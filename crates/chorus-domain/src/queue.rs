//! The play queue: one per user, kept on the server, versioned (Chorus Connect).
//!
//! The owner chose Spotify's model (decisions_owner.md, 2026-12-08): one "now playing" and one
//! queue per user; devices take turns playing it, so handing off is just "another device becomes
//! the player" and nothing has to be merged.
//!
//! **Invariants, held by construction** (fields are private; every change goes through
//! [`Queue::apply`]; a stored queue is re-validated when read back, see [`Queue::validate`]):
//! * entry ids are unique, and never reused within a queue (so a stale "remove entry 7" from a
//!   slow client can't hit a different entry);
//! * `current` is `None` or names an entry that exists;
//! * the queue holds at most [`MAX_ENTRIES`];
//! * the version goes up by exactly one per successful edit, and a failed edit changes nothing.
//!
//! Edits name *entries*, not tracks: the same track may be queued twice.
//!
//! The version is optimistic concurrency: a client sends the version it saw, and the server
//! refuses the edit (409 + the current queue) if someone else edited first. So two devices editing
//! at once never silently overwrite each other.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::entity::Track;
use crate::id::{TrackUid, Uid};

/// Longest queue accepted (a whole large library played in order is about this size; more is a
/// client bug, and the queue is stored and sent as one document).
pub const MAX_ENTRIES: usize = 10_000;

/// A queue entry's own id (see the module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EntryId(u64);

/// The queue's edit counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct QueueVersion(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Entry {
    pub id: EntryId,
    pub track: TrackUid,
}

crate::wire_enum! {
    /// What happens at the end of the current track / the queue.
    #[derive(Default)]
    pub enum Repeat {
        #[default]
        Off = "off",
        All = "all",
        One = "one",
    }
}

