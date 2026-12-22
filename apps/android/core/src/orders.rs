//! The order each playlist is looked at in, remembered on this phone. The orders and their names are
//! client-core's, the same on every client. Sorting is a way of looking at a list: its own order is
//! rewritten only by moving songs, or by [`Chorus::save_order`].

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use chorus_client_core::prefs;
use chorus_client_core::sorting::{Choice, ListKind, Order};
use chorus_client_core::writes::Op;
use chorus_domain::id::PlaylistUid;

use crate::app::Chorus;
use crate::browse::{SortWay, Sorting, name};
use crate::live::Live;
use crate::shelf::capital;
use crate::views::Trouble;

pub type Orders = HashMap<PlaylistUid, Choice>;

/// In the app's own folder.
const FILE: &str = "playlist-orders.toml";

pub fn kept(files: &Path) -> Orders {
    let read = prefs::load::<BTreeMap<String, Choice>>(&files.join(FILE));
    let all = read.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "the playlists' orders couldn't be read");
        BTreeMap::new()
    });
    all.into_iter().filter_map(|(id, c)| Some((id.parse().ok()?, c))).collect()
}

fn keep(files: &Path, all: &Orders) {
    let all: BTreeMap<String, Choice> = all.iter().map(|(id, c)| (id.to_string(), *c)).collect();
    if let Err(e) = prefs::save(&files.join(FILE), &all) {
        tracing::warn!(error = %e, "the playlists' orders couldn't be kept");
    }
}

/// `None`: its own order.
pub fn sorting(choice: Option<Choice>) -> Sorting {
    let c = choice.unwrap_or(Choice::default_of(ListKind::Playlist));
    Sorting { by: name(c.by), reversed: c.reversed }
}

/// Look at `playlist` in this order from now on; the usual one is kept as none.
fn choose(live: &Live, playlist: PlaylistUid, choice: Choice) {
    live.sort(|all| {
        if choice == Choice::default_of(ListKind::Playlist) {
            all.remove(&playlist);
        } else {
            all.insert(playlist, choice);
        }
        keep(&live.files, all);
    });
}

#[uniffi::export]
impl Chorus {
    /// The orders a playlist's songs have, its own first.
    pub fn playlist_ways(&self) -> Vec<SortWay> {
        let list = ListKind::Playlist;
        let way = |by: &Order| SortWay {
            by: name(*by),
            says: capital(list.label(*by)),
            usual: by.direction(false).to_owned(),
            turned: by.direction(true).to_owned(),
        };
        list.orders().iter().map(way).collect()
    }

    /// Another order for this playlist; the same one again turns it round. Its page and what plays from it
    /// follow at once.
    pub async fn sort_playlist(self: Arc<Self>, playlist: String, by: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id: PlaylistUid = playlist.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let Some(by) = ListKind::Playlist.orders().iter().copied().find(|o| name(*o) == by) else { return Ok(()) };
            if by == Order::Plays && live.shelf().plays.is_empty() {
                live.read_plays().await.map_err(Trouble::of)?;
            }
            let now = live.shelf().sorts.get(&id).copied().unwrap_or(Choice::default_of(ListKind::Playlist));
            choose(&live, id, now.choose(by));
            Ok(())
        })
        .await
    }

    /// Make the order on the screen the playlist's own, for everybody who sees it. One edit, to be undone
    /// among its changes. Songs that aren't found yet go last.
    pub async fn save_order(self: Arc<Self>, playlist: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id: PlaylistUid = playlist.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let shelf = live.shelf();
            let Some(p) = shelf.library.playlists.iter().find(|p| p.id == id && p.editable) else {
                return Err(Trouble::of("This playlist isn't yours to change."));
            };
            let mut entries: Vec<_> = shelf.in_order(p).into_iter().filter_map(|i| p.places.get(i).copied()).collect();
            let all = live.session.client.reads().playlist(id).await.map_err(Trouble::of)?.entries;
            entries.extend(all.iter().map(|e| e.id).filter(|e| !p.places.contains(e)));
            let op = Op::MoveEntries { playlist: id, entries, before: None };
            live.session.client.write_or_why(op).await.map_err(Trouble::of)?;
            choose(&live, id, Choice::default_of(ListKind::Playlist));
            live.playlists_changed().await;
            Ok(())
        })
        .await
    }
}
