//! Plays and their raw events: stored as the apps send them, and the whole play judged again with each batch
//! (`chorus_domain::listen::judge`; docs/design/SCROBBLES.md).

use chorus_domain::copy_rule::Network;
use chorus_domain::id::{DeviceId, Id, RecordingId, TrackId, UserId};
use chorus_domain::listen::{
    EndReason, EventSeq, HANDOVER_WITHIN_MS, MAX_EVENTS_PER_PLAY, PlayEvent, PlayEventKind, PlayId, PlayVerdict,
    continues, judge, listens_in,
};
use chorus_domain::time::{DurationMs, Position, UnixMs};

use super::{corrupt, duration, ms};
use crate::{Result, WriteTx};

/// Who played what, for [`WriteTx::append_play_events`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayHeader {
    pub user: UserId,
    pub device: DeviceId,
    pub play: PlayId,
    pub track: TrackId,
    /// The track's length (the rule needs it).
    pub duration: Option<DurationMs>,
}

/// Why events for a play were refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayRefusal {
    /// The play id is already used by another device (UUIDs don't collide by accident).
    OtherDevice,
    /// The play is known with another song (recording): a play is one song.
    OtherTrack,
    /// An event names another play than the header.
    MixedPlays,
    /// The play would hold more than `MAX_EVENTS_PER_PLAY` events (nothing of this batch is
    /// stored: the caller drops the transaction).
    TooManyEvents,
}

/// Where a play stands after new events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayProgress {
    pub verdict: PlayVerdict,
    /// Listens the whole playthrough is worth: this play with those it took the song over from or
    /// handed it to (`continues`).
    pub listens: u32,
    /// Listens already made from the playthrough before these events.
    pub emitted: u32,
    /// When the playthrough started.
    pub since: Option<UnixMs>,
    /// Events that were new (the rest were resent).
    pub new_events: u32,
    /// The recording heard (it survives the copy: a rescan may drop the file, a merge moves it).
    pub recording: Option<RecordingId>,
    pub duration: Option<DurationMs>,
}

/// The columns of one stored event.
struct EventColumns {
    kind: &'static str,
    position: i64,
    to: Option<i64>,
    reason: Option<&'static str>,
}

fn columns(kind: PlayEventKind) -> EventColumns {
    let p = |p: Position| i64::try_from(p.0).unwrap_or(i64::MAX);
    let (position, to, reason) = match kind {
        PlayEventKind::Started { at } | PlayEventKind::Paused { at } | PlayEventKind::Resumed { at } => {
            (p(at), None, None)
        }
        PlayEventKind::Seeked { from, to } => (p(from), Some(p(to)), None),
        PlayEventKind::Ended { at, reason } => (p(at), None, Some(reason.as_str())),
    };
    EventColumns { kind: kind.name(), position, to, reason }
}

fn event_kind(kind: &str, position: i64, to: Option<i64>, reason: Option<&str>) -> Option<PlayEventKind> {
    let pos = |v: i64| u64::try_from(v).ok().map(Position);
    let at = pos(position)?;
    Some(match kind {
        "started" => PlayEventKind::Started { at },
        "paused" => PlayEventKind::Paused { at },
        "resumed" => PlayEventKind::Resumed { at },
        "seeked" => PlayEventKind::Seeked { from: at, to: pos(to?)? },
        "ended" => PlayEventKind::Ended { at, reason: EndReason::parse(reason?)? },
        _ => return None,
    })
}

/// A play before a batch of events.
struct Begun {
    /// Listens made from it already.
    emitted: u32,
    recording: Option<RecordingId>,
    duration: Option<DurationMs>,
}

