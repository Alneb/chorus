//! The write outbox (docs/design/MIRROR.md §Writes; owner, session 007: only the safe writes
//! queue offline). An [`Op`] is applied to the mirror's documents in the same transaction that
//! queues it, so the UI shows the change at once; [`Writes::flush`] sends the queue in order;
//! after each sync the ops still waiting are applied again on top of what the server sent
//! ([`reapply`]), so a refetch never hides the user's own unsent change. Once sent, the next
//! sync's refetch replaces the local guess with the server's truth.
//!
//! Every op is idempotent on the server (a feeling, a star, a rating or an exclusion is *set*;
//! playlists and their entries carry client-chosen ids, removing a gone entry is a no-op, and a
//! move or a rename says where things end up), so resending after a lost answer is harmless.
//! Member changes and deletes are not ops: they stay online-only, because a late replay could undo
//! someone else's change. Only its owner renames a playlist, so a late rename undoes nobody else's.

use chorus_domain::id::{ArtistUid, PlaylistEntryUid, PlaylistUid, RecordingUid, ReleaseGroupUid, Uid};
use chorus_domain::like::Feeling;
use chorus_domain::rating::{ExclusionScope, Stars};
use chorus_domain::time::UnixMs;
use chorus_wire::catalog::RecordingPage;
use chorus_wire::likes::LikeDto;
use chorus_wire::per_user::{ExclusionDto, RatingDto, StarDto, TargetRef};
use chorus_wire::playlists::PlaylistPatch;
use chorus_wire::song::SongIs;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use tracing::{info, warn};

mod asked;
mod playlists;

use crate::api::{Admission, Api, Failure, MarkOn, StarOn};
use crate::mirror::{Doc, DocKey, Mirror, MirrorError, MirrorTx};

/// What a star can be on, by public id (songs are liked, not starred).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum StarTarget {
    ReleaseGroup(ReleaseGroupUid),
    Artist(ArtistUid),
}

impl StarTarget {
    fn target(self) -> TargetRef {
        match self {
            Self::ReleaseGroup(g) => TargetRef::ReleaseGroup(g),
            Self::Artist(a) => TargetRef::Artist(a),
        }
    }
}

/// One safe write.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// Love or hate a recording, or (`None`) clear the feeling.
    Like {
        recording: RecordingUid,
        feeling: Option<Feeling>,
    },
    Star {
        target: StarTarget,
        on: bool,
    },
    /// `None` clears the rating.
    Rate {
        target: TargetRef,
        stars: Option<Stars>,
    },
    Exclude {
        target: TargetRef,
        scope: ExclusionScope,
        on: bool,
    },
    /// Add recordings at the end of a playlist; `ids` are the new entries' ids, one each.
    AddEntries {
        playlist: PlaylistUid,
        recordings: Vec<RecordingUid>,
        ids: Vec<PlaylistEntryUid>,
    },
    RemoveEntries {
        playlist: PlaylistUid,
        entries: Vec<PlaylistEntryUid>,
    },
    /// A new, empty playlist at the top, `playlist` being the id it gets.
    CreatePlaylist {
        playlist: PlaylistUid,
        name: String,
    },
    RenamePlaylist {
        playlist: PlaylistUid,
        name: String,
    },
    /// Put entries, in this order, just before `before` (`None`: at the end).
    MoveEntries {
        playlist: PlaylistUid,
        entries: Vec<PlaylistEntryUid>,
        before: Option<PlaylistEntryUid>,
    },
}

/// A playlist's name as the server takes it, or why it won't.
pub fn playlist_name(name: &str) -> Result<String, &'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A playlist needs a name.");
    }
    if name.contains('/') {
        return Err("A playlist's name can't hold a \"/\".");
    }
    Ok(name.to_owned())
}

impl Op {
    /// Make a playlist, choosing its id here.
    pub fn create_playlist(name: String) -> (PlaylistUid, Self) {
        let playlist = Uid::from_uuid(uuid::Uuid::now_v7());
        (playlist, Self::CreatePlaylist { playlist, name })
    }

