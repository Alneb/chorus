//! The chorus terminal client (TUI.md): screens, keys and view state only. Everything a web or
//! desktop client would also need (the session, sync, the library and search, queue
//! arithmetic, formatting) is chorus-client-core's.
//!
//! * [`app`]: state and what keys and events do; [`action`]: the one table of actions and keys.
//! * [`ui`]: drawing; [`run`]: the event loop; [`services`]: client-core calls run in tasks;
//!   [`tree`]: the Library screen's open/closed nodes.

pub mod action;
pub mod app;
pub mod event;
pub mod login;
pub mod run;
pub mod services;
pub mod tree;
pub mod ui;
