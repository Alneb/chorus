//! The entries of a playlist: reading them, adding, moving, removing and matching.
//!
//! An entry points at a recording when matched and always keeps its hints; matching is the caller's
//! (chorus-services resolves, the store keeps). Order is a [`SortKey`]: a move rewrites one row.

use std::collections::HashSet;

use chorus_domain::change::Op;
use chorus_domain::entity::PlaylistEntry;
use chorus_domain::id::{Id, PlaylistEntryId, PlaylistEntryUid, PlaylistId, RecordingId, Uid, UserId};
use chorus_domain::link::StreamLookup;
use chorus_domain::playlist::{EntryHints, EntryMatch, Resolution, SortKey};
use chorus_domain::time::UnixMs;

use crate::browse::uid_of;
use crate::listen_lookup::RetryBefore;
use crate::{Result, Store, StoreError, WriteTx};

/// An entry to add: what matching found, and what the entry said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry {
    pub matched: EntryMatch,
    pub hints: EntryHints,
}

/// Where entries go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    End,
    /// Just before this entry (of the same playlist).
    Before(PlaylistEntryId),
}

/// An unmatched entry waiting for a stream lookup, and whose playlist it is.
#[derive(Debug, Clone, Copy)]
pub struct EntryToLookUp {
    pub entry: PlaylistEntryId,
    pub playlist: PlaylistId,
    pub owner: UserId,
}

/// One entry, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryRow {
    pub id: PlaylistEntryId,
    pub uid: Uid<PlaylistEntry>,
    pub sort_key: SortKey,
    pub matched: EntryMatch,
    pub hints: EntryHints,
    pub added_at: UnixMs,
    pub added_by: Option<UserId>,
}

pub(crate) fn corrupt(column: &'static str, value: impl std::fmt::Display) -> StoreError {
    StoreError::Corrupt { table: "playlist_entry", column, value: value.to_string() }
}

fn entry_match(resolution: &str, recording: Option<i64>) -> Result<EntryMatch> {
    match (Resolution::parse(resolution), recording) {
        (Some(Resolution::Resolved), Some(r)) => Ok(EntryMatch::Resolved(Id::from_raw(r))),
        (Some(Resolution::Unresolved), None) => Ok(EntryMatch::Unresolved),
        (Some(Resolution::Ambiguous), None) => Ok(EntryMatch::Ambiguous),
        _ => Err(corrupt("resolution", format!("{resolution}/{recording:?}"))),
    }
}

