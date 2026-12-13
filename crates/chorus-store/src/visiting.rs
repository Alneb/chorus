//! Songs somebody streamed and nobody kept: out of the library's lists, and in every other way a
//! song like the rest (`recording_visiting` in the schema; DISCOVERY.md §Visiting songs).

use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::Id;

use crate::{Result, Store};

/// What may be visiting: a song, or what is only here because of one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visitor {
    Recording(Id<Recording>),
    Release(Id<Release>),
    ReleaseGroup(Id<ReleaseGroup>),
    Artist(Id<Artist>),
}

impl Store {
    pub async fn is_visiting(&self, v: Visitor) -> Result<bool> {
        let (recording, release, group, artist) = match v {
            Visitor::Recording(id) => (Some(id.raw()), None, None, None),
            Visitor::Release(id) => (None, Some(id.raw()), None, None),
            Visitor::ReleaseGroup(id) => (None, None, Some(id.raw()), None),
            Visitor::Artist(id) => (None, None, None, Some(id.raw())),
        };
        let n = sqlx::query_scalar!(
            r#"SELECT (SELECT COUNT(*) FROM recording_visiting WHERE id = ?1)
                    + (SELECT COUNT(*) FROM release_visiting WHERE id = ?2)
                    + (SELECT COUNT(*) FROM release g WHERE g.release_group_id = ?3 AND g.id IN (SELECT id FROM release_visiting)
                         AND NOT EXISTS (SELECT 1 FROM release o WHERE o.release_group_id = ?3 AND o.hidden = 0))
                    + (SELECT COUNT(*) FROM artist_visiting WHERE id = ?4) AS "n!: i64""#,
            recording,
            release,
            group,
            artist
        )
        .fetch_one(self.reader())
        .await?;
        Ok(n > 0)
    }
}
