//! The chorus terminal client (TUI.md). Screens and keys only: the mirror, sync, the player actor,
//! the outbox and Connect are chorus-client-core's, wired in [`session`].
//!
//! * [`app`]: state and what keys and events do; [`action`]: the one table of actions and keys.
//! * [`ui`]: drawing; [`run`]: the event loop; [`catalog`], [`tree`], [`search`]: what the
//!   library screens browse, held in memory.

pub mod action;
pub mod app;
pub mod catalog;
pub mod event;
pub mod login;
pub mod run;
pub mod search;
pub mod session;
pub mod text;
pub mod tree;
pub mod ui;
