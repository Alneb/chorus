//! The queues a user left by starting another (CONNECT.md §The queue): the last [`KEPT`], each with the song it
//! was at. Written by the edit that replaces the queue ([`WriteTx::edit_queue`]).

use std::collections::HashSet;

use chorus_domain::entity::{Track, User};
use chorus_domain::id::{Id, Uid};
use chorus_domain::queue::{ContextRef, Queue};
use chorus_domain::time::UnixMs;

use crate::uid::HasUid;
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
        let mut queues = Vec::with_capacity(rows.len());
        for r in rows {
            let source = serde_json::from_str(&r.source).map_err(|_| corrupt("source", &r.source))?;
            let name = match r.name {
                Some(name) => Some(name),
                None => self.name_since(&source).await?,
            };
            queues.push(PastQueue {
                id: r.id,
                left_at: UnixMs(r.left_at),
                source,
                name,
                tracks: serde_json::from_str(&r.tracks).map_err(|_| corrupt("tracks", &r.tracks))?,
                at: usize::try_from(r.at).unwrap_or(0),
            });
        }
        Ok(queues)
    }

    /// The name of what `source` was merged into since.
    async fn name_since(&self, source: &ContextRef) -> Result<Option<String>> {
        let (sql, id) = match source {
            ContextRef::Album { id } => {
                ("SELECT text FROM release_alias WHERE release_id = ? AND is_primary = 1", self.id_since(*id).await?)
            }
            ContextRef::AlbumGroup { id } => (
                "SELECT n.text FROM release_group g JOIN release r ON r.release_group_id = g.id
                   JOIN release_alias n ON n.release_id = r.id AND n.is_primary = 1
                 WHERE g.id = ? ORDER BY r.id = g.default_release_id DESC, r.id LIMIT 1",
                self.id_since(*id).await?,
            ),
            ContextRef::Artist { id } => {
                ("SELECT text FROM artist_alias WHERE artist_id = ? AND is_primary = 1", self.id_since(*id).await?)
            }
            _ => return Ok(None),
        };
        let Some(id) = id else { return Ok(None) };
        Ok(sqlx::query_scalar(sql).bind(id).fetch_optional(self.reader()).await?)
    }

    async fn id_since<T: HasUid>(&self, uid: Uid<T>) -> Result<Option<i64>> {
        Ok(self.resolve_uid(uid).await?.id().map(Id::raw))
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

#[cfg(test)]
mod tests {
    use chorus_domain::queue::{QueueOp, QueueVersion};

    use super::*;
    use crate::queue::tests::two_tracks;
    use crate::testutil::{add_file, file, store};

    /// G-477: the queue another took the place of is kept with the song it was at; not one that lives on in the
    /// new one, nor a song alone. The same album's comes once.
    #[tokio::test]
    async fn a_queue_that_was_replaced_can_be_gone_back_to() {
        let (store, _dir) = store().await;
        let (user, a, b) = two_tracks(&store).await;
        let mut tx = store.write().await.unwrap();
        let mut version = 0;
        let mut edit = async |tx: &mut WriteTx, op| {
            tx.edit_queue(user, QueueVersion(version), op).await.unwrap().unwrap();
            version += 1;
        };
        let play = |source, tracks| QueueOp::PlayContext { source, tracks, start: Some(0), seed: 1 };
        let album: String = sqlx::query_scalar("SELECT uuid FROM release_group").fetch_one(tx.conn()).await.unwrap();
        let album = ContextRef::AlbumGroup { id: Uid::parse(&album).unwrap() };
        edit(&mut tx, play(album.clone(), vec![a, b])).await;
        edit(&mut tx, QueueOp::Replace { tracks: vec![b, a], start: 0 }).await;
        assert_eq!(store.past_queues(user).await.unwrap(), []);
        edit(&mut tx, play(album.clone(), vec![a, b])).await;
        let second = serde_json::from_str("5").unwrap();
        edit(&mut tx, QueueOp::Jump { entry: second }).await;
        edit(&mut tx, play(ContextRef::Tracks, vec![a])).await;
        edit(&mut tx, QueueOp::Clear).await;
        tx.commit().await.unwrap();

        let past = store.past_queues(user).await.unwrap();
        assert_eq!(past.len(), 1, "{past:?}");
        let q = &past[0];
        assert_eq!((&q.source, &q.tracks, q.at), (&album, &vec![a, b], 1));
        assert_eq!(q.name.as_deref(), Some("Untrue"));
        assert_eq!(store.past_queue(user, q.id).await.unwrap().as_ref(), Some(q));
        assert_eq!(store.past_queue(user, 99).await.unwrap(), None);

        // The album turned out to be another one: it goes by that one's name.
        let mut other = file("b/1.flac", "Raver", 1, chorus_domain::audio::Codec::Flac);
        other.tags.album = "Untrue (Deluxe)".into();
        add_file(&store, &other).await;
        let mut tx = store.write().await.unwrap();
        let groups: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM release_group ORDER BY id").fetch_all(tx.conn()).await.unwrap();
        let by_hand = crate::Decision::by_hand(&crate::Actor::User(user));
        tx.merge(crate::MergeKind::ReleaseGroup, groups[0], groups[1], &by_hand).await.unwrap();
        tx.commit().await.unwrap();
        let past = store.past_queues(user).await.unwrap();
        assert!(past[0].name.as_deref().is_some_and(|n| n.starts_with("Untrue")), "{past:?}");
    }
}