/// An edit (see [`Queue::apply`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum QueueOp {
    /// Play these tracks, starting at index `start` (an album from its third track).
    Replace {
        tracks: Vec<TrackUid>,
        start: usize,
    },
    /// Add to the end.
    Append {
        tracks: Vec<TrackUid>,
    },
    /// Insert right after the current entry (at the front when nothing is current).
    PlayNext {
        tracks: Vec<TrackUid>,
    },
    /// Remove entries. If the current one goes, the next surviving entry becomes current.
    Remove {
        entries: Vec<EntryId>,
    },
    /// Move an entry before another one (`before: None` = to the end).
    Move {
        entry: EntryId,
        before: Option<EntryId>,
    },
    /// Make an entry current (the player advancing, or the user tapping a row).
    Jump {
        entry: EntryId,
    },
    /// Empty the queue.
    Clear,
    SetRepeat {
        repeat: Repeat,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum QueueError {
    #[error("no queue entry {0:?}")]
    UnknownEntry(EntryId),
    #[error("start index {start} is past the {len} tracks given")]
    StartOutOfRange { start: usize, len: usize },
    #[error("the queue would hold {0} entries; the limit is {MAX_ENTRIES}")]
    TooLong(usize),
    #[error("an entry can't be moved before itself")]
    MoveBeforeItself,
    /// A stored queue that breaks an invariant (hand-edited, or a bug): reported, never repaired.
    #[error("stored queue is inconsistent: {0}")]
    Inconsistent(&'static str),
}

/// The queue (see the module docs).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Queue {
    version: QueueVersion,
    entries: Vec<Entry>,
    current: Option<EntryId>,
    repeat: Repeat,
    /// The next entry id to hand out.
    next_id: u64,
}

impl Queue {
    pub const fn version(&self) -> QueueVersion {
        self.version
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub const fn current(&self) -> Option<EntryId> {
        self.current
    }

    /// The current entry's track.
    pub fn current_track(&self) -> Option<Uid<Track>> {
        let cur = self.current?;
        self.entries.iter().find(|e| e.id == cur).map(|e| e.track)
    }

    pub const fn repeat(&self) -> Repeat {
        self.repeat
    }

    /// Apply an edit. On error the queue is unchanged (edits are computed on a copy's worth of
    /// state and committed at the end).
    pub fn apply(&mut self, op: QueueOp) -> Result<(), QueueError> {
        match op {
            QueueOp::Replace { tracks, start } => {
                if !tracks.is_empty() && start >= tracks.len() {
                    return Err(QueueError::StartOutOfRange { start, len: tracks.len() });
                }
                Self::check_len(tracks.len())?;
                let entries = self.mint(&tracks);
                self.current = entries.get(start).map(|e| e.id);
                self.entries = entries;
            }
            QueueOp::Append { tracks } => {
                Self::check_len(self.entries.len() + tracks.len())?;
                let new = self.mint(&tracks);
                self.entries.extend(new);
            }
            QueueOp::PlayNext { tracks } => {
                Self::check_len(self.entries.len() + tracks.len())?;
                let at = self.current.and_then(|c| self.index_of(c)).map_or(0, |i| i + 1);
                let new = self.mint(&tracks);
                self.entries.splice(at..at, new);
            }
            QueueOp::Remove { entries } => {
                if let Some(&missing) = entries.iter().find(|&&id| self.index_of(id).is_none()) {
                    return Err(QueueError::UnknownEntry(missing));
                }
                if let Some(cur) = self.current.filter(|c| entries.contains(c)) {
                    // The next entry after the current one that survives, if any.
                    let from = self.index_of(cur).map_or(0, |i| i + 1);
                    self.current = self.entries[from..].iter().map(|e| e.id).find(|id| !entries.contains(id));
                }
                self.entries.retain(|e| !entries.contains(&e.id));
            }
            QueueOp::Move { entry, before } => {
                if before == Some(entry) {
                    return Err(QueueError::MoveBeforeItself);
                }
                let from = self.index_of(entry).ok_or(QueueError::UnknownEntry(entry))?;
                if let Some(b) = before {
                    self.index_of(b).ok_or(QueueError::UnknownEntry(b))?;
                }
                let moved = self.entries.remove(from);
                // Look the target up again: removing shifted the indices after `from`.
                let to = before.and_then(|b| self.index_of(b)).unwrap_or(self.entries.len());
                self.entries.insert(to, moved);
            }
            QueueOp::Jump { entry } => {
                self.index_of(entry).ok_or(QueueError::UnknownEntry(entry))?;
                self.current = Some(entry);
            }
            QueueOp::Clear => {
                self.entries.clear();
                self.current = None;
            }
            QueueOp::SetRepeat { repeat } => self.repeat = repeat,
        }
        self.version.0 += 1;
        Ok(())
    }

    /// Check the invariants of a queue read back from storage.
    pub fn validate(self) -> Result<Self, QueueError> {
        let mut seen = std::collections::HashSet::with_capacity(self.entries.len());
        for e in &self.entries {
            if !seen.insert(e.id) {
                return Err(QueueError::Inconsistent("duplicate entry id"));
            }
            if e.id.0 >= self.next_id {
                return Err(QueueError::Inconsistent("entry id not below the id counter"));
            }
        }
        if self.current.is_some_and(|c| !seen.contains(&c)) {
            return Err(QueueError::Inconsistent("current entry is not in the queue"));
        }
        if self.entries.len() > MAX_ENTRIES {
            return Err(QueueError::Inconsistent("longer than the limit"));
        }
        Ok(self)
    }

    fn index_of(&self, id: EntryId) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }

    const fn check_len(len: usize) -> Result<(), QueueError> {
        if len > MAX_ENTRIES { Err(QueueError::TooLong(len)) } else { Ok(()) }
    }

    /// New entries with fresh ids. Only called after the length check, so the edit can't fail
    /// after ids were consumed (a consumed id is harmless anyway: ids only need to be unique).
    fn mint(&mut self, tracks: &[Uid<Track>]) -> Vec<Entry> {
        tracks
            .iter()
            .map(|&track| {
                let id = EntryId(self.next_id);
                self.next_id += 1;
                Entry { id, track }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn t(n: i64) -> Uid<Track> {
        Uid::from_uuid(uuid::Uuid::from_u128(n.unsigned_abs().into()))
    }

    fn tracks(q: &Queue) -> Vec<i64> {
        q.entries().iter().map(|e| i64::try_from(e.track.uuid().as_u128()).unwrap()).collect()
    }

    #[test]
    fn an_album_from_its_third_track_then_edits() {
        let mut q = Queue::default();
        q.apply(QueueOp::Replace { tracks: vec![t(1), t(2), t(3), t(4)], start: 2 }).unwrap();
        assert_eq!(q.current_track(), Some(t(3)));
        q.apply(QueueOp::PlayNext { tracks: vec![t(9)] }).unwrap();
        assert_eq!(tracks(&q), [1, 2, 3, 9, 4]);
        // Removing the current entry makes the next survivor current.
        let cur = q.current().unwrap();
        let nine = q.entries()[3].id;
        q.apply(QueueOp::Remove { entries: vec![cur, nine] }).unwrap();
        assert_eq!(q.current_track(), Some(t(4)));
        // Move the last entry to the front.
        let four = q.entries()[2].id;
        let first = q.entries()[0].id;
        q.apply(QueueOp::Move { entry: four, before: Some(first) }).unwrap();
        assert_eq!(tracks(&q), [4, 1, 2]);
        assert_eq!(q.version(), QueueVersion(4));
    }

    #[test]
    fn failed_edits_change_nothing() {
        let mut q = Queue::default();
        q.apply(QueueOp::Append { tracks: vec![t(1)] }).unwrap();
        let before = q.clone();
        assert!(q.apply(QueueOp::Jump { entry: EntryId(99) }).is_err());
        assert!(q.apply(QueueOp::Replace { tracks: vec![t(1)], start: 1 }).is_err());
        assert!(q.apply(QueueOp::Remove { entries: vec![EntryId(0), EntryId(42)] }).is_err());
        let e = q.entries()[0].id;
        assert_eq!(q.apply(QueueOp::Move { entry: e, before: Some(e) }), Err(QueueError::MoveBeforeItself));
        assert!(q.apply(QueueOp::Append { tracks: vec![t(1); MAX_ENTRIES] }).is_err());
        assert_eq!(q, before);
    }

    #[test]
    fn a_stored_queue_is_checked_when_read_back() {
        let good = r#"{"version":3,"entries":[{"id":0,"track":"00000000-0000-0000-0000-000000000005"}],"current":0,"repeat":"all","next_id":1}"#;
        let q: Queue = serde_json::from_str(good).unwrap();
        assert_eq!(q.clone().validate().unwrap().repeat(), Repeat::All);
        let dangling = r#"{"version":3,"entries":[{"id":0,"track":"00000000-0000-0000-0000-000000000005"}],"current":7,"repeat":"off","next_id":1}"#;
        let q: Queue = serde_json::from_str(dangling).unwrap();
        assert!(matches!(q.validate(), Err(QueueError::Inconsistent(_))));
    }

    fn op() -> impl Strategy<Value = QueueOp> {
        let ts = prop::collection::vec((1i64..20).prop_map(t), 0..6);
        let id = (0u64..40).prop_map(EntryId);
        prop_oneof![
            (ts.clone(), 0usize..6).prop_map(|(tracks, start)| QueueOp::Replace { tracks, start }),
            ts.clone().prop_map(|tracks| QueueOp::Append { tracks }),
            ts.prop_map(|tracks| QueueOp::PlayNext { tracks }),
            prop::collection::vec(id.clone(), 0..3).prop_map(|entries| QueueOp::Remove { entries }),
            (id.clone(), prop::option::of(id.clone())).prop_map(|(entry, before)| QueueOp::Move { entry, before }),
            id.prop_map(|entry| QueueOp::Jump { entry }),
            Just(QueueOp::Clear),
        ]
    }

    proptest! {
        /// Any sequence of edits keeps every invariant, and the version counts successes exactly.
        #[test]
        fn invariants_survive_any_edit_sequence(ops in prop::collection::vec(op(), 0..40)) {
            let mut q = Queue::default();
            let mut ok = 0;
            for op in ops {
                let before = q.clone();
                if q.apply(op).is_ok() {
                    ok += 1;
                } else {
                    prop_assert_eq!(&q, &before);
                }
                prop_assert!(q.clone().validate().is_ok(), "{:?}", q);
            }
            prop_assert_eq!(q.version(), QueueVersion(ok));
            // A round trip through storage gives the same queue.
            let back: Queue = serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap();
            prop_assert_eq!(back, q);
        }
    }
}
