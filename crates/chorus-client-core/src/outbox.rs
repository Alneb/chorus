//! The play-event outbox (docs/design/CLIENT-CORE.md §Outbox): raw play events are written to
//! the mirror database first, then sent to `POST /api/plays` in batches, and deleted only once
//! the server accepted them. tuna posted scrobbles fire-and-forget and lost every offline play;
//! here a week offline, a crash or a dead server loses nothing.
//!
//! Resending is harmless (the server keys events by `(play, seq)`). One play the server refuses
//! (400/409) must not block every later play, so a refused batch is retried play by play and only
//! the plays still refused are set aside in `play_outbox_refused`, with the server's reason.

use std::time::Duration;

use chorus_domain::id::{TrackUid, Uid};
use chorus_domain::listen::{EventSeq, PlayEventKind, PlayId};
use chorus_domain::time::UnixMs;
use chorus_wire::plays::PlayEventIn;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use thiserror::Error;
use tokio::sync::Notify;
use tracing::{info, warn};

use crate::api::{Admission, Api, Failure};
use crate::mirror::{Mirror, MirrorError};
use crate::own_files::strangers::introduce;

/// Events per request (the server takes up to 10,000, and 1,000 per play).
pub const BATCH: u32 = 500;
/// So many plays the server fails at (500), one after the other: it is the server, not the plays.
const FAILS_IN_A_ROW: usize = 3;

/// One raw play event, as the player produced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayEventRecord {
    pub play: PlayId,
    pub track: TrackUid,
    pub seq: EventSeq,
    /// Wall-clock time, by the player's per-play clock.
    pub at: UnixMs,
    pub kind: PlayEventKind,
}

#[derive(Debug, Error)]
pub enum OutboxError {
    #[error(transparent)]
    Mirror(#[from] MirrorError),
    #[error("a stored play event is unreadable: {0}")]
    Corrupt(String),
}

impl From<sqlx::Error> for OutboxError {
    fn from(e: sqlx::Error) -> Self {
        Self::Mirror(MirrorError::Db(e))
    }
}

/// How a flush ended.
#[derive(Debug)]
pub enum Flushed {
    /// Nothing left to send.
    Done { sent: u64, refused: u64 },
    /// Stopped early; the rest waits (the failure says whether to retry or to log in again).
    Stopped { sent: u64, refused: u64, failure: Failure },
}

/// What a flush did so far.
#[derive(Debug, Default)]
struct Tally {
    sent: u64,
    refused: u64,
    /// The plays the server fails at: left for the next flush.
    failing: Vec<String>,
    /// The last failure that leaves something waiting.
    failure: Option<Failure>,
}

impl Tally {
    fn ended(self) -> Flushed {
        let Self { sent, refused, failure, .. } = self;
        match failure {
            None => Flushed::Done { sent, refused },
            Some(failure) => Flushed::Stopped { sent, refused, failure },
        }
    }
}

/// The outbox over a mirror database.
#[derive(Debug, Clone)]
pub struct Outbox {
    mirror: Mirror,
    wake: std::sync::Arc<Notify>,
}

impl Outbox {
    pub fn new(mirror: Mirror) -> Self {
        Self { mirror, wake: std::sync::Arc::new(Notify::new()) }
    }

    /// Store an event (durably, before anything else happens with it) and wake the flusher.
    pub async fn push(&self, e: &PlayEventRecord) -> Result<(), OutboxError> {
        let event = serde_json::to_string(&e.kind).map_err(|err| OutboxError::Corrupt(err.to_string()))?;
        sqlx::query("INSERT OR IGNORE INTO play_outbox (play, seq, track, at, event) VALUES (?, ?, ?, ?, ?)")
            .bind(e.play.uuid().to_string())
            .bind(e.seq.0)
            .bind(e.track.to_string())
            .bind(e.at.0)
            .bind(event)
            .execute(&*self.mirror.writing().await)
            .await?;
        self.wake.notify_one();
        Ok(())
    }

    /// The server is back: send what waits now, not when the pause is over.
    pub fn send_now(&self) {
        self.wake.notify_one();
    }

    /// Events waiting to be sent.
    pub async fn pending(&self) -> Result<u64, OutboxError> {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM play_outbox").fetch_one(self.mirror.pool()).await?;
        Ok(u64::try_from(n).unwrap_or(0))
    }