impl Store {
    /// A playlist's entries in order, if `user` may see it.
    pub async fn playlist_entries(&self, user: UserId, playlist: PlaylistId) -> Result<Vec<EntryRow>> {
        self.require_seen(user, playlist).await?;
        let p = playlist.raw();
        let rows = sqlx::query!(
            r#"SELECT id AS "id!: i64", uuid, sort_key, recording_id, hints, resolution, added_at, added_by
               FROM playlist_entry WHERE playlist_id = ? ORDER BY sort_key, id"#,
            p
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(EntryRow {
                    id: Id::from_raw(r.id),
                    uid: uid_of("playlist_entry", r.uuid)?,
                    sort_key: SortKey::parse(&r.sort_key).ok_or_else(|| corrupt("sort_key", &r.sort_key))?,
                    matched: entry_match(&r.resolution, r.recording_id)?,
                    hints: serde_json::from_str(&r.hints).map_err(|_| corrupt("hints", &r.hints))?,
                    added_at: UnixMs(r.added_at),
                    added_by: r.added_by.map(Id::from_raw),
                })
            })
            .collect()
    }

    /// The recordings of a playlist's first `limit` matched entries, in order: what its picture is made of.
    /// Whoever asks was let see the playlist already.
    pub async fn playlist_first(&self, playlist: PlaylistId, limit: u32) -> Result<Vec<RecordingId>> {
        let (p, limit) = (playlist.raw(), i64::from(limit));
        let rows = sqlx::query_scalar!(
            r#"SELECT recording_id AS "id!: i64" FROM playlist_entry
               WHERE playlist_id = ? AND resolution = 'resolved' AND recording_id IS NOT NULL ORDER BY sort_key, id LIMIT ?"#,
            p,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(Id::from_raw).collect())
    }

    /// Entries not matched to a recording, oldest first, for the resolver's sweep after a scan.
    pub async fn unmatched_entries(
        &self,
        after: Option<PlaylistEntryId>,
        limit: u32,
    ) -> Result<Vec<(PlaylistEntryId, EntryHints)>> {
        let (after, limit) = (after.map_or(0, Id::raw), i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT id AS "id!: i64", hints FROM playlist_entry WHERE resolution <> 'resolved' AND id > ? ORDER BY id LIMIT ?"#,
            after,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| Ok((Id::from_raw(r.id), serde_json::from_str(&r.hints).map_err(|_| corrupt("hints", &r.hints))?)))
            .collect()
    }

    /// Unmatched entries to look a stream up for, oldest first: never tried, or last tried
    /// before `retry`. With the playlist's owner, who the lookup acts as.
    pub async fn entries_to_look_up(&self, retry: RetryBefore, limit: u32) -> Result<Vec<EntryToLookUp>> {
        let (answered, failed, limit) = (retry.answered.0, retry.failed.0, i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT e.id AS "entry!: i64", e.playlist_id AS "playlist!: i64", p.owner_id AS "owner!: i64"
               FROM playlist_entry e
               JOIN playlist p ON p.id = e.playlist_id
               LEFT JOIN playlist_entry_lookup l ON l.entry_id = e.id
               WHERE e.resolution <> 'resolved' AND (l.tried_at IS NULL OR l.tried_at < CASE l.outcome WHEN 'failed' THEN ? ELSE ? END)
               ORDER BY l.tried_at IS NOT NULL, l.tried_at, e.id
               LIMIT ?"#,
            failed,
            answered,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| EntryToLookUp {
                entry: Id::from_raw(r.entry),
                playlist: Id::from_raw(r.playlist),
                owner: Id::from_raw(r.owner),
            })
            .collect())
    }

    /// Unmatched entries that hold nothing but an address at YouTube, not asked for since `before`, in the playlists'
    /// order.
    pub async fn addresses_to_name(&self, before: UnixMs, limit: u32) -> Result<Vec<(PlaylistEntryId, String)>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT e.id, json_extract(e.hints, '$.location') FROM playlist_entry e
               LEFT JOIN playlist_entry_lookup l ON l.entry_id = e.id
              WHERE e.resolution <> 'resolved' AND json_extract(e.hints, '$.title') IS NULL
                AND (json_extract(e.hints, '$.location') LIKE 'https://%youtube.com/%'
                     OR json_extract(e.hints, '$.location') LIKE 'https://youtu.be/%')
                AND (l.tried_at IS NULL OR l.outcome = 'failed' OR l.tried_at < ?)
              ORDER BY e.playlist_id, e.sort_key LIMIT ?",
        )
        .bind(before.0)
        .bind(i64::from(limit))
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|(entry, at)| (Id::from_raw(entry), at)).collect())
    }

    /// Remember a stream lookup for an entry (see [`Self::entries_to_look_up`]). When nothing has its song, the
    /// guess of before goes.
    pub async fn note_entry_lookup(&self, entry: PlaylistEntryId, at: UnixMs, outcome: StreamLookup) -> Result<()> {
        let (e, t, outcome) = (entry.raw(), at.0, outcome.as_str());
        let mut tx = self.write().await?;
        sqlx::query!(
            "INSERT INTO playlist_entry_lookup (entry_id, tried_at, outcome) VALUES (?, ?, ?)
             ON CONFLICT (entry_id) DO UPDATE SET tried_at = excluded.tried_at, outcome = excluded.outcome",
            e,
            t,
            outcome
        )
        .execute(tx.conn())
        .await?;
        sqlx::query!("DELETE FROM entry_guess WHERE entry_id = ?1 AND ?2 = 'no_result'", e, outcome)
            .execute(tx.conn())
            .await?;
        tx.commit().await?;
        Ok(())
    }
}

