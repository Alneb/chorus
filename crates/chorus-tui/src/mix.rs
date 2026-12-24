//! Mixes the server draws: random songs or a genre's (`g m`) [G-259], and a radio around what is selected
//! (`g M`) [G-248].

use chorus_client_core::library::Hit;
use chorus_client_core::player::Command;
use chorus_client_core::session::SyncStatus;
use chorus_domain::id::TrackUid;

use crate::action::{Action, Scope};
use crate::app::{App, Overlay, Subject, View};
use crate::page::Kind;

/// A mix that arrived.
#[derive(Debug)]
pub struct Mix {
    /// How it was drawn, for the message.
    pub how: String,
    pub seed: u64,
    pub tracks: Vec<TrackUid>,
    /// The server goes on with it; `how` is what it is around.
    pub radio: bool,
}

impl App {
    /// `g m`: ask the server for a mix; it plays when it arrives ([`Self::play_mix`]).
    pub(crate) fn ask_mix(&mut self) {
        if self.no_mix_offline() {
            return;
        }
        let genre = self.genres.at().filter(|_| self.overlay == Some(Overlay::Genres));
        let genre = genre.and_then(|(of, name)| match of {
            crate::genres::Of::Genre(id) => Some((id, format!(" of {name}"))),
            crate::genres::Of::Composer(_) => None,
        });
        let (id, of) = genre.unzip();
        self.say(format!("asking the server for a mix{}…", of.unwrap_or_default()));
        self.services().mix(id);
    }

    pub(crate) fn radio_key(&mut self, action: Action) {
        if action == Action::StopRadio { self.services().stop_radio() } else { self.ask_radio() }
    }

    /// `g M`: a radio around the open page's or the selected song, album, artist or playlist.
    fn ask_radio(&mut self) {
        if self.no_mix_offline() {
            return;
        }
        let Some((item, name)) = self.mix_middle() else {
            return self.say("select a song, an album, an artist or a playlist to start a radio".into());
        };
        self.say(format!("starting a radio around {name}…"));
        self.services().start_radio(item);
    }

    fn no_mix_offline(&mut self) -> bool {
        let offline = self.sync.status == SyncStatus::Offline;
        if offline {
            let key = self.keymap.first(Scope::Global, Action::ShuffleAll).unwrap_or_else(|| "shuffle all".into());
            self.say(format!("a mix needs the server (offline); {key} shuffles this device's library"));
        }
        offline
    }

    fn mix_middle(&self) -> Option<(uuid::Uuid, String)> {
        match (self.view, self.page().map(|p| &p.kind)) {
            (View::Page, Some(Kind::Artist(a))) => return Some((a.id.uuid(), a.name.clone())),
            (View::Page, Some(Kind::Album(a))) => return Some((a.id.uuid(), a.title.clone())),
            (View::Page, Some(Kind::Playlist(p))) => return Some((p.id.uuid(), p.name.clone())),
            _ => {}
        }
        match self.cover_subject()?.0 {
            Subject::Hit(Hit::Artist(a)) => Some((a.uuid(), self.library.artist(a)?.name.clone())),
            Subject::Hit(Hit::Album(g)) | Subject::Edition(g, _) => {
                Some((g.uuid(), self.library.album(g)?.title.clone()))
            }
            Subject::Hit(Hit::Track(t)) => Some((t.uuid(), self.library.track(t)?.title.clone())),
            Subject::Hit(Hit::Playlist(p)) => Some((p.uuid(), self.library.playlist(p)?.name.clone())),
        }
    }

    /// A mix arrived: play it as the context, in its order (songs this device's library doesn't
    /// hold yet are left out: there is nothing to show them with).
    pub(crate) fn play_mix(&mut self, mix: Result<Mix, String>) {
        let mix = match mix {
            Ok(m) => m,
            Err(e) => return self.say(format!("no mix: {e}")),
        };
        if mix.radio {
            // Its new songs may not be in this device's copy of the library yet; they come with the queue.
            for op in chorus_client_core::playing::play_radio(mix.tracks) {
                self.services().player(Command::Edit(op));
            }
            return self.say(format!("radio: {}", mix.how));
        }
        let tracks: Vec<TrackUid> = mix.tracks.into_iter().filter(|t| self.library.tracks.contains_key(t)).collect();
        if tracks.is_empty() {
            return self.say("the mix came back empty: nothing in the library to pick from yet".into());
        }
        let n = tracks.len();
        for op in chorus_client_core::playing::play_mix(tracks, mix.seed) {
            self.services().player(Command::Edit(op));
        }
        self.say(format!("playing a mix of {n} songs ({}; shuffle off: the mix is its own order)", mix.how));
    }
}
