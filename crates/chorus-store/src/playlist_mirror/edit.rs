//! An edit made to a playlist's file outside chorus, applied to the playlist.

use chorus_domain::change::Op;
use chorus_domain::id::{Id, PlaylistEntryId, PlaylistId, UserId};
use chorus_domain::playlist::SortKey;

use crate::playlist_entry::NewEntry;
use crate::{Result, StoreError, WriteTx};

/// One entry of a playlist as a file now has it, in the file's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Desired {
    /// An entry we wrote (its uuid was in the file).
    Keep(PlaylistEntryId),
    /// An entry added outside chorus, already matched by the caller.
    New(NewEntry),
}

/// What applying a file's edit changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditReport {
    pub added: u32,
    pub removed: u32,
    pub reordered: bool,
}

impl EditReport {
    pub const fn changed(self) -> bool {
        self.added > 0 || self.removed > 0 || self.reordered
    }
}

impl WriteTx {
    /// Make a playlist's entries what a file edited outside chorus says, as the owner: entries
    /// not named are removed, new ones added, and the order is the file's. Keys are rewritten
    /// only when the order changed, so an untouched file changes nothing.
    pub async fn apply_file_edit(&mut self, playlist: PlaylistId, desired: &[Desired]) -> Result<EditReport> {
        let p = playlist.raw();
        let owner: UserId = Id::from_raw(
            sqlx::query_scalar!("SELECT owner_id FROM playlist WHERE id = ?", p)
                .fetch_optional(self.conn())
                .await?
                .ok_or(StoreError::NotFound("playlist"))?,
        );
        let current = sqlx::query!(
            r#"SELECT id AS "id!: i64", sort_key FROM playlist_entry WHERE playlist_id = ? ORDER BY sort_key, id"#,
            p
        )
        .fetch_all(self.conn())
        .await?;
        let kept: std::collections::HashSet<i64> = desired
            .iter()
            .filter_map(|d| match d {
                Desired::Keep(e) => Some(e.raw()),
                Desired::New(_) => None,
            })
            .collect();
        let mut report = EditReport::default();
        let gone: Vec<PlaylistEntryId> =
            current.iter().filter(|r| !kept.contains(&r.id)).map(|r| Id::from_raw(r.id)).collect();
        report.removed = u32::try_from(self.remove_playlist_entries(owner, playlist, &gone).await?).unwrap_or(u32::MAX);
        // The order the file wants, against the order the kept entries already have.
        let before: Vec<i64> = current.iter().map(|r| r.id).filter(|id| kept.contains(id)).collect();
        let wanted: Vec<i64> = desired
            .iter()
            .filter_map(|d| match d {
                Desired::Keep(e) if kept.contains(&e.raw()) => Some(e.raw()),
                _ => None,
            })
            .collect();
        let has_new = desired.iter().any(|d| matches!(d, Desired::New(_)));
        if before == wanted && !has_new {
            return Ok(report);
        }
        report.reordered = before != wanted;
        report.added = self.write_in_file_order(playlist, owner, desired).await?;
        self.touched(playlist, Op::Upsert).await?;
        Ok(report)
    }