impl WriteTx {
    /// The sort key of an entry of `playlist`, or `NotFound`.
    async fn key_of(&mut self, playlist: PlaylistId, entry: PlaylistEntryId) -> Result<SortKey> {
        let (p, e) = (playlist.raw(), entry.raw());
        let k = sqlx::query_scalar!("SELECT sort_key FROM playlist_entry WHERE id = ? AND playlist_id = ?", e, p)
            .fetch_optional(self.conn())
            .await?
            .ok_or(StoreError::NotFound("playlist entry"))?;
        SortKey::parse(&k).ok_or_else(|| corrupt("sort_key", k))
    }

    /// The keys around a place: (the entry before it, the entry at it), leaving out `except`
    /// (the entry being moved).
    async fn neighbours(
        &mut self,
        playlist: PlaylistId,
        place: Place,
        except: Option<PlaylistEntryId>,
    ) -> Result<(Option<SortKey>, Option<SortKey>)> {
        let (p, ex) = (playlist.raw(), except.map(Id::raw));
        let upper = match place {
            Place::End => None,
            Place::Before(e) => Some(self.key_of(playlist, e).await?),
        };
        let up = upper.as_ref().map(SortKey::as_str);
        let lower = sqlx::query_scalar!(
            "SELECT sort_key FROM playlist_entry WHERE playlist_id = ? AND id IS NOT ? AND (? IS NULL OR sort_key < ?)
             ORDER BY sort_key DESC LIMIT 1",
            p,
            ex,
            up,
            up
        )
        .fetch_optional(self.conn())
        .await?;
        let lower = lower.map(|k| SortKey::parse(&k).ok_or_else(|| corrupt("sort_key", k))).transpose()?;
        Ok((lower, upper))
    }

    /// Add entries at `place`, in the given order (owner and editors).
    pub async fn add_playlist_entries(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        place: Place,
        entries: &[NewEntry],
    ) -> Result<Vec<PlaylistEntryId>> {
        self.add_playlist_entries_as(user, playlist, place, entries, &[]).await
    }

    /// [`Self::add_playlist_entries`] with the entries' public ids chosen by the client (one per
    /// entry, or none: then the server picks). This makes a replayed add harmless, which an
    /// offline client's outbox relies on (MIRROR.md §Writes): an id already in **this** playlist
    /// is skipped (its id is returned, nothing moves); an id used anywhere else is refused.
    pub async fn add_playlist_entries_as(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        place: Place,
        entries: &[NewEntry],
        uuids: &[PlaylistEntryUid],
    ) -> Result<Vec<PlaylistEntryId>> {
        self.require_entry_edit(user, playlist).await?;
        if !uuids.is_empty() && uuids.len() != entries.len() {
            return Err(StoreError::Refused("give one entry id per recording, or none".into()));
        }
        let mut ids: Vec<Option<PlaylistEntryId>> = vec![None; entries.len()];
        for (slot, u) in ids.iter_mut().zip(uuids) {
            let text = u.to_string();
            let found = sqlx::query!(
                r#"SELECT id AS "id!: i64", playlist_id AS "playlist!: i64" FROM playlist_entry WHERE uuid = ?"#,
                text
            )
            .fetch_optional(self.conn())
            .await?;
            match found {
                Some(f) if f.playlist == playlist.raw() => *slot = Some(Id::from_raw(f.id)),
                Some(_) => return Err(StoreError::Refused(format!("entry id {u} is already used"))),
                None => {}
            }
        }
        let fresh = ids.iter().filter(|i| i.is_none()).count();
        let (lower, upper) = self.neighbours(playlist, place, None).await?;
        let keys = SortKey::run_between(lower.as_ref(), upper.as_ref(), fresh)
            .ok_or_else(|| corrupt("sort_key", "neighbours out of order"))?;
        let mut keys = keys.iter();
        let mut added = Vec::new();
        for (n, e) in entries.iter().enumerate() {
            if ids[n].is_some() {
                continue;
            }
            let key = keys.next().ok_or_else(|| corrupt("sort_key", "too few keys"))?;
            let uuid = uuids.get(n).map_or_else(crate::library::public_id, ToString::to_string);
            let id = self.insert_entry(playlist, key, e, &uuid, user).await?;
            added.push(id.raw());
            ids[n] = Some(id);
        }
        if fresh > 0 {
            let entries = self.entry_rows(&added).await?;
            self.journal_playlist(user, playlist, &crate::merge::EntryEdit::Added { entries }, None).await?;
            self.touched(playlist, Op::Upsert).await?;
        }
        ids.into_iter().map(|i| i.ok_or_else(|| corrupt("id", "an entry was not written"))).collect()
    }