    /// The documents it changes in the mirror.
    fn changes(&self) -> Vec<DocKey> {
        match self {
            Self::Like { .. } => vec![DocKey::Likes],
            Self::Star { .. } => vec![DocKey::Stars],
            Self::Rate { .. } => vec![DocKey::Ratings],
            Self::Exclude { .. } => vec![DocKey::Exclusions],
            Self::AddEntries { playlist, .. }
            | Self::RemoveEntries { playlist, .. }
            | Self::CreatePlaylist { playlist, .. }
            | Self::RenamePlaylist { playlist, .. }
            | Self::MoveEntries { playlist, .. } => vec![DocKey::Playlist(*playlist), DocKey::Playlists],
        }
    }

    /// Add recordings to a playlist, choosing the new entries' ids here.
    pub fn add_entries(playlist: PlaylistUid, recordings: Vec<RecordingUid>) -> Self {
        let ids = recordings.iter().map(|_| Uid::from_uuid(uuid::Uuid::now_v7())).collect();
        Self::AddEntries { playlist, recordings, ids }
    }

    /// Send it to the server.
    async fn send(&self, api: &Api) -> Result<(), Failure> {
        match self {
            Self::Like { recording, feeling } => api.set_like(*recording, *feeling).await.map(drop),
            Self::Star { target, on } => {
                let s = match *target {
                    StarTarget::ReleaseGroup(g) => StarOn::ReleaseGroup(g),
                    StarTarget::Artist(a) => StarOn::Artist(a),
                };
                api.set_star(s, *on).await.map(drop)
            }
            Self::Rate { target, stars } => api.set_rating(mark(*target), *stars).await.map(drop),
            Self::Exclude { target, scope, on } => api.set_exclusion(mark(*target), *scope, *on).await.map(drop),
            Self::AddEntries { playlist, recordings, ids } => {
                api.add_entries_as(*playlist, recordings.clone(), None, ids.clone()).await.map(drop)
            }
            Self::RemoveEntries { playlist, entries } => api.remove_entries(*playlist, entries.clone()).await.map(drop),
            Self::CreatePlaylist { playlist, name } => api.create_playlist_as(name, *playlist).await.map(drop),
            Self::RenamePlaylist { playlist, name } => {
                let patch = PlaylistPatch { name: Some(name.clone()), ..PlaylistPatch::default() };
                api.patch_playlist(*playlist, &patch).await.map(drop)
            }
            Self::MoveEntries { playlist, entries, before } => {
                let Some((first, others)) = entries.split_first() else { return Ok(()) };
                api.move_entries(*playlist, *first, others.to_vec(), *before).await.map(drop)
            }
        }
    }
}

fn mark(t: TargetRef) -> MarkOn {
    match t {
        TargetRef::Recording(r) => MarkOn::Recording(r),
        TargetRef::ReleaseGroup(g) => MarkOn::ReleaseGroup(g),
        TargetRef::Artist(a) => MarkOn::Artist(a),
    }
}

/// The wall clock as Unix ms (a write's time; "added lately" in `arrange`).
pub fn now() -> UnixMs {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    UnixMs(i64::try_from(ms).unwrap_or(i64::MAX))
}

/// The credit of a recording as it reads ("A feat. B").
fn credit_text(p: &RecordingPage) -> String {
    p.credit.iter().flat_map(|c| [c.credited_as.as_str(), c.join.as_str()]).collect()
}

