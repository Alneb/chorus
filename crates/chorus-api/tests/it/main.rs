//! All of chorus-api's integration tests, in ONE test binary (session 013).
//!
//! Each `tests/*.rs` used to be its own crate: every one recompiled the shared helpers and
//! monomorphised the whole stack again (16–28 s each for chorus-api's 28) and linked its own
//! ~140 MB binary. As modules of one crate they compile and link once.
//! Exception: `tests/snapshot_queries.rs` stays its own binary: it installs a process-wide tracing
//! subscriber to count SQL statements, which tests running in the same process would disturb.
//! Run one file's tests with `cargo test -p chorus-api --test it <module>::`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

mod accounts;
mod admin;
mod alerts;
mod auth;
mod bandcamp;
mod batch;
mod connect;
mod copy_pins;
mod curation;
mod discover;
mod edits;
mod guest_day;
mod guest_reach;
mod guests;
mod journal;
mod layers;
mod library;
mod library_dirs;
mod library_model;
mod likes;
mod links;
mod listenbrainz;
mod metadata;
mod modes;
mod openapi;
mod own_library;
mod ownership;
mod pairing;
mod password;
mod per_user;
mod playlists;
mod plays;
mod radio;
mod recommend;
mod reports;
mod scopes;
mod settings;
mod sync;
mod whole;
mod wire_parity;
