//! A playlist's history (docs/design/PLAYLISTS.md §History and undo; owner, session 010): every
//! change to a playlist made by a person (its entries: add, remove, move, match by hand; its name; its members) is one
//! `playlist` event, journalled by the store's own write functions so the native API, Subsonic
//! and offline replays all record it. Anyone who can read the playlist sees its history; anyone
//! who can edit its entries can undo an edit, unless the entries it touched changed since. An
//! undo is itself an edit (undo it to redo). The system's own changes (file sync, re-matching
//! after a scan, generated playlists) aren't journalled.
//!
//! A child of `merge`: it writes events and row snapshots the same way.

use chorus_domain::change::Op;
use chorus_domain::id::{PlaylistId, UserId};
use chorus_domain::identity::Evidence;
use chorus_domain::playlist::Role;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{Actor, Decision, corrupt};
use crate::{Result, StoreError, WriteTx};

/// What one playlist edit did, with what's needed to take it back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum EntryEdit {
    /// These entries were added (their rows as written).
    Added { entries: Vec<Map<String, Value>> },
    /// These entries were removed (their rows as they were).
    Removed { entries: Vec<Map<String, Value>> },
    /// One entry moved from `before` to `after` (sort keys).
    Moved { entry: i64, before: String, after: String },
    /// Several entries moved at once, each with its place before and after.
    Arranged { entries: Vec<(i64, String, String)> },
    /// One entry was matched by hand: its recording and resolution before and after.
    Matched { entry: i64, before: (Option<i64>, String), after: (Option<i64>, String) },
    /// The playlist got another name.
    Renamed { before: String, after: String },
    /// Somebody was let in, got another role, or was taken off (`None`: not a member).
    Member { user: i64, name: String, before: Option<Role>, after: Option<Role> },
}

impl EntryEdit {
    /// The edit that takes this one back.
    fn inverse(&self) -> Self {
        match self {
            Self::Added { entries } => Self::Removed { entries: entries.clone() },
            Self::Removed { entries } => Self::Added { entries: entries.clone() },
            Self::Moved { entry, before, after } => {
                Self::Moved { entry: *entry, before: after.clone(), after: before.clone() }
            }
            Self::Arranged { entries } => {
                Self::Arranged { entries: entries.iter().map(|(e, b, a)| (*e, a.clone(), b.clone())).collect() }
            }
            Self::Matched { entry, before, after } => {
                Self::Matched { entry: *entry, before: after.clone(), after: before.clone() }
            }
            Self::Renamed { before, after } => Self::Renamed { before: after.clone(), after: before.clone() },
            Self::Member { user, name, before, after } => {
                Self::Member { user: *user, name: name.clone(), before: *after, after: *before }
            }
        }
    }

    /// `added`, `removed`, `moved`, `matched`, `renamed`, `member`.
    pub const fn op(&self) -> &'static str {
        match self {
            Self::Added { .. } => "added",
            Self::Removed { .. } => "removed",
            Self::Moved { .. } | Self::Arranged { .. } => "moved",
            Self::Matched { .. } => "matched",
            Self::Renamed { .. } => "renamed",
            Self::Member { .. } => "member",
        }
    }

    /// How many entries it touched.
    pub fn count(&self) -> usize {
        match self {
            Self::Added { entries } | Self::Removed { entries } => entries.len(),
            Self::Arranged { entries } => entries.len(),
            Self::Moved { .. } | Self::Matched { .. } => 1,
            Self::Renamed { .. } | Self::Member { .. } => 0,
        }
    }

    /// Whether it changed the list itself (its name, who sees it) and not its entries.
    const fn of_the_list(&self) -> bool {
        matches!(self, Self::Renamed { .. } | Self::Member { .. })
    }
}

fn changed() -> StoreError {
    StoreError::Refused("the playlist changed since: these entries aren't as the edit left them".into())
}

/// One edit in a playlist's history, newest first.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaylistEditRow {
    pub id: i64,
    pub uuid: String,
    pub at: UnixMs,
    /// Who made it, by name (`None`: the account is gone).
    pub by: Option<String>,
    pub edit: EntryEdit,
    /// The title of the first song it touched, as far as it is still known.
    pub song: Option<String>,
    /// The event that undid this one (uuid).
    pub undone_by: Option<String>,
    /// The event this one undid (uuid).
    pub undoes: Option<String>,
}