/// Apply `op` to the mirrored documents (a document the mirror lacks is left alone: the
/// server's answer after the flush fills it). Idempotent: applying twice changes nothing more.
async fn apply(tx: &mut MirrorTx, op: &Op, at: UnixMs) -> Result<(), MirrorError> {
    match op {
        Op::Like { recording, feeling } => {
            let Some(mut likes) = tx.get::<Vec<LikeDto>>(DocKey::Likes).await? else { return Ok(()) };
            likes.retain(|l| l.recording != Some(*recording));
            if let Some(feeling) = feeling {
                let page = tx.get::<RecordingPage>(DocKey::Recording(*recording)).await?;
                likes.insert(
                    0,
                    LikeDto {
                        feeling: *feeling,
                        recording: Some(*recording),
                        artist: page.as_ref().map(credit_text),
                        title: page.as_ref().map(|p| p.title.clone()),
                        release: page.as_ref().and_then(|p| p.appearances.first()).map(|a| a.edition_title.clone()),
                        recording_mbid: page.as_ref().and_then(|p| p.mbid.clone()),
                        updated_at: at,
                        // The mirror holds no track for it until the next sync brings the server's.
                        song: SongIs::Silent { recording: *recording },
                    },
                );
            }
            tx.put(&Doc::Likes(likes)).await
        }
        Op::Star { target, on } => {
            let Some(mut stars) = tx.get::<Vec<StarDto>>(DocKey::Stars).await? else { return Ok(()) };
            let t = target.target();
            let had = stars.iter().position(|s| s.target == t);
            match (had, on) {
                (None, true) => stars.insert(0, StarDto { target: t, starred_at: at }),
                (Some(i), false) => {
                    stars.remove(i);
                }
                _ => return Ok(()),
            }
            tx.put(&Doc::Stars(stars)).await
        }
        Op::Rate { target, stars } => {
            let Some(mut ratings) = tx.get::<Vec<RatingDto>>(DocKey::Ratings).await? else { return Ok(()) };
            ratings.retain(|r| r.target != *target);
            if let Some(s) = stars {
                // Last set now, so last in the list, as the server orders it.
                ratings.push(RatingDto { target: *target, stars: *s, rated_at: at });
            }
            tx.put(&Doc::Ratings(ratings)).await
        }
        Op::Exclude { target, scope, on } => {
            let Some(mut ex) = tx.get::<Vec<ExclusionDto>>(DocKey::Exclusions).await? else { return Ok(()) };
            ex.retain(|e| !(e.target == *target && e.scope == *scope));
            if *on {
                ex.push(ExclusionDto { scope: *scope, target: *target });
            }
            tx.put(&Doc::Exclusions(ex)).await
        }
        Op::AddEntries { .. }
        | Op::RemoveEntries { .. }
        | Op::CreatePlaylist { .. }
        | Op::RenamePlaylist { .. }
        | Op::MoveEntries { .. } => playlists::apply(tx, op, at).await,
    }
}

/// The ops still waiting, oldest first, applied again (after a sync wrote the server's answers).
pub async fn reapply(tx: &mut MirrorTx) -> Result<(), MirrorError> {
    for (_, op, at) in tx.pending_ops().await? {
        apply(tx, &op, at).await?;
    }
    Ok(())
}

/// A queued op.
#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    pub seq: i64,
    pub op: Op,
    pub created_at: UnixMs,
}

/// A refused op, kept with the server's reason.
#[derive(Debug, Clone, PartialEq)]
pub struct Refused {
    pub pending: Pending,
    pub reason: String,
    pub refused_at: UnixMs,
}

/// What one [`Writes::flush`] did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FlushReport {
    pub sent: u32,
    pub refused: u32,
    /// What the refused ones had changed in the mirror, to be read from the server again.
    pub undo: Vec<DocKey>,
    /// Ops still waiting (the server was unreachable, or credentials need renewing).
    pub left: u32,
    /// Why the flush stopped early, if it did.
    pub stopped: Option<Admission>,
}

/// The outbox of one mirror.
#[derive(Debug, Clone)]
pub struct Writes {
    mirror: Mirror,
}

impl Writes {
    pub fn new(mirror: Mirror) -> Self {
        Self { mirror }
    }

    /// Queue `op` and apply it to the mirror, in one transaction.
    pub async fn queue(&self, op: Op) -> Result<i64, MirrorError> {
        let at = now();
        let mut tx = self.mirror.write().await?;
        let seq = tx.push_op(&op, at).await?;
        apply(&mut tx, &op, at).await?;
        tx.commit().await?;
        Ok(seq)
    }

    pub async fn pending(&self) -> Result<Vec<Pending>, MirrorError> {
        let mut tx = self.mirror.write().await?;
        let ops = tx.pending_ops().await?;
        tx.commit().await?;
        Ok(ops.into_iter().map(|(seq, op, created_at)| Pending { seq, op, created_at }).collect())
    }

