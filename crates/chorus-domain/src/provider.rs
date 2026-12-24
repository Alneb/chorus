//! References into outside services.
//!
//! A [`ProviderRef`] says *which* service and *which* id, in one value. There is no
//! `(String, String)` pair of "provider name" and "external id" anywhere in chorus: adding a
//! provider means adding a variant, and every `match` that must handle it stops compiling until
//! it does. That is how the stream tier (remote copies), capture resolution and cross-provider
//! matching stay exhaustive as integrations are added.

use serde::{Deserialize, Serialize};

/// Which outside service a reference points into. Used for registries, settings and logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    MusicBrainz,
    ListenBrainz,
    LastFm,
    Discogs,
    Deezer,
    Spotify,
    YouTubeMusic,
    Bandcamp,
    SoundCloud,
    Soulseek,
    ITunes,
}

/// One entity in one outside service.
///
/// Variants hold the provider's own id shape: Deezer ids are integers, YouTube video ids are
/// 11-character strings, Bandcamp and SoundCloud are addressed by URL. Where a provider has
/// several entity kinds, the variant names the kind, because a YouTube *playlist* id and a
/// YouTube *video* id are not interchangeable.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "provider", content = "id", rename_all = "snake_case")]
pub enum ProviderRef {
    /// A YouTube / YouTube Music video (the playable unit).
    YtmVideo(String),
    /// A YouTube Music browse id for an album or playlist.
    YtmBrowse(String),
    DeezerTrack(u64),
    DeezerAlbum(u64),
    DeezerArtist(u64),
    /// A Spotify id, only ever learned from an account-data export or a pasted link (chorus has
    /// no Spotify API access).
    SpotifyTrack(String),
    SpotifyAlbum(String),
    DiscogsRelease(u64),
    DiscogsMaster(u64),
    BandcampUrl(String),
    SoundCloudUrl(String),
    /// A Soulseek search hit: the peer and the shared file path.
    Soulseek {
        user: String,
        path: String,
    },
}

impl ProviderRef {
    /// The id in a link to a Spotify song: `spotify:track:…`, or its page's address, which may name a language
    /// (`open.spotify.com/intl-es/track/…`).
    pub fn spotify_track(link: &str) -> Option<&str> {
        let link = link.trim().split(['?', '#']).next()?;
        let id = if let Some(id) = link.strip_prefix("spotify:track:") {
            id
        } else {
            let page = link.strip_prefix("https://").or_else(|| link.strip_prefix("http://"))?;
            let page = page.strip_prefix("open.spotify.com/")?;
            let page = match page.split_once('/')? {
                (language, rest) if language.starts_with("intl-") => rest,
                _ => page,
            };
            page.strip_prefix("track/")?.trim_end_matches('/')
        };
        (id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(id)
    }

    /// The service this reference points into.
    pub const fn provider(&self) -> Provider {
        match self {
            Self::YtmVideo(_) | Self::YtmBrowse(_) => Provider::YouTubeMusic,
            Self::DeezerTrack(_) | Self::DeezerAlbum(_) | Self::DeezerArtist(_) => Provider::Deezer,
            Self::SpotifyTrack(_) | Self::SpotifyAlbum(_) => Provider::Spotify,
            Self::DiscogsRelease(_) | Self::DiscogsMaster(_) => Provider::Discogs,
            Self::BandcampUrl(_) => Provider::Bandcamp,
            Self::SoundCloudUrl(_) => Provider::SoundCloud,
            Self::Soulseek { .. } => Provider::Soulseek,
        }
    }

    /// Whether this reference can be *played* directly (by streaming), as opposed to being only
    /// a pointer to metadata. Drives the stream tier: only playable references become
    /// remote copies.
    pub const fn is_playable(&self) -> bool {
        match self {
            Self::YtmVideo(_) | Self::BandcampUrl(_) | Self::SoundCloudUrl(_) => true,
            // Albums, artists and browse ids are collections; Deezer and Spotify do not stream to
            // us; Discogs is metadata only; a Soulseek hit must be downloaded before it plays.
            Self::YtmBrowse(_)
            | Self::DeezerTrack(_)
            | Self::DeezerAlbum(_)
            | Self::DeezerArtist(_)
            | Self::SpotifyTrack(_)
            | Self::SpotifyAlbum(_)
            | Self::DiscogsRelease(_)
            | Self::DiscogsMaster(_)
            | Self::Soulseek { .. } => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_to_a_spotify_song_gives_its_id() {
        const ID: &str = "4uLU6hMCjMI75M1A2tKUQC";
        for link in [
            " https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC\n",
            "http://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC/?si=abc&nd=1",
            "https://open.spotify.com/intl-es/track/4uLU6hMCjMI75M1A2tKUQC?si=abc",
            "spotify:track:4uLU6hMCjMI75M1A2tKUQC",
        ] {
            assert_eq!(ProviderRef::spotify_track(link), Some(ID), "{link}");
        }
        for link in [
            "https://open.spotify.com/album/4uLU6hMCjMI75M1A2tKUQC",
            "https://open.spotify.com/a/track/4uLU6hMCjMI75M1A2tKUQC",
            "https://evil.example/track/4uLU6hMCjMI75M1A2tKUQC",
            "spotify:track:4uLU6hMCjMI",
            "spotify:album:4uLU6hMCjMI75M1A2tKUQC",
            "4uLU6hMCjMI75M1A2tKUQC",
        ] {
            assert_eq!(ProviderRef::spotify_track(link), None, "{link}");
        }
    }

    #[test]
    fn serialises_as_a_tagged_object_and_round_trips() {
        let r = ProviderRef::DeezerTrack(3_135_556);
        let json = serde_json::to_string(&r).unwrap();
        assert_eq!(json, r#"{"provider":"deezer_track","id":3135556}"#);
        assert_eq!(serde_json::from_str::<ProviderRef>(&json).unwrap(), r);
        assert_eq!(r.provider(), Provider::Deezer);
        assert!(!r.is_playable());
        assert!(ProviderRef::YtmVideo("dQw4w9WgXcQ".into()).is_playable());
    }
}
