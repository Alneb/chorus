//! chorus-client-core: everything a client does that is not drawing screens
//! (docs/design/CLIENT-CORE.md).
//!
//! The rule that shapes it: the **player actor** ([`player`]) is the only owner of queue and
//! playback state; UIs send commands and render snapshots (the fix for tuna's two queues).
//! Used directly by the TUI and Tauri, through UniFFI by Android.
//!
//! * [`login`], [`credentials`]: device pairing, the IdP device flow, keys on disk (M1);
//!   [`gate`]: the extra header a login gate in front of the server may want.
//! * [`api`]: the typed HTTP client and its error admission table.
//! * [`mirror`]: the local SQLite mirror; [`sync`]: the `/api/sync` engine that feeds it.
//! * [`player`] with [`audio`]: the actor and the backend trait (a fake for tests).
//! * [`outbox`]: raw play events, stored first, then sent to `/api/plays`.
//!
//! * [`session`]: all of the above wired for one login (the sync loop, restore, the audio
//!   output); [`library`]: the mirror as a browsable library in memory, with search;
//!   [`playing`]: what a UI reads off a player snapshot; [`format`]: credits and durations.
//!
//! * What a UI shows beyond lists (TUI redesign, session 012): [`cover`] (covers fetched and
//!   cached on disk) with [`accent`] (a readable accent from a cover), [`search`] (the server's
//!   ranked search online, the mirror's offline), [`explore`] (artist, album and playlist
//!   pages), [`account_settings`] (playback quality, show hidden), [`prefs`] (a client's TOML
//!   files), [`upkeep`] (library scans, deleted imports), [`sleep`] (the sleep timer) and
//!   [`media_keys`] (MPRIS / media keys, feature `media-keys`).
//!
//! * [`heard`]: what was played, for a home screen, kept for when the server is away.
//! * [`offline`]: music kept on this device (pins, the smart cache), played before the server's.

pub mod accent;
pub mod account_settings;
pub mod api;
pub mod arrange;
pub mod audio;
pub mod catalog;
pub mod client;
pub mod clock;
pub mod connect;
pub mod copy_rules;
pub mod cover;
pub mod credentials;
pub mod details;
pub mod disc_copy;
pub mod discogs;
pub mod discover;
pub mod explore;
mod feed;
pub mod flat;
pub mod follow;
pub mod format;
pub mod gate;
pub mod genres;
pub mod heard;
pub mod imports;
pub mod info;
pub mod journal;
pub mod library;
pub mod line;
pub mod listens;
pub mod login;
pub mod lookup;
pub mod lyrics;
#[cfg(feature = "media-keys")]
pub mod media_keys;
pub mod mirror;
pub mod now;
pub mod offline;
pub mod outbox;
pub mod own_files;
pub mod player;
pub mod playing;
pub mod playlists;
pub mod prefs;
pub mod queue_sync;
pub mod queue_view;
pub mod reads;
pub mod search;
pub mod session;
mod sign_in_here;
pub mod sleep;
pub mod smart_draft;
pub mod sorting;
pub mod sound_choice;
pub mod sources;
pub mod sync;
pub mod taste;
pub mod undo;
pub mod upkeep;
pub mod wanted;
pub mod where_is;
pub mod whole;
pub mod writes;
