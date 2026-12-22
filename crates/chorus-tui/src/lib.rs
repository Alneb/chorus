//! The chorus terminal client (TUI.md): screens, keys and view state only. Everything a web or
//! desktop client would also need (the session, sync, the library and search, queue
//! arithmetic, formatting) is chorus-client-core's.
//!
//! * [`app`]: state and what keys, taps and events do; [`action`]: the one table of actions
//!   and keys (with `keys.toml`); [`config`]: `tui.toml`.
//! * [`ui`]: drawing; [`hit`]: what a tap lands on (built while drawing); [`art`]: covers on
//!   the terminal; [`run`]: the event loop; [`services`]: client-core calls run in tasks;
//!   [`tree`]: the Library's open/closed nodes; [`page`]: the explore pages' rows;
//!   [`accounts`]: the scrobble-accounts popup; [`imports`]: the listen-imports popup;
//!   [`deleted`]: the deleted-imports popup; [`sources`]: the Sources popup (where values came from);
//!   [`journal`]: the Journal popup (my changes, library history, review inbox); [`listens`]: the
//!   Listens popup (history, unlinked texts, doubtful links); [`playlist_edit`]: the "Add to a
//!   playlist" picker [G-133]; [`reading`]: a read-only popup (a source's record, the sources'
//!   status) [G-304]; [`marks`]: the rows marked with `Shift+↑↓` [G-091].

pub mod accounts;
pub mod action;
pub mod app;
pub mod art;
pub mod config;
pub mod deleted;
pub mod event;
pub mod genres;
pub mod hit;
pub mod imports;
mod info;
pub mod journal;
pub mod listens;
pub mod login;
pub mod marks;
pub mod mix;
pub mod page;
pub mod playlist_edit;
pub mod reading;
pub mod rules;
pub mod run;
pub mod services;
pub mod sources;
pub mod tree;
pub mod ui;