impl WriteTx {
    /// Full rows of these entries, for the journal.
    pub(crate) async fn entry_rows(&mut self, ids: &[i64]) -> Result<Vec<Map<String, Value>>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let shape = self.shape("playlist_entry").await?;
        let ids = serde_json::to_string(ids).unwrap_or_else(|_| "[]".into());
        self.fetch_objects(
            &format!(
                "SELECT {} FROM playlist_entry WHERE id IN (SELECT value FROM json_each(?)) ORDER BY sort_key",
                shape.row_json()
            ),
            &[json!(ids)],
        )
        .await
    }

    /// Record one edit by `user` on `playlist` (nothing when it was to touch entries and touched none).
    pub(crate) async fn journal_playlist(
        &mut self,
        user: UserId,
        playlist: PlaylistId,
        edit: &EntryEdit,
        undoes: Option<i64>,
    ) -> Result<Option<i64>> {
        if edit.count() == 0 && !edit.of_the_list() {
            return Ok(None);
        }
        let why = Decision {
            actor: Actor::User(user),
            evidence: vec![Evidence::User],
            confidence: None,
            scorer: None,
            features: None,
        };
        let payload = json!({"playlist": playlist.raw(), "edit": edit, "undoes": undoes});
        Ok(Some(self.write_event(&crate::library::public_id(), "playlist", &why.actor, &payload, &why, None).await?))
    }

    /// Undo one edit of `playlist` (owner and editors; a new name or a member: the owner): the inverse edit, journalled, which marks
    /// the original undone. Refused when it is already undone or the entries changed since.
    pub async fn undo_playlist_edit(&mut self, user: UserId, playlist: PlaylistId, event: i64) -> Result<i64> {
        self.require_entry_edit(user, playlist).await?;
        let p = playlist.raw();
        let row = sqlx::query!(
            r#"SELECT payload, undone_by FROM event
               WHERE id = ? AND kind = 'playlist' AND json_extract(payload, '$.playlist') = ?"#,
            event,
            p
        )
        .fetch_optional(self.conn())
        .await?
        .ok_or(StoreError::NotFound("playlist edit"))?;
        if row.undone_by.is_some() {
            return Err(StoreError::Refused("this edit is already undone".into()));
        }
        let payload: Value = serde_json::from_str(&row.payload).map_err(|e| corrupt("event", &e))?;
        let edit: EntryEdit = serde_json::from_value(payload["edit"].clone()).map_err(|e| corrupt("event", &e))?;
        let back = edit.inverse();
        self.apply_entry_edit(user, playlist, &back).await?;
        let undo = self.journal_playlist(user, playlist, &back, Some(event)).await?.unwrap_or_default();
        sqlx::query!("UPDATE event SET undone_by = ? WHERE id = ?", undo, event).execute(self.conn()).await?;
        self.touched(playlist, Op::Upsert).await?;
        Ok(undo)
    }

    /// Move one entry from the place `before`, if it is still there.
    async fn shift_entry(&mut self, playlist: i64, entry: i64, before: &str, after: &str) -> Result<()> {
        let done = sqlx::query!(
            "UPDATE playlist_entry SET sort_key = ? WHERE id = ? AND playlist_id = ? AND sort_key = ?",
            after,
            entry,
            playlist,
            before
        )
        .execute(self.conn())
        .await?
        .rows_affected();
        if done == 0 { Err(changed()) } else { Ok(()) }
    }

    /// Taking back a removal: the rows come back as they were, ids and places included.
    async fn bring_back(&mut self, playlist: i64, entries: &[Map<String, Value>]) -> Result<()> {
        let shape = self.shape("playlist_entry").await?;
        for row in entries {
            let id = row.get("id").and_then(Value::as_i64).unwrap_or_default();
            let taken = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "n!: i64" FROM playlist_entry WHERE id = ?"#, id)
                .fetch_one(self.conn())
                .await?;
            if taken > 0 || row.get("playlist_id").and_then(Value::as_i64) != Some(playlist) {
                return Err(changed());
            }
            self.insert_row(&shape, row).await?;
        }
        Ok(())
    }

    /// Taking back an add: every added entry must still be there.
    async fn take_out(&mut self, playlist: i64, entries: &[Map<String, Value>]) -> Result<()> {
        for row in entries {
            let id = row.get("id").and_then(Value::as_i64).unwrap_or_default();
            let gone = sqlx::query!("DELETE FROM playlist_entry WHERE id = ? AND playlist_id = ?", id, playlist)
                .execute(self.conn())
                .await?
                .rows_affected();
            if gone == 0 {
                return Err(changed());
            }
        }
        Ok(())
    }

    /// Make `edit` happen (as part of an undo), refusing when the entries aren't as it expects.
    async fn apply_entry_edit(&mut self, user: UserId, playlist: PlaylistId, edit: &EntryEdit) -> Result<()> {
        let p = playlist.raw();
        match edit {
            EntryEdit::Added { entries } => self.bring_back(p, entries).await?,
            EntryEdit::Removed { entries } => self.take_out(p, entries).await?,
            EntryEdit::Moved { entry, before, after } => self.shift_entry(p, *entry, before, after).await?,
            EntryEdit::Arranged { entries } => {
                for (entry, before, after) in entries {
                    self.shift_entry(p, *entry, before, after).await?;
                }
            }
            EntryEdit::Matched { entry, before, after } => {
                let done = sqlx::query!(
                    "UPDATE playlist_entry SET recording_id = ?, resolution = ?
                     WHERE id = ? AND playlist_id = ? AND recording_id IS ? AND resolution = ?",
                    after.0,
                    after.1,
                    entry,
                    p,
                    before.0,
                    before.1
                )
                .execute(self.conn())
                .await?
                .rows_affected();
                if done == 0 {
                    return Err(changed());
                }
            }
            EntryEdit::Renamed { before, after } => {
                if self.name_playlist(user, playlist, after).await? != *before {
                    return Err(StoreError::Refused("the playlist got yet another name since".into()));
                }
            }
            EntryEdit::Member { user: member, name, before, after } => {
                if self.put_member(user, playlist, UserId::from_raw(*member), *after).await? != *before {
                    return Err(StoreError::Refused(format!("what {name} may do was changed since")));
                }
            }
        }
        Ok(())
    }
}