impl WriteTx {
    /// Store a play's new events (resent ones are ignored), judge the whole play again, and
    /// cache the verdict on the play. The caller makes the listens the verdict adds
    /// (`listens - emitted`) and then calls [`Self::add_listens_emitted`].
    pub async fn append_play_events(
        &mut self,
        h: &PlayHeader,
        events: &[PlayEvent],
    ) -> Result<std::result::Result<PlayProgress, PlayRefusal>> {
        if events.iter().any(|e| e.play != h.play || e.device != h.device) {
            return Ok(Err(PlayRefusal::MixedPlays));
        }
        let begun = match self.begin_play(h, events).await? {
            Ok(begun) => begun,
            Err(refused) => return Ok(Err(refused)),
        };
        let new_events = self.keep_events(h.play, events).await?;
        let all = self.play_events(h.play, h.device).await?;
        if all.len() > MAX_EVENTS_PER_PLAY {
            return Ok(Err(PlayRefusal::TooManyEvents));
        }
        let verdict = judge(&all, begun.duration);
        let heard = i64::try_from(verdict.heard.get()).unwrap_or(i64::MAX);
        let ended = verdict.ended.map(EndReason::as_str);
        let id = h.play.uuid().hyphenated().to_string();
        let started = verdict.started_at.map(|t| t.0);
        let now = self.now().0;
        sqlx::query!(
            "UPDATE play SET heard_ms = ?, ended = ?, started_at = COALESCE(?, started_at), updated_at = ? WHERE id = ?",
            heard,
            ended,
            started,
            now,
            id
        )
        .execute(self.conn())
        .await?;
        let others = self.handed_over(h, begun.recording, &all).await?;
        let mut heard = verdict.heard;
        let (mut emitted, mut since) = (begun.emitted, verdict.started_at);
        for (events, made) in &others {
            let v = judge(events, begun.duration);
            heard = heard.plus(v.heard);
            emitted = emitted.saturating_add(*made);
            since = since.into_iter().chain(v.started_at).min();
        }
        let listens = listens_in(heard, begun.duration);
        Ok(Ok(PlayProgress {
            verdict,
            listens,
            emitted,
            since,
            new_events,
            recording: begun.recording,
            duration: begun.duration,
        }))
    }

