//! Splitting by hand (docs/design/MANUAL-EDITS.md §Splitting): part of a recording, an edition
//! or an album that the scanner joined becomes its own. One `separate` event per split; its undo
//! log (the merge [`Step`]s) joins them again. The two sides get a negative `match_label`, so the
//! identify rules never merge them back, and locks keep the scanner from re-joining them:
//! * a recording: each moved copy is locked to the new recording (`user_override('copy', id,
//!   'recording')`, value `{recording, from}`), honoured while the file's tags still resolve to
//!   `from` (a retagged file follows its tags again, as with a moved track);
//! * an edition: each track moves with the "move a track" lock;
//! * an album: each edition is locked to its new album;
//! * an artist: `separate_artist.rs`.
//!
//! Data that knows the file follows it (owner, session 010): plays of a moved copy, playlist
//! entries and copy pins on a moved copy, the words read from its file, and what a stream's
//! service says of it. Likes, ratings and the rest stay on the original.
//! Copies that share a track are split in `separate_copies.rs`.

use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup, Track};
use chorus_domain::id::Id;
use chorus_domain::identity::Evidence;
use serde_json::{Value, json};

#[path = "separate_copies.rs"]
mod copies;
pub use copies::SeparateCopies;

use super::edit::{Place, obj};
use super::{Actor, Decision, Step};
use crate::{Result, StoreError, WriteTx};

/// What to split off, and from what. Every listed item must belong to `from`, and at least
/// one item must stay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Separate {
    /// These tracks (with their copies) become a new recording.
    Recording { from: Id<Recording>, tracks: Vec<Id<Track>> },
    /// These tracks (with their discs and copies) become a new edition of the same album.
    Release { from: Id<Release>, tracks: Vec<Id<Track>> },
    /// These editions become a new album.
    Group { from: Id<ReleaseGroup>, releases: Vec<Id<Release>> },
    /// These albums are by another artist of the same name. `about`: a few words that tell the two apart.
    Artist { from: Id<Artist>, albums: Vec<Id<ReleaseGroup>>, about: String },
}

