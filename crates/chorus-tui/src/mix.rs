//! Mixes the server draws: random songs or a genre's (`g m`) [G-259], and music like what is selected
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

    /// `g M`: a mix around the open page's or the selected song, album or artist.
    pub(crate) fn ask_mix_around(&mut self) {
        if self.no_mix_offline() {
            return;
        }
        let Some((item, name)) = self.mix_middle() else {
            return self.say("select a song, an album or an artist to play music like it".into());
        };
        self.say(format!("asking the server for music like {name}…"));
        self.services().mix_around(item, name);
    }

    fn no_mix_offline(&mut self) -> bool {
        let offline = self.sync.status == SyncStatus::Offline;
        if offline {
            let key = self.keymap.first(Scope::Global, Action::ShuffleAll).unwrap_or_else(|| "shuffle all".into());
            self.say(format!("a mix needs the server (offline); {key} shuffles this device's library"));
        }
        offline
    }

    fn mix_middle(&self) -> Option<(String, String)> {
        match (self.view, self.page().map(|p| &p.kind)) {
            (View::Page, Some(Kind::Artist(a))) => return Some((a.id.to_string(), a.name.clone())),
            (View::Page, Some(Kind::Album(a))) => return Some((a.id.to_string(), a.title.clone())),
            _ => {}
        }
        match self.cover_subject()?.0 {
            Subject::Hit(Hit::Artist(a)) => Some((a.to_string(), self.library.artist(a)?.name.clone())),
            Subject::Hit(Hit::Album(g)) | Subject::Edition(g, _) => {
                Some((g.to_string(), self.library.album(g)?.title.clone()))
            }
            Subject::Hit(Hit::Track(t)) => Some((t.to_string(), self.library.track(t)?.title.clone())),
            Subject::Hit(Hit::Playlist(_)) => None,
        }
    }

    /// A mix arrived: play it as the context, in its order (songs this device's library doesn't
    /// hold yet are left out: there is nothing to show them with).
    pub(crate) fn play_mix(&mut self, mix: Result<Mix, String>) {
        let mix = match mix {
            Ok(m) => m,
            Err(e) => return self.say(format!("no mix: {e}")),
        };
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