    /// Plays the server refused, with its reason (one row per play).
    pub async fn refused(&self) -> Result<Vec<(String, String)>, OutboxError> {
        let rows = sqlx::query("SELECT play, min(reason) FROM play_outbox_refused GROUP BY play ORDER BY play")
            .fetch_all(self.mirror.pool())
            .await?;
        rows.iter().map(|r| Ok((r.try_get(0)?, r.try_get(1)?))).collect()
    }

    /// The oldest unsent events (a "waiting to be sent" view; tests).
    pub async fn peek(&self, limit: u32) -> Result<Vec<PlayEventIn>, OutboxError> {
        self.oldest(limit, None).await
    }

    async fn oldest(&self, limit: u32, play: Option<&str>) -> Result<Vec<PlayEventIn>, OutboxError> {
        let rows = match play {
            None => {
                sqlx::query("SELECT play, seq, track, at, event FROM play_outbox ORDER BY rowid LIMIT ?").bind(limit)
            }
            Some(p) => {
                sqlx::query("SELECT play, seq, track, at, event FROM play_outbox WHERE play = ? ORDER BY seq LIMIT ?")
                    .bind(p)
                    .bind(limit)
            }
        }
        .fetch_all(self.mirror.pool())
        .await?;
        rows.iter().map(event_of).collect()
    }

    /// The next batch, without the events of `failing` plays.
    async fn oldest_but(&self, failing: &[String]) -> Result<Vec<PlayEventIn>, OutboxError> {
        if failing.is_empty() {
            return self.oldest(BATCH, None).await;
        }
        let but = serde_json::to_string(failing).map_err(|e| OutboxError::Corrupt(e.to_string()))?;
        sqlx::query(
            "SELECT play, seq, track, at, event FROM play_outbox
             WHERE play NOT IN (SELECT value FROM json_each(?)) ORDER BY rowid LIMIT ?",
        )
        .bind(but)
        .bind(BATCH)
        .fetch_all(self.mirror.pool())
        .await?
        .iter()
        .map(event_of)
        .collect()
    }

    /// The first play waiting that this version can't read (a newer one wrote it), and why.
    async fn unreadable(&self) -> Result<Option<(String, String)>, OutboxError> {
        let rows = sqlx::query("SELECT play, seq, track, at, event FROM play_outbox ORDER BY rowid")
            .fetch_all(self.mirror.pool())
            .await?;
        for r in &rows {
            if let Err(OutboxError::Corrupt(why)) = event_of(r) {
                return Ok(Some((r.try_get(0)?, why)));
            }
        }
        Ok(None)
    }

