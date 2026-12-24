//! The Listens popup [G-086] (`L`): five shelves, Tab between them. History (newest first; `x`
//! twice deletes a listen, here and where it was scrobbled when the account allows; Enter plays from there), Most played
//! and Last 30 days (the songs with the most listens [G-116]; Enter plays the shelf from there), Unlinked
//! (texts no song is linked to; Enter searches the library for the text and lists candidates
//! under it, Enter on one links every listen of that text) and Suspicious (links the resolver
//! is least sure of; `x` unlinks for good). `r` runs the resolver now. Online only.

use chorus_client_core::client::Client;
use chorus_client_core::listens as lines;
use chorus_domain::id::{ListenUid, RecordingUid, TrackUid};
use ratatui::widgets::ListState;

use crate::event::Event;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shelf {
    #[default]
    History,
    Most,
    Month,
    Unlinked,
    Suspicious,
}

impl Shelf {
    pub const ALL: [Self; 5] = [Self::History, Self::Most, Self::Month, Self::Unlinked, Self::Suspicious];

    pub const fn title(self) -> &'static str {
        match self {
            Self::History => "History",
            Self::Most => "Most played",
            Self::Month => "Last 30 days",
            Self::Unlinked => "Unlinked",
            Self::Suspicious => "Suspicious",
        }
    }

    #[must_use]
    pub fn step(self, forward: bool) -> Self {
        chorus_client_core::arrange::cycle(&Self::ALL, self, forward)
    }
}

/// What a line is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// A play, and what plays its song now, here or streamed.
    Listen(ListenUid, Option<TrackUid>),
    /// A song played often.
    Heard(TrackUid),
    /// An unlinked text: its key, and what was scrobbled (searched for in the library).
    Text { key: String, artist: String, title: String },
    /// A library song a text could be linked to.
    Candidate { key: String, recording: RecordingUid },
    /// A doubtful link (by text key).
    Suspect { key: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub item: Item,
}

#[derive(Debug, Default)]
pub struct Listens {
    pub shelf: Shelf,
    /// The shelf's lines as the server last answered (`None` while reading).
    pub list: Option<Result<Vec<Line>, String>>,
    /// The unlinked texts in all (the shelf shows a page).
    pub total: Option<u64>,
    /// The listen `x` was pressed on once: a second `x` deletes it.
    pub confirm: Option<ListenUid>,
    pub rows: ListState,
}

impl Listens {
    pub fn lines(&self) -> &[Line] {
        match &self.list {
            Some(Ok(l)) => l,
            _ => &[],
        }
    }

    pub fn selected(&self) -> Option<&Line> {
        self.rows.selected().and_then(|i| self.lines().get(i))
    }

    /// The songs of the shelf from the selected line on, those that play.
    pub fn songs_from_here(&self) -> Vec<TrackUid> {
        let from = self.rows.selected().unwrap_or(0);
        let song = |l: &Line| match l.item {
            Item::Heard(t) => Some(t),
            Item::Listen(_, t) => t,
            _ => None,
        };
        self.lines().iter().skip(from).filter_map(song).collect()
    }

    pub fn open(&mut self, which: Shelf) {
        *self = Self { shelf: which, ..Self::default() };
    }

    pub fn arrived(&mut self, which: Shelf, list: Result<Vec<Line>, String>, total: Option<u64>) {
        if which != self.shelf {
            return;
        }
        self.list = Some(list);
        self.total = total;
        self.confirm = None;
        let n = self.lines().len();
        crate::accounts::reselect(&mut self.rows, n, 0);
    }

    /// The library's candidates for the text `key`, put right under it (replacing any shown
    /// before) and the first one selected.
    pub fn candidates(&mut self, key: &str, found: Vec<Line>) {
        let Some(Ok(lines)) = &mut self.list else { return };
        lines.retain(|l| !matches!(l.item, Item::Candidate { .. }));
        let Some(at) = lines.iter().position(|l| matches!(&l.item, Item::Text { key: k, .. } if k == key)) else {
            return;
        };
        let n = found.len();
        let under = at + 1;
        lines.splice(under..under, found);
        if n > 0 {
            self.rows.select(Some(at + 1));
        }
    }
}

/// Ask the server for a shelf.
pub async fn read(client: &Client, which: Shelf) -> Event {
    const PAGE: u32 = 100;
    let api = client.api();
    let (got, total) = match which {
        Shelf::History => (
            api.listens(None, Some(PAGE)).await.map(|ls| {
                ls.iter()
                    .map(|l| Line {
                        text: lines::listen_line(l),
                        item: Item::Listen(l.id, l.song.track().map(|t| t.id)),
                    })
                    .collect()
            }),
            None,
        ),
        Shelf::Most | Shelf::Month => (
            api.heard_songs(true, (which == Shelf::Month).then_some(30), PAGE).await.map(|songs| {
                songs.iter().map(|s| Line { text: lines::heard_line(s), item: Item::Heard(s.track.id) }).collect()
            }),
            None,
        ),
        Shelf::Unlinked => match api.unlinked(Some(PAGE), None).await {
            Ok(page) => {
                let to = |u: &chorus_wire::links::UnlinkedDto| Line {
                    text: lines::unlinked_line(u),
                    item: Item::Text { key: u.key.clone(), artist: u.text.artist.clone(), title: u.text.title.clone() },
                };
                (Ok(page.items.iter().map(to).collect()), Some(page.total))
            }
            Err(e) => (Err(e), None),
        },
        Shelf::Suspicious => (
            api.suspicious(None, Some(PAGE)).await.map(|ss| {
                ss.iter()
                    .map(|s| Line { text: lines::suspect_line(s), item: Item::Suspect { key: s.key.clone() } })
                    .collect()
            }),
            None,
        ),
    };
    Event::Listens(which, got.map_err(|e| e.to_string()), total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(key: &str) -> Line {
        Line { text: key.into(), item: Item::Text { key: key.into(), artist: key.into(), title: key.into() } }
    }

    #[test]
    fn history_plays_from_the_selected_song_and_leaves_out_what_nothing_plays() {
        let mut l = Listens::default();
        let play = |n: u128, plays: bool| Line {
            text: String::new(),
            item: Item::Listen(ListenUid::from_u128(n), plays.then(|| TrackUid::from_u128(n))),
        };
        l.arrived(Shelf::History, Ok(vec![play(1, true), play(2, true), play(3, false), play(4, true)]), None);
        l.rows.select(Some(1));
        assert_eq!(l.songs_from_here(), [TrackUid::from_u128(2), TrackUid::from_u128(4)]);
    }

    #[test]
    fn candidates_go_under_their_text_and_replace_the_last_ones() {
        let mut l = Listens::default();
        l.arrived(Shelf::History, Ok(vec![text("a"), text("b")]), None);
        let rec: RecordingUid = "00000000-0000-7000-8000-000000000001".parse().unwrap();
        let cand = |key: &str| Line { text: "c".into(), item: Item::Candidate { key: key.into(), recording: rec } };
        l.candidates("a", vec![cand("a"), cand("a")]);
        assert_eq!(l.lines().len(), 4);
        assert_eq!(l.rows.selected(), Some(1));
        l.candidates("b", vec![cand("b")]);
        let items: Vec<_> = l.lines().iter().map(|x| matches!(x.item, Item::Candidate { .. })).collect();
        assert_eq!(items, [false, false, true], "a's candidates are gone, b's sit under b");
    }
}
