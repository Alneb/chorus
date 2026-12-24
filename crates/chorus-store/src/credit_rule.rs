//! Credit rules (docs/design/MANUAL-EDITS.md): the owner's reading of a printed credit. A rule
//! says "wherever `text` is printed as a run of a credit, it means these parts": one name made
//! several ("Burial & Four Tet" → Burial, Four Tet) or several made one ("Bob / Alice", a band).
//! A rule spells its text exactly, so what is printed never changes, only which artists it names.
//!
//! Written as one journal event that re-reads every credit the rule touches (logged step by
//! step, so it undoes); applied again by the store on every scan, before artists are resolved.
//! A child of `merge`: it shares the undo log and the credit fold.

use std::borrow::Cow;
use std::collections::HashMap;

use chorus_domain::change::{Change, Op};
use chorus_domain::credit::{AliasKind, AliasSource};
use chorus_domain::id::Id;
use chorus_domain::key::{KeyKind, NameKey, sort_key};
use chorus_domain::split::{NamePart, apply_rules, rule_spells};
use serde_json::{Value, json};

use super::refs::ARTIST_REFS;
use super::{Step, corrupt};
use crate::library::{NewLocalFile, TagArtist, credit_key_of, public_id};
use crate::remote::NewStream;
use crate::{Result, StoreError, WriteTx};

/// One credit's re-reading under a new rule.
struct Reread {
    credit: i64,
    key: String,
    /// `(artist, name, join)` as stored.
    old: Vec<(i64, String, String)>,
    new: Vec<NamePart>,
}

fn parts_json(parts: &[NamePart]) -> Value {
    Value::Array(parts.iter().map(|p| json!({"name": p.name, "join": p.join})).collect())
}

fn parts_of(v: &Value) -> Option<Vec<NamePart>> {
    v.as_array()?
        .iter()
        .map(|p| Some(NamePart { name: p["name"].as_str()?.to_owned(), join: p["join"].as_str()?.to_owned() }))
        .collect()
}

/// A stored rule, as the API lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreditRuleRow {
    pub text: String,
    pub parts: Vec<NamePart>,
}

impl crate::Store {
    /// How many credits a credit-rule event re-read (its payload's `credits`).
    pub async fn event_credits(&self, event: i64) -> Result<u32> {
        let n = sqlx::query_scalar!(
            r#"SELECT COALESCE(json_array_length(payload, '$.credits'), 0) AS "n!: i64" FROM event WHERE id = ?"#,
            event
        )
        .fetch_optional(self.reader())
        .await?
        .ok_or(StoreError::NotFound("event"))?;
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }

