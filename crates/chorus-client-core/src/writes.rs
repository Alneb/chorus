//! The write outbox (docs/design/MIRROR.md §Writes; owner, session 007: only the safe writes
//! queue offline). An [`Op`] is applied to the mirror's documents in the same transaction that
//! queues it, so the UI shows the change at once; [`Writes::flush`] sends the queue in order;
//! after each sync the ops still waiting are applied again on top of what the server sent
//! ([`reapply`]), so a refetch never hides the user's own unsent change. Once sent, the next
//! sync's refetch replaces the local guess with the server's truth.
//!
//! Every op is idempotent on the server (a feeling, a star, a rating or an exclusion is *set*;
//! playlists and their entries carry client-chosen ids, removing a gone entry is a no-op, and a
//! move or a rename says where things end up). And each carries an id of its own, by which the server
//! knows one sent again after a lost answer and doesn't do it twice: what another device said in between stays.
//! Member changes and deletes are not ops: they stay online-only, because a late replay could undo
//! someone else's change. Only its owner renames a playlist, so a late rename undoes nobody else's.

use std::sync::Arc;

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
use sqlx::sqlite::SqliteRow;
use tracing::{info, warn};

mod asked;
mod playlists;
mod sent;

pub(crate) use sent::{Act, Mark, Sent};

use crate::api::{Admission, Api, Failure, MarkOn, StarOn};
use crate::mirror::{Doc, DocKey, Mirror, MirrorError, MirrorTx};
use crate::own_files::strangers::introduce;
use crate::sync::SyncError;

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
    /// Pin a playlist to the top of the person's own lists, or take the pin off.
    PinPlaylist {
        playlist: PlaylistUid,
        on: bool,
    },
    /// Put entries, in this order, just before `before` (`None`: at the end).
    MoveEntries {
        playlist: PlaylistUid,
        entries: Vec<PlaylistEntryUid>,
        before: Option<PlaylistEntryUid>,
    },
}

/// See [`Op::subject`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Subject {
    Like(RecordingUid),
    Star(StarTarget),
    Rating(TargetRef),
    Exclusion(TargetRef),
    Playlist(PlaylistUid),
}

