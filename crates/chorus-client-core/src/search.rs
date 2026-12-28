//! Which search a client runs (TUI.md §Search; owner, session 010): **online, the server's
//! ranked search** (`/api/search`: relevance and importance, typo tolerance; SEARCH.md), and
//! the mirror's full-text match **only offline**. The choice lives here so every client makes
//! it the same way.
//!
//! [`Mode::Auto`] asks the server (bounded by [`SERVER_WAIT`]) and falls back to the mirror when
//! it can't answer; a client that already knows it is offline passes [`Mode::Offline`] and
//! skips the wait. Hits are grouped artists, albums, songs (tuna's order), each group in the
//! server's order; ids the mirror doesn't hold are no hits. [`Answer::whole`] has them too, for a client that shows what
//! isn't in the library: the server finds the songs of everybody on it.

use std::time::Duration;

use chorus_domain::id::TrackUid;
use chorus_wire::library::SearchResult;

use crate::client::Client;
use crate::library::{Hit, Library};
use crate::mirror::MirrorError;

/// How long the server gets before the mirror answers instead.
pub const SERVER_WAIT: Duration = Duration::from_secs(3);
/// Hits per kind asked of the server.
pub const SERVER_LIMIT: u32 = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The server, else the mirror.
    Auto,
    /// The mirror only (the client knows it is offline).
    Offline,
}

/// Who answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Server,
    Mirror,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub hits: Vec<Hit>,
    /// All the server found, best first, in the library or not; `None` when the mirror answered.
    pub whole: Option<SearchResult>,
    /// Songs with the words in their lyrics, each with the line meant. Only the server knows them.
    pub sung: Vec<(TrackUid, String)>,
    /// Nothing is written as the words were typed: these come close.
    pub close: bool,
    pub source: Source,
}

/// Search `query` per [`Mode`].
pub async fn search(client: &Client, library: &Library, query: &str, mode: Mode) -> Result<Answer, MirrorError> {
    if mode == Mode::Auto {
        match tokio::time::timeout(SERVER_WAIT, client.api().search(query, Some(SERVER_LIMIT))).await {
            Ok(Ok(found)) => {
                let hits = with_playlists(library, query, server_hits(library, &found));
                let (sung, close) = (sung(library, &found), found.guessed);
                return Ok(Answer { hits, whole: Some(found), sung, close, source: Source::Server });
            }
            Ok(Err(e)) => tracing::debug!(error = %e, "server search failed; searching the mirror"),
            Err(_) => tracing::debug!("server search too slow; searching the mirror"),
        }
    }
    let hits = with_playlists(library, query, library.search(client.reads(), query).await?);
    Ok(Answer { hits, whole: None, sung: Vec::new(), close: false, source: Source::Mirror })
}

/// The playlists the query names, between the albums and the songs. Both answers get them here:
/// a user's playlists are all in the library, so no server search is needed.
fn with_playlists(library: &Library, query: &str, mut hits: Vec<Hit>) -> Vec<Hit> {
    let songs = hits.iter().position(|h| matches!(h, Hit::Track(_))).unwrap_or(hits.len());
    let mut named = library.playlists_named(query);
    if named.is_empty() && hits.is_empty() {
        named = library.playlists_nearly_named(query);
    }
    hits.splice(songs..songs, named);
    hits
}

/// The songs of the server's answer that were found by their lyrics.
fn sung(library: &Library, found: &SearchResult) -> Vec<(TrackUid, String)> {
    let known = found.lyrics.iter().filter(|h| library.track(h.track.id).is_some());
    known.map(|h| (h.track.id, h.line.clone())).collect()
}

