//! What the user says of a song: love and hate, stars, no more of it; and fetching it as a file.

use chorus_domain::id::TrackUid;
use chorus_domain::like::Feeling;

use super::{App, View, stars_line};
use crate::action::Action;
use crate::event::HitUse;

impl App {
    /// Love or hate the selected track (in a list that shows tracks), else the playing one;
    /// pressing it again clears the feeling.
    pub(super) fn feel(&mut self, feeling: Feeling) {
        if self.view == View::Discover {
            return self.use_selected_hit(HitUse::Feel(feeling));
        }
        let Some(track) = self.selected_track().or_else(|| self.current_track()) else {
            return self.say("nothing to like: select or play a track".into());
        };
        self.feel_about(track, feeling);
    }

    pub(super) fn feel_about(&mut self, track: TrackUid, feeling: Feeling) {
        if let Some(op) = self.library.toggle_feeling(track, feeling) {
            self.services.write(op);
        }
    }

    /// The track a mark applies to: the selected one in a list of tracks, else the playing one.
    pub(super) fn mark_target(&mut self, what: &str) -> Option<TrackUid> {
        let t = self.selected_track().or_else(|| self.current_track());
        if t.is_none() {
            self.say(format!("nothing to {what}: select or play a track"));
        }
        t
    }

    /// Rate the track (G-157); on the server a song's rating also sets love/hate.
    pub(super) fn rate(&mut self, stars: Option<u8>) {
        let Some(track) = self.mark_target("rate") else { return };
        let stars = stars.and_then(chorus_domain::rating::Stars::new);
        if let Some(op) = self.library.rate(track, stars) {
            self.services.write(op);
            self.say(stars.map_or_else(|| "rating cleared".to_owned(), |s| format!("rated {}", stars_line(s.get()))));
        }
    }

    /// Star or unstar the track's album (G-210).
    pub(super) fn star_album(&mut self) {
        if self.save_full_album() {
            return;
        }
        let Some(track) = self.mark_target("star") else { return };
        if let Some((op, on)) = self.library.toggle_album_star(track) {
            self.services.write(op);
            self.say(if on { "album starred" } else { "album unstarred" }.to_owned());
        }
    }

    /// Fetch the streamed song into the library as a file [G-168].
    pub(super) fn download(&mut self) {
        let Some(track) = self.mark_target("download") else { return };
        let Some(t) = self.library.track(track) else { return };
        self.services.download(t.recording);
    }

    pub(super) fn hide_key(&mut self, action: Action) {
        if action == Action::HideArtist { self.hide_artist() } else { self.hide() }
    }

    /// Hide the track from shuffle and radio, or show it again (G-211).
    pub(super) fn hide(&mut self) {
        let Some(track) = self.mark_target("hide") else { return };
        if let Some((op, on)) = self.library.toggle_hidden(track) {
            self.services.write(op);
            self.say(if on { "hidden from shuffle and radio" } else { "back in shuffle and radio" }.to_owned());
        }
    }

    /// No more of the track's artist, or again [G-183]: never suggested, shuffled or played by a radio.
    pub(super) fn hide_artist(&mut self) {
        let Some(track) = self.mark_target("hide") else { return };
        let Some((ops, on)) = self.library.toggle_refused(track) else {
            return self.say("this song names no artist".into());
        };
        for op in ops {
            self.services.write(op);
        }
        self.say(
            if on { "this artist won’t play again unless you pick them" } else { "this artist can play again" }
                .to_owned(),
        );
    }
}
