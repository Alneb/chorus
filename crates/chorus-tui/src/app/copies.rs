//! The copies on a song's page: which one plays, always, on one edition or just now [G-212] [G-213].

use chorus_client_core::details::{CopyDetail, SongPage};
use chorus_domain::id::RecordingUid;

use super::{App, View};
use crate::page;

impl App {
    /// Enter on a copy of the song page: play this copy from now on, or (on the chosen one) go
    /// back to the automatic pick [G-212].
    pub(super) fn pin_selected_copy(&self, song: &SongPage, index: usize) {
        if let Some(c) = song.copies.get(index) {
            self.services.pin_copy(song.id, None, (!c.pinned).then_some(c.id));
        }
    }

    /// `V` on a copy of the song page: it plays on the edition whose tags named it (again: back
    /// to the automatic pick there) [G-212].
    pub(super) fn pin_copy_on_edition(&mut self) {
        let Some((song, c)) = self.selected_song_copy() else {
            return self.say("select a copy on a song page".into());
        };
        let Some(edition) = c.edition else {
            return self.say("that copy names no edition: Enter pins it on every edition".into());
        };
        self.services.pin_copy(song, Some(edition), (!c.pinned_on_edition).then_some(c.id));
    }

    /// The song page's selected copy, with the song's id (`None` elsewhere).
    pub(super) fn selected_song_copy(&self) -> Option<(RecordingUid, CopyDetail)> {
        let page = self.page().filter(|_| self.view == View::Page)?;
        let (page::Kind::Song(song), Some(i)) = (&page.kind, page.selected_copy()) else { return None };
        song.copies.get(i).map(|c| (song.id, c.clone()))
    }

    /// `P` on a copy of the song page: play that copy now, this once [G-213].
    pub(super) fn play_selected_copy(&mut self) {
        let Some((song, copy)) = self.selected_song_copy() else {
            return self.say("select a copy on a song page".into());
        };
        let Some(track) = copy.track else {
            return self.say("that copy isn't on a track of the library".into());
        };
        self.services.session.play_copy(track, song, copy.id);
        self.say(format!("playing this copy now: {}", copy.label));
    }

    pub(super) fn copy_pinned(&mut self, song: SongPage) {
        let everywhere = song.copies.iter().find(|c| c.pinned);
        let on_editions: Vec<&str> =
            song.copies.iter().filter(|c| c.pinned_on_edition).map(|c| c.label.as_str()).collect();
        self.say(match (everywhere, on_editions.as_slice()) {
            (Some(c), _) => format!("this copy plays from now on: {}", c.label),
            (None, []) => "the copy is picked automatically again".to_owned(),
            (None, labels) => format!("on its edition, this copy plays: {}", labels.join(", ")),
        });
        // The album page's copies line is read again.
        self.copies.remove(&song.id);
        let shown = self.pages.iter_mut().find(|p| matches!(&p.kind, page::Kind::Song(s) if s.id == song.id));
        if let Some(p) = shown {
            p.refresh_song(song);
        }
    }
}
