//! Playback reports: `/Sessions/Playing`, `/Playing/Progress`, `/Playing/Stopped`.
//!
//! Jellyfin apps say "playing", then their position every few seconds, then "stopped". chorus
//! keeps play **events** (started, paused, resumed, seeked, ended) and decides itself what is a
//! listen, so the reports are turned into events here, one [`Playing`] per device in memory:
//! * a position where it should be by now is no event: a song costs two or three writes, not one
//!   every few seconds;
//! * once enough was heard for a listen, one event says so (a seek to where it already is), so an
//!   app that dies before its "stopped" still gets the listen;
//! * another song starting ends the one before.
//!
//! After a restart of the server the first report starts the play again from its position.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chorus_domain::id::{DeviceId, TrackId};
use chorus_domain::listen::{EndReason, EventSeq, PlayAccumulator, PlayEvent, PlayEventKind, PlayId, counts_as_listen};
use chorus_domain::time::{DurationMs, Position, UnixMs};
use chorus_services::model::{DeviceRow, Named};
use uuid::Uuid;

use crate::JellyfinState;
use crate::dto::from_ticks;
use crate::request::{Call, Refused, field, named, text};

/// A position this far from where it should be is a seek.
const SEEK_MS: u64 = 3_000;
/// An app this long silent may be gone: nothing after its last report is taken as heard.
const SILENT_MS: u64 = 90_000;
/// Stopping this close to the end is having played it.
const END_MS: u64 = 5_000;
/// Devices kept; one silent for a day is forgotten.
const FORGET_MS: i64 = 24 * 3600 * 1000;

/// Whether a path is a playback report (the rest of `/Sessions` is the account's).
pub(crate) fn is_report(path: &[&str]) -> bool {
    matches!(path, ["sessions", "playing", ..])
}

/// What one device plays, as last reported.
#[derive(Debug, Clone)]
struct Playing {
    play: PlayId,
    track: TrackId,
    length: Option<DurationMs>,
    next: u32,
    paused: bool,
    /// Where it was, and when.
    at: u64,
    when: UnixMs,
    /// What the events sent so far add up to, by the server's own rule.
    heard: PlayAccumulator,
    /// The event that lets it count as a listen was sent.
    counted: bool,
}

/// One report.
#[derive(Debug, Clone, Copy)]
struct Report {
    track: TrackId,
    length: Option<DurationMs>,
    /// `None`: the app didn't say.
    at: Option<u64>,
    paused: bool,
    kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Start,
    Progress,
    Stop,
}

/// Events of one play, to be sent together.
#[derive(Debug, PartialEq, Eq)]
struct Batch {
    play: PlayId,
    track: TrackId,
    events: Vec<(u32, PlayEventKind)>,
}

/// What each device is playing.
#[derive(Debug, Default)]
pub struct Reports {
    by_device: Mutex<HashMap<DeviceId, Playing>>,
}

impl Playing {
    fn start(r: Report, now: UnixMs) -> Option<(Self, Batch)> {
        let play = PlayId::from_uuid(Uuid::now_v7())?;
        let Report { track, length, paused, .. } = r;
        let at = r.at.unwrap_or(0);
        let heard = PlayAccumulator::new();
        let mut new = Self { play, track, length, next: 0, paused, at, when: now, heard, counted: false };
        let mut kinds = vec![PlayEventKind::Started { at: Position(at) }];
        if paused {
            kinds.push(PlayEventKind::Paused { at: Position(at) });
        }
        let batch = new.batch(kinds, now);
        Some((new, batch))
    }

    /// Where it should be by now if nothing was touched.
    fn expected(&self, now: UnixMs) -> u64 {
        let on = if self.paused { 0 } else { now.since(self.when).0 };
        self.length.map_or(self.at + on, |len| (self.at + on).min(len.0.max(self.at)))
    }

    /// How far it surely got: where it should be, unless the app fell silent.
    fn reached(&self, now: UnixMs) -> u64 {
        if now.since(self.when).0 > SILENT_MS { self.at } else { self.expected(now) }
    }

    fn ended(&self, at: u64, otherwise: EndReason) -> PlayEventKind {
        let done = self.length.is_some_and(|len| at + END_MS >= len.0);
        PlayEventKind::Ended { at: Position(at), reason: if done { EndReason::Completed } else { otherwise } }
    }