impl Separate {
    const fn entity(&self) -> &'static str {
        match self {
            Self::Recording { .. } => "recording",
            Self::Release { .. } => "release",
            Self::Group { .. } => "release_group",
            Self::Artist { .. } => "artist",
        }
    }

    fn from(&self) -> i64 {
        match self {
            Self::Recording { from, .. } => from.raw(),
            Self::Release { from, .. } => from.raw(),
            Self::Group { from, .. } => from.raw(),
            Self::Artist { from, .. } => from.raw(),
        }
    }

    fn items(&self) -> Vec<i64> {
        let mut v: Vec<i64> = match self {
            Self::Recording { tracks, .. } | Self::Release { tracks, .. } => tracks.iter().map(|t| t.raw()).collect(),
            Self::Group { releases, .. } => releases.iter().map(|r| r.raw()).collect(),
            Self::Artist { albums, .. } => albums.iter().map(|a| a.raw()).collect(),
        };
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// A JSON array of ids, for `IN (SELECT value FROM json_each(?))`.
pub(super) fn ids_json(ids: &[i64]) -> String {
    serde_json::to_string(ids).unwrap_or_else(|_| "[]".into())
}

impl WriteTx {
    /// Split part of an entity off into a new one; returns (event id, the new entity's row id).
    pub async fn separate(&mut self, what: &Separate, actor: &Actor) -> Result<(i64, i64)> {
        self.defer_foreign_keys().await?;
        let (entity, from, items) = (what.entity(), what.from(), what.items());
        self.check_separable(what, from, &items).await?;
        let why = Decision {
            actor: actor.clone(),
            evidence: vec![Evidence::User],
            confidence: None,
            scorer: None,
            features: None,
        };
        let payload = json!({"entity": entity, "from": from, "items": items});
        let event = self.write_event(&crate::library::public_id(), "separate", actor, &payload, &why, None).await?;
        let mut steps = Vec::new();
        let into = match what {
            Separate::Recording { .. } => self.separate_recording(from, &items, event, &mut steps).await?,
            Separate::Release { .. } => self.separate_release(from, &items, event, &mut steps).await?,
            Separate::Group { .. } => self.separate_group(from, &items, event, &mut steps).await?,
            Separate::Artist { about, .. } => self.separate_artist(from, &items, about, event, &mut steps).await?,
        };
        self.keep_apart(entity, from, into, &mut steps).await?;
        let mut payload = payload;
        payload["into"] = json!(into);
        let releases = self.touched_releases(entity, from, into).await?;
        payload["releases"] = json!(releases);
        let (p, undo) =
            (payload.to_string(), serde_json::to_string(&steps).map_err(|e| sqlx::Error::Encode(Box::new(e)))?);
        sqlx::query!("UPDATE event SET payload = ?, undo = ? WHERE id = ?", p, undo, event)
            .execute(self.conn())
            .await?;
        self.settle_library().await?;
        self.record_separated(&payload).await?;
        Ok((event, into))
    }

    /// Every item belongs to `from`, and something stays behind.
    async fn check_separable(&mut self, what: &Separate, from: i64, items: &[i64]) -> Result<()> {
        if items.is_empty() {
            return Err(StoreError::Refused("name at least one item to split off".into()));
        }
        let ids = ids_json(items);
        let (exists, mine, total) = match what {
            Separate::Recording { .. } => {
                let r = sqlx::query!(
                    r#"SELECT (SELECT COUNT(*) FROM recording WHERE id = ?1) AS "e!: i64",
                              (SELECT COUNT(*) FROM track WHERE recording_id = ?1 AND id IN (SELECT value FROM json_each(?2))) AS "m!: i64",
                              (SELECT COUNT(*) FROM track WHERE recording_id = ?1) AS "t!: i64""#,
                    from,
                    ids
                )
                .fetch_one(self.conn())
                .await?;
                (r.e, r.m, r.t)
            }
            Separate::Release { .. } => {
                let r = sqlx::query!(
                    r#"SELECT (SELECT COUNT(*) FROM release WHERE id = ?1) AS "e!: i64",
                              (SELECT COUNT(*) FROM track WHERE release_id = ?1 AND id IN (SELECT value FROM json_each(?2))) AS "m!: i64",
                              (SELECT COUNT(*) FROM track WHERE release_id = ?1) AS "t!: i64""#,
                    from,
                    ids
                )
                .fetch_one(self.conn())
                .await?;
                (r.e, r.m, r.t)
            }
            Separate::Group { .. } => {
                let r = sqlx::query!(
                    r#"SELECT (SELECT COUNT(*) FROM release_group WHERE id = ?1) AS "e!: i64",
                              (SELECT COUNT(*) FROM release WHERE release_group_id = ?1 AND id IN (SELECT value FROM json_each(?2))) AS "m!: i64",
                              (SELECT COUNT(*) FROM release WHERE release_group_id = ?1) AS "t!: i64""#,
                    from,
                    ids
                )
                .fetch_one(self.conn())
                .await?;
                (r.e, r.m, r.t)
            }
            Separate::Artist { .. } => {
                sqlx::query_as(
                    "SELECT (SELECT COUNT(*) FROM artist WHERE id = ?1), ifnull(SUM(g.id IN (SELECT value FROM json_each(?2))), 0), COUNT(*)
                       FROM release_group g
                      WHERE EXISTS (SELECT 1 FROM artist_credit_part p WHERE p.credit_id = g.credit_id AND p.artist_id = ?1)",
                )
                .bind(from)
                .bind(ids)
                .fetch_one(self.conn())
                .await?
            }
        };
        let entity = what.entity();
        if exists == 0 {
            return Err(StoreError::NotFound(match what {
                Separate::Recording { .. } => "recording",
                Separate::Release { .. } => "release",
                Separate::Group { .. } => "release_group",
                Separate::Artist { .. } => "artist",
            }));
        }
        if usize::try_from(mine).unwrap_or(0) != items.len() {
            return Err(StoreError::Refused(format!("every item must belong to this {entity}")));
        }
        if mine == total {
            return Err(StoreError::Refused(format!("leave at least one item on this {entity}")));
        }
        Ok(())
    }

    /// A new recording named and credited as the first moved track prints it, with `from`'s
    /// version (no MBID, ISRC or key: they stay evidence of the original); then the tracks, their
    /// copies and what follows the copies.
    async fn separate_recording(
        &mut self,
        from: i64,
        tracks: &[i64],
        event: i64,
        steps: &mut Vec<Step>,
    ) -> Result<i64> {
        let (uuid, now, first) =
            (crate::library::public_id(), self.now().0, tracks.first().copied().unwrap_or_default());
        let into = sqlx::query_scalar!(
            r#"INSERT INTO recording (uuid, credit_id, duration_ms, version, hidden, created_at)
               SELECT ?, t.credit_id, t.duration_ms, r.version, r.hidden, ? FROM recording r JOIN track t ON t.id = ?
               WHERE r.id = ?
               RETURNING id AS "id!: i64""#,
            uuid,
            now,
            first,
            from
        )
        .fetch_one(self.conn())
        .await?;
        let into = self.own_id("recording", into).await?;
        steps.push(Step::Inserted { table: "recording".into(), keys: vec![obj(&[("id", json!(into))])] });
        let alias = sqlx::query_scalar!(
            r#"INSERT INTO recording_alias (recording_id, text, source, is_primary)
               SELECT ?, title, 'file_tag', 1 FROM track WHERE id = ?
               RETURNING text AS "t!: String""#,
            into,
            first
        )
        .fetch_all(self.conn())
        .await?;
        steps.push(Step::Inserted {
            table: "recording_alias".into(),
            keys: alias.into_iter().map(|t| obj(&[("recording_id", json!(into)), ("text", json!(t))])).collect(),
        });

        let ids = ids_json(tracks);
        let copies = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM copy WHERE recording_id = ? AND track_id IN (SELECT value FROM json_each(?))"#,
            from,
            ids
        )
        .fetch_all(self.conn())
        .await?;
        self.move_rows("track", "recording_id", from, into, "id", tracks, steps).await?;
        // Each copy is locked to the new recording while its tags still say `from`.
        for c in &copies {
            let place = Place {
                table: "copy",
                id: *c,
                entity: "copy",
                field: "recording",
                columns: vec![("recording_id", json!(into))],
                lock: Some(json!({"recording": into, "from": from})),
            };
            self.set_field(&place, event, steps).await?;
        }
        self.with_copies(&copies, from, into, steps).await?;
        Ok(into)
    }

    /// What knows `copies` goes with them to `into`: their plays, what is pinned to them, the words read from
    /// their files, and what the services say of their streams.
    pub(crate) async fn with_copies(
        &mut self,
        copies: &[i64],
        from: i64,
        into: i64,
        steps: &mut Vec<Step>,
    ) -> Result<()> {
        for (table, by) in [("play", "copy_id"), ("playlist_entry", "pinned_copy_id"), ("copy_preference", "copy_id")] {
            self.move_rows(table, "recording_id", from, into, by, copies, steps).await?;
        }
        let files: Vec<i64> = sqlx::query_scalar(
            "SELECT file_id FROM copy WHERE id IN (SELECT value FROM json_each(?)) AND file_id IS NOT NULL
               AND segment_start_ms IS NULL",
        )
        .bind(ids_json(copies))
        .fetch_all(self.conn())
        .await?;
        self.move_rows("lyrics", "recording_id", from, into, "file_id", &files, steps).await?;
        self.move_stream_claims(copies, from, into, steps).await
    }

    /// A new edition of the same album, like `from` but without MBID, barcode or key; the tracks
    /// move onto it at their disc and place (locked, as a moved track).
    async fn separate_release(&mut self, from: i64, tracks: &[i64], event: i64, steps: &mut Vec<Step>) -> Result<i64> {
        let (uuid, now) = (crate::library::public_id(), self.now().0);
        let into = sqlx::query_scalar!(
            r#"INSERT INTO release (uuid, release_group_id, credit_id, date_year, date_month, date_day, status, country,
                                    packaging, hidden, created_at)
               SELECT ?, release_group_id, credit_id, date_year, date_month, date_day, status, country,
                      packaging, hidden, ? FROM release WHERE id = ?
               RETURNING id AS "id!: i64""#,
            uuid,
            now,
            from
        )
        .fetch_one(self.conn())
        .await?;
        let into = self.own_id("release", into).await?;
        steps.push(Step::Inserted { table: "release".into(), keys: vec![obj(&[("id", json!(into))])] });
        let alias = sqlx::query_scalar!(
            r#"INSERT INTO release_alias (release_id, text, source, is_primary)
               SELECT ?, text, source, 1 FROM release_alias WHERE release_id = ? AND is_primary = 1
               RETURNING text AS "t!: String""#,
            into,
            from
        )
        .fetch_all(self.conn())
        .await?;
        steps.push(Step::Inserted {
            table: "release_alias".into(),
            keys: alias.into_iter().map(|t| obj(&[("release_id", json!(into)), ("text", json!(t))])).collect(),
        });
        for &t in tracks {
            let at = self.check_move(Id::from_raw(t), Id::from_raw(into)).await?;
            let place = sqlx::query!(
                r#"SELECT m.position AS "disc!: i64", t.position FROM track t JOIN medium m ON m.id = t.medium_id WHERE t.id = ?"#,
                t
            )
            .fetch_one(self.conn())
            .await?;
            let disc = u32::try_from(place.disc).unwrap_or(1).max(1);
            let position = place.position.and_then(|p| u32::try_from(p).ok());
            self.move_track(Id::from_raw(t), &at, Id::from_raw(into), disc, position, event, steps).await?;
        }
        Ok(into)
    }

    /// A new album like `from` (credit and types; no MBID); the editions move onto it, locked.
    /// A default-edition pin on a moved edition is lifted (the rule picks again on both sides).
    async fn separate_group(&mut self, from: i64, releases: &[i64], event: i64, steps: &mut Vec<Step>) -> Result<i64> {
        let (uuid, now) = (crate::library::public_id(), self.now().0);
        let into = sqlx::query_scalar!(
            r#"INSERT INTO release_group (uuid, credit_id, primary_type, secondary_types, created_at)
               SELECT ?, credit_id, primary_type, secondary_types, ? FROM release_group WHERE id = ?
               RETURNING id AS "id!: i64""#,
            uuid,
            now,
            from
        )
        .fetch_one(self.conn())
        .await?;
        let into = self.own_id("release_group", into).await?;
        steps.push(Step::Inserted { table: "release_group".into(), keys: vec![obj(&[("id", json!(into))])] });
        self.forget_default(from, releases, steps).await?;
        for &r in releases {
            let place = Place {
                table: "release",
                id: r,
                entity: "release",
                field: "release_group",
                columns: vec![("release_group_id", json!(into))],
                lock: Some(json!(into)),
            };
            self.set_field(&place, event, steps).await?;
        }
        Ok(into)
    }

    /// Before `releases` leave the album `from`: one of them doesn't stay the edition it shows, chosen or not.
    pub(crate) async fn forget_default(&mut self, from: i64, releases: &[i64], steps: &mut Vec<Step>) -> Result<()> {
        let pinned = sqlx::query!(
            r#"SELECT default_release_id, default_pinned AS "pinned!: i64" FROM release_group WHERE id = ?"#,
            from
        )
        .fetch_one(self.conn())
        .await?;
        if pinned.default_release_id.is_some_and(|d| releases.contains(&d)) {
            steps.push(Step::Updated {
                table: "release_group".into(),
                key: obj(&[("id", json!(from))]),
                before: obj(&[
                    ("default_release_id", json!(pinned.default_release_id)),
                    ("default_pinned", json!(pinned.pinned)),
                ]),
            });
            sqlx::query!("UPDATE release_group SET default_release_id = NULL, default_pinned = 0 WHERE id = ?", from)
                .execute(self.conn())
                .await?;
        }
        Ok(())
    }

    /// Re-point `table.column` from `from` to `into` on the rows whose `by` is in `ids`, logged.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn move_rows(
        &mut self,
        table: &'static str,
        column: &'static str,
        from: i64,
        into: i64,
        by: &'static str,
        ids: &[i64],
        steps: &mut Vec<Step>,
    ) -> Result<()> {
        let shape = self.shape(table).await?;
        let cond = format!("\"{column}\" = ? AND \"{by}\" IN (SELECT value FROM json_each(?))");
        let keys = self
            .fetch_objects(
                &format!("SELECT {} FROM \"{table}\" WHERE {cond}", shape.key_json()),
                &[json!(from), json!(ids_json(ids))],
            )
            .await?;
        if keys.is_empty() {
            return Ok(());
        }
        let sql = format!("UPDATE \"{table}\" SET \"{column}\" = ? WHERE {cond}");
        sqlx::query(super::audited(sql)).bind(into).bind(from).bind(ids_json(ids)).execute(self.conn()).await?;
        steps.push(Step::Moved { table: table.into(), column: column.into(), from, keys });
        Ok(())
    }

    /// The pair is never merged again by the identify rules (a negative label from the user).
    async fn keep_apart(&mut self, entity: &'static str, from: i64, into: i64, steps: &mut Vec<Step>) -> Result<()> {
        let sql = format!("SELECT uuid FROM \"{entity}\" WHERE id IN (?, ?) ORDER BY uuid");
        let uuids: Vec<String> =
            sqlx::query_scalar(super::audited(sql)).bind(from).bind(into).fetch_all(self.conn()).await?;
        let (subjects, kind, now) =
            (serde_json::to_string(&uuids).unwrap_or_default(), format!("merge_{entity}"), self.now().0);
        let id = sqlx::query_scalar!(
            r#"INSERT INTO match_label (kind, subjects, features, label, source, created_at)
               VALUES (?, ?, '{}', 0, 'user', ?) RETURNING id AS "id!: i64""#,
            kind,
            subjects,
            now
        )
        .fetch_one(self.conn())
        .await?;
        steps.push(Step::Inserted { table: "match_label".into(), keys: vec![obj(&[("id", json!(id))])] });
        Ok(())
    }

    /// The editions whose pages change: the tracks' editions, or the moved editions.
    async fn touched_releases(&mut self, entity: &str, from: i64, into: i64) -> Result<Vec<i64>> {
        Ok(match entity {
            "recording" => {
                sqlx::query_scalar!(
                    r#"SELECT DISTINCT release_id AS "r!: i64" FROM track WHERE recording_id IN (?, ?)"#,
                    from,
                    into
                )
                .fetch_all(self.conn())
                .await?
            }
            "release" => vec![from, into],
            "artist" => {
                sqlx::query_scalar(
                    "SELECT DISTINCT r.id FROM artist_credit_part p JOIN release r ON r.credit_id = p.credit_id WHERE p.artist_id IN (?, ?)",
                )
                .bind(from)
                .bind(into)
                .fetch_all(self.conn())
                .await?
            }
            _ => {
                sqlx::query_scalar!(
                    r#"SELECT id AS "r!: i64" FROM release WHERE release_group_id IN (?, ?)"#,
                    from,
                    into
                )
                .fetch_all(self.conn())
                .await?
            }
        })
    }

    /// The event was a split, or a question answered "no" (`reject.rs`).
    pub(super) async fn after_separate_undo(&mut self, payload: &Value) -> Result<()> {
        if let Some(item) = payload["review"].as_i64() {
            return self.after_refusal_undo(item, payload).await;
        }
        self.settle_library().await?;
        self.record_separated(payload).await
    }

    /// Sync changes for a split or its undo: both sides, and the editions they show on.
    pub(super) async fn record_separated(&mut self, payload: &Value) -> Result<()> {
        let (from, into) = (payload["from"].as_i64().unwrap_or_default(), payload["into"].as_i64().unwrap_or_default());
        if payload["entity"] == "recording" {
            self.record_songs([from, into]);
        }
        self.record_releases(payload);
        if payload["entity"] == "artist" { self.record_namesakes(payload).await } else { Ok(()) }
    }

    /// Before the undo deletes the split-off entity: refuse when anything not moved by the split
    /// points at it now (a file scanned onto it since, a like, a new edition), as the delete would
    /// cascade it away. Called after every other step is reversed.
    pub(super) async fn refuse_if_split_used(&mut self, payload: &Value) -> Result<()> {
        let into = payload["into"].as_i64().unwrap_or_default();
        let used: i64 = match payload["entity"].as_str() {
            Some("recording") => sqlx::query_scalar!(
                r#"SELECT (SELECT COUNT(*) FROM track WHERE recording_id = ?1) + (SELECT COUNT(*) FROM copy WHERE recording_id = ?1)
                        + (SELECT COUNT(*) FROM play WHERE recording_id = ?1) + (SELECT COUNT(*) FROM liked WHERE recording_id = ?1)
                        + (SELECT COUNT(*) FROM rating WHERE recording_id = ?1) + (SELECT COUNT(*) FROM playlist_entry WHERE recording_id = ?1)
                        AS "n!: i64""#,
                into
            )
            .fetch_one(self.conn())
            .await?,
            Some("release") => sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM track WHERE release_id = ?"#, into)
                .fetch_one(self.conn())
                .await?,
            Some("release_group") => sqlx::query_scalar!(
                r#"SELECT (SELECT COUNT(*) FROM release WHERE release_group_id = ?1) + (SELECT COUNT(*) FROM star WHERE release_group_id = ?1)
                        + (SELECT COUNT(*) FROM rating WHERE release_group_id = ?1) AS "n!: i64""#,
                into
            )
            .fetch_one(self.conn())
            .await?,
            Some("artist") => self.uses_of_namesake(into).await?,
            _ => 0,
        };
        if used > 0 {
            return Err(StoreError::Refused(
                "the split-off part has been used since (a new file, a like, a rating): merge the two instead".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::lyrics::{LyricsKind, Version};

    use super::*;
    use crate::merge::MergeKind;
    use crate::testutil::{DIR, file, store};

    #[tokio::test]
    async fn the_words_of_a_file_go_with_it_and_come_back() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let mut songs = Vec::new();
        for (n, title) in [(1, "Archangel"), (2, "Near Dark")] {
            let mut f = file(&format!("{n}/{n}.opus"), title, n, Codec::Opus);
            f.tags.album = format!("Album {n}");
            tx.upsert_local_file(&f, scan).await.unwrap();
            let words = Version::from_text(&format!("words of {title}"), LyricsKind::Original, None).unwrap();
            tx.replace_embedded_lyrics(scan, &f.path, &[words]).await.unwrap();
            let song: (i64, i64) = sqlx::query_as("SELECT id, recording_id FROM track WHERE title = ?")
                .bind(title)
                .fetch_one(tx.conn())
                .await
                .unwrap();
            songs.push(song);
        }
        let [(_, a), (track, b)] = songs[..] else { panic!("two songs") };
        tx.merge(MergeKind::Recording, b, a, &Decision::by_hand(&Actor::Auto)).await.unwrap();
        let what = Separate::Recording { from: Id::from_raw(a), tracks: vec![Id::from_raw(track)] };
        let (event, own) = tx.separate(&what, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        let words = async |song: i64| -> Vec<String> {
            store.lyrics_of(Id::from_raw(song)).await.unwrap().into_iter().map(|l| l.body).collect()
        };
        assert_eq!(
            (words(a).await, words(own).await),
            (vec!["words of Archangel".into()], vec!["words of Near Dark".into()])
        );
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(words(a).await.len(), 2);
    }
}
