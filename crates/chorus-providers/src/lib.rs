//! chorus-providers: outside services behind capability traits.
//!
//! Traits: MetadataSource, ArtSource, LyricsSource, AcquireSource, SimilaritySource, ScrobbleSink,
//! ReleaseFeed, LibraryImport. One shared HTTP client ([`http`]: a real User-Agent, no redirects,
//! timeouts, every error classified with `chorus_domain::retry::RetryClass`). One crate per
//! service will split out of here as they grow.
//!
//! Built so far (M2, docs/design/SINKS-IMPORTS.md):
//! * [`scrobble::ScrobbleSink`] with [`listenbrainz::ListenBrainz`] and [`lastfm::LastFm`];
//! * [`import`]: streaming parsers for ListenBrainz, Last.fm, Maloja and Spotify histories;
//! * [`lrclib::Lrclib`]: synced and plain lyrics for songs the files have none for (LYRICS.md §8);
//! * [`genius::Genius`]: plain lyrics for songs nobody else has them for;
//! * [`extract`]: the `chorus-extract` sidecar (yt-dlp + ytmusicapi) and its supervisor, and
//!   [`stream`]: the `StreamProvider` trait with the YouTube Music and YouTube adapters, each
//!   behind a circuit breaker and a rate bucket (DISCOVERY.md §2, §4).

pub mod accuraterip;
pub mod bandcamp_buys;
pub mod extract;
pub mod fresh;
pub mod genius;
pub mod health;
pub mod http;
pub mod import;
pub mod lastfm;
pub mod listenbrainz;
pub mod lrclib;
pub mod reviews;
mod robots;
pub mod scrobble;
pub mod shops;
pub mod stream;
