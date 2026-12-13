//! `getPlayQueue` / `savePlayQueue` and OpenSubsonic's `indexBasedQueue` extension
//! (`getPlayQueueByIndex` / `savePlayQueueByIndex`) [G-153]: chorus's two-layer queue flattened
//! into Subsonic's one list. The mapping and what Subsonic loses: design/SHUFFLE.md §Subsonic
//! play queue, and docs/design/SUBSONIC.md.
//!
//! - Reading flattens: the context already played, now, the user queue, the rest of the context
//!   (`Queue::entries`).
//! - Saving the same list moves only `now` (and the position): clients that save every few
//!   seconds to keep the position (Symfonium, Feishin) must not flatten the two layers.
//! - Saving another list makes it the context, in the given order with shuffle off (the client
//!   shuffled it itself), and empties the user queue (its songs are in the list).

use axum::response::Response;
use chorus_domain::id::TrackUid;
use chorus_domain::queue::{ContextRef, Queue, QueueOp};
use chorus_services::Services;
use chorus_services::model::{DeviceRow, Personal};
use serde::Serialize;

use crate::ids::SubsonicId;
use crate::payload::{Child, iso8601};
use crate::response::{ErrorCode, Format, SubsonicError, ok, to_value};
use crate::{Method, Params, internal, payload};

/// Where the client says the current song is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Current {
    /// `currentIndex` (the index-based forms): resolves a song queued twice.
    Index(usize),
    /// `current`, a song id: its first place in the list (or now's, when now plays it).
    Track(TrackUid),
    /// Neither given: the first song.
    First,
}

/// What a save asks of the queue, as the ops that do it (empty: only the position changes).
/// Pure, so the mapping is tested without a store.
pub fn plan(queue: &Queue, list: &[TrackUid], current: Current) -> Result<Vec<QueueOp>, String> {
    if list.is_empty() {
        let empty = queue.entries().is_empty();
        return Ok(if empty { Vec::new() } else { vec![QueueOp::Clear] });
    }
    let flat = queue.entries();
    let same = flat.len() == list.len() && flat.iter().zip(list).all(|(e, t)| e.track == *t);
    let now_at = flat.iter().position(|e| Some(e.id) == queue.current());
    let at = match current {
        Current::Index(i) if i < list.len() => i,
        Current::Index(i) => return Err(format!("currentIndex {i} is past the {} songs saved", list.len())),
        // The song playing now keeps its place when it is the one named (it may be queued twice).
        Current::Track(t) if same && now_at.is_some_and(|i| flat[i].track == t) => now_at.unwrap_or(0),
        Current::Track(t) => list.iter().position(|x| *x == t).ok_or("current is not among the songs saved")?,
        Current::First => 0,
    };
    if same {
        return Ok(if now_at == Some(at) { Vec::new() } else { vec![QueueOp::Jump { entry: flat[at].id }] });
    }
    let mut ops = Vec::new();
    if queue.shuffle().is_some() {
        ops.push(QueueOp::SetShuffle { shuffle: None, seed: 0 });
    }
    if !queue.user().is_empty() {
        ops.push(QueueOp::ClearUserQueue);
    }
    ops.push(QueueOp::PlayContext { source: ContextRef::Tracks, tracks: list.to_vec(), start: Some(at), seed: 0 });
    Ok(ops)
}

/// Answer one of the play queue methods.
pub(crate) async fn answer(
    svc: Services<'_>,
    method: Method,
    p: &Params,
    f: Format,
    device: &DeviceRow,
    st: &Personal,
) -> Result<Response, SubsonicError> {
    match method {
        Method::GetPlayQueue { by_index } => get(svc, f, device, st, by_index).await,
        Method::SavePlayQueue { by_index } => {
            save(svc, p, device, by_index).await?;
            Ok(ok(f, None, None))
        }
        _ => Err(bad("not a play queue method")),
    }
}

/// Subsonic's `playQueue` (and OpenSubsonic's `playQueueByIndex`, with `currentIndex`).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlayQueue {
    #[serde(skip_serializing_if = "Option::is_none")]
    current: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    current_index: Option<usize>,
    position: u64,
    username: String,
    changed: String,
    /// chorus doesn't keep which client saved it: the server's name stands in.
    changed_by: &'static str,
    entry: Vec<Child>,
}

/// `getPlayQueue` (`by_index`: `getPlayQueueByIndex`). Songs deleted since they were queued
/// are left out.
async fn get(
    svc: Services<'_>,
    f: Format,
    device: &DeviceRow,
    st: &Personal,
    by_index: bool,
) -> Result<Response, SubsonicError> {
    let stored = svc.queue().queue(device.user.id).await.map_err(|e| internal(&e))?;
    let flat = stored.queue.entries();
    let mut rows = Vec::with_capacity(flat.len());
    let mut current = None;
    for e in &flat {
        let Some(id) = svc.ids().live(e.track).await.map_err(|e| internal(&e))? else { continue };
        let Some(row) = svc.library().track(id).await.map_err(|e| internal(&e))? else { continue };
        if Some(e.id) == stored.queue.current() {
            current = Some(rows.len());
        }
        rows.push(row);
    }
    let queue = PlayQueue {
        current: if by_index { None } else { current.map(|i| crate::ids::track(rows[i].uid)) },
        current_index: if by_index { current } else { None },
        position: stored.position_ms,
        username: device.user.name.clone(),
        changed: iso8601(stored.updated_at.map_or(0, |t| t.0)),
        changed_by: "chorus",
        entry: payload::songs(&rows, st),
    };
    let key = if by_index { "playQueueByIndex" } else { "playQueue" };
    Ok(ok(f, Some(key), Some(to_value(&queue)?)))
}

