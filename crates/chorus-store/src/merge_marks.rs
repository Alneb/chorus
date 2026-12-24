//! What people marked, told to their devices when a merge (or its undo) moved it to another row.
//!
//! A merge repoints every love, star, rating, exclusion, copy pin and copy rule. The rows of the library it
//! touches are in the change log anyway; a person's own lists are read again only when a change of theirs says so.

use chorus_domain::change::{Change, Op};
use chorus_domain::id::{Id, UserId};
use chorus_domain::rating::Target;

use crate::merge::{MergeKind, Step};
use crate::{Result, WriteTx};

/// Who marked row `?1`, and how. The pins of an edition are named by their song.
const fn marks_of(kind: MergeKind) -> Option<&'static str> {
    Some(match kind {
        MergeKind::Recording => {
            "SELECT 'like', user_id, recording_id FROM liked WHERE recording_id = ?1
             UNION SELECT 'rating', user_id, recording_id FROM rating WHERE recording_id = ?1
             UNION SELECT 'exclusion', user_id, recording_id FROM exclusion WHERE recording_id = ?1
             UNION SELECT 'pin', user_id, recording_id FROM copy_preference WHERE recording_id = ?1"
        }
        MergeKind::ReleaseGroup => {
            "SELECT 'star', user_id, release_group_id FROM star WHERE release_group_id = ?1
             UNION SELECT 'rating', user_id, release_group_id FROM rating WHERE release_group_id = ?1
             UNION SELECT 'exclusion', user_id, release_group_id FROM exclusion WHERE release_group_id = ?1
             UNION SELECT 'rule', user_id, release_group_id FROM copy_rule WHERE release_group_id = ?1"
        }
        MergeKind::Release => {
            "SELECT 'pin', user_id, recording_id FROM copy_preference WHERE release_id = ?1
             UNION SELECT 'rule', user_id, release_id FROM copy_rule WHERE release_id = ?1"
        }
        MergeKind::Artist => {
            "SELECT 'star', user_id, artist_id FROM star WHERE artist_id = ?1
             UNION SELECT 'rating', user_id, artist_id FROM rating WHERE artist_id = ?1
             UNION SELECT 'exclusion', user_id, artist_id FROM exclusion WHERE artist_id = ?1
             UNION SELECT 'rule', user_id, artist_id FROM copy_rule WHERE artist_id = ?1"
        }
        MergeKind::Track | MergeKind::Genre => return None,
    })
}

impl WriteTx {
    /// Tell everyone who marked row `id` that their marks changed.
    pub(crate) async fn record_marks(&mut self, kind: MergeKind, id: i64) -> Result<()> {
        let Some(sql) = marks_of(kind) else { return Ok(()) };
        let rows: Vec<(String, i64, i64)> = sqlx::query_as(sql).bind(id).fetch_all(self.conn()).await?;
        for (mark, user, on) in rows {
            let (user, op) = (UserId::from_raw(user), Op::Upsert);
            let target = match kind {
                MergeKind::ReleaseGroup => Target::ReleaseGroup(Id::from_raw(on)),
                MergeKind::Artist => Target::Artist(Id::from_raw(on)),
                MergeKind::Recording | MergeKind::Release | MergeKind::Track | MergeKind::Genre => {
                    Target::Recording(Id::from_raw(on))
                }
            };
            self.record(match (mark.as_str(), target) {
                ("like", _) => Change::Like { user, recording: Id::from_raw(on), op },
                ("pin", _) => Change::CopyPin { user, recording: Id::from_raw(on) },
                ("star", Target::Artist(artist)) => Change::ArtistStar { user, artist, op },
                ("star", _) => Change::AlbumStar { user, group: Id::from_raw(on), op },
                ("rating", target) => Change::Rating { user, target, op },
                ("exclusion", target) => Change::Exclusion { user, target, op },
                _ => Change::CopyRules { user },
            });
        }
        Ok(())
    }

    /// After a merge was undone: each row it had taken away is back, with the marks people had put on it. An
    /// album's editions are named too, since they returned to it.
    pub(crate) async fn record_split(&mut self, steps: &[Step]) -> Result<()> {
        for step in steps {
            let Step::Redirected { entity, old_id } = step else { continue };
            let Some(kind) = MergeKind::parse(entity) else { continue };
            self.record_marks(kind, *old_id).await?;
            if kind == MergeKind::ReleaseGroup {
                for rel in self.release_ids_where("release_group_id", *old_id).await? {
                    self.record(Change::Release { id: Id::from_raw(rel), op: Op::Upsert });
                }
            }
        }
        Ok(())
    }
}