    /// The events a report of the same song stands for.
    fn advance(&mut self, r: Report, now: UnixMs) -> Vec<PlayEventKind> {
        let said = r.at.unwrap_or_else(|| self.reached(now));
        let moved = said.abs_diff(self.expected(now)) > SEEK_MS;
        if r.kind == Kind::Stop {
            // A stop further on than the song can have come is a jump nobody heard the end of.
            let at = if moved { said.min(self.reached(now)) } else { said };
            return vec![self.ended(at, EndReason::Stopped)];
        }
        let mut out = Vec::new();
        if moved {
            out.push(PlayEventKind::Seeked { from: Position(self.reached(now)), to: Position(said) });
        }
        (self.at, self.when) = (said, now);
        let at = Position(said);
        if r.paused != self.paused {
            out.push(if r.paused { PlayEventKind::Paused { at } } else { PlayEventKind::Resumed { at } });
            self.paused = r.paused;
        }
        if !self.counted {
            let here = PlayEventKind::Seeked { from: at, to: at };
            let mut heard = self.heard.clone();
            out.iter().chain([&here]).for_each(|k| heard.push(*k, now));
            self.counted = counts_as_listen(heard.heard(), self.length);
            if self.counted && out.is_empty() {
                out.push(here);
            }
        }
        out
    }

    fn batch(&mut self, kinds: Vec<PlayEventKind>, now: UnixMs) -> Batch {
        let mut events = Vec::with_capacity(kinds.len());
        for kind in kinds {
            self.heard.push(kind, now);
            events.push((self.next, kind));
            self.next += 1;
        }
        Batch { play: self.play, track: self.track, events }
    }
}

impl Reports {
    /// Take a report in: the events to store, of the song before and of this one.
    fn take(&self, device: DeviceId, r: Report, now: UnixMs) -> Vec<Batch> {
        let mut map = self.by_device.lock().unwrap_or_else(PoisonError::into_inner);
        map.retain(|_, p| now.0.saturating_sub(p.when.0) < FORGET_MS);
        let mut out = Vec::new();
        // "Playing" again from the start is the song on repeat: a play of its own.
        let again = |p: &Playing| {
            let from = r.at.unwrap_or(0);
            r.kind == Kind::Start && from < SEEK_MS && p.expected(now) > from + SEEK_MS
        };
        let playing = match map.remove(&device) {
            Some(mut p) if p.track == r.track && !again(&p) => {
                let kinds = p.advance(r, now);
                if !kinds.is_empty() {
                    out.push(p.batch(kinds, now));
                }
                Some(p)
            }
            before => {
                if let Some(mut old) = before {
                    let end = old.ended(old.reached(now), EndReason::Skipped);
                    out.push(old.batch(vec![end], now));
                }
                let new = if r.kind == Kind::Stop { None } else { Playing::start(r, now) };
                new.map(|(p, started)| {
                    out.push(started);
                    p
                })
            }
        };
        if let Some(p) = playing.filter(|_| r.kind != Kind::Stop) {
            map.insert(device, p);
        }
        out
    }
}