/// The server's answer as hits this library can show, in the server's order per kind.
pub fn server_hits(library: &Library, found: &SearchResult) -> Vec<Hit> {
    let artists = found.artists.iter().filter(|a| library.artist(a.id).is_some()).map(|a| Hit::Artist(a.id));
    let mut seen = std::collections::HashSet::new();
    // Two editions of one album are one hit, where the first ranked.
    let albums = found
        .albums
        .iter()
        .filter_map(|a| library.by_edition.get(&a.id).copied())
        .filter(|g| library.album(*g).is_some() && seen.insert(*g))
        .map(Hit::Album);
    let tracks = found.tracks.iter().filter(|t| library.track(t.id).is_some()).map(|t| Hit::Track(t.id));
    artists.chain(albums).chain(tracks).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Album, Artist, Track};
    use chorus_domain::audio::Codec;
    use chorus_domain::id::{ArtistUid, ReleaseGroupUid, ReleaseUid, TrackUid};
    use chorus_wire::library::{AlbumDto, ArtistDto, LyricsHitDto, TrackDto};

    fn id<T>(n: u128) -> chorus_domain::id::Uid<T> {
        chorus_domain::id::Uid::from_u128(n)
    }

    #[test]
    fn playlists_are_found_by_the_start_of_their_words_before_the_songs() {
        let playlist = |n: u128, name: &str| crate::library::Playlist {
            id: id(n),
            name: name.into(),
            owner: "owner".into(),
            tracks: vec![],
            places: vec![],
            added: vec![],
            guesses: std::collections::HashSet::new(),
            gaps: vec![],
            entries: 0,
            editable: true,
            kind: chorus_domain::playlist::PlaylistKind::Static,
            mine: true,
            pinned: false,
            follows: None,
            created_at: None,
            last_added_at: None,
            folder: None,
        };
        let lib = Library {
            playlists: vec![playlist(1, "Canción del Verano"), playlist(2, "Weekly Jams, week of 2026-06-22")],
            ..Library::default()
        };
        let (artist, song) = (Hit::Artist(id(3)), Hit::Track(id(4)));
        assert_eq!(with_playlists(&lib, "cancion ver", vec![artist, song]), [artist, Hit::Playlist(id(1)), song]);
        assert_eq!(with_playlists(&lib, "jam week", vec![artist]), [artist, Hit::Playlist(id(2))]);
        assert_eq!(with_playlists(&lib, "ams", vec![song]), [song]);
        assert_eq!(with_playlists(&lib, " ", vec![]), []);
        // Mistyped, and only when nothing has the words as they are.
        assert_eq!(with_playlists(&lib, "weakly jmas", vec![]), [Hit::Playlist(id(2))]);
        assert_eq!(with_playlists(&lib, "weakly jmas", vec![song]), [song]);
    }

    #[test]
    fn server_order_is_kept_and_unknown_ids_dropped() {
        let (a1, a2): (ArtistUid, ArtistUid) = (id(1), id(2));
        let g: ReleaseGroupUid = id(10);
        let (e1, e2, e3): (ReleaseUid, ReleaseUid, ReleaseUid) = (id(20), id(21), id(22));
        let t: TrackUid = id(30);
        let mut lib = Library {
            artists: vec![
                Artist { id: a1, name: "B".into(), sorts_as: "B".into(), albums: vec![g] },
                Artist { id: a2, name: "A".into(), sorts_as: "A".into(), albums: vec![] },
            ],
            ..Library::default()
        };
        lib.albums.insert(
            g,
            Album {
                id: g,
                title: "x".into(),
                credit: String::new(),
                year: None,
                edition: Some(e1),
                has_cover: true,
                tracks: vec![t],
                added: None,
                lossless: false,
                owned: true,
                labels: vec![],
            },
        );
        lib.by_edition.extend([(e1, g), (e2, g)]);
        lib.tracks.insert(
            t,
            Track {
                id: t,
                recording: id(40),
                title: "t".into(),
                credit: String::new(),
                by: Vec::new(),
                album: Some(g),
                album_title: "x".into(),
                number: None,
                disc: None,
                duration_ms: None,
                streamed: None,
                also_streams: None,
                explicit: false,
                edition: None,
            },
        );
        let artist = |a: ArtistUid| ArtistDto { id: a, name: String::new(), album_count: 1, picture_url: None };
        let album = |e: ReleaseUid| AlbumDto {
            id: e,
            name: String::new(),
            artist: String::new(),
            artist_id: None,
            year: None,
            track_count: 1,
            duration_ms: 0,
            cover_url: None,
            files: None,
        };
        let track = |t: TrackUid| TrackDto {
            id: t,
            recording: id(40),
            title: String::new(),
            artist: String::new(),
            artist_id: None,
            artists: Vec::new(),
            album: String::new(),
            album_id: e1,
            disc: None,
            number: None,
            year: None,
            duration_ms: None,
            codec: Codec::Opus,
            codec_known: true,
            explicit: false,
            bitrate_kbps: None,
            streamed: None,
            also_streams: None,
            loudness: None,
            cover_url: None,
            stream_url: None,
        };
        let found = SearchResult {
            // a2 (sorted first by name locally) stays second: the server's rank wins.
            artists: vec![artist(a1), artist(id(99)), artist(a2)],
            albums: vec![album(e2), album(e3), album(e1)],
            tracks: vec![track(id(98)), track(t)],
            lyrics: [id(98), t].map(|t| LyricsHitDto { track: track(t), line: "a line of it".into() }).to_vec(),
            ..SearchResult::default()
        };
        assert_eq!(server_hits(&lib, &found), vec![Hit::Artist(a1), Hit::Artist(a2), Hit::Album(g), Hit::Track(t)]);
        assert_eq!(sung(&lib, &found), [(t, "a line of it".to_owned())]);
    }
}