    /// The play of `h` as stored, made if these are its first `events`.
    async fn begin_play(
        &mut self,
        h: &PlayHeader,
        events: &[PlayEvent],
    ) -> Result<std::result::Result<Begun, PlayRefusal>> {
        let id = h.play.uuid().hyphenated().to_string();
        let (user, device, track) = (h.user.raw(), h.device.raw(), h.track.raw());
        let recording = sqlx::query_scalar!(r#"SELECT recording_id AS "r!: i64" FROM track WHERE id = ?"#, track)
            .fetch_optional(self.conn())
            .await?;
        let existing = sqlx::query!(
            r#"SELECT user_id, device_id, recording_id, duration_ms, listens_emitted FROM play WHERE id = ?"#,
            id
        )
        .fetch_optional(self.conn())
        .await?;
        Ok(Ok(match existing {
            Some(p) if p.user_id != user || p.device_id != device => return Ok(Err(PlayRefusal::OtherDevice)),
            // A play is one song: another edition of the same recording is the same play.
            Some(p) if p.recording_id.is_some() && p.recording_id != recording => {
                return Ok(Err(PlayRefusal::OtherTrack));
            }
            Some(p) => Begun {
                emitted: u32::try_from(p.listens_emitted).unwrap_or(u32::MAX),
                recording: p.recording_id.map(Id::from_raw),
                duration: duration(p.duration_ms),
            },
            None => {
                let (now, len) = (self.now().0, h.duration.map(ms));
                let first = events.iter().map(|e| e.at.0).min().unwrap_or(now);
                let copy = crate::browse::served_copy(self.conn(), h.track, Some(h.user), Network::Any).await?;
                sqlx::query!(
                    "INSERT INTO play (id, user_id, device_id, copy_id, recording_id, duration_ms, started_at, updated_at)
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                    id,
                    user,
                    device,
                    copy,
                    recording,
                    len,
                    first,
                    now
                )
                .execute(self.conn())
                .await?;
                Begun { emitted: 0, recording: recording.map(Id::from_raw), duration: h.duration }
            }
        }))
    }

    /// Store the events of `play` not stored yet; how many those were.
    async fn keep_events(&mut self, play: PlayId, events: &[PlayEvent]) -> Result<u32> {
        let id = play.uuid().hyphenated().to_string();
        let mut new_events = 0;
        for e in events {
            let c = columns(e.kind);
            let seq = i64::from(e.seq.0);
            let at = e.at.0;
            let done = sqlx::query!(
                "INSERT OR IGNORE INTO play_event (play_id, seq, at, kind, position_ms, to_ms, reason) VALUES (?, ?, ?, ?, ?, ?, ?)",
                id,
                seq,
                at,
                c.kind,
                c.position,
                c.to,
                c.reason
            )
            .execute(self.conn())
            .await?;
            new_events += u32::try_from(done.rows_affected()).unwrap_or(0);
        }
        Ok(new_events)
    }

    /// The other plays of the same playthrough, each with its events and the listens it made: the
    /// song moved between devices or tabs, perhaps more than once. Found anew for every batch, so
    /// the order in which devices report doesn't matter.
    async fn handed_over(
        &mut self,
        h: &PlayHeader,
        recording: Option<RecordingId>,
        events: &[PlayEvent],
    ) -> Result<Vec<(Vec<PlayEvent>, u32)>> {
        let (Some(recording), Some(first), Some(last)) = (recording, events.first(), events.last()) else {
            return Ok(Vec::new());
        };
        let (id, user, rec) = (h.play.uuid().hyphenated().to_string(), h.user.raw(), recording.raw());
        let from = first.at.0.saturating_sub(HANDOVER_WITHIN_MS);
        let to = last.at.0.saturating_add(HANDOVER_WITHIN_MS);
        let rows = sqlx::query!(
            r#"SELECT id AS "id!: String", device_id, listens_emitted FROM play
               WHERE recording_id = ? AND user_id = ? AND id <> ? AND started_at BETWEEN ? AND ?
               ORDER BY started_at DESC LIMIT 50"#,
            rec,
            user,
            id,
            from,
            to
        )
        .fetch_all(self.conn())
        .await?;
        let mut rest = Vec::with_capacity(rows.len());
        for r in rows {
            let play = PlayId::parse(&r.id).ok_or_else(|| corrupt("play", "id", &r.id))?;
            let events = self.play_events(play, Id::from_raw(r.device_id)).await?;
            rest.push((events, u32::try_from(r.listens_emitted).unwrap_or(u32::MAX)));
        }
        let mut chain: Vec<(Vec<PlayEvent>, u32)> = Vec::new();
        loop {
            let joins = |e: &[PlayEvent]| {
                let touches = |o: &[PlayEvent]| continues(o, e) || continues(e, o);
                touches(events) || chain.iter().any(|(o, _)| touches(o))
            };
            let (found, left): (Vec<_>, Vec<_>) = rest.into_iter().partition(|(e, _)| joins(e));
            if found.is_empty() {
                return Ok(chain);
            }
            chain.extend(found);
            rest = left;
        }
    }

    /// Every stored event of a play.
    async fn play_events(&mut self, play: PlayId, device: DeviceId) -> Result<Vec<PlayEvent>> {
        let id = play.uuid().hyphenated().to_string();
        let rows = sqlx::query!(
            r#"SELECT seq, at, kind, position_ms, to_ms, reason FROM play_event WHERE play_id = ? ORDER BY seq"#,
            id
        )
        .fetch_all(self.conn())
        .await?;
        rows.into_iter()
            .map(|r| {
                let kind = event_kind(&r.kind, r.position_ms, r.to_ms, r.reason.as_deref())
                    .ok_or_else(|| corrupt("play_event", "kind", &r.kind))?;
                let seq = u32::try_from(r.seq).map_err(|_| corrupt("play_event", "seq", r.seq.to_string()))?;
                Ok(PlayEvent { device, play, seq: EventSeq(seq), at: UnixMs(r.at), kind })
            })
            .collect()
    }

    /// The public page of the stream a play came from; `None` for a file, or a service without one.
    pub async fn page_of_play(&mut self, play: PlayId) -> Result<Option<String>> {
        let id = play.uuid().hyphenated().to_string();
        let r = sqlx::query!(
            r#"SELECT c.provider, c.provider_ref FROM play p JOIN copy c ON c.id = p.copy_id
               WHERE p.id = ? AND c.kind = 'remote'"#,
            id
        )
        .fetch_optional(self.conn())
        .await?;
        let Some(r) = r else { return Ok(None) };
        Ok(crate::browse::stream_of(r.provider, r.provider_ref)?.web_url())
    }

    /// Record that a play has produced `n` more listens.
    pub async fn add_listens_emitted(&mut self, play: PlayId, n: u32) -> Result<()> {
        let id = play.uuid().hyphenated().to_string();
        let n = i64::from(n);
        sqlx::query!("UPDATE play SET listens_emitted = listens_emitted + ? WHERE id = ?", n, id)
            .execute(self.conn())
            .await?;
        Ok(())
    }
}
