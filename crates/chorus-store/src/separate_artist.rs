//! Two artists of one name that the library took for one (docs/design/MANUAL-EDITS.md §Splitting): some of
//! the albums go to a new artist of the same name, with the songs that are only on them.
//!
//! * A few words tell the two apart (`artist.disambiguation`, set by a person): the identify rules never
//!   join an artist with such words to another of its name.
//! * A credit is one row for everything that prints it, so what goes gets credits of its own.
//! * The name still finds the first artist. A file or a stream of an album finds the album first, and
//!   there the name means the album's artist ([`WriteTx::resolve_artists_on`]).
//! * What the sources know of the first artist is not the other's: its links are blocked for the new one.
//!
//! Stars, ratings and exclusions of the artist stay with the first.

use chorus_domain::change::{Change, Op};
use chorus_domain::credit::AliasSource;
use chorus_domain::entity::{Artist, Release};
use chorus_domain::id::Id;
use chorus_domain::key::NameKey;
use chorus_metadata::model::EntityKind;
use serde_json::{Value, json};

use super::Step;
use super::edit::{Place, obj};
use crate::library::{TagArtist, TagFacts, credit_key_of, recording_key};
use crate::{Result, StoreError, WriteTx};

/// What prints a credit, and the rows of it that go to the new artist: those of the albums, and the songs
/// that are on no other album.
const PRINTED: [(&str, &str); 4] = [
    ("release_group", "SELECT x.id, x.credit_id FROM release_group x WHERE x.id IN (SELECT value FROM json_each(?1))"),
    ("release", "SELECT x.id, x.credit_id FROM release x WHERE x.release_group_id IN (SELECT value FROM json_each(?1))"),
    (
        "track",
        "SELECT x.id, x.credit_id FROM track x JOIN release r ON r.id = x.release_id
          WHERE r.release_group_id IN (SELECT value FROM json_each(?1))",
    ),
    (
        "recording",
        "SELECT x.id, x.credit_id FROM recording x
          WHERE EXISTS (SELECT 1 FROM track t JOIN release r ON r.id = t.release_id
                         WHERE t.recording_id = x.id AND r.release_group_id IN (SELECT value FROM json_each(?1)))
            AND NOT EXISTS (SELECT 1 FROM track t JOIN release r ON r.id = t.release_id
                             WHERE t.recording_id = x.id AND r.release_group_id NOT IN (SELECT value FROM json_each(?1)))",
    ),
];

/// Whether the recording `r` and the credit `?2` have one first artist.
const SAME_LEAD: &str =
    "ifnull((SELECT p.artist_id FROM artist_credit_part p WHERE p.credit_id = r.credit_id AND p.position = 0)
    = (SELECT p.artist_id FROM artist_credit_part p WHERE p.credit_id = ?2 AND p.position = 0), 0)";

impl WriteTx {
    /// The new artist, with everything of these albums that named the old one.
    pub(super) async fn separate_artist(
        &mut self,
        from: i64,
        groups: &[i64],
        about: &str,
        event: i64,
        steps: &mut Vec<Step>,
    ) -> Result<i64> {
        let about = about.trim();
        if about.is_empty() {
            return Err(StoreError::Refused("say in a few words which artist of this name it is".into()));
        }
        let into = self.insert_namesake(from, about, event, steps).await?;
        let groups = super::separate::ids_json(groups);
        let mut credits: std::collections::BTreeMap<i64, i64> = std::collections::BTreeMap::new();
        for (table, sql) in PRINTED {
            let rows: Vec<(i64, i64)> = sqlx::query_as(sql).bind(&groups).fetch_all(self.conn()).await?;
            let mut by_credit: std::collections::BTreeMap<i64, Vec<i64>> = std::collections::BTreeMap::new();
            for (id, credit) in rows {
                by_credit.entry(credit).or_default().push(id);
            }
            for (old, ids) in by_credit {
                let new = match credits.get(&old) {
                    Some(new) => *new,
                    None => self.credit_of_namesake(old, from, into, steps).await?,
                };
                credits.insert(old, new);
                if new == old {
                    continue;
                }
                self.move_rows(table, "credit_id", old, new, "id", &ids, steps).await?;
                let place = match table {
                    "recording" => "recording_id",
                    "release" => "release_id",
                    "track" => "track_id",
                    _ => continue,
                };
                self.move_rows("credit_role", "artist_id", from, into, place, &ids, steps).await?;
            }
        }
        // A credit nothing prints any more goes now, logged: tidying up would delete it unlogged.
        for (old, new) in credits {
            if old != new && !self.is_credit_used(old).await? {
                self.fold_credit(old, new, steps).await?;
            }
        }
        Ok(into)
    }

