//! What somebody may be told of, where a server has several libraries [G-041]: what their own library has, and what
//! they reached themselves: loved, rated, saved, listed, heard. A row only somebody else has a file of, or found among
//! the streams, is none of theirs, and so appears in no feed or copy of the library made for them. A search finds it all
//! the same, and it plays.
//!
//! Asked about rows somebody already holds the ids of, a page at a time. Outside [`within`](crate::within) all is known.

use std::collections::HashSet;

use chorus_domain::id::UserId;
use sqlx::AssertSqlSafe;

use crate::browse::id_list;
use crate::catalog::CatalogKind;
use crate::{Result, Store};

/// A kind of row somebody may or may not be told of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reached {
    Track,
    Recording,
    Release,
    ReleaseGroup,
    Artist,
}

impl From<CatalogKind> for Reached {
    fn from(k: CatalogKind) -> Self {
        match k {
            CatalogKind::ReleaseGroup => Self::ReleaseGroup,
            CatalogKind::Release => Self::Release,
            CatalogKind::Recording => Self::Recording,
            CatalogKind::Artist => Self::Artist,
        }
    }
}

/// Whether `rec`, a row of `recording`, is known to user `?2`. `owned` is their library's own mark here.
const SONG: &str = "(rec.owned = 1
    OR EXISTS (SELECT 1 FROM liked x WHERE x.recording_id = rec.id AND x.user_id = ?2)
    OR EXISTS (SELECT 1 FROM listen_link x WHERE x.recording_id = rec.id AND x.user_id = ?2)
    OR EXISTS (SELECT 1 FROM play x WHERE x.recording_id = rec.id AND x.user_id = ?2)
    OR EXISTS (SELECT 1 FROM rating x WHERE x.recording_id = rec.id AND x.user_id = ?2)
    OR EXISTS (SELECT 1 FROM playlist_entry x JOIN playlist p ON p.id = x.playlist_id
                WHERE x.recording_id = rec.id
                  AND (p.owner_id = ?2 OR EXISTS (SELECT 1 FROM playlist_member m WHERE m.playlist_id = p.id AND m.user_id = ?2))))";

/// Whether the album (release group) `{g}` is saved or rated by user `?2`.
fn album(group: &str) -> String {
    format!(
        "(EXISTS (SELECT 1 FROM star x WHERE x.release_group_id = {group} AND x.user_id = ?2)
       OR EXISTS (SELECT 1 FROM rating x WHERE x.release_group_id = {group} AND x.user_id = ?2))"
    )
}

/// The query for those of the ids `?1` user `?2` is told of.
fn asked(kind: Reached) -> String {
    let ids = "(SELECT value FROM json_each(?1))";
    // An album with a song they know is known, and so are all its songs: its page lists them.
    let release = |r: &str| {
        format!(
            "({r}.owned = 1 OR {} OR EXISTS (SELECT 1 FROM track t JOIN recording rec ON rec.id = t.recording_id
                                             WHERE t.release_id = {r}.id AND {SONG}))",
            album(&format!("{r}.release_group_id"))
        )
    };
    let on_known = |song: &str| {
        format!(
            "EXISTS (SELECT 1 FROM track o JOIN release r ON r.id = o.release_id WHERE o.recording_id = {song} AND {})",
            release("r")
        )
    };
    match kind {
        Reached::Track => {
            format!(
                "SELECT y.id FROM track y JOIN release r ON r.id = y.release_id WHERE y.id IN {ids} AND {}",
                release("r")
            )
        }
        Reached::Recording => {
            format!("SELECT rec.id FROM recording rec WHERE rec.id IN {ids} AND ({SONG} OR {})", on_known("rec.id"))
        }
        Reached::Release => format!("SELECT r.id FROM release r WHERE r.id IN {ids} AND {}", release("r")),
        Reached::ReleaseGroup => format!(
            "SELECT DISTINCT r.release_group_id FROM release r WHERE r.release_group_id IN {ids} AND {}",
            release("r")
        ),
        // Of a known album, or on a known song.
        Reached::Artist => format!(
            "SELECT a.id FROM artist a WHERE a.id IN {ids}
               AND (a.owned = 1
                 OR EXISTS (SELECT 1 FROM star x WHERE x.artist_id = a.id AND x.user_id = ?2)
                 OR EXISTS (SELECT 1 FROM rating x WHERE x.artist_id = a.id AND x.user_id = ?2)
                 OR EXISTS (SELECT 1 FROM artist_credit_part c JOIN release r ON r.credit_id = c.credit_id
                             WHERE c.artist_id = a.id AND {})
                 OR EXISTS (SELECT 1 FROM artist_credit_part c JOIN recording rec ON rec.credit_id = c.credit_id
                             WHERE c.artist_id = a.id AND {SONG}))",
            release("r")
        ),
    }
}

impl Store {
    /// Those of `ids` that whoever is asking may be told of, in their order.
    pub async fn told_of(&self, kind: Reached, ids: Vec<i64>) -> Result<Vec<i64>> {
        match crate::own_library::here() {
            Some(asker) if !ids.is_empty() => {
                let known = self.known(kind, asker.user, &ids).await?;
                Ok(ids.into_iter().filter(|id| known.contains(id)).collect())
            }
            _ => Ok(ids),
        }
    }

    /// Whether whoever is asking may be told of the row with this public id. One that isn't there says yes: whoever
    /// answers knows whether it was merged into another.
    pub async fn told_of_uid(&self, kind: Reached, uid: uuid::Uuid) -> Result<bool> {
        if crate::own_library::here().is_none() {
            return Ok(true);
        }
        let table = match kind {
            Reached::Track => "track",
            Reached::Recording => "recording",
            Reached::Release => "release",
            Reached::ReleaseGroup => "release_group",
            Reached::Artist => "artist",
        };
        let id: Option<i64> = sqlx::query_scalar(AssertSqlSafe(format!("SELECT id FROM {table} WHERE uuid = ?")))
            .bind(uid.to_string())
            .fetch_optional(self.reader())
            .await?;
        match id {
            Some(id) => Ok(!self.told_of(kind, vec![id]).await?.is_empty()),
            None => Ok(true),
        }
    }

    async fn known(&self, kind: Reached, user: Option<UserId>, ids: &[i64]) -> Result<HashSet<i64>> {
        let rows: Vec<i64> = sqlx::query_scalar(AssertSqlSafe(asked(kind)))
            .bind(id_list(ids)?)
            .bind(user.map(UserId::raw))
            .fetch_all(self.reader())
            .await?;
        Ok(rows.into_iter().collect())
    }
}