impl crate::Store {
    /// The playlist's history, newest first (anyone who can read it). `all`: with its names and members, not
    /// only its entries.
    pub async fn playlist_history(
        &self,
        user: UserId,
        playlist: PlaylistId,
        before: Option<i64>,
        limit: u32,
        all: bool,
    ) -> Result<Vec<PlaylistEditRow>> {
        if self.playlist_access(user, playlist).await?.is_none() {
            return Err(StoreError::NotFound("playlist"));
        }
        let (p, limit) = (playlist.raw(), i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT e.id AS "id!: i64", e.uuid, e.at, e.payload,
                      (SELECT name FROM user u WHERE 'user:' || u.id = e.actor) AS "by_name?",
                      (SELECT uuid FROM event x WHERE x.id = e.undone_by) AS "undone_by_uuid?",
                      (SELECT uuid FROM event x WHERE x.id = json_extract(e.payload, '$.undoes')) AS "undoes_uuid?",
                      ifnull((SELECT text FROM recording_alias a WHERE a.is_primary = 1 AND a.recording_id = ifnull(
                                json_extract(e.payload, '$.edit.entries[0].recording_id'),
                                (SELECT recording_id FROM playlist_entry p WHERE p.id = ifnull(
                                    json_extract(e.payload, '$.edit.entry'),
                                    json_extract(e.payload, '$.edit.entries[0][0]'))))),
                             json_extract(json_extract(e.payload, '$.edit.entries[0].hints'), '$.title'))
                          AS "song?: String"
               FROM event e
               WHERE e.kind = 'playlist' AND json_extract(e.payload, '$.playlist') = ? AND (? IS NULL OR e.id < ?)
                 AND (? OR json_extract(e.payload, '$.edit.op') NOT IN ('renamed', 'member'))
               ORDER BY e.id DESC LIMIT ?"#,
            p,
            before,
            before,
            all,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let payload: Value = serde_json::from_str(&r.payload).map_err(|e| corrupt("event", &e))?;
                let edit = serde_json::from_value(payload["edit"].clone()).map_err(|e| corrupt("event", &e))?;
                Ok(PlaylistEditRow {
                    id: r.id,
                    uuid: r.uuid,
                    at: UnixMs(r.at),
                    by: r.by_name,
                    edit,
                    song: r.song,
                    undone_by: r.undone_by_uuid,
                    undoes: r.undoes_uuid,
                })
            })
            .collect()
    }
}