/// Writes in a row that the server fails at (500) before it counts as broken for all of them.
const FAILS_IN_A_ROW: usize = 3;
/// One the server failed at this often, over at least this long, is set aside like a refused one.
const FAILS_BEFORE_ASIDE: i64 = 5;
const FAILS_FOR_MS: i64 = 24 * 60 * 60 * 1000;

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
    /// What it is, for a sentence.
    const fn name(&self) -> &'static str {
        match self {
            Self::Like { .. } => "a mark on a song",
            Self::Star { .. } => "a star",
            Self::Rate { .. } => "a rating",
            Self::Exclude { .. } => "what you never want to hear",
            Self::AddEntries { .. }
            | Self::RemoveEntries { .. }
            | Self::CreatePlaylist { .. }
            | Self::RenamePlaylist { .. }
            | Self::PinPlaylist { .. }
            | Self::MoveEntries { .. } => "a change of a playlist",
        }
    }

    /// Make a playlist, choosing its id here.
    pub fn create_playlist(name: String) -> (PlaylistUid, Self) {
        let playlist = Uid::from_uuid(uuid::Uuid::now_v7());
        (playlist, Self::CreatePlaylist { playlist, name })
    }

    /// What it is about: writes about one thing go in their order, those about others don't wait for them.
    fn subject(&self) -> Subject {
        match self {
            Self::Like { recording, .. } => Subject::Like(*recording),
            Self::Star { target, .. } => Subject::Star(*target),
            Self::Rate { target, .. } => Subject::Rating(*target),
            Self::Exclude { target, .. } => Subject::Exclusion(*target),
            Self::AddEntries { playlist, .. }
            | Self::RemoveEntries { playlist, .. }
            | Self::CreatePlaylist { playlist, .. }
            | Self::RenamePlaylist { playlist, .. }
            | Self::PinPlaylist { playlist, .. }
            | Self::MoveEntries { playlist, .. } => Subject::Playlist(*playlist),
        }
    }

    /// The songs it names.
    fn recordings(&self) -> Vec<RecordingUid> {
        match self {
            Self::Like { recording, .. } => vec![*recording],
            Self::Rate { target: TargetRef::Recording(r), .. }
            | Self::Exclude { target: TargetRef::Recording(r), .. } => {
                vec![*r]
            }
            Self::AddEntries { recordings, .. } => recordings.clone(),
            _ => Vec::new(),
        }
    }

    /// The documents it changes in the mirror.
    pub(crate) fn changes(&self) -> Vec<DocKey> {
        match self.subject() {
            Subject::Like(_) => vec![DocKey::Likes],
            Subject::Star(_) => vec![DocKey::Stars],
            Subject::Rating(TargetRef::Recording(_)) => vec![DocKey::Ratings, DocKey::Likes],
            Subject::Rating(_) => vec![DocKey::Ratings],
            Subject::Exclusion(_) => vec![DocKey::Exclusions],
            Subject::Playlist(playlist) => vec![DocKey::Playlist(playlist), DocKey::Playlists],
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
            Self::PinPlaylist { playlist, on } => {
                let patch = PlaylistPatch { pinned: Some(*on), ..PlaylistPatch::default() };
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
    UnixMs::from(std::time::SystemTime::now())
}

/// The credit of a recording as it reads ("A feat. B").
fn credit_text(p: &RecordingPage) -> String {
    p.credit.iter().flat_map(|c| [c.credited_as.as_str(), c.join.as_str()]).collect()
}

/// The song is loved, hated or neither, in the mirrored likes.
async fn feel(
    tx: &mut MirrorTx,
    recording: RecordingUid,
    feeling: Option<Feeling>,
    at: UnixMs,
) -> Result<(), MirrorError> {
    let Some(mut likes) = tx.get::<Vec<LikeDto>>(DocKey::Likes).await? else { return Ok(()) };
    if likes.iter().find(|l| l.recording == Some(recording)).map(|l| l.feeling) == feeling {
        // As the server: said again, nothing changes, not even when it was.
        return Ok(());
    }
    likes.retain(|l| l.recording != Some(recording));
    if let Some(feeling) = feeling {
        let page = tx.get::<RecordingPage>(DocKey::Recording(recording)).await?;
        let like = LikeDto {
            feeling,
            recording: Some(recording),
            artist: page.as_ref().map(credit_text),
            title: page.as_ref().map(|p| p.title.clone()),
            release: page.as_ref().and_then(|p| p.appearances.first()).map(|a| a.edition_title.clone()),
            recording_mbid: page.as_ref().and_then(|p| p.mbid.clone()),
            updated_at: at,
            // The mirror holds no track for it until the next sync brings the server's.
            song: SongIs::Silent { recording },
        };
        likes.insert(0, like);
    }
    tx.put(&Doc::Likes(likes)).await
}

async fn rate(tx: &mut MirrorTx, target: TargetRef, stars: Option<Stars>, at: UnixMs) -> Result<(), MirrorError> {
    if let (TargetRef::Recording(song), Some(stars)) = (target, stars) {
        // The rating wins, as on the server: it says whether the song is loved, hated or neither.
        feel(tx, song, stars.feeling_after_rating(), at).await?;
    }
    let Some(mut ratings) = tx.get::<Vec<RatingDto>>(DocKey::Ratings).await? else { return Ok(()) };
    if ratings.iter().find(|r| r.target == target).map(|r| r.stars) == stars {
        return Ok(());
    }
    ratings.retain(|r| r.target != target);
    // Last set now, so last in the list, as the server orders it.
    ratings.extend(stars.map(|stars| RatingDto { target, stars, rated_at: at }));
    tx.put(&Doc::Ratings(ratings)).await
}

/// Apply `op` to the mirrored documents (a document the mirror lacks is left alone: the
/// server's answer after the flush fills it). Idempotent: applying twice changes nothing more.
async fn apply(tx: &mut MirrorTx, op: &Op, at: UnixMs) -> Result<(), MirrorError> {
    match op {
        Op::Like { recording, feeling } => feel(tx, *recording, *feeling, at).await,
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
        Op::Rate { target, stars } => rate(tx, *target, *stars, at).await,
        Op::Exclude { target, scope, on } => {
            let Some(mut ex) = tx.get::<Vec<ExclusionDto>>(DocKey::Exclusions).await? else { return Ok(()) };
            let had = ex.iter().any(|e| e.target == *target && e.scope == *scope);
            if had == *on {
                return Ok(());
            }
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
        | Op::PinPlaylist { .. }
        | Op::MoveEntries { .. } => playlists::apply(tx, op, at).await,
    }
}

/// The person's writes again, oldest first, after the server's answers were written: those it took after it was
/// asked for these answers (`taken`), then those still waiting. One this version can't read shows nothing;
/// [`Writes::flush`] sets it aside.
pub(crate) async fn reapply(tx: &mut MirrorTx, taken: &[Act]) -> Result<(), MirrorError> {
    for act in taken {
        match act {
            Act::Op(op, at) => apply(tx, op, *at).await?,
            Act::Deleted(playlist) => playlists::forget(tx, *playlist).await?,
        }
    }
    let rows = sqlx::query("SELECT op, created_at FROM write_outbox ORDER BY seq").fetch_all(tx.conn()).await?;
    for r in rows {
        if let Ok(op) = op_of(r.try_get(0)?) {
            apply(tx, &op, UnixMs(r.try_get(1)?)).await?;
        }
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
    /// One sender at a time: two would send each op twice, and an older one after a newer.
    sending: Arc<tokio::sync::Mutex<()>>,
}

impl Writes {
    pub fn new(mirror: Mirror) -> Self {
        Self { mirror, sending: Arc::default() }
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

    /// The ops waiting, oldest first (those this version can read).
    pub async fn pending(&self) -> Result<Vec<Pending>, MirrorError> {
        let rows = sqlx::query("SELECT seq, op, created_at FROM write_outbox ORDER BY seq")
            .fetch_all(self.mirror.pool())
            .await?;
        readable(&rows, Pending::of)
    }

    /// The ops the server refused, with its reason (those this version can read).
    pub async fn refused(&self) -> Result<Vec<Refused>, MirrorError> {
        let rows = sqlx::query("SELECT seq, op, created_at, reason, refused_at FROM write_outbox_refused ORDER BY seq")
            .fetch_all(self.mirror.pool())
            .await?;
        readable(&rows, |r| {
            Ok(Refused { pending: Pending::of(r)?, reason: r.try_get(3)?, refused_at: UnixMs(r.try_get(4)?) })
        })
    }

    /// How many wait, and how many were refused.
    pub async fn counts(&self) -> Result<(u32, u32), MirrorError> {
        let (waiting, refused): (i64, i64) =
            sqlx::query_as("SELECT (SELECT count(*) FROM write_outbox), (SELECT count(*) FROM write_outbox_refused)")
                .fetch_one(self.mirror.pool())
                .await?;
        let n = |v: i64| u32::try_from(v).unwrap_or(u32::MAX);
        Ok((n(waiting), n(refused)))
    }

    /// Why the server refused op `seq`, if it did. Whoever asks tells the person: [`Self::untold`] leaves it out.
    pub async fn why_refused(&self, seq: i64) -> Result<Option<String>, MirrorError> {
        Ok(sqlx::query_scalar("UPDATE write_outbox_refused SET told = 1 WHERE seq = ? RETURNING reason")
            .bind(seq)
            .fetch_optional(&*self.mirror.writing().await)
            .await?)
    }

    /// What to tell of the changes refused since the last time, such as those made without the server. Once.
    pub async fn untold(&self) -> Result<Option<String>, MirrorError> {
        let some: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM write_outbox_refused WHERE told = 0)")
            .fetch_one(self.mirror.pool())
            .await?;
        if !some {
            return Ok(None);
        }
        let refused: Vec<(String, String)> =
            sqlx::query_as("UPDATE write_outbox_refused SET told = 1 WHERE told = 0 RETURNING op, reason")
                .fetch_all(&*self.mirror.writing().await)
                .await?;
        Ok(refused.last().map(|(op, why)| {
            let what = op_of(op).map_or("a change", |op| op.name());
            match refused.len() - 1 {
                0 => format!("The server didn’t take {what}, so it is undone: {why}"),
                more => format!("The server didn’t take {what} and {more} more, so they are undone: {why}"),
            }
        }))
    }

    /// Send the queue in order. Each op leaves the queue once the server took it; a refused one
    /// is set aside with the reason; an unreachable server or a credentials problem stops the
    /// flush with the rest kept. One the server fails at (500) stays, with those about the same thing. Sync afterwards to read the server's truth.
    pub async fn flush(&self, api: &Api) -> Result<FlushReport, MirrorError> {
        let _alone = self.sending.lock().await;
        let mut report = FlushReport::default();
        let (mut last, mut failing, mut in_a_row) = (i64::MIN, Vec::new(), 0);
        loop {
            let Some(next) = self.next_after(last).await? else { break };
            let (seq, json, at) = (next.seq, next.op, next.created_at);
            last = seq;
            let op = match op_of(&json) {
                Ok(op) => op,
                Err(e) => {
                    self.set_aside(seq, None, &e.to_string()).await?;
                    report.refused += 1;
                    continue;
                }
            };
            if failing.contains(&op.subject()) {
                continue;
            }
            if matches!(op, Op::CreatePlaylist { .. }) {
                self.tries(seq).await?;
            }
            let sent = match introduce(api, &self.mirror, op.recordings()).await {
                Ok(()) => op.send(&api.for_write(next.uid)).await,
                Err(e) => Err(e),
            };
            let failed = match sent {
                // Taken, by a server that says more about it than this version understands.
                Ok(()) | Err(Failure::Unknown(_)) => {
                    self.taken(seq, op, UnixMs(at)).await?;
                    report.sent += 1;
                    in_a_row = 0;
                    continue;
                }
                Err(e) => e,
            };
            if failed.is_its_fault() {
                if self.failed_for_good(seq).await? {
                    self.set_aside(seq, Some(&op), &failed.to_string()).await?;
                    report.undo.extend(op.changes());
                    report.refused += 1;
                    continue;
                }
                info!(seq, error = %failed, "write outbox: the server fails at this one; it waits");
                failing.push(op.subject());
                in_a_row += 1;
                report.stopped = Some(Admission::Retry);
                if in_a_row >= FAILS_IN_A_ROW {
                    break;
                }
                continue;
            }
            match refusal(&op, &failed) {
                Admission::Refused => {
                    self.set_aside(seq, Some(&op), &failed.to_string()).await?;
                    report.undo.extend(op.changes());
                    report.refused += 1;
                }
                stop @ (Admission::Retry | Admission::HoldForCredentials) => {
                    info!(seq, error = %failed, "write outbox: stopped; the rest waits");
                    report.stopped = Some(stop);
                    break;
                }
            }
        }
        report.left = self.counts().await?.0;
        Ok(report)
    }

    /// The first one that waits after `last`.
    async fn next_after(&self, last: i64) -> Result<Option<Next>, MirrorError> {
        Ok(sqlx::query_as("SELECT seq, op, created_at, uid FROM write_outbox WHERE seq > ? ORDER BY seq LIMIT 1")
            .bind(last)
            .fetch_optional(self.mirror.pool())
            .await?)
    }

    /// From now on the server may have done op `seq`.
    async fn tries(&self, seq: i64) -> Result<(), MirrorError> {
        sqlx::query("UPDATE write_outbox SET tried = 1 WHERE seq = ?")
            .bind(seq)
            .execute(&*self.mirror.writing().await)
            .await?;
        Ok(())
    }

    /// The server took op `seq`: it waits no longer, and what it changed here is unsure until it was read again.
    async fn taken(&self, seq: i64, op: Op, at: UnixMs) -> Result<(), MirrorError> {
        let mut tx = self.mirror.write().await?;
        sqlx::query("DELETE FROM write_outbox WHERE seq = ?").bind(seq).execute(tx.conn()).await?;
        tx.doubt(&op.changes()).await?;
        tx.did(Act::Op(op, at));
        tx.commit().await
    }

    /// Delete playlist `id` by `ask`ing the server, or here alone while it was never told of it. All that waits for it
    /// goes too. Nothing is sent meanwhile: what waits must not come after.
    pub(crate) async fn delete_playlist(
        &self,
        id: PlaylistUid,
        ask: impl Future<Output = Result<(), Failure>>,
    ) -> Result<(), SyncError> {
        let _alone = self.sending.lock().await;
        if !self.is_unmade(id).await? {
            match ask.await {
                // Gone already, or it never got there.
                Ok(()) => {}
                Err(e) if e.is_not_found() => {}
                Err(e) => return Err(e.into()),
            }
        }
        let waits = self.pending().await?.into_iter().filter(|p| p.op.subject() == Subject::Playlist(id));
        let mut tx = self.mirror.write().await?;
        for p in waits {
            sqlx::query("DELETE FROM write_outbox WHERE seq = ?")
                .bind(p.seq)
                .execute(tx.conn())
                .await
                .map_err(MirrorError::from)?;
        }
        playlists::forget(&mut tx, id).await?;
        tx.doubt(&[DocKey::Playlists, DocKey::Playlist(id)]).await?;
        tx.did(Act::Deleted(id));
        tx.commit().await?;
        Ok(())
    }

    /// Whether playlist `id` waits to be made and was never sent: the server never heard of it.
    async fn is_unmade(&self, id: PlaylistUid) -> Result<bool, MirrorError> {
        let rows: Vec<String> =
            sqlx::query_scalar("SELECT op FROM write_outbox WHERE tried = 0").fetch_all(self.mirror.pool()).await?;
        Ok(rows
            .iter()
            .filter_map(|json| op_of(json).ok())
            .any(|op| matches!(op, Op::CreatePlaylist { playlist, .. } if playlist == id)))
    }

    /// Count one more failure of the server at `seq`; whether that was enough.
    async fn failed_for_good(&self, seq: i64) -> Result<bool, MirrorError> {
        let at = now().0;
        let (times, since): (i64, i64) = sqlx::query_as(
            "UPDATE write_outbox SET failed = failed + 1, failed_since = coalesce(failed_since, ?) WHERE seq = ?
             RETURNING failed, failed_since",
        )
        .bind(at)
        .bind(seq)
        .fetch_one(&*self.mirror.writing().await)
        .await?;
        Ok(times >= FAILS_BEFORE_ASIDE && at - since >= FAILS_FOR_MS)
    }

    /// Out of the queue, kept with why. What it showed is read from the server again: of one this version can't read
    /// (`None`), all of the person's own.
    async fn set_aside(&self, seq: i64, op: Option<&Op>, why: &str) -> Result<(), MirrorError> {
        warn!(seq, why, "write outbox: an op the server doesn't take; set aside");
        let mut tx = self.mirror.write().await?;
        sqlx::query(
            "INSERT INTO write_outbox_refused (seq, op, created_at, reason, refused_at)
             SELECT seq, op, created_at, ?, ? FROM write_outbox WHERE seq = ?",
        )
        .bind(why)
        .bind(now().0)
        .bind(seq)
        .execute(tx.conn())
        .await?;
        sqlx::query("DELETE FROM write_outbox WHERE seq = ?").bind(seq).execute(tx.conn()).await?;
        match op {
            Some(op) => tx.doubt(&op.changes()).await?,
            None => tx.doubt_own().await?,
        }
        tx.commit().await
    }
}

/// A row of the outbox, about to be sent.
#[derive(sqlx::FromRow)]
struct Next {
    seq: i64,
    op: String,
    created_at: i64,
    /// Its name at the server, the same however often it is sent; none for one from a damaged file of an old version.
    uid: Option<String>,
}

impl Pending {
    /// A row of `seq, op, created_at`.
    fn of(r: &SqliteRow) -> Result<Self, MirrorError> {
        Ok(Self { seq: r.try_get(0)?, op: op_of(r.try_get(1)?)?, created_at: UnixMs(r.try_get(2)?) })
    }
}

/// `rows` without those written by another version, which this one can't read.
fn readable<T>(rows: &[SqliteRow], of: impl Fn(&SqliteRow) -> Result<T, MirrorError>) -> Result<Vec<T>, MirrorError> {
    rows.iter().map(of).filter(|r| !matches!(r, Err(MirrorError::Corrupt(_)))).collect()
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
        let seq: i64 =
            sqlx::query_scalar("INSERT INTO write_outbox (op, created_at, uid) VALUES (?, ?, ?) RETURNING seq")
                .bind(json)
                .bind(at.0)
                .bind(uuid::Uuid::now_v7().simple().to_string())
                .fetch_one(self.conn())
                .await?;
        Ok(seq)
    }
}
