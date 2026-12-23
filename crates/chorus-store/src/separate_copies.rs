//! Splitting copies off a recording by hand (docs/design/MANUAL-EDITS.md §Splitting) [G-022]: a file or a
//! stream that plays another song than the one it was filed under, also when it shares its track with the
//! right one. Nothing but the person knows what it plays, so they name the new song.
//!
//! Where the new song stands:
//! * a track whose every copy goes, goes with them under the new name, and so does the single it was found as;
//! * a file that leaves others behind on its track gets a track beside it, on the same album: its tags say so;
//! * a stream gets a single of its own, as one found alone does: the album never had it.
//!
//! Journaled, locked and undone as every split ([`super`]).

use std::collections::BTreeMap;

use chorus_domain::credit::AliasSource;
use chorus_domain::entity::{Copy, Recording, Release};
use chorus_domain::id::Id;
use chorus_domain::matching::title_key;
use chorus_domain::split::NamePart;
use chorus_domain::time::DurationMs;
use chorus_domain::title::Title;
use serde_json::json;

use super::ids_json;
use crate::album_list::single;
use crate::library::{TagArtist, release_key};
use crate::merge::edit::{Edit, Place, obj};
use crate::merge::{Actor, Decision, Step};
use crate::{Result, StoreError, WriteTx};

/// These copies of `from` play another song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeparateCopies {
    pub from: Id<Recording>,
    /// At least one copy of `from` must stay behind.
    pub copies: Vec<Id<Copy>>,
    /// What the other song is called.
    pub title: String,
    /// Who it is by; empty: as `from`.
    pub artists: Vec<NamePart>,
}

/// A copy to split off, and the track it is on.
#[derive(sqlx::FromRow)]
struct Leaving {
    id: i64,
    file: bool,
    provider_ref: Option<String>,
    duration_ms: Option<i64>,
    track: Option<i64>,
    /// Another copy stays on that track, or the album's own list keeps the song there.
    shared: bool,
}

impl WriteTx {
    /// Split copies off into a song of their own; returns (event id, the new recording's row id).
    pub async fn separate_copies(&mut self, what: &SeparateCopies, actor: &Actor) -> Result<(i64, i64)> {
        self.defer_foreign_keys().await?;
        let from = what.from.raw();
        let title = what.title.trim();
        if title.is_empty() {
            return Err(StoreError::Refused("say what the other song is called".into()));
        }
        let leaving = self.leaving(what).await?;
        let copies: Vec<i64> = leaving.iter().map(|c| c.id).collect();
        let why = Decision::by_hand(actor);
        let mut payload = json!({"entity": "recording", "from": from, "copies": copies});
        let event = self.write_event(&crate::library::public_id(), "separate", actor, &payload, &why, None).await?;
        let mut steps = Vec::new();

        let credit = self.credit_of_split(from, &what.artists).await?;
        let length = leaving.iter().find_map(|c| c.duration_ms);
        let into = self.named_by_hand(from, title, credit, length, event, &mut steps).await?;
        let tracks = self.tracks_for(&leaving, (from, into), (title, credit), &mut steps).await?;
        for track in leaving.iter().filter(|c| !c.shared).filter_map(|c| c.track) {
            self.rename_single(track, (title, &what.artists, credit), event, &mut steps).await?;
        }
        for c in &leaving {
            let place = Place {
                table: "copy",
                id: c.id,
                entity: "copy",
                field: "recording",
                columns: vec![("recording_id", json!(into)), ("track_id", json!(tracks[&c.id]))],
                // A scan keeps it there while the file's tags still say `from`.
                lock: Some(json!({"recording": into, "from": from})),
            };
            self.set_field(&place, event, &mut steps).await?;
        }
        self.what_follows(&leaving, from, into, &mut steps).await?;
        self.keep_apart("recording", from, into, &mut steps).await?;

        payload["into"] = json!(into);
        payload["releases"] = json!(self.touched_releases("recording", from, into).await?);
        let undo = serde_json::to_string(&steps).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        sqlx::query("UPDATE event SET payload = ?, undo = ? WHERE id = ?")
            .bind(payload.to_string())
            .bind(undo)
            .bind(event)
            .execute(self.conn())
            .await?;
        self.settle_library().await?;
        self.record_songs([from, into]);
        self.record_releases(&payload);
        Ok((event, into))
    }