pub(crate) async fn answer(
    app: &JellyfinState,
    call: &Call,
    device: &DeviceRow,
    path: &[&str],
) -> Result<Response, Refused> {
    let kind = match *path {
        ["sessions", "playing"] => Kind::Start,
        ["sessions", "playing", "progress"] => Kind::Progress,
        ["sessions", "playing", "stopped"] => Kind::Stop,
        ["sessions", "playing", "ping"] => return Ok(StatusCode::NO_CONTENT.into_response()),
        _ => return Err(Refused::NotFound("this part of Jellyfin's API is not here")),
    };
    let body = call.json()?;
    let id = text(&body, "ItemId").ok_or_else(|| Refused::Bad("`ItemId` is missing".to_owned()))?;
    let Named::Track(track) = named(app, id).await? else { return Err(Refused::NotFound("song")) };
    let length = app.scrobbles.track_text(track).await?.duration;
    let paused = field(&body, "IsPaused").and_then(serde_json::Value::as_bool).unwrap_or(false);
    let at = field(&body, "PositionTicks").map(|t| from_ticks(Some(t)));
    let r = Report { track, length, at, paused, kind };
    let now = chorus_services::scrobble::now();
    for batch in app.plays.take(device.id, r, now) {
        let event = |(seq, kind)| PlayEvent { device: device.id, play: batch.play, seq: EventSeq(seq), at: now, kind };
        let events: Vec<PlayEvent> = batch.events.into_iter().map(event).collect();
        app.scrobbles.play_events(device.user.id, device.id, batch.play, batch.track, &events).await?;
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: DeviceId = DeviceId::from_raw(1);

    fn report(track: i64, secs: u64, kind: Kind) -> Report {
        let length = Some(DurationMs(200_000));
        Report { track: TrackId::from_raw(track), length, at: Some(secs * 1_000), paused: false, kind }
    }

    fn at(secs: i64) -> UnixMs {
        UnixMs(1_700_000_000_000 + secs * 1_000)
    }

    fn kinds(batches: &[Batch]) -> Vec<Vec<&'static str>> {
        batches.iter().map(|b| b.events.iter().map(|(_, k)| k.name()).collect()).collect()
    }

    #[test]
    fn a_song_heard_through_is_three_events() {
        let r = Reports::default();
        assert_eq!(kinds(&r.take(D, report(1, 0, Kind::Start), at(0))), [["started"]]);
        let mut said = Vec::new();
        for s in (10..200_i64).step_by(10) {
            said.extend(r.take(D, report(1, s.unsigned_abs(), Kind::Progress), at(s)));
        }
        assert_eq!(kinds(&said), [["seeked"]], "once, when half was heard");
        let end = r.take(D, report(1, 199, Kind::Stop), at(199));
        assert_eq!(end[0].events, [(2, PlayEventKind::Ended { at: Position(199_000), reason: EndReason::Completed })]);
        assert!(r.take(D, report(1, 199, Kind::Stop), at(200)).is_empty(), "stopped twice");
    }

    #[test]
    fn pauses_and_jumps_are_told_and_never_heard() {
        let r = Reports::default();
        r.take(D, report(1, 0, Kind::Start), at(0));
        let paused = Report { paused: true, ..report(1, 20, Kind::Progress) };
        assert_eq!(kinds(&r.take(D, paused, at(20))), [["paused"]]);
        assert!(r.take(D, paused, at(60)).is_empty(), "still paused, still there");
        assert_eq!(kinds(&r.take(D, report(1, 20, Kind::Progress), at(80))), [["resumed"]]);
        let jump = r.take(D, report(1, 150, Kind::Progress), at(90));
        assert_eq!(jump[0].events, [(3, PlayEventKind::Seeked { from: Position(30_000), to: Position(150_000) })]);
        assert!(r.take(D, report(1, 160, Kind::Progress), at(100)).is_empty(), "40 s heard is not half");
    }

    #[test]
    fn a_stop_far_ahead_or_long_after_claims_nothing() {
        let r = Reports::default();
        r.take(D, report(1, 0, Kind::Start), at(0));
        let end = r.take(D, report(1, 199, Kind::Stop), at(5));
        assert_eq!(end[0].events, [(1, PlayEventKind::Ended { at: Position(5_000), reason: EndReason::Stopped })]);
        r.take(D, report(1, 0, Kind::Start), at(100));
        r.take(D, report(1, 10, Kind::Progress), at(110));
        // The app died; hours later it plays something else.
        let end = r.take(D, report(2, 0, Kind::Start), at(9_000));
        assert_eq!(end[0].events, [(1, PlayEventKind::Ended { at: Position(10_000), reason: EndReason::Skipped })]);
    }

    #[test]
    fn the_next_song_ends_this_one_and_a_repeat_is_a_new_play() {
        let r = Reports::default();
        let first = r.take(D, report(1, 0, Kind::Start), at(0));
        assert_eq!(kinds(&r.take(D, report(2, 0, Kind::Start), at(30))), [["ended"], ["started"]]);
        assert!(r.take(D, report(2, 1, Kind::Start), at(31)).is_empty(), "said twice");
        let again = r.take(D, report(2, 0, Kind::Start), at(231));
        assert_eq!(kinds(&again), [["ended"], ["started"]]);
        assert_ne!(first[0].play, again[1].play);
        assert_eq!(
            kinds(&Reports::default().take(D, report(3, 90, Kind::Progress), at(0))),
            [["started"]],
            "restarted server"
        );
    }
}