/// `savePlayQueue` (`by_index`: `savePlayQueueByIndex`): the `id` songs, the current one and
/// the position in it (ms).
async fn save(svc: Services<'_>, p: &Params, device: &DeviceRow, by_index: bool) -> Result<(), SubsonicError> {
    let user = device.user.id;
    let mut list = Vec::new();
    for raw in p.all("id") {
        list.push(song(svc, raw).await?);
    }
    let current = if by_index {
        match p.get("currentIndex") {
            Some(v) => Current::Index(v.parse().map_err(|_| bad(format!("currentIndex must be a number, not `{v}`")))?),
            None => Current::First,
        }
    } else {
        match p.get("current") {
            Some(raw) => Current::Track(song(svc, raw).await?),
            None => Current::First,
        }
    };
    let position = match p.get("position") {
        Some(v) => v.parse().map_err(|_| bad(format!("position must be milliseconds, not `{v}`")))?,
        None => 0,
    };
    let stored = svc.queue().queue(user).await.map_err(|e| internal(&e))?;
    let mut version = stored.queue.version();
    for op in plan(&stored.queue, &list, current).map_err(bad)? {
        match svc.queue().edit(user, version, op).await.map_err(|e| internal(&e))? {
            Ok(now) => version = now.queue.version(),
            Err(refusal) => return Err(bad(format!("the queue wasn't saved: {refusal:?}"))),
        }
    }
    svc.queue().set_queue_position(user, position).await.map_err(|e| internal(&e))
}

/// A song id's public id (a merged-away id follows to its survivor).
async fn song(svc: Services<'_>, raw: &str) -> Result<TrackUid, SubsonicError> {
    let Some(SubsonicId::Track(id)) = SubsonicId::find(svc, raw).await.map_err(|e| internal(&e))? else {
        return Err(SubsonicError::not_found("song"));
    };
    svc.ids().uid_of(id).await.map_err(|e| internal(&e))?.ok_or_else(|| SubsonicError::not_found("song"))
}

fn bad(why: impl Into<String>) -> SubsonicError {
    SubsonicError::new(ErrorCode::Generic, why.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chorus_domain::id::Uid;
    use chorus_domain::shuffle::Algorithm;

    fn t(n: u128) -> TrackUid {
        Uid::from_u128(n)
    }

    /// A context of 1..=4 playing its second track, with 9 queued by the person.
    fn queue() -> Queue {
        let mut q = Queue::default();
        let start = QueueOp::PlayContext {
            source: ContextRef::Tracks,
            tracks: vec![t(1), t(2), t(3), t(4)],
            start: Some(1),
            seed: 0,
        };
        q.apply(start).unwrap();
        q.apply(QueueOp::PlayNext { tracks: vec![t(9)] }).unwrap();
        q
    }

    fn tracks(q: &Queue) -> Vec<TrackUid> {
        q.entries().iter().map(|e| e.track).collect()
    }

    #[test]
    fn subsonic_flatten_round_trip() {
        let q = queue();
        let flat = tracks(&q);
        assert_eq!(flat, [t(1), t(2), t(9), t(3), t(4)], "played, now, the user queue, the rest");
        assert_eq!(plan(&q, &flat, Current::Track(t(2))).unwrap(), [], "the same list and now: only the position");
        assert_eq!(plan(&q, &flat, Current::Index(1)).unwrap(), []);
        let ops = plan(&q, &flat, Current::Index(2)).unwrap();
        let mut moved = q.clone();
        for op in ops {
            moved.apply(op).unwrap();
        }
        assert_eq!(moved.current_track(), Some(t(9)), "the same list, another now: a jump");
        assert_eq!(moved.source(), q.source(), "the layers stay");
    }

    #[test]
    fn another_list_becomes_the_context_unshuffled_and_the_user_queue_empties() {
        let mut q = queue();
        q.apply(QueueOp::SetShuffle { shuffle: Some(Algorithm::Pure), seed: 7 }).unwrap();
        let list = [t(4), t(3), t(2)];
        let ops = plan(&q, &list, Current::Track(t(3))).unwrap();
        for op in ops {
            q.apply(op).unwrap();
        }
        assert_eq!(tracks(&q), list, "the client's order is the order");
        assert_eq!((q.current_track(), q.shuffle(), q.user().len()), (Some(t(3)), None, 0));
    }

    #[test]
    fn an_empty_list_clears_and_a_bad_current_is_refused() {
        let q = queue();
        assert_eq!(plan(&q, &[], Current::First).unwrap(), [QueueOp::Clear]);
        assert_eq!(plan(&Queue::default(), &[], Current::First).unwrap(), []);
        assert!(plan(&q, &[t(1)], Current::Index(3)).is_err());
        assert!(plan(&q, &[t(1)], Current::Track(t(5))).is_err());
    }
}
