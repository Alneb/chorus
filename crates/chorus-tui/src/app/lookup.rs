//! Songs of a playlist the library lacks [G-318]: Enter looks one up and plays it; while a
//! playlist plays, the next ones are looked up ahead and join the queue. What isn't sure opens
//! the Match popup, with the library's and the providers' candidates.

use std::sync::Arc;

use chorus_client_core::follow::{self, Follow, Step};
use chorus_client_core::player::Command;
use chorus_client_core::playing::new_seed;
use chorus_domain::id::{PlaylistEntryUid, PlaylistUid, TrackUid};
use chorus_domain::queue::{ContextRef, QueueOp};
use chorus_wire::discover::RemoteHitDto;
use chorus_wire::playlists::{EntryFound, EntryLookup};

use super::{App, Overlay, View};
use crate::page;
use crate::playlist_edit::{Candidate, Match};

/// One lookup: which entry, and what asked for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lookup {
    pub playlist: PlaylistUid,
    pub entry: PlaylistEntryUid,
    /// Its place in the playlist.
    pub at: usize,
    /// The person pressed Enter on it: play it, or ask. Else it was looked up ahead.
    pub asked: bool,
}

impl App {
    /// Playing the selection: a playlist plays as itself, so its songs can be found ahead.
    pub(super) fn play_op(&mut self, tracks: Vec<TrackUid>, start: usize) -> QueueOp {
        let playlist = (self.view == View::Page).then(|| self.playlist_page()).flatten();
        let Some((id, steps)) = playlist.map(|p| {
            let shown = self.page().into_iter().flat_map(|page| &page.rows);
            let steps = shown.filter_map(|r| match r {
                page::Row::Entry(i) => p.entries.get(*i),
                _ => None,
            });
            (
                p.id,
                steps
                    .map(|e| Step { entry: e.entry, track: e.track, wanted: !e.matched && e.track.is_none() })
                    .collect(),
            )
        }) else {
            return QueueOp::Replace { tracks, start };
        };
        self.follow = Some(Follow::new(id, steps));
        QueueOp::PlayContext { source: ContextRef::Playlist { id }, tracks, start: Some(start), seed: new_seed() }
    }

    /// The playing song changed: look up the playlist's next unmatched entries.
    pub(super) fn look_ahead(&mut self) {
        let Some(follow) = &mut self.follow else { return };
        let playlist = follow.playlist;
        for entry in follow.next(&self.snapshot.queue) {
            // Its place only matters for the page's selection, which a lookup ahead leaves alone.
            let at = self.page().and_then(page::Page::selected_entry).unwrap_or(0);
            self.services.find_entry(Lookup { playlist, entry, at, asked: false });
        }
    }

    /// Enter on an unmatched entry.
    pub(super) fn find_entry(&mut self, at: usize) {
        let Some((playlist, e)) = self.playlist_page().and_then(|p| Some((p.id, p.entries.get(at)?))) else { return };
        let (entry, title) = (e.entry, e.title.clone());
        self.say(format!("looking for \u{201c}{title}\u{201d}…"));
        self.services.find_entry(Lookup { playlist, entry, at, asked: true });
    }

    pub(super) fn entry_found(&mut self, of: Lookup, got: Result<Box<EntryFound>, String>) {
        let found = match got {
            Ok(f) => f,
            // Without the server (or its streams) the library may still have it.
            Err(e) if of.asked => {
                self.say(format!("streams weren't searched: {e}"));
                return self.open_matching(of, Vec::new());
            }
            Err(e) => return tracing::warn!(error = %e, "a playlist song wasn't looked up"),
        };
        match follow::why(&found) {
            Some(why) => drop(self.missing.insert(of.entry, why)),
            None => drop(self.missing.remove(&of.entry)),
        }
        let Some(track) = &found.track else {
            if of.asked {
                if let Some(why) = follow::why(&found).filter(|_| found.outcome != EntryLookup::Unsure) {
                    self.say(why.to_owned());
                }
                self.open_matching(of, found.offers);
            }
            return;
        };
        Arc::make_mut(&mut self.library).note(track);
        if let Some(page::Kind::Playlist(p)) = self.pages.last_mut().map(|p| &mut p.kind)
            && p.id == of.playlist
            && let Some(e) = p.entries.iter_mut().find(|e| e.entry == of.entry)
        {
            e.track = Some(track.id);
            e.matched = found.kept;
        }
        if of.asked {
            // Still on it: it plays, and the playlist goes on from there.
            if self.still_on(&of) {
                self.say(format!("found: {} \u{2014} {}", track.artist, track.title));
                self.play_selection();
            }
            return;
        }
        if let Some(op) = self.follow.as_mut().and_then(|f| f.found(of.entry, track.id, &self.snapshot.queue)) {
            self.services.player(Command::Edit(op));
        }
    }

    /// Whether the entry looked up is the one selected now.
    fn still_on(&self, of: &Lookup) -> bool {
        self.view == View::Page
            && self.playlist_page().is_some_and(|p| p.id == of.playlist)
            && self.page().and_then(page::Page::selected_entry) == Some(of.at)
    }

    /// The Match popup: the library's candidates for what the entry says, then the streams.
    fn open_matching(&mut self, of: Lookup, offers: Vec<RemoteHitDto>) {
        let Some(p) = self.playlist_page().filter(|p| p.id == of.playlist) else { return };
        if !p.editable {
            return self.say("not found; only the playlist's owner and editors can choose a song for it".into());
        }
        let Some(e) = p.entries.get(of.at).filter(|e| e.entry == of.entry) else { return };
        let (artist, title) = (e.credit.clone(), e.title.clone());
        let said = if artist.is_empty() { title.clone() } else { format!("{artist} \u{2014} {title}") };
        self.matching.open(of.playlist, of.entry, of.at, said);
        self.matching.streams = offers.into_iter().filter_map(stream_candidate).collect();
        self.overlay = Some(Overlay::Match);
        self.services.find_matches(of.entry, artist, title);
    }

    pub(super) fn choose_match(&mut self) {
        let Some((id, entry, at, _)) = self.matching.entry.clone() else { return };
        let Some(c) = self.matching.rows.selected().and_then(|i| self.matching.candidates().get(i)) else { return };
        let what = c.what.clone();
        self.overlay = None;
        self.missing.remove(&entry);
        self.say("matching…".into());
        self.services.match_entry(id, entry, what, at);
    }
}

fn stream_candidate(h: RemoteHitDto) -> Option<Candidate> {
    let length = h.duration_ms.map(chorus_client_core::format::clock).unwrap_or_default();
    let line = format!("{} \u{2014} {}   {length} · {}", h.artists.join(", "), h.title, h.provider);
    Some(Candidate { what: Match::Stream(h.hit?), line })
}
