//! chorus-services: the use cases, called by every adapter.
//!
//! library · playback sessions and Chorus Connect · listens (PlayEvent → Listen rule, outbox) ·
//! acquire · organize · discover · radio · radar · stats · cd. Adapters (api, subsonic, lb) never
//! touch the store directly; they call these services, so a feature built once reaches every
//! client. Built from milestone M1 onwards.

pub mod connect;
pub mod playback;
pub mod scanner;
pub mod search;
pub mod transcode;