    /// A new artist by the name of `from`, told apart by what a person wrote.
    async fn insert_namesake(&mut self, from: i64, about: &str, event: i64, steps: &mut Vec<Step>) -> Result<i64> {
        let (uuid, now) = (crate::library::public_id(), self.now().0);
        let into: i64 = sqlx::query_scalar(
            r#"INSERT INTO artist (uuid, sources, created_at) VALUES (?, '{"disambiguation":"user"}', ?) RETURNING id"#,
        )
        .bind(uuid)
        .bind(now)
        .fetch_one(self.conn())
        .await?;
        let into = self.own_id("artist", into).await?;
        steps.push(Step::Inserted { table: "artist".into(), keys: vec![obj(&[("id", json!(into))])] });
        let name: String = sqlx::query_scalar("SELECT text FROM artist_alias WHERE artist_id = ? AND is_primary = 1")
            .bind(from)
            .fetch_one(self.conn())
            .await?;
        self.insert_artist_alias(into, &name, AliasSource::User, true).await?;
        steps.push(Step::Inserted {
            table: "artist_alias".into(),
            keys: vec![obj(&[("artist_id", json!(into)), ("text", json!(name))])],
        });
        let place = Place {
            table: "artist",
            id: into,
            entity: "artist",
            field: "disambiguation",
            columns: vec![("disambiguation", json!(about))],
            lock: Some(json!(about)),
        };
        self.set_field(&place, event, steps).await?;
        let blocked: Vec<i64> = sqlx::query_scalar(
            "INSERT INTO source_link (artist_id, source, kind, external_id, state, method, confidence, event_id, decided_at)
             SELECT ?1, source, kind, external_id, 'blocked', 'user', 1.0, ?3, ?4 FROM source_link
              WHERE artist_id = ?2 AND state = 'linked' RETURNING id",
        )
        .bind(into)
        .bind(from)
        .bind(event)
        .bind(now)
        .fetch_all(self.conn())
        .await?;
        if !blocked.is_empty() {
            let keys = blocked.into_iter().map(|id| obj(&[("id", json!(id))])).collect();
            steps.push(Step::Inserted { table: "source_link".into(), keys });
        }
        Ok(into)
    }

