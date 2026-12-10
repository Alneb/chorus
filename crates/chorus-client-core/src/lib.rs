//! chorus-client-core: everything a client does that is not drawing screens
//! (docs/design/CLIENT-CORE.md).
//!
//! The rule that shapes it: the **player actor** ([`player`]) is the only owner of queue and
//! playback state; UIs send commands and render snapshots (the fix for tuna's two queues).
//! Used directly by the TUI and Tauri, through UniFFI by Android.
//!
//! * [`login`], [`credentials`]: device pairing, the IdP device flow, keys on disk (M1).
//! * [`api`]: the typed HTTP client and its error admission table.
//! * [`mirror`]: the local SQLite mirror; [`sync`]: the `/api/sync` engine that feeds it.
//! * [`player`] with [`audio`]: the actor and the backend trait (a fake for tests).
//! * [`outbox`]: raw play events, stored first, then sent to `/api/plays`.
//!
//! * [`session`]: all of the above wired for one login (the sync loop, restore, the audio
//!   output); [`library`]: the mirror as a browsable library in memory, with search;
//!   [`playing`]: what a UI reads off a player snapshot; [`format`]: credits and durations.
//!
//! Designed, not built yet: the offline manager.

pub mod api;
pub mod audio;
pub mod catalog;
pub mod client;
pub mod clock;
pub mod connect;
pub mod credentials;
pub mod format;
pub mod library;
pub mod listens;
pub mod login;
pub mod mirror;
pub mod outbox;
pub mod player;
pub mod playing;
pub mod playlists;
pub mod queue_sync;
pub mod reads;
pub mod session;
pub mod sync;
pub mod writes;