    pub async fn refused(&self) -> Result<Vec<Refused>, MirrorError> {
        let rows = sqlx::query("SELECT seq, op, created_at, reason, refused_at FROM write_outbox_refused ORDER BY seq")
            .fetch_all(self.mirror.pool())
            .await?;
        rows.iter()
            .map(|r| {
                Ok(Refused {
                    pending: Pending {
                        seq: r.try_get(0)?,
                        op: op_of(r.try_get(1)?)?,
                        created_at: UnixMs(r.try_get(2)?),
                    },
                    reason: r.try_get(3)?,
                    refused_at: UnixMs(r.try_get(4)?),
                })
            })
            .collect()
    }

    /// Send the queue in order. Each op leaves the queue once the server took it; a refused one
    /// is set aside with the reason; an unreachable server or a credentials problem stops the
    /// flush with the rest kept. Sync afterwards to read the server's truth.
    pub async fn flush(&self, api: &Api) -> Result<FlushReport, MirrorError> {
        let mut report = FlushReport::default();
        let pending = self.pending().await?;
        let total = u32::try_from(pending.len()).unwrap_or(u32::MAX);
        for p in pending {
            match p.op.send(api).await {
                Ok(()) => {
                    sqlx::query("DELETE FROM write_outbox WHERE seq = ?")
                        .bind(p.seq)
                        .execute(&*self.mirror.writing().await)
                        .await?;
                    report.sent += 1;
                }
                Err(e) => match refusal(&p.op, &e) {
                    Admission::Refused => {
                        report.undo.extend(p.op.changes());
                        warn!(seq = p.seq, error = %e, "write outbox: the server refused an op; set aside");
                        let turn = self.mirror.writing().await;
                        let mut tx = turn.begin().await?;
                        sqlx::query(
                            "INSERT INTO write_outbox_refused (seq, op, created_at, reason, refused_at)
                             SELECT seq, op, created_at, ?, ? FROM write_outbox WHERE seq = ?",
                        )
                        .bind(e.to_string())
                        .bind(now().0)
                        .bind(p.seq)
                        .execute(&mut *tx)
                        .await?;
                        sqlx::query("DELETE FROM write_outbox WHERE seq = ?").bind(p.seq).execute(&mut *tx).await?;
                        tx.commit().await?;
                        report.refused += 1;
                    }
                    stop @ (Admission::Retry | Admission::HoldForCredentials) => {
                        info!(seq = p.seq, error = %e, "write outbox: stopped; the rest waits");
                        report.stopped = Some(stop);
                        break;
                    }
                },
            }
        }
        report.left = total - report.sent - report.refused;
        Ok(report)
    }
}

/// What to do about an op the server didn't take. A playlist the person may no longer change is a
/// refusal like any other: waiting for a better credential would hold up everything behind it.
fn refusal(op: &Op, e: &Failure) -> Admission {
    if e.is_not_theirs() && op.changes().contains(&DocKey::Playlists) { Admission::Refused } else { e.admission() }
}

pub(crate) fn op_of(json: &str) -> Result<Op, MirrorError> {
    serde_json::from_str(json).map_err(|e| MirrorError::Corrupt(format!("write op: {e}")))
}

impl MirrorTx {
    async fn push_op(&mut self, op: &Op, at: UnixMs) -> Result<i64, MirrorError> {
        let json = serde_json::to_string(op).map_err(|e| MirrorError::Corrupt(format!("write op: {e}")))?;
        let seq: i64 = sqlx::query_scalar("INSERT INTO write_outbox (op, created_at) VALUES (?, ?) RETURNING seq")
            .bind(json)
            .bind(at.0)
            .fetch_one(self.conn())
            .await?;
        Ok(seq)
    }

    async fn pending_ops(&mut self) -> Result<Vec<(i64, Op, UnixMs)>, MirrorError> {
        let rows =
            sqlx::query("SELECT seq, op, created_at FROM write_outbox ORDER BY seq").fetch_all(self.conn()).await?;
        rows.iter().map(|r| Ok((r.try_get(0)?, op_of(r.try_get(1)?)?, UnixMs(r.try_get(2)?)))).collect()
    }
}
