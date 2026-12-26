//! Songs of one's own files that the server never heard of. They have ids already ([`OwnSong::track`]), so they play,
//! queue and are loved with no server; but it refuses a play, an edit of the queue or a love of a song it doesn't know,
//! and what it refuses is lost. So whatever sends one of these [`introduce`]s its songs first.

use chorus_domain::id::Uid;
use chorus_wire::own_songs::{MOST, OwnSong};
use chorus_wire::queue::{Edit, QueueDto};
use sqlx::Row as _;
use tracing::{debug, warn};

use crate::api::{Admission, Api, Failure, QueueEditError};
use crate::mirror::{Mirror, MirrorError};
use crate::player::{BoxFuture, QueueRemote};

/// These wait to be introduced. Those that do already stay as they are.
pub(super) async fn wait(mirror: &Mirror, songs: &[OwnSong]) -> Result<(), MirrorError> {
    let mut tx = mirror.write().await?;
    for s in songs {
        let song = serde_json::to_string(s).map_err(|e| MirrorError::Corrupt(e.to_string()))?;
        sqlx::query("INSERT OR IGNORE INTO own_song (track, recording, song) VALUES (?, ?, ?)")
            .bind(s.track().to_string())
            .bind(s.recording().to_string())
            .bind(song)
            .execute(tx.conn())
            .await?;
    }
    tx.commit().await
}

/// The server has a track for each of these.
pub(super) async fn known(mirror: &Mirror, songs: &[OwnSong]) -> Result<(), MirrorError> {
    let mut tx = mirror.write().await?;
    for s in songs {
        sqlx::query("DELETE FROM own_song WHERE track = ?").bind(s.track().to_string()).execute(tx.conn()).await?;
    }
    tx.commit().await
}

/// Those of `ids` (tracks or recordings) that still wait.
async fn waiting(mirror: &Mirror, ids: &[String]) -> Result<Vec<OwnSong>, MirrorError> {
    let ids = serde_json::to_string(ids).map_err(|e| MirrorError::Corrupt(e.to_string()))?;
    let rows = sqlx::query(
        "SELECT song FROM own_song WHERE track IN (SELECT value FROM json_each(?1))
         UNION SELECT song FROM own_song WHERE recording IN (SELECT value FROM json_each(?1))",
    )
    .bind(ids)
    .fetch_all(mirror.pool())
    .await?;
    // One that can't be read is asked for again when its folder is read.
    Ok(rows.iter().filter_map(|r| serde_json::from_str(r.try_get(0).ok()?).ok()).collect())
}

/// Tell the server of the songs among `ids` it doesn't know.
///
/// # Errors
/// It can't be asked now: what names these songs waits too. A server that has no such question, or that fails at it, is
/// no reason to hold anything back.
pub(crate) async fn introduce<T>(
    api: &Api,
    mirror: &Mirror,
    ids: impl IntoIterator<Item = Uid<T>>,
) -> Result<(), Failure> {
    let ids: Vec<String> = ids.into_iter().map(|id| id.to_string()).collect();
    let songs = waiting(mirror, &ids).await.unwrap_or_else(|e| {
        warn!(error = %e, "own files: what the server doesn't know can't be read");
        Vec::new()
    });
    for some in songs.chunks(MOST) {
        match api.own_songs(some.to_vec()).await {
            Ok(_) => {
                if let Err(e) = known(mirror, some).await {
                    debug!(error = %e, "own files: they are named to the server once more next time");
                }
            }
            Err(e) if e.admission() == Admission::Refused || e.is_its_fault() => {
                warn!(error = %e, "own files: the server takes no songs of one's own");
                return Ok(());
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// The server's queue, told of one's own songs before they stand in it.
#[derive(Debug, Clone)]
pub(crate) struct Introducing {
    pub api: Api,
    pub mirror: Mirror,
}

impl QueueRemote for Introducing {
    fn edit(&self, edit: Edit) -> BoxFuture<'static, Result<QueueDto, QueueEditError>> {
        let Self { api, mirror } = self.clone();
        Box::pin(async move {
            introduce(&api, &mirror, edit.op.tracks().iter().copied()).await?;
            api.send_edit(&edit).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_song_waits_until_the_server_knows_it() {
        let dir = tempfile::tempdir().unwrap();
        let mirror = Mirror::open(&dir.path().join("m.db"), "http://s", "ana").await.unwrap();
        let song = |title: &str| OwnSong { title: title.into(), artist: "Ana".into(), ..OwnSong::default() };
        let (harbour, noon) = (song("Harbour"), song("Noon"));
        for _ in 0..2 {
            wait(&mirror, &[harbour.clone(), noon.clone()]).await.unwrap();
        }
        let by_track = [harbour.track().to_string()];
        assert_eq!(waiting(&mirror, &by_track).await.unwrap(), std::slice::from_ref(&harbour));
        assert_eq!(waiting(&mirror, &[noon.recording().to_string()]).await.unwrap(), [noon]);

        // With no server, what names it can't be sent; what names others can.
        let api = Api::new("http://127.0.0.1:9", "chk_x".into()).unwrap();
        assert!(introduce(&api, &mirror, [harbour.track()]).await.is_err());
        introduce(&api, &mirror, [song("Elsewhere").track()]).await.unwrap();
        known(&mirror, &[harbour]).await.unwrap();
        assert_eq!(waiting(&mirror, &by_track).await.unwrap(), [] as [OwnSong; 0]);
    }
}