    async fn delete(&self, sent: &[PlayEventIn]) -> Result<(), OutboxError> {
        let turn = self.mirror.writing().await;
        let mut tx = turn.begin().await?;
        for e in sent {
            sqlx::query("DELETE FROM play_outbox WHERE play = ? AND seq = ?")
                .bind(&e.play)
                .bind(e.seq)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Move every pending event of `play` aside, with the server's reason.
    async fn set_aside(&self, play: &str, reason: &str) -> Result<u64, OutboxError> {
        let now = crate::writes::now().0;
        let turn = self.mirror.writing().await;
        let mut tx = turn.begin().await?;
        sqlx::query(
            "INSERT OR REPLACE INTO play_outbox_refused (play, seq, track, at, event, reason, refused_at)
             SELECT play, seq, track, at, event, ?, ? FROM play_outbox WHERE play = ?",
        )
        .bind(reason)
        .bind(now)
        .bind(play)
        .execute(&mut *tx)
        .await?;
        let n =
            sqlx::query("DELETE FROM play_outbox WHERE play = ?").bind(play).execute(&mut *tx).await?.rows_affected();
        tx.commit().await?;
        Ok(n)
    }

    /// Send everything pending, oldest first, until done or a failure that isn't the events'
    /// fault (unreachable, or credentials). Refused plays are set aside (see the module docs); one the
    /// server fails at (500) waits for the next flush, and the plays after it go on.
    pub async fn flush(&self, api: &Api) -> Result<Flushed, OutboxError> {
        let mut done = Tally::default();
        loop {
            let batch = match self.oldest_but(&done.failing).await {
                Err(OutboxError::Corrupt(why)) => {
                    // One row nobody can read would hold every later play for ever.
                    let Some((play, why)) = self.unreadable().await? else { return Err(OutboxError::Corrupt(why)) };
                    warn!(play, why, "outbox: a play this version can't read; set aside");
                    done.refused += self.set_aside(&play, &why).await?;
                    continue;
                }
                read => read?,
            };
            if batch.is_empty() {
                return Ok(done.ended());
            }
            if let Err(f) = introduce(api, &self.mirror, batch.iter().map(|e| e.track)).await {
                done.failure = Some(f);
                return Ok(done.ended());
            }
            match api.post_plays(&batch).await {
                Ok(_) | Err(Failure::Unknown(_)) => {
                    self.delete(&batch).await?;
                    done.sent += batch.len() as u64;
                }
                Err(f) if f.is_its_fault() || f.admission() == Admission::Refused => {
                    if self.one_by_one(api, &batch, &mut done).await? {
                        return Ok(done.ended());
                    }
                }
                Err(f) => {
                    done.failure = Some(f);
                    return Ok(done.ended());
                }
            }
        }
    }

    /// Something in `batch` isn't taken: send its plays one at a time, to find which. `true`: stop here.
    async fn one_by_one(&self, api: &Api, batch: &[PlayEventIn], done: &mut Tally) -> Result<bool, OutboxError> {
        let mut in_a_row = 0;
        let mut plays: Vec<&str> = Vec::new();
        for e in batch {
            if !plays.contains(&e.play.as_str()) {
                plays.push(&e.play);
            }
        }
        for play in plays {
            let events = self.oldest(u32::MAX, Some(play)).await?;
            match api.post_plays(&events).await {
                // Taken, though the answer says something new: as for the whole batch.
                Ok(_) | Err(Failure::Unknown(_)) => {
                    self.delete(&events).await?;
                    done.sent += events.len() as u64;
                    in_a_row = 0;
                }
                Err(f) if f.admission() == Admission::Refused => {
                    warn!(play, reason = %f, "outbox: the server refused a play; set aside");
                    done.refused += self.set_aside(play, &f.to_string()).await?;
                    in_a_row = 0;
                }
                Err(f) => {
                    let its_fault = f.is_its_fault();
                    done.failure = Some(f);
                    in_a_row += 1;
                    if !its_fault || in_a_row >= FAILS_IN_A_ROW {
                        return Ok(true);
                    }
                    info!(play, "outbox: the server fails at this play; it waits");
                    done.failing.push(play.to_owned());
                }
            }
        }
        Ok(false)
    }

    /// Flush in the background: on start, whenever an event is pushed, and after failures with
    /// a backoff (1 s doubling to 5 min). Holds (credentials) wait for the next push. It lives as
    /// long as the client; abort the returned handle to stop it.
    pub fn spawn_flusher(&self, api: Api) -> tokio::task::JoinHandle<()> {
        let outbox = self.clone();
        tokio::spawn(async move {
            let mut backoff = Duration::from_secs(1);
            loop {
                match outbox.flush(&api).await {
                    Ok(Flushed::Done { sent, refused }) => {
                        if sent + refused > 0 {
                            info!(sent, refused, "outbox: flushed");
                        }
                        backoff = Duration::from_secs(1);
                        outbox.wake.notified().await;
                    }
                    Ok(Flushed::Stopped { failure, .. }) if failure.admission() == Admission::HoldForCredentials => {
                        warn!(%failure, "outbox: holding play events until this device logs in again");
                        outbox.wake.notified().await;
                    }
                    Ok(Flushed::Stopped { failure, .. }) => {
                        warn!(%failure, retry_in = ?backoff, "outbox: will retry");
                        tokio::select! {
                            () = tokio::time::sleep(backoff) => {}
                            () = outbox.wake.notified() => {}
                        }
                        backoff = (backoff * 2).min(Duration::from_secs(300));
                    }
                    Err(e) => {
                        warn!(error = %e, retry_in = ?backoff, "outbox: local database error");
                        tokio::time::sleep(backoff).await;
                        backoff = (backoff * 2).min(Duration::from_secs(300));
                    }
                }
            }
        })
    }
}

/// A row of `play, seq, track, at, event`.
fn event_of(r: &SqliteRow) -> Result<PlayEventIn, OutboxError> {
    let (track, event): (String, String) = (r.try_get(2)?, r.try_get(4)?);
    Ok(PlayEventIn {
        play: r.try_get(0)?,
        seq: r.try_get(1)?,
        track: Uid::parse(&track).map_err(|_| OutboxError::Corrupt(format!("track {track:?}")))?,
        at: UnixMs(r.try_get(3)?),
        event: serde_json::from_str(&event).map_err(|e| OutboxError::Corrupt(format!("{event}: {e}")))?,
    })
}