    /// Give entries the dates their source says they were added. The playlist is as old as its oldest song, or as
    /// its source says it is (`made`).
    pub async fn date_playlist_entries(
        &mut self,
        playlist: PlaylistId,
        dates: &[(PlaylistEntryId, UnixMs)],
        made: Option<UnixMs>,
    ) -> Result<()> {
        let p = playlist.raw();
        for (entry, at) in dates {
            let (e, at) = (entry.raw(), at.0);
            sqlx::query!("UPDATE playlist_entry SET added_at = ? WHERE id = ? AND playlist_id = ?", at, e, p)
                .execute(self.conn())
                .await?;
        }
        sqlx::query(
            "UPDATE playlist SET created_at = min(created_at, coalesce(?2, created_at),
                                                  coalesce((SELECT min(added_at) FROM playlist_entry WHERE playlist_id = ?1), created_at))
              WHERE id = ?1",
        )
        .bind(p)
        .bind(made.map(|at| at.0))
        .execute(self.conn())
        .await?;
        self.touched(playlist, Op::Upsert).await
    }

    /// Write one entry at `key`.
    pub(crate) async fn insert_entry(
        &mut self,
        playlist: PlaylistId,
        key: &SortKey,
        e: &NewEntry,
        uuid: &str,
        by: UserId,
    ) -> Result<PlaylistEntryId> {
        let (p, u, now, k) = (playlist.raw(), by.raw(), self.now().0, key.as_str());
        let (rec, res) = (e.matched.recording().map(Id::raw), e.matched.resolution().as_str());
        let hints = serde_json::to_string(&e.hints).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let id = sqlx::query_scalar!(
            r#"INSERT INTO playlist_entry (uuid, playlist_id, sort_key, recording_id, hints, resolution, added_at, added_by)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            p,
            k,
            rec,
            hints,
            res,
            now,
            u
        )
        .fetch_one(self.conn())
        .await?;
        Ok(Id::from_raw(id))
    }

    /// Move entries to `place`, in the order given (owner and editors): one edit in the playlist's history, however many.
    pub async fn move_playlist_entries(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        entries: &[PlaylistEntryId],
        place: Place,
    ) -> Result<()> {
        self.require_entry_edit(user, playlist).await?;
        let mut named = HashSet::with_capacity(entries.len());
        let mut moved = Vec::with_capacity(entries.len());
        // Before one that goes along itself: the others would end up around it, not as given.
        let place = match place {
            Place::Before(at) if entries.len() > 1 && entries.contains(&at) => {
                self.first_staying(playlist, at, entries).await?
            }
            place => place,
        };
        for entry in entries {
            // Each goes right before the same one (or last), so they end up as given. Named twice, it is
            // moved once: an undo knows one place it had.
            if place != Place::Before(*entry) && named.insert(entry.raw()) {
                moved.push(self.place_entry(playlist, *entry, place).await?);
            }
        }
        let edit = match moved.as_slice() {
            [] => return Ok(()),
            [(entry, before, after)] => {
                crate::merge::EntryEdit::Moved { entry: *entry, before: before.clone(), after: after.clone() }
            }
            _ => crate::merge::EntryEdit::Arranged { entries: moved },
        };
        self.journal_playlist(user, playlist, &edit, None).await?;
        self.touched(playlist, Op::Upsert).await
    }

    /// The place before the first entry from `at` on that isn't one of `going`, or the end.
    async fn first_staying(
        &mut self,
        playlist: PlaylistId,
        at: PlaylistEntryId,
        going: &[PlaylistEntryId],
    ) -> Result<Place> {
        let from = self.key_of(playlist, at).await?;
        let after: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM playlist_entry WHERE playlist_id = ? AND (sort_key, id) > (?, ?) ORDER BY sort_key, id",
        )
        .bind(playlist.raw())
        .bind(from.as_str())
        .bind(at.raw())
        .fetch_all(self.conn())
        .await?;
        let staying = after.into_iter().map(Id::from_raw).find(|e| !going.contains(e));
        Ok(staying.map_or(Place::End, Place::Before))
    }

    /// Give an entry its key at `place`; its row id, and its key before and after.
    async fn place_entry(
        &mut self,
        playlist: PlaylistId,
        entry: PlaylistEntryId,
        place: Place,
    ) -> Result<(i64, String, String)> {
        let before = self.key_of(playlist, entry).await?;
        // Without the moved entry itself, so it lands between the others.
        let (lower, upper) = self.neighbours(playlist, place, Some(entry)).await?;
        let key = SortKey::between(lower.as_ref(), upper.as_ref())
            .ok_or_else(|| corrupt("sort_key", "neighbours out of order"))?;
        let (k, e) = (key.as_str(), entry.raw());
        sqlx::query!("UPDATE playlist_entry SET sort_key = ? WHERE id = ?", k, e).execute(self.conn()).await?;
        Ok((e, before.as_str().to_owned(), k.to_owned()))
    }

    /// Remove entries (owner and editors). Returns how many were removed.
    pub async fn remove_playlist_entries(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        entries: &[PlaylistEntryId],
    ) -> Result<u64> {
        self.require_entry_edit(user, playlist).await?;
        let p = playlist.raw();
        let raw: Vec<i64> = entries.iter().map(|e| e.raw()).collect();
        let rows: Vec<_> = self
            .entry_rows(&raw)
            .await?
            .into_iter()
            .filter(|r| r.get("playlist_id").and_then(serde_json::Value::as_i64) == Some(p))
            .collect();
        let mut gone = 0;
        for e in entries {
            let e = e.raw();
            gone += sqlx::query!("DELETE FROM playlist_entry WHERE id = ? AND playlist_id = ?", e, p)
                .execute(self.conn())
                .await?
                .rows_affected();
        }
        if gone > 0 {
            self.journal_playlist(user, playlist, &crate::merge::EntryEdit::Removed { entries: rows }, None).await?;
            self.touched(playlist, Op::Upsert).await?;
        }
        Ok(gone)
    }

    /// Match one entry of `playlist` to `recording` by hand (owner and editors): an unmatched
    /// or ambiguous entry, or a wrong match. `false`: it was already matched to it.
    pub async fn match_playlist_entry(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        entry: PlaylistEntryId,
        recording: RecordingId,
    ) -> Result<bool> {
        self.require_entry_edit(user, playlist).await?;
        self.key_of(playlist, entry).await?;
        let e = entry.raw();
        let was = sqlx::query!(r#"SELECT recording_id, resolution FROM playlist_entry WHERE id = ?"#, e)
            .fetch_one(self.conn())
            .await?;
        let changed = self.set_entry_match(entry, EntryMatch::Resolved(recording)).await?;
        if changed {
            let edit = crate::merge::EntryEdit::Matched {
                entry: e,
                before: (was.recording_id, was.resolution),
                after: (Some(recording.raw()), "resolved".to_owned()),
            };
            self.journal_playlist(user, playlist, &edit, None).await?;
        }
        Ok(changed)
    }

    /// Record what matching found for an entry (the resolver, after a scan or a merge). Not a
    /// user's edit: no access check, and the revision moves only when the match changed.
    pub async fn set_entry_match(&mut self, entry: PlaylistEntryId, matched: EntryMatch) -> Result<bool> {
        let (e, rec, res) = (entry.raw(), matched.recording().map(Id::raw), matched.resolution().as_str());
        let playlist = sqlx::query_scalar!(
            r#"UPDATE playlist_entry SET recording_id = ?, resolution = ?
               WHERE id = ? AND (recording_id IS NOT ? OR resolution <> ?) RETURNING playlist_id AS "p!: i64""#,
            rec,
            res,
            e,
            rec,
            res
        )
        .fetch_optional(self.conn())
        .await?;
        match playlist {
            Some(p) => {
                self.touched(Id::from_raw(p), Op::Upsert).await?;
                Ok(true)
            }
            None => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::playlist::Access;

    use super::*;
    use crate::playlist::testing::{entry, order, world};

    #[tokio::test]
    async fn entries_keep_their_order_through_inserts_moves_and_removals() {
        let w = world().await;
        let r = &w.recs;
        let mut tx = w.store.write().await.unwrap();
        let p = tx.create_playlist(w.owner, None, "Burial").await.unwrap();
        let ids =
            tx.add_playlist_entries(w.owner, p, Place::End, &[entry(r[0]), entry(r[1]), entry(r[2])]).await.unwrap();
        tx.add_playlist_entries(w.owner, p, Place::Before(ids[1]), &[entry(r[3])]).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await, [r[0], r[3], r[1], r[2]].map(Some));

        let mut tx = w.store.write().await.unwrap();
        tx.move_playlist_entries(w.owner, p, &[ids[2]], Place::Before(ids[0])).await.unwrap();
        tx.move_playlist_entries(w.owner, p, &[ids[0]], Place::End).await.unwrap();
        assert_eq!(tx.remove_playlist_entries(w.owner, p, &[ids[1]]).await.unwrap(), 1);
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await, [r[2], r[3], r[0]].map(Some));
        let row = &w.store.playlists(w.owner).await.unwrap()[0];
        assert_eq!((row.entries, row.revision, row.access), (3, 5, Access::Owner));
    }

    /// Several moved before one of themselves stand as given all the same, and named twice they can be put back.
    #[tokio::test]
    async fn entries_moved_before_one_of_them_stay_in_the_order_given() {
        let w = world().await;
        let r = &w.recs;
        let mut tx = w.store.write().await.unwrap();
        let p = tx.create_playlist(w.owner, None, "Burial").await.unwrap();
        let new = [entry(r[0]), entry(r[1]), entry(r[2]), entry(r[3])];
        let ids = tx.add_playlist_entries(w.owner, p, Place::End, &new).await.unwrap();
        let going = [ids[0], ids[1], ids[2], ids[0]];
        tx.move_playlist_entries(w.owner, p, &going, Place::Before(ids[1])).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await, [r[0], r[1], r[2], r[3]].map(Some));

        let mut tx = w.store.write().await.unwrap();
        tx.move_playlist_entries(w.owner, p, &[ids[3], ids[1], ids[3]], Place::Before(ids[0])).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await, [r[3], r[1], r[0], r[2]].map(Some));
        let event: i64 = sqlx::query_scalar("SELECT MAX(id) FROM event").fetch_one(w.store.reader()).await.unwrap();
        let mut tx = w.store.write().await.unwrap();
        tx.undo_playlist_edit(w.owner, p, event).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await, [r[0], r[1], r[2], r[3]].map(Some));
    }

    /// Unmatched entries are kept and shown; a later match fills them in; a merge moves them.
    #[tokio::test]
    async fn unmatched_entries_are_kept_and_matched_later() {
        let w = world().await;
        let hints = EntryHints { title: Some("Untrue".into()), artist: Some("Burial".into()), ..EntryHints::default() };
        let mut tx = w.store.write().await.unwrap();
        let p = tx.create_playlist(w.owner, None, "Wish list").await.unwrap();
        let ids = tx
            .add_playlist_entries(
                w.owner,
                p,
                Place::End,
                &[NewEntry { matched: EntryMatch::Unresolved, hints: hints.clone() }],
            )
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let row = &w.store.playlists(w.owner).await.unwrap()[0];
        assert_eq!((row.entries, row.unresolved), (1, 1));
        assert_eq!(w.store.unmatched_entries(None, 10).await.unwrap(), vec![(ids[0], hints)]);

        let guess = crate::KeptGuess { recording: w.recs[1], others: "[]".into() };
        let mut tx = w.store.write().await.unwrap();
        tx.keep_entry_guess(ids[0], &guess).await.unwrap();
        tx.commit().await.unwrap();
        for (outcome, kept) in [(StreamLookup::Unsure, 1), (StreamLookup::Failed, 1), (StreamLookup::NoResult, 0)] {
            w.store.note_entry_lookup(ids[0], UnixMs(1), outcome).await.unwrap();
            let guesses = w.store.entry_guesses(&ids).await.unwrap();
            assert_eq!(guesses.len(), kept, "{outcome:?}: a guess goes once nothing has the song");
        }

        let mut tx = w.store.write().await.unwrap();
        assert!(tx.set_entry_match(ids[0], EntryMatch::Resolved(w.recs[2])).await.unwrap());
        assert!(!tx.set_entry_match(ids[0], EntryMatch::Resolved(w.recs[2])).await.unwrap(), "no change, no revision");
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await, [Some(w.recs[2])]);
        assert_eq!(w.store.unmatched_entries(None, 10).await.unwrap().len(), 0);
    }

    /// Migration 0062: songs that were only looked for by their English names are due once more.
    #[tokio::test]
    async fn unsure_songs_in_japanese_or_korean_are_due_again() {
        let w = world().await;
        let mut tx = w.store.write().await.unwrap();
        let p = tx.create_playlist(w.owner, None, "Radio").await.unwrap();
        let named = |title: &str| NewEntry {
            matched: EntryMatch::Unresolved,
            hints: EntryHints { title: Some(title.into()), artist: Some("Somebody".into()), ..EntryHints::default() },
        };
        let songs = ["夜明け前", "밤편지", "Été", "あの夏へ"].map(named);
        let ids = tx.add_playlist_entries(w.owner, p, Place::End, &songs).await.unwrap();
        tx.commit().await.unwrap();
        for id in &ids[..3] {
            w.store.note_entry_lookup(*id, UnixMs(1000), StreamLookup::Unsure).await.unwrap();
        }
        w.store.note_entry_lookup(ids[3], UnixMs(1000), StreamLookup::Failed).await.unwrap();
        let mut tx = w.store.write().await.unwrap();
        sqlx::raw_sql(include_str!("../migrations/0062_ask_in_their_language.sql")).execute(tx.conn()).await.unwrap();
        tx.commit().await.unwrap();
        let retry = RetryBefore { answered: UnixMs(500), failed: UnixMs(500) };
        let due: Vec<_> = w.store.entries_to_look_up(retry, 10).await.unwrap().iter().map(|e| e.entry).collect();
        assert_eq!(due, ids[..2]);
    }
}