    /// `credit` with the new artist in the old one's place; itself when it doesn't name the old one.
    async fn credit_of_namesake(&mut self, credit: i64, from: i64, into: i64, steps: &mut Vec<Step>) -> Result<i64> {
        let parts: Vec<(i64, i64, String, String)> = sqlx::query_as(
            "SELECT position, artist_id, credited_as, join_phrase FROM artist_credit_part WHERE credit_id = ? ORDER BY position",
        )
        .bind(credit)
        .fetch_all(self.conn())
        .await?;
        if parts.iter().all(|p| p.1 != from) {
            return Ok(credit);
        }
        let named = |artist: i64| if artist == from { into } else { artist };
        let key = credit_key_of(&parts.iter().map(|p| (named(p.1), p.2.as_str(), p.3.as_str())).collect::<Vec<_>>());
        let new: i64 = sqlx::query_scalar("INSERT INTO artist_credit (uuid, key) VALUES (?, ?) RETURNING id")
            .bind(crate::library::public_id())
            .bind(key)
            .fetch_one(self.conn())
            .await?;
        steps.push(Step::Inserted { table: "artist_credit".into(), keys: vec![obj(&[("id", json!(new))])] });
        let mut keys = Vec::with_capacity(parts.len());
        for (position, artist, name, join) in parts {
            sqlx::query(
                "INSERT INTO artist_credit_part (credit_id, position, artist_id, credited_as, join_phrase) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(new)
            .bind(position)
            .bind(named(artist))
            .bind(name)
            .bind(join)
            .execute(self.conn())
            .await?;
            keys.push(obj(&[("credit_id", json!(new)), ("position", json!(position))]));
        }
        steps.push(Step::Inserted { table: "artist_credit_part".into(), keys });
        Ok(new)
    }

    async fn is_credit_used(&mut self, credit: i64) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM release_group WHERE credit_id = ?1) OR EXISTS (SELECT 1 FROM release WHERE credit_id = ?1)
                 OR EXISTS (SELECT 1 FROM track WHERE credit_id = ?1) OR EXISTS (SELECT 1 FROM recording WHERE credit_id = ?1)",
        )
        .bind(credit)
        .fetch_one(self.conn())
        .await?)
    }

    /// What has come to a split-off artist since the split, seen while its undo runs: the credits it got by
    /// the split are gone by then, so what still prints one, or names the artist, is new.
    pub(super) async fn uses_of_namesake(&mut self, artist: i64) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT (SELECT COUNT(*) FROM artist_credit_part WHERE artist_id = ?1) + (SELECT COUNT(*) FROM star WHERE artist_id = ?1)
                  + (SELECT COUNT(*) FROM rating WHERE artist_id = ?1) + (SELECT COUNT(*) FROM exclusion WHERE artist_id = ?1)
                  + (SELECT COUNT(*) FROM copy_rule WHERE artist_id = ?1) + (SELECT COUNT(*) FROM credit_role WHERE artist_id = ?1)
                  + (SELECT COUNT(*) FROM artist_say WHERE artist_id = ?1)
                  + (SELECT COUNT(*) FROM track t WHERE NOT EXISTS (SELECT 1 FROM artist_credit c WHERE c.id = t.credit_id))
                  + (SELECT COUNT(*) FROM recording t WHERE NOT EXISTS (SELECT 1 FROM artist_credit c WHERE c.id = t.credit_id))
                  + (SELECT COUNT(*) FROM release t WHERE NOT EXISTS (SELECT 1 FROM artist_credit c WHERE c.id = t.credit_id))",
        )
        .bind(artist)
        .fetch_one(self.conn())
        .await?)
    }

    /// Whether a person told two artists of this name apart.
    pub(crate) async fn has_namesakes(&mut self, name: &str) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT COUNT(DISTINCT n.artist_id) > 1 AND MAX(ifnull(json_extract(a.sources, '$.disambiguation'), '') = 'user')
               FROM artist_alias n JOIN artist a ON a.id = n.artist_id WHERE n.key = ?",
        )
        .bind(NameKey::artist(name).as_str())
        .fetch_one(self.conn())
        .await?)
    }

    /// As [`WriteTx::resolve_artists`], for what is on `release`: a name that several artists have means the
    /// one the album is by.
    pub(crate) async fn resolve_artists_on(
        &mut self,
        release: Id<Release>,
        parts: &[TagArtist],
        source: AliasSource,
    ) -> Result<Vec<Id<Artist>>> {
        let mut ids = self.resolve_artists(parts, source).await?;
        for (id, p) in ids.iter_mut().zip(parts).filter(|(_, p)| p.mbid.is_none()) {
            if !self.has_namesakes(&p.name).await? {
                continue;
            }
            let own: Option<i64> = sqlx::query_scalar(
                "SELECT p.artist_id FROM release r JOIN artist_credit_part p ON p.credit_id = r.credit_id
                   JOIN artist_alias n ON n.artist_id = p.artist_id AND n.key = ?2
                  WHERE r.id = ?1 ORDER BY p.position LIMIT 1",
            )
            .bind(release.raw())
            .bind(NameKey::artist(&p.name).as_str())
            .fetch_optional(self.conn())
            .await?;
            if let Some(own) = own {
                *id = Id::from_raw(own);
            }
        }
        Ok(ids)
    }

    /// The recording found by a song's name, unless it is by the other artist of that name: then this one's
    /// own song of the name, if there is one. `credit`: who the song is by.
    pub(crate) async fn not_the_namesakes(&mut self, found: i64, t: &TagFacts, credit: i64) -> Result<Option<i64>> {
        let Some(first) = t.artists.first() else { return Ok(Some(found)) };
        if t.recording_mbid.is_some() || !self.has_namesakes(&first.name).await? {
            return Ok(Some(found));
        }
        let same: bool =
            sqlx::query_scalar(super::audited(format!("SELECT {SAME_LEAD} FROM recording r WHERE r.id = ?1")))
                .bind(found)
                .bind(credit)
                .fetch_one(self.conn())
                .await?;
        if same {
            return Ok(Some(found));
        }
        Ok(sqlx::query_scalar(super::audited(format!(
            "SELECT r.id FROM recording r WHERE r.tag_key = ?1 AND {SAME_LEAD} ORDER BY r.id LIMIT 1"
        )))
        .bind(recording_key(t))
        .bind(credit)
        .fetch_optional(self.conn())
        .await?)
    }

    /// Both artists and all they are credited on changed; after an undo the new one is gone.
    pub(super) async fn record_namesakes(&mut self, payload: &Value) -> Result<()> {
        for side in ["from", "into"] {
            let id = payload[side].as_i64().unwrap_or_default();
            let here: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM artist WHERE id = ?)")
                .bind(id)
                .fetch_one(self.conn())
                .await?;
            if here {
                self.record_credited(id).await?;
            } else {
                self.record(Change::Artist { id: Id::from_raw(id), op: Op::Delete });
            }
        }
        self.touch_claimed(EntityKind::Artist, payload["from"].as_i64().unwrap_or_default()).await
    }
}

#[cfg(test)]
#[path = "separate_artist_tests.rs"]
mod tests;