    /// Every credit rule, by text.
    pub async fn credit_rules(&self) -> Result<Vec<CreditRuleRow>> {
        let rows = sqlx::query!(r#"SELECT text AS "text!: String", parts FROM credit_rule ORDER BY text"#)
            .fetch_all(self.reader())
            .await?;
        rows.into_iter()
            .map(|r| {
                let parts = serde_json::from_str(&r.parts).ok().as_ref().and_then(parts_of);
                Ok(CreditRuleRow { parts: parts.ok_or_else(|| corrupt("credit_rule", &r.parts))?, text: r.text })
            })
            .collect()
    }
}

/// A credit as the rules read it; `None` when none of them applies.
fn read_by(rules: &HashMap<String, Vec<NamePart>>, artists: &[TagArtist]) -> Option<Vec<TagArtist>> {
    let parts: Vec<NamePart> =
        artists.iter().map(|a| NamePart { name: a.name.clone(), join: a.join.clone() }).collect();
    let mbid_of = |name: &str| artists.iter().find(|a| a.name == name).and_then(|a| a.mbid);
    let new = apply_rules(&parts, |t| rules.get(t).cloned())?;
    Some(new.into_iter().map(|p| TagArtist { mbid: mbid_of(&p.name), name: p.name, join: p.join }).collect())
}

impl WriteTx {
    /// A stream as the rules read its artists.
    pub(crate) async fn read_stream_credit<'s>(&mut self, s: &'s NewStream) -> Result<Cow<'s, NewStream>> {
        let rules = self.rules().await?;
        Ok(match read_by(&rules, &s.artists) {
            Some(artists) => Cow::Owned(NewStream { artists, ..s.clone() }),
            None => Cow::Borrowed(s),
        })
    }

    /// Every rule, by the text it reads (none: an empty map, and the scan skips the work).
    async fn rules(&mut self) -> Result<HashMap<String, Vec<NamePart>>> {
        let rows =
            sqlx::query!(r#"SELECT text AS "text!: String", parts FROM credit_rule"#).fetch_all(self.conn()).await?;
        let mut out = HashMap::with_capacity(rows.len());
        for r in rows {
            let parts = serde_json::from_str(&r.parts).ok().as_ref().and_then(parts_of);
            out.insert(r.text, parts.ok_or_else(|| corrupt("credit_rule", &r.parts))?);
        }
        Ok(out)
    }

    /// The file as the rules read its credits (the file itself when no rule applies). An MBID
    /// stays on a part that keeps its name.
    pub(crate) async fn read_credits<'f>(&mut self, f: &'f NewLocalFile) -> Result<Cow<'f, NewLocalFile>> {
        let rules = self.rules().await?;
        if rules.is_empty() {
            return Ok(Cow::Borrowed(f));
        }
        let (artists, album_artists) = (read_by(&rules, &f.tags.artists), read_by(&rules, &f.tags.album_artists));
        if artists.is_none() && album_artists.is_none() {
            return Ok(Cow::Borrowed(f));
        }
        let mut out = f.clone();
        if let Some(a) = artists {
            out.tags.artists = a;
        }
        if let Some(a) = album_artists {
            out.tags.album_artists = a;
        }
        Ok(Cow::Owned(out))
    }

    /// Write the rule `text` → `parts` (replacing one for the same text) under `event`, and
    /// re-read every credit it touches. Returns the credits changed and the artists they no
    /// longer name (the journal's subject).
    pub(super) async fn write_credit_rule(
        &mut self,
        text: &str,
        parts: &[NamePart],
        event: i64,
        steps: &mut Vec<Step>,
    ) -> Result<Vec<i64>> {
        let plan = self.plan_credit_rule(text, parts).await?;
        let shape = self.shape("credit_rule").await?;
        let sql = format!("DELETE FROM credit_rule WHERE text = ? RETURNING {}", shape.row_json());
        for row in self.fetch_objects(&sql, &[json!(text)]).await? {
            steps.push(Step::Deleted { table: "credit_rule".into(), row });
        }
        let stored = parts_json(parts).to_string();
        sqlx::query!("INSERT INTO credit_rule (text, parts, event_id) VALUES (?, ?, ?)", text, stored, event)
            .execute(self.conn())
            .await?;
        steps.push(Step::Inserted { table: "credit_rule".into(), keys: vec![obj("text", json!(text))] });
        let mut changed = Vec::new();
        let mut left: Vec<i64> = Vec::new();
        for r in &plan {
            if self.reread(r, steps).await? {
                changed.push(r.credit);
                for (artist, name, _) in &r.old {
                    if !r.new.iter().any(|p| &p.name == name) && !left.contains(artist) {
                        left.push(*artist);
                    }
                }
            }
        }
        for artist in left {
            self.drop_uncredited(artist, steps).await?;
        }
        Ok(changed)
    }

    /// The artists a rule would stop naming (for the journal), and its validation.
    pub(super) async fn credit_rule_subjects(&mut self, text: &str, parts: &[NamePart]) -> Result<Vec<i64>> {
        if !rule_spells(text, parts) {
            return Err(StoreError::Refused(
                "the parts must spell the text exactly: names without spaces around them, every join but the last"
                    .into(),
            ));
        }
        let mut subjects = Vec::new();
        for r in self.plan_credit_rule(text, parts).await? {
            for (artist, name, _) in &r.old {
                if !r.new.iter().any(|p| &p.name == name) && !subjects.contains(artist) {
                    subjects.push(*artist);
                }
            }
        }
        Ok(subjects)
    }

    /// Every credit whose printed parts the rule reads differently.
    async fn plan_credit_rule(&mut self, text: &str, parts: &[NamePart]) -> Result<Vec<Reread>> {
        // Candidates: a credited name inside the text (every name of a run is).
        let rows = sqlx::query!(
            r#"SELECT c.id AS "credit!: i64", c.key, p.artist_id AS "artist!: i64", p.credited_as, p.join_phrase
               FROM artist_credit c JOIN artist_credit_part p ON p.credit_id = c.id
               WHERE c.id IN (SELECT credit_id FROM artist_credit_part WHERE instr(?, credited_as) > 0)
               ORDER BY c.id, p.position"#,
            text
        )
        .fetch_all(self.conn())
        .await?;
        let mut plan: Vec<Reread> = Vec::new();
        for row in rows {
            match plan.last_mut() {
                Some(r) if r.credit == row.credit => r.old.push((row.artist, row.credited_as, row.join_phrase)),
                _ => plan.push(Reread {
                    credit: row.credit,
                    key: row.key,
                    old: vec![(row.artist, row.credited_as, row.join_phrase)],
                    new: Vec::new(),
                }),
            }
        }
        plan.retain_mut(|r| {
            let old: Vec<NamePart> =
                r.old.iter().map(|(_, name, join)| NamePart { name: name.clone(), join: join.clone() }).collect();
            match apply_rules(&old, |t| (t == text).then(|| parts.to_vec())) {
                Some(new) => {
                    r.new = new;
                    true
                }
                None => false,
            }
        });
        Ok(plan)
    }

    /// One credit re-read: its parts rewritten (or the credit folded into the one that already
    /// reads that way). `false` when the new reading is the same credit after all.
    async fn reread(&mut self, r: &Reread, steps: &mut Vec<Step>) -> Result<bool> {
        let mut ids = Vec::with_capacity(r.new.len());
        for p in &r.new {
            let kept = r.old.iter().find(|(_, name, _)| *name == p.name).map(|(a, ..)| *a);
            ids.push(match kept {
                Some(a) => a,
                None => self.artist_named(&p.name, steps).await?,
            });
        }
        let spelled: Vec<(i64, &str, &str)> =
            r.new.iter().zip(&ids).map(|(p, a)| (*a, p.name.as_str(), p.join.as_str())).collect();
        let key = credit_key_of(&spelled);
        if key == r.key {
            return Ok(false);
        }
        let twin = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM artist_credit WHERE key = ?"#, key)
            .fetch_optional(self.conn())
            .await?;
        if let Some(twin) = twin {
            self.record_credit_users(r.credit).await?;
            self.fold_credit(r.credit, twin, steps).await?;
            self.record_credit_users(twin).await?;
            return Ok(true);
        }
        let shape = self.shape("artist_credit_part").await?;
        let sql = format!("DELETE FROM artist_credit_part WHERE credit_id = ? RETURNING {}", shape.row_json());
        for row in self.fetch_objects(&sql, &[json!(r.credit)]).await? {
            steps.push(Step::Deleted { table: "artist_credit_part".into(), row });
        }
        let mut keys = Vec::new();
        for (position, (artist, name, join)) in (0_i64..).zip(&spelled) {
            sqlx::query!(
                "INSERT INTO artist_credit_part (credit_id, position, artist_id, credited_as, join_phrase) VALUES (?, ?, ?, ?, ?)",
                r.credit,
                position,
                artist,
                name,
                join
            )
            .execute(self.conn())
            .await?;
            keys.push(
                [("credit_id".to_owned(), json!(r.credit)), ("position".to_owned(), json!(position))]
                    .into_iter()
                    .collect(),
            );
        }
        steps.push(Step::Inserted { table: "artist_credit_part".into(), keys });
        steps.push(Step::Updated {
            table: "artist_credit".into(),
            key: obj("id", json!(r.credit)),
            before: obj("key", json!(r.key)),
        });
        sqlx::query!("UPDATE artist_credit SET key = ? WHERE id = ?", key, r.credit).execute(self.conn()).await?;
        self.record_credit_users(r.credit).await?;
        Ok(true)
    }

    /// An artist no credit names any more goes now, logged with every row pointing at it, so
    /// the undo can name it again (the scan's settle would delete it unlogged).
    async fn drop_uncredited(&mut self, artist: i64, steps: &mut Vec<Step>) -> Result<()> {
        let credited = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM artist_credit_part WHERE artist_id = ?) AS "x!: bool""#,
            artist
        )
        .fetch_one(self.conn())
        .await?;
        if credited {
            return Ok(());
        }
        for rf in ARTIST_REFS {
            let shape = self.shape(rf.table).await?;
            let sql =
                format!("DELETE FROM \"{}\" WHERE \"{}\" = ? RETURNING {}", rf.table, rf.column, shape.row_json());
            for row in self.fetch_objects(&sql, &[json!(artist)]).await? {
                steps.push(Step::Deleted { table: rf.table.into(), row });
            }
        }
        let shape = self.shape("artist").await?;
        let sql = format!("DELETE FROM artist WHERE id = ? RETURNING {}", shape.row_json());
        for row in self.fetch_objects(&sql, &[json!(artist)]).await? {
            steps.push(Step::Deleted { table: "artist".into(), row });
        }
        self.record(Change::Artist { id: Id::from_raw(artist), op: Op::Delete });
        Ok(())
    }

    /// The artist a rule's new name means: one already known by that name, else a new one
    /// (logged, so the undo removes it).
    async fn artist_named(&mut self, name: &str, steps: &mut Vec<Step>) -> Result<i64> {
        let key = NameKey::artist(name);
        let key = key.as_str();
        let known = sqlx::query_scalar!(
            r#"SELECT artist_id AS "id!: i64" FROM artist_alias WHERE key = ? ORDER BY artist_id LIMIT 1"#,
            key
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(id) = known {
            return Ok(id);
        }
        let (uuid, now) = (public_id(), self.now().0);
        let id = sqlx::query_scalar!(
            r#"INSERT INTO artist (uuid, created_at) VALUES (?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            now
        )
        .fetch_one(self.conn())
        .await?;
        let id = self.own_id("artist", id).await?;
        let (sort, kind, source) =
            (sort_key(name, KeyKind::Artist), AliasKind::Name.as_str(), AliasSource::User.as_str());
        sqlx::query!(
            "INSERT INTO artist_alias (artist_id, text, key, sort_key, kind, source, is_primary) VALUES (?, ?, ?, ?, ?, ?, 1)",
            id,
            name,
            key,
            sort,
            kind,
            source
        )
        .execute(self.conn())
        .await?;
        // The alias goes with the artist (ON DELETE CASCADE) when the undo removes it.
        steps.push(Step::Inserted { table: "artist".into(), keys: vec![obj("id", json!(id))] });
        self.record(Change::Artist { id: Id::from_raw(id), op: Op::Upsert });
        Ok(id)
    }

    /// Everything a credit is printed on, and the artists it names, for clients to refetch.
    pub(super) async fn record_credit_users(&mut self, credit: i64) -> Result<()> {
        let rows = sqlx::query!(
            r#"SELECT 'release' AS "kind!: String", id AS "id!: i64" FROM release WHERE credit_id = ?1
               UNION SELECT 'release', release_id FROM track WHERE credit_id = ?1
               UNION SELECT 'release', r.id FROM release r JOIN release_group g ON g.id = r.release_group_id WHERE g.credit_id = ?1
               UNION SELECT 'recording', id FROM recording WHERE credit_id = ?1
               UNION SELECT 'artist', artist_id FROM artist_credit_part WHERE credit_id = ?1"#,
            credit
        )
        .fetch_all(self.conn())
        .await?;
        for r in rows {
            let id = r.id;
            self.record(match r.kind.as_str() {
                "release" => Change::Release { id: Id::from_raw(id), op: Op::Upsert },
                "recording" => Change::Recording { id: Id::from_raw(id), op: Op::Upsert },
                _ => Change::Artist { id: Id::from_raw(id), op: Op::Upsert },
            });
        }
        Ok(())
    }
}

fn obj(k: &str, v: Value) -> serde_json::Map<String, Value> {
    [(k.to_owned(), v)].into_iter().collect()
}
