//! Playing a playlist whose songs have no stream yet: the next few are looked for while it plays, and each one found
//! goes into the queue at its place ([`Follow`]). One nobody is sure of plays as its best guess.

use std::sync::{Arc, Mutex, PoisonError};

use chorus_client_core::api::Failure;
use chorus_client_core::follow::{Follow, Step};
use chorus_client_core::library;
use chorus_domain::id::{PlaylistEntryUid, PlaylistUid, TrackUid};
use chorus_domain::queue::ContextRef;

use crate::latest::Start;
use crate::live::Live;
use crate::shelf::Shelf;
use crate::steer::{self, Ask};
use crate::views::{News, Place};

/// A playlist nothing of which plays yet begins with the first song found among so many.
const FIRST: usize = 5;

/// The playlist that plays, as far as its songs are still looked for.
#[derive(Clone, Default)]
pub struct Ahead(Arc<Mutex<Option<Follow>>>);

impl Ahead {
    fn with<T>(&self, how: impl FnOnce(&mut Follow) -> T) -> Option<T> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).as_mut().map(how)
    }

    /// `place` plays from now on.
    pub fn begin(&self, shelf: &Shelf, place: &Place) {
        self.put(steps(shelf, place).map(|(list, steps)| Follow::new(list, steps)));
    }

    fn put(&self, follow: Option<Follow>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = follow;
    }
}

/// The songs of a playlist in the order it is looked at in; those without a stream stand where the page shows them.
pub fn steps(shelf: &Shelf, place: &Place) -> Option<(PlaylistUid, Vec<Step>)> {
    let Place::Playlist { id } = place else { return None };
    let list = shelf.library.playlist(id.parse().ok()?)?;
    Some((list.id, in_places(list, &shelf.in_order(list), shelf.sorts.contains_key(&list.id))))
}

/// `sorted`: `order` isn't the playlist's own, and what has no stream comes last.
fn in_places(list: &library::Playlist, order: &[usize], sorted: bool) -> Vec<Step> {
    let mut gaps = list.gaps.iter().peekable();
    let mut steps = Vec::with_capacity(order.len() + list.gaps.len());
    for n in 0..=order.len() {
        while let Some(gap) = gaps.next_if(|g| n == order.len() || !sorted && g.after <= n) {
            steps.push(Step { entry: gap.entry, track: None, wanted: gap.may_be_found() });
        }
        let Some(at) = order.get(n) else { break };
        if let (Some(entry), Some(track)) = (list.places.get(*at), list.tracks.get(*at)) {
            steps.push(Step { entry: *entry, track: Some(*track), wanted: false });
        }
    }
    steps
}

/// The queue moved: look for the songs that come next.
pub fn look(live: &Live) {
    // Asked for once each, so not while nobody can answer.
    if live.away() {
        return;
    }
    let queue = live.snapshots.borrow().queue.clone();
    let Some((list, entries)) = live.ahead.with(|f| (f.playlist, f.next(&queue))) else { return };
    if !entries.is_empty() {
        tokio::spawn(add(live.clone(), list, entries));
    }
}

async fn add(live: Live, list: PlaylistUid, entries: Vec<PlaylistEntryUid>) {
    let mut came = false;
    for entry in entries {
        match find(&live, list, entry).await {
            Ok(Some(track)) => {
                came = true;
                let queue = live.snapshots.borrow().queue.clone();
                let here = |f: &mut Follow| (f.playlist == list).then(|| f.found(entry, track, &queue)).flatten();
                if let Some(op) = live.ahead.with(here).flatten() {
                    live.ask(Ask::Edit(vec![op]));
                }
            }
            Ok(None) => {}
            Err(e) => {
                tracing::warn!(error = %e, "the next songs of a playlist weren't looked for");
                break;
            }
        }
    }
    if came {
        crate::lists::changed(&live, Some(list)).await;
    }
}

/// What plays an entry now, sure or the best guess.
async fn find(live: &Live, list: PlaylistUid, entry: PlaylistEntryUid) -> Result<Option<TrackUid>, Failure> {
    let found = live.session.client.api().find_entry(list, entry).await?;
    let track = found.track.or(found.guess);
    Ok(track.map(|track| {
        let id = track.id;
        live.know([track]);
        id
    }))
}

/// Begin a playlist nothing of which plays yet with the first of its songs that is found, unless something else was
/// started meanwhile.
pub async fn first(live: Live, list: PlaylistUid, mut steps: Vec<Step>, start: Start) {
    let wanted: Vec<usize> = (0..steps.len()).filter(|i| steps[*i].wanted).take(FIRST).collect();
    let mut says = "None of its first songs was found. Tap one to look for it.".to_owned();
    for i in wanted {
        match find(&live, list, steps[i].entry).await {
            Ok(None) => {}
            Ok(Some(track)) => {
                steps[i].track = Some(track);
                if start.is_last() {
                    let queue = live.snapshots.borrow().queue.clone();
                    live.ahead.put(Some(Follow::new(list, steps)));
                    let source = ContextRef::Playlist { id: list };
                    live.ask(Ask::Edit(steer::start(&queue, source, vec![track], Some(0), None)));
                }
                return crate::lists::changed(&live, Some(list)).await;
            }
            Err(e) => {
                says = e.to_string();
                break;
            }
        }
    }
    if start.is_last() {
        live.news(News::Said { says });
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use chorus_domain::id::Uid;
    use chorus_domain::link::StreamLookup;
    use chorus_domain::playlist::PlaylistKind;

    use super::*;

    #[test]
    fn songs_without_a_stream_stand_in_their_places_and_last_in_another_order() {
        let gap = |entry: u128, after, lookup| library::Gap {
            entry: Uid::from_u128(entry),
            title: "Lost".into(),
            artist: "Somebody".into(),
            after,
            lookup,
            gone: false,
        };
        let list = library::Playlist {
            id: Uid::from_u128(9),
            name: "Mix".into(),
            owner: "me".into(),
            tracks: vec![Uid::from_u128(1), Uid::from_u128(2)],
            places: vec![Uid::from_u128(21), Uid::from_u128(22)],
            added: Vec::new(),
            guesses: HashSet::new(),
            gaps: vec![gap(31, 0, None), gap(32, 1, Some(StreamLookup::NoResult)), gap(33, 2, None)],
            entries: 5,
            editable: true,
            mine: true,
            pinned: false,
            kind: PlaylistKind::Static,
            created_at: None,
            last_added_at: None,
            folder: None,
            follows: None,
        };
        let entries = |steps: Vec<Step>| steps.iter().map(|s| (s.entry, s.wanted)).collect::<Vec<_>>();
        let e = |n: u128, wanted| (Uid::from_u128(n), wanted);
        let own = [e(31, true), e(21, false), e(32, false), e(22, false), e(33, true)];
        assert_eq!(entries(in_places(&list, &[0, 1], false)), own);
        let turned = [e(22, false), e(21, false), e(31, true), e(32, false), e(33, true)];
        assert_eq!(entries(in_places(&list, &[1, 0], true)), turned);
    }
}
