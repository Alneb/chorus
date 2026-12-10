//! Search: the mirror's full-text search (offline-capable, MIRROR.md §As built) turned into rows
//! the screen shows. The server's ranked search (SEARCH.md) is the online upgrade, not built yet.

use chorus_client_core::mirror::DocKey;
use chorus_domain::id::{ArtistUid, ReleaseGroupUid, TrackUid};

use crate::catalog::Catalog;

/// Hits asked of the mirror per query.
pub const LIMIT: u32 = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    Artist(ArtistUid),
    Album(ReleaseGroupUid),
    Track(TrackUid),
}

/// The hits the catalogue can show, in the mirror's order; artists first, then albums, then
/// tracks (tuna's search tree order). Keys the catalogue doesn't hold (an artist with no album,
/// an edition) are skipped.
pub fn resolve(keys: &[DocKey], catalog: &Catalog) -> Vec<Hit> {
    let mut artists = Vec::new();
    let mut albums = Vec::new();
    let mut tracks = Vec::new();
    for key in keys {
        match *key {
            DocKey::Artist(a) if catalog.artist(a).is_some() => artists.push(Hit::Artist(a)),
            DocKey::Group(g) if catalog.album(g).is_some() => albums.push(Hit::Album(g)),
            DocKey::Recording(r) => {
                if let Some(t) = catalog.by_recording.get(&r) {
                    tracks.push(Hit::Track(*t));
                }
            }
            DocKey::Artist(_)
            | DocKey::Group(_)
            | DocKey::Edition(_)
            | DocKey::Copies(_)
            | DocKey::Playlist(_)
            | DocKey::Playlists
            | DocKey::Likes
            | DocKey::Stars
            | DocKey::Ratings
            | DocKey::Exclusions
            | DocKey::Queue
            | DocKey::Settings
            | DocKey::CopyRules => {}
        }
    }
    artists.into_iter().chain(albums).chain(tracks).collect()
}
