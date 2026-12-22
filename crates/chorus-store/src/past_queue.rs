//! The queues a user left by starting another (CONNECT.md §The queue): the last [`KEPT`], each with the song it
//! was at. Written by the edit that replaces the queue ([`WriteTx::edit_queue`]).

use std::collections::HashSet;

use chorus_domain::entity::{Track, User};
use chorus_domain::id::{Id, Uid};
use chorus_domain::queue::{ContextRef, Queue};
use chorus_domain::time::UnixMs;

use crate::{Result, Store, StoreError, WriteTx};

/// Queues remembered of each user.
const KEPT: i64 = 20;

/// A queue as it was when it was left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastQueue {
    pub id: i64,
    pub left_at: UnixMs,
    pub source: ContextRef,
    /// The name of what it was started from, when that has one and is still there.
    pub name: Option<String>,
    /// In the order they played.
    pub tracks: Vec<Uid<Track>>,
    /// Which of them played.
    pub at: usize,
}

fn corrupt(column: &'static str, value: &str) -> StoreError {
    StoreError::Corrupt { table: "past_queue", column, value: value.to_owned() }
}

fn json<T: serde::Serialize>(value: &T) -> Result<String> {
    Ok(serde_json::to_string(value).map_err(|e| sqlx::Error::Encode(Box::new(e)))?)
}

impl Store {
    /// The queues the user left, the last one first.
    pub async fn past_queues(&self, user: Id<User>) -> Result<Vec<PastQueue>> {
        let user = user.raw();
        let rows = sqlx::query!(
            r#"SELECT q.id AS "id!: i64", q.left_at, q.source, q.tracks, q.at,
                 CASE json_extract(q.source, '$.kind')
                   WHEN 'album' THEN (SELECT n.text FROM release r JOIN release_alias n ON n.release_id = r.id AND n.is_primary = 1
                     WHERE r.uuid = json_extract(q.source, '$.id'))
                   WHEN 'album_group' THEN (SELECT n.text FROM release_group g JOIN release r ON r.release_group_id = g.id
                     JOIN release_alias n ON n.release_id = r.id AND n.is_primary = 1
                     WHERE g.uuid = json_extract(q.source, '$.id') ORDER BY r.id = g.default_release_id DESC, r.id LIMIT 1)
                   WHEN 'playlist' THEN (SELECT p.name FROM playlist p WHERE p.uuid = json_extract(q.source, '$.id'))
                   WHEN 'artist' THEN (SELECT n.text FROM artist a JOIN artist_alias n ON n.artist_id = a.id AND n.is_primary = 1
                     WHERE a.uuid = json_extract(q.source, '$.id'))
                 END AS "name?: String"
               FROM past_queue q WHERE q.user_id = ? ORDER BY q.left_at DESC, q.id DESC"#,
            user
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(PastQueue {
                    id: r.id,
                    left_at: UnixMs(r.left_at),
                    source: serde_json::from_str(&r.source).map_err(|_| corrupt("source", &r.source))?,
                    name: r.name,
                    tracks: serde_json::from_str(&r.tracks).map_err(|_| corrupt("tracks", &r.tracks))?,
                    at: usize::try_from(r.at).unwrap_or(0),
                })
            })
            .collect()
    }

    /// One of them, without the songs that are gone since.
    pub async fn past_queue(&self, user: Id<User>, id: i64) -> Result<Option<PastQueue>> {
        let Some(mut queue) = self.past_queues(user).await?.into_iter().find(|q| q.id == id) else { return Ok(None) };
        // Unchecked: sqlx can't describe `json_each` (see `queue::missing_tracks`).
        let gone: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT value FROM json_each(?) WHERE value NOT IN (SELECT uuid FROM track)
               AND value NOT IN (SELECT old_uuid FROM redirect WHERE entity = 'track')",
        )
        .bind(json(&queue.tracks)?)
        .fetch_all(self.reader())
        .await?;
        let gone: HashSet<Uid<Track>> =
            gone.into_iter().map(|u| crate::browse::uid_of("track", u)).collect::<Result<_>>()?;
        queue.at = queue.tracks.iter().take(queue.at).filter(|t| !gone.contains(t)).count();
        queue.tracks.retain(|t| !gone.contains(t));
        queue.at = queue.at.min(queue.tracks.len().saturating_sub(1));
        Ok((!queue.tracks.is_empty()).then_some(queue))
    }
}

impl WriteTx {
    /// Remember `left`, which `now` took the place of; not when it was a song alone or nothing of it is
    /// lost. One left before from the same album, playlist or artist gives way to it.
    pub(crate) async fn remember_queue(&mut self, user: Id<User>, left: &Queue, now: &Queue) -> Result<()> {
        let tracks: Vec<Uid<Track>> = left.entries().iter().map(|e| e.track).collect();
        let still: HashSet<Uid<Track>> = now.entries().iter().map(|e| e.track).collect();
        let (Some(current), true) = (left.current(), tracks.len() > 1) else { return Ok(()) };
        if tracks.iter().all(|t| still.contains(t)) {
            return Ok(());
        }
        let at = left.entries().iter().position(|e| e.id == current).unwrap_or(0);
        let source = left.source().cloned().unwrap_or_default();
        let named = matches!(
            source,
            ContextRef::Album { .. }
                | ContextRef::AlbumGroup { .. }
                | ContextRef::Playlist { .. }
                | ContextRef::Artist { .. }
        );
        let (user, left_at) = (user.raw(), self.now().0);
        let (source, tracks) = (json(&source)?, json(&tracks)?);
        let at = i64::try_from(at).unwrap_or(0);
        sqlx::query!(
            "DELETE FROM past_queue WHERE user_id = ?1 AND source = ?2 AND (?3 OR tracks = ?4)",
            user,
            source,
            named,
            tracks
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            "INSERT INTO past_queue (user_id, left_at, source, tracks, at) VALUES (?, ?, ?, ?, ?)",
            user,
            left_at,
            source,
            tracks,
            at
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            "DELETE FROM past_queue WHERE user_id = ?1 AND id NOT IN
               (SELECT id FROM past_queue WHERE user_id = ?1 ORDER BY left_at DESC, id DESC LIMIT ?2)",
            user,
            KEPT
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}