    /// Rewrite every key in the file's order: the simplest correct answer, and outside edits are rare. How many
    /// entries are new.
    async fn write_in_file_order(&mut self, playlist: PlaylistId, owner: UserId, desired: &[Desired]) -> Result<u32> {
        let keys = SortKey::run_after(None, desired.len());
        let (u, now) = (owner.raw(), self.now().0);
        let (p, mut added) = (playlist.raw(), 0);
        let mut seen = std::collections::HashSet::new();
        for (d, key) in desired.iter().zip(&keys) {
            let k = key.as_str();
            match d {
                Desired::Keep(e) => {
                    let e = e.raw();
                    if seen.insert(e) {
                        sqlx::query!(
                            "UPDATE playlist_entry SET sort_key = ? WHERE id = ? AND playlist_id = ?",
                            k,
                            e,
                            p
                        )
                        .execute(self.conn())
                        .await?;
                    }
                }
                Desired::New(n) => {
                    let (uuid, rec, res) = (
                        crate::library::public_id(),
                        n.matched.recording().map(Id::raw),
                        n.matched.resolution().as_str(),
                    );
                    let hints = serde_json::to_string(&n.hints).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
                    sqlx::query!(
                        "INSERT INTO playlist_entry (uuid, playlist_id, sort_key, recording_id, hints, resolution, added_at, added_by)
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                        uuid,
                        p,
                        k,
                        rec,
                        hints,
                        res,
                        now,
                        u
                    )
                    .execute(self.conn())
                    .await?;
                    added += 1;
                }
            }
        }
        Ok(added)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::playlist::{EntryHints, EntryMatch};

    use super::*;
    use crate::playlist_entry::Place;
    use crate::testutil::{DIR, add_file, file, store};

    #[tokio::test]
    async fn an_outside_edit_reorders_removes_and_adds_and_a_no_op_changes_nothing() {
        let (store, dir) = store().await;
        let mut recs = Vec::new();
        for (i, t) in ["A", "B", "C"].iter().enumerate() {
            recs.push(
                add_file(&store, &file(&format!("Sync/{i}.opus"), t, u32::try_from(i).unwrap() + 1, Codec::Opus))
                    .await
                    .0,
            );
        }
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let p = tx.create_playlist(owner, None, "Edited").await.unwrap();
        let new = |r| NewEntry { matched: EntryMatch::Resolved(r), hints: EntryHints::default() };
        let ids =
            tx.add_playlist_entries(owner, p, Place::End, &[new(recs[0]), new(recs[1]), new(recs[2])]).await.unwrap();
        tx.commit().await.unwrap();
        let rev = store.playlist_place(p).await.unwrap().unwrap().revision;

        let mut tx = store.write().await.unwrap();
        let same = [Desired::Keep(ids[0]), Desired::Keep(ids[1]), Desired::Keep(ids[2])];
        assert!(!tx.apply_file_edit(p, &same).await.unwrap().changed());
        tx.commit().await.unwrap();
        assert_eq!(store.playlist_place(p).await.unwrap().unwrap().revision, rev, "an untouched file is no edit");

        let hints = EntryHints { title: Some("Not in the library".into()), ..EntryHints::default() };
        let edit = [
            Desired::Keep(ids[2]),
            Desired::New(NewEntry { matched: EntryMatch::Unresolved, hints: hints.clone() }),
            Desired::Keep(ids[0]),
        ];
        let mut tx = store.write().await.unwrap();
        let report = tx.apply_file_edit(p, &edit).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(report, EditReport { added: 1, removed: 1, reordered: true });
        let got: Vec<_> =
            store.playlist_entries(owner, p).await.unwrap().into_iter().map(|e| (e.matched, e.hints)).collect();
        assert_eq!(
            got,
            [
                (EntryMatch::Resolved(recs[2]), EntryHints::default()),
                (EntryMatch::Unresolved, hints),
                (EntryMatch::Resolved(recs[0]), EntryHints::default()),
            ]
        );
        let facts = store.entry_facts(&recs).await.unwrap();
        assert_eq!(facts[&recs[0]].file, Some(dir.path().join("Sync/0.opus")), "absolute, in its directory");
        assert_eq!(store.recording_at_path(DIR, "Sync/1.opus").await.unwrap(), Some(recs[1]));
        let elsewhere = store.seed_library_dir("/elsewhere").await.unwrap();
        assert_eq!(store.recording_at_path(elsewhere, "Sync/1.opus").await.unwrap(), None, "scoped by directory");
        assert_eq!(store.recording_by_uuid(&facts[&recs[2]].uuid).await.unwrap(), Some(recs[2]));
    }
}
