//! chorus-services: the use cases, called by every adapter.
//!
//! library · playback sessions and Chorus Connect · scrobbles (PlayEvent → Listen rule, resolver, outbox) ·
//! acquire · organize · discover · radio · radar · stats · cd. Adapters (api, subsonic, lb) never
//! touch the store directly; they call these services, so a feature built once reaches every
//! client. Built from milestone M1 onwards.

pub mod connect;
pub mod library_writes;
pub mod playback;
pub mod playlist_files;
pub mod rawtags;
pub mod scanner;
pub mod scans;
pub mod scrobble;
pub mod search;
pub mod transcode;
