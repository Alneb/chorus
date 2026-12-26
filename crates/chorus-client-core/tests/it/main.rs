//! All of chorus-client-core's integration tests, in ONE test binary (session 013).
//!
//! Each `tests/*.rs` used to be its own crate: every one recompiled the shared helpers and
//! monomorphised the whole stack again (16–28 s each for chorus-api's 28) and linked its own
//! ~140 MB binary. As modules of one crate they compile and link once.
//! Run one file's tests with `cargo test -p chorus-client-core --test it <module>::`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

mod admin;
mod audio;
mod capabilities;
mod catalog;
mod client;
mod connect;
mod explore;
mod gate;
mod hears;
mod late;
mod layers;
mod line;
mod lookup;
mod lyrics;
mod parity;
mod parity_random;
mod per_user;
mod playlists;
mod plays;
mod session;
mod sign_in;
mod size;
mod storm;
mod sync;
mod tui_deps;
mod view_examples;
mod writes;