    /// The copies named, checked: all of this recording, and not all of them.
    async fn leaving(&mut self, what: &SeparateCopies) -> Result<Vec<Leaving>> {
        let from = what.from.raw();
        let mut ids: Vec<i64> = what.copies.iter().map(|c| c.raw()).collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Err(StoreError::Refused("name at least one copy to split off".into()));
        }
        let all: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM copy WHERE recording_id = ?")
            .bind(from)
            .fetch_one(self.conn())
            .await?;
        // A listed place stays the song's while something else plays the song, unless a file says that it is on
        // that place, or another song has come to it (`settle_library` clears those).
        let leaving: Vec<Leaving> = sqlx::query_as(
            "SELECT c.id, c.file_id IS NOT NULL AS file, c.provider_ref, c.duration_ms, c.track_id AS track,
                    ifnull(EXISTS (SELECT 1 FROM copy o WHERE o.track_id = c.track_id AND o.id NOT IN (SELECT value FROM json_each(?2)))
                     OR (t.listed = 1
                         AND NOT EXISTS (SELECT 1 FROM copy o WHERE o.track_id = c.track_id AND o.file_id IS NOT NULL)
                         AND EXISTS (SELECT 1 FROM copy o WHERE o.recording_id = ?1 AND o.playable = 1
                                      AND o.id NOT IN (SELECT value FROM json_each(?2)))
                         AND NOT EXISTS (SELECT 1 FROM track x JOIN copy o ON o.track_id = x.id
                                          WHERE x.medium_id = t.medium_id AND x.position = t.position AND x.id <> t.id)), 0) AS shared
               FROM copy c LEFT JOIN track t ON t.id = c.track_id
              WHERE c.recording_id = ?1 AND c.id IN (SELECT value FROM json_each(?2)) ORDER BY c.id",
        )
        .bind(from)
        .bind(ids_json(&ids))
        .fetch_all(self.conn())
        .await?;
        if leaving.len() != ids.len() {
            return Err(StoreError::Refused("every copy must be one of this song's".into()));
        }
        if i64::try_from(ids.len()).is_ok_and(|n| n >= all) {
            return Err(StoreError::Refused(
                "leave at least one copy on this song: if they all play another one, rename it".into(),
            ));
        }
        Ok(leaving)
    }

    /// The credit of the new song: these artists, else `from`'s own.
    async fn credit_of_split(&mut self, from: i64, artists: &[NamePart]) -> Result<i64> {
        if artists.is_empty() {
            return Ok(sqlx::query_scalar("SELECT credit_id FROM recording WHERE id = ?")
                .bind(from)
                .fetch_one(self.conn())
                .await?);
        }
        if artists.iter().any(|a| a.name.trim().is_empty()) {
            return Err(StoreError::Refused("an artist needs a name".into()));
        }
        let parts: Vec<TagArtist> = artists
            .iter()
            .map(|a| TagArtist { name: a.name.trim().to_owned(), join: a.join.clone(), mbid: None })
            .collect();
        let ids = self.resolve_artists(&parts, AliasSource::User).await?;
        self.credit_for(&parts, &ids).await
    }

    /// The new recording, under the name the person gave it: no rule renames it or files it elsewhere.
    async fn named_by_hand(
        &mut self,
        from: i64,
        title: &str,
        credit: i64,
        length: Option<i64>,
        event: i64,
        steps: &mut Vec<Step>,
    ) -> Result<i64> {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO recording (uuid, credit_id, duration_ms, version, hidden, created_at)
             SELECT ?, ?, ?, ?, hidden, ? FROM recording WHERE id = ? RETURNING id",
        )
        .bind(crate::library::public_id())
        .bind(credit)
        .bind(length)
        .bind(Title::parse(title).version().as_str())
        .bind(self.now().0)
        .bind(from)
        .fetch_one(self.conn())
        .await?;
        let into = self.own_id("recording", id).await?;
        // First of all steps, so that the undo removes it last, once nothing uses it.
        steps.push(Step::Inserted { table: "recording".into(), keys: vec![obj(&[("id", json!(into))])] });
        sqlx::query(
            "INSERT INTO recording_alias (recording_id, text, source, is_primary, title_key) VALUES (?, ?, 'user', 1, ?)",
        )
        .bind(into)
        .bind(title)
        .bind(title_key(title))
        .execute(self.conn())
        .await?;
        steps.push(Step::Inserted {
            table: "recording_alias".into(),
            keys: vec![obj(&[("recording_id", json!(into)), ("text", json!(title))])],
        });
        sqlx::query(
            "INSERT INTO user_override (entity, id, field, value, event_id) VALUES ('recording', ?, 'title', ?, ?)",
        )
        .bind(into)
        .bind(json!(title).to_string())
        .bind(event)
        .execute(self.conn())
        .await?;
        steps.push(Step::Inserted {
            table: "user_override".into(),
            keys: vec![obj(&[("entity", json!("recording")), ("id", json!(into)), ("field", json!("title"))])],
        });
        Ok(into)
    }

    /// The track of each copy, by the copy (see the module docs).
    async fn tracks_for(
        &mut self,
        leaving: &[Leaving],
        (from, into): (i64, i64),
        (title, credit): (&str, i64),
        steps: &mut Vec<Step>,
    ) -> Result<BTreeMap<i64, i64>> {
        let mut placed = BTreeMap::new();
        // An old track, and the one that takes its place for the copies that leave.
        let mut instead: BTreeMap<i64, i64> = BTreeMap::new();
        for c in leaving {
            let Some(old) = c.track.filter(|_| c.file || !c.shared) else { continue };
            let track = match instead.get(&old) {
                Some(track) => *track,
                None if c.shared => self.track_beside(old, into, title, credit, c.duration_ms, steps).await?,
                None => {
                    self.move_rows("track", "recording_id", from, into, "id", &[old], steps).await?;
                    self.print_anew(old, title, credit, steps).await?;
                    old
                }
            };
            instead.insert(old, track);
            placed.insert(c.id, track);
        }
        let mut own = placed.values().next().copied();
        for c in leaving {
            if placed.contains_key(&c.id) {
                continue;
            }
            let track = match own {
                Some(track) => track,
                None => self.single_of(into, title, credit, c.duration_ms, steps).await?,
            };
            own = Some(track);
            placed.insert(c.id, track);
        }
        Ok(placed)
    }

    /// The track prints the new song's name.
    async fn print_anew(&mut self, track: i64, title: &str, credit: i64, steps: &mut Vec<Step>) -> Result<()> {
        let (was, by): (String, i64) = sqlx::query_as("SELECT title, credit_id FROM track WHERE id = ?")
            .bind(track)
            .fetch_one(self.conn())
            .await?;
        steps.push(Step::Updated {
            table: "track".into(),
            key: obj(&[("id", json!(track))]),
            before: obj(&[("title", json!(was)), ("credit_id", json!(by))]),
        });
        sqlx::query("UPDATE track SET title = ?, credit_id = ? WHERE id = ?")
            .bind(title)
            .bind(credit)
            .bind(track)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// The single of a stream that was called wrongly takes the new name, when this song is all it holds.
    async fn rename_single(
        &mut self,
        track: i64,
        (title, artists, credit): (&str, &[NamePart], i64),
        event: i64,
        steps: &mut Vec<Step>,
    ) -> Result<()> {
        let alone: Option<(i64, i64, i64, String)> = sqlx::query_as(
            "SELECT r.id, r.release_group_id, r.credit_id, a.text FROM track t JOIN release r ON r.id = t.release_id
               JOIN release_alias a ON a.release_id = r.id AND a.is_primary = 1
              WHERE t.id = ? AND r.mbid IS NULL
                AND (SELECT COUNT(*) FROM track o WHERE o.release_id = r.id) = 1
                AND (SELECT COUNT(*) FROM release o WHERE o.release_group_id = r.release_group_id) = 1
                AND NOT EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.file_id IS NOT NULL)",
        )
        .bind(track)
        .fetch_optional(self.conn())
        .await?;
        let Some((release, group, by, called)) = alone else { return Ok(()) };
        if called != title {
            self.rename(&Edit::RenameRelease(Id::from_raw(release), title.to_owned()), steps).await?;
        }
        if !artists.is_empty() && by != credit {
            self.set_group_artists(Id::from_raw(group), artists, event, steps).await?;
        }
        Ok(())
    }

    /// A track of `into` on the disc and at the number of `old`, held there as `old` is.
    async fn track_beside(
        &mut self,
        old: i64,
        into: i64,
        title: &str,
        credit: i64,
        length: Option<i64>,
        steps: &mut Vec<Step>,
    ) -> Result<i64> {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO track (uuid, release_id, medium_id, recording_id, position, number, title, credit_id, duration_ms)
             SELECT ?, release_id, medium_id, ?, position, number, ?, ?, ? FROM track WHERE id = ? RETURNING id",
        )
        .bind(crate::library::public_id())
        .bind(into)
        .bind(title)
        .bind(credit)
        .bind(length)
        .bind(old)
        .fetch_one(self.conn())
        .await?;
        let track = self.own_id("track", id).await?;
        steps.push(Step::Inserted { table: "track".into(), keys: vec![obj(&[("id", json!(track))])] });
        // Moved to this album by hand: the tags name another one, and mustn't take the new track there.
        let held = sqlx::query(
            "INSERT INTO user_override (entity, id, field, value, event_id)
             SELECT entity, ?, field, value, event_id FROM user_override WHERE entity = 'track' AND id = ? AND field = 'release'",
        )
        .bind(track)
        .bind(old)
        .execute(self.conn())
        .await?
        .rows_affected();
        if held > 0 {
            steps.push(Step::Inserted {
                table: "user_override".into(),
                keys: vec![obj(&[("entity", json!("track")), ("id", json!(track)), ("field", json!("release"))])],
            });
        }
        Ok(track)
    }

    /// A track of `into` on a single of its name. The single isn't in the undo's steps: without a song on it
    /// `settle_library` removes it, and one that got another song since stays.
    async fn single_of(
        &mut self,
        into: i64,
        title: &str,
        credit: i64,
        length: Option<i64>,
        steps: &mut Vec<Step>,
    ) -> Result<i64> {
        let parts: Vec<(String, String)> = sqlx::query_as(
            "SELECT credited_as, join_phrase FROM artist_credit_part WHERE credit_id = ? ORDER BY position",
        )
        .bind(credit)
        .fetch_all(self.conn())
        .await?;
        let artists = parts.into_iter().map(|(name, join)| TagArtist { name, join, mbid: None }).collect();
        let facts = single(title, artists);
        let release: Id<Release> = self.resolve_release(&facts, None, release_key(&facts)).await?;
        let length = length.and_then(|d| u64::try_from(d).ok()).map(DurationMs);
        let track = self.place_track(&facts, length, release, Id::from_raw(into), credit).await?;
        steps.push(Step::Inserted { table: "track".into(), keys: vec![obj(&[("id", json!(track))])] });
        Ok(track)
    }

    /// What knows the copy goes with it: its plays, what is pinned to it, the words read from a file, and the
    /// provider's id of a stream.
    async fn what_follows(&mut self, leaving: &[Leaving], from: i64, into: i64, steps: &mut Vec<Step>) -> Result<()> {
        let copies: Vec<i64> = leaving.iter().map(|c| c.id).collect();
        for (table, by) in [("play", "copy_id"), ("playlist_entry", "pinned_copy_id"), ("copy_preference", "copy_id")] {
            self.move_rows(table, "recording_id", from, into, by, &copies, steps).await?;
        }
        let files: Vec<i64> = sqlx::query_scalar(
            "SELECT file_id FROM copy WHERE id IN (SELECT value FROM json_each(?)) AND file_id IS NOT NULL
               AND segment_start_ms IS NULL",
        )
        .bind(ids_json(&copies))
        .fetch_all(self.conn())
        .await?;
        self.move_rows("lyrics", "recording_id", from, into, "file_id", &files, steps).await?;
        let refs: Vec<&str> = leaving.iter().filter_map(|c| c.provider_ref.as_deref()).collect();
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM external_id WHERE recording_id = ? AND source = 'provider' AND value IN (SELECT value FROM json_each(?))",
        )
        .bind(from)
        .bind(json!(refs).to_string())
        .fetch_all(self.conn())
        .await?;
        self.move_rows("external_id", "recording_id", from, into, "id", &ids, steps).await
    }
}

#[cfg(test)]
#[path = "separate_copies_tests.rs"]
mod tests;
