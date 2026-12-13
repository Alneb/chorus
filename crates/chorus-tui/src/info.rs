//! `g i`: what the server's sources say about the open page's or the selected artist or album
//! [G-247], in the read-only popup ([`crate::reading`]).

use chorus_client_core::library::Hit;

use crate::app::{App, Overlay, Subject, View};
use crate::page::Kind;
use crate::reading::Topic;

impl App {
    /// The open artist or album page, else the selection's; a song's is its album's.
    pub(crate) fn open_info(&mut self) {
        let Some((topic, name)) = self.info_topic() else {
            return self.say("select an artist or an album to read about".into());
        };
        self.services().load_info(topic.clone());
        self.reading.open(topic, name, None);
        self.overlay = Some(Overlay::Reading);
    }

    fn info_topic(&self) -> Option<(Topic, String)> {
        match (self.view, self.page().map(|p| &p.kind)) {
            (View::Page, Some(Kind::Artist(a))) => return Some((Topic::Artist(a.id), a.name.clone())),
            (View::Page, Some(Kind::Album(a))) => return Some((Topic::Album(a.id), a.title.clone())),
            _ => {}
        }
        let album = match self.cover_subject()?.0 {
            Subject::Hit(Hit::Artist(a)) => return Some((Topic::Artist(a), self.library.artist(a)?.name.clone())),
            Subject::Hit(Hit::Album(g)) | Subject::Edition(g, _) => g,
            Subject::Hit(Hit::Track(t)) => self.library.track(t)?.album?,
            Subject::Hit(Hit::Playlist(_)) => return None,
        };
        Some((Topic::Album(album), self.library.album(album)?.title.clone()))
    }
}
