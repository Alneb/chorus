//! What a search found, as its page shows it.

use std::collections::HashSet;

use chorus_client_core::library::Hit;
use chorus_domain::id::{ArtistUid, ReleaseGroupUid};
use chorus_wire::library::{AlbumDto, ArtistDto, SearchResult};

use super::Shelf;
use crate::beyond::{Card, To};
use crate::views::{Found, FoundAlbum, FoundArtist, InLyrics};

impl Shelf {
    /// What this phone found by itself. `away`: what plays without the server comes first.
    pub fn found(&self, hits: Vec<Hit>, away: bool) -> Found {
        let mut found = Found::default();
        for hit in hits {
            match hit {
                Hit::Artist(a) => found.artists.extend(self.found_artist(a)),
                Hit::Album(g) => found.albums.extend(self.found_album(g)),
                Hit::Playlist(p) => found.playlists.extend(self.library.playlist(p).map(|p| self.playlist(p))),
                Hit::Track(t) => found.songs.extend(self.song(t)),
            }
        }
        if away {
            found.artists.sort_by_key(|a| matches!(a, FoundArtist::Here { artist } if artist.here == 0));
            found.albums.sort_by_key(|a| matches!(a, FoundAlbum::Here { album } if album.here == 0));
            found.playlists.sort_by_key(|p| p.here == 0);
            found.songs.sort_by_key(|s| !s.here);
        }
        found
    }

    /// All the server found, in its order, whether or not the library has it. Its songs are known already
    /// ([`crate::live::Live::know`]). The playlists are this phone's to find.
    pub fn found_on_server(&self, r: SearchResult) -> Found {
        let mut seen = HashSet::new();
        let artist = |a: ArtistDto| {
            self.found_artist(a.id).unwrap_or_else(|| FoundArtist::Far {
                card: far_card(To::Artist { at: format!("chorus:{}", a.id) }, a.name, String::new(), a.picture_url),
            })
        };
        // Two editions of one album are one hit, where the first ranked.
        let album = |a: AlbumDto| match self.library.by_edition.get(&a.id) {
            Some(g) if !seen.insert(*g) => None,
            Some(g) if self.library.album(*g).is_some() => self.found_album(*g),
            _ => Some(FoundAlbum::Far {
                card: far_card(To::Album { at: format!("chorus:{}", a.id) }, a.name, a.artist, a.cover_url),
            }),
        };
        Found {
            artists: r.artists.into_iter().map(artist).collect(),
            albums: r.albums.into_iter().filter_map(album).collect(),
            playlists: Vec::new(),
            songs: r.tracks.iter().filter_map(|t| self.song(t.id)).collect(),
            sung: r
                .lyrics
                .into_iter()
                .filter_map(|h| Some(InLyrics { song: self.song(h.track.id)?, line: h.line }))
                .collect(),
            close: r.guessed,
        }
    }

    fn found_artist(&self, id: ArtistUid) -> Option<FoundArtist> {
        self.library.artist(id).map(|a| FoundArtist::Here { artist: self.artist(a) })
    }

    fn found_album(&self, id: ReleaseGroupUid) -> Option<FoundAlbum> {
        self.album(id).map(|album| FoundAlbum::Here { album })
    }
}

const fn far_card(to: To, title: String, note: String, cover: Option<String>) -> Card {
    Card { to, title, note, cover, suggested: None }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use chorus_domain::stream::ProviderId;
    use chorus_wire::library::TrackDto;

    use super::*;
    use crate::shelf::tests::{n, shelf};

    /// A search shows what the server has beside the library's own, in the server's order.
    #[test]
    fn a_search_shows_what_only_the_server_has_in_its_place() {
        let mut s = shelf();
        let track = |i: u128| TrackDto {
            id: n(i),
            recording: n(i),
            title: format!("Song {i}"),
            artist: "Zephyrine".into(),
            artist_id: None,
            artists: Vec::new(),
            album: "Far LP".into(),
            album_id: n(90),
            disc: None,
            number: None,
            year: None,
            duration_ms: None,
            codec: chorus_domain::audio::Codec::Opus,
            codec_known: false,
            explicit: false,
            bitrate_kbps: None,
            streamed: Some(ProviderId::YtMusic),
            also_streams: None,
            loudness: None,
            cover_url: None,
            stream_url: None,
        };
        s.strangers = Arc::new(HashMap::from([(n(80), track(80))]));
        let album = AlbumDto {
            id: n(90),
            name: "Far LP".into(),
            artist: "Zephyrine".into(),
            artist_id: None,
            year: None,
            track_count: 1,
            duration_ms: 0,
            cover_url: None,
            files: None,
        };
        let artist = ArtistDto { id: n(70), name: "Zephyrine".into(), album_count: 1, picture_url: None };
        let found = s.found_on_server(SearchResult {
            artists: vec![artist],
            albums: vec![album],
            tracks: vec![track(80), track(2)],
            ..SearchResult::default()
        });
        let titles: Vec<&str> = found.songs.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Song 80", "apple"], "one's own isn't moved to the front");
        let FoundAlbum::Far { card } = &found.albums[0] else { panic!("the library hasn't this album") };
        assert_eq!(card.to, To::Album { at: format!("chorus:{}", n::<chorus_domain::entity::Release>(90)) });
        assert!(matches!(&found.artists[0], FoundArtist::Far { card } if card.title == "Zephyrine"));
    }
}
