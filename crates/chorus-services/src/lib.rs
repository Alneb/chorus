//! chorus-services: the use cases, called by every adapter.
//!
//! library · playback sessions and Chorus Connect · scrobbles (PlayEvent → Listen rule, resolver, outbox) ·
//! acquire · organize · discover · radio · radar · stats · cd. Adapters (api, subsonic, lb) never
//! touch the store directly; they call these services, so a feature built once reaches every
//! client. Built from milestone M1 onwards.

pub mod accounts;
pub mod archive;
pub mod around;
pub mod art;
mod artists_to_try;
pub mod background;
pub mod bandcamp;
pub mod catalog;
pub mod connect;
pub mod copies;
pub mod curation;
pub mod discover;
pub mod discs;
pub mod disk_cache;
pub mod downloads;
pub mod edits;
pub mod error;
pub mod genres;
mod guess;
pub mod hearing;
/// How the outside services have answered (chorus-providers; the Server page reads it).
pub use chorus_providers::health;
pub use chorus_providers::stream::{budget, invidious};
pub mod ids;
pub mod imports;
pub mod info;
mod landing;
pub mod libraries;
pub mod library;
pub mod library_files;
pub mod library_writes;
pub mod listenbrainz;
pub mod listing;
pub mod loudness;
pub mod lyrics;
pub mod lyrics_fetch;
pub mod metadata;
pub mod model;
pub mod official;
pub mod own_data;
pub mod own_songs;
pub mod per_user;
pub mod playback;
pub mod playlist_files;
pub mod playlists;
pub mod queue;
pub mod radio;
pub mod rawtags;
pub mod recommend;
pub mod releases;
pub mod reports;
pub mod reviews;
pub mod romanise;
pub mod scanner;
pub mod scans;
pub mod scrobble;
pub mod search;
mod services;
pub mod settings;
pub mod sinks;
pub mod smart;
pub mod song_file;
pub mod songs_to_try;
pub mod stream_status;
pub mod suggestions;
pub mod sync;
pub mod taste_map;
#[cfg(any(test, feature = "test-util"))]
pub mod testutil;
pub mod transcode;
pub mod upload_names;
pub mod uploads;
pub mod uptime;
pub mod wanted;
pub mod whole;
pub mod wrapped;

/// The store handle's type, so adapters can hold one (to build [`Services`]) without depending
/// on chorus-store. They never call it: `tests/layers.rs` in each adapter checks.
pub use chorus_store::{Store, over_all, pass_on};
pub use error::ServiceError;
pub use services::Services;
