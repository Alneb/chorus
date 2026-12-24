//! All of chorus-lb's integration tests, in ONE test binary (session 013).
//!
//! Each `tests/*.rs` used to be its own crate: every one recompiled the shared helpers and
//! monomorphised the whole stack again (16–28 s each for chorus-api's 28) and linked its own
//! ~140 MB binary. As modules of one crate they compile and link once.
//! Run one file's tests with `cargo test -p chorus-lb --test it <module>::`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod charts;
mod http;
mod metadata;
mod others;
mod pano;
mod playlists;
// The adapters reach the store only through chorus-services: the same check as chorus-api's
// (one file, so the rule has one definition), run with this crate's tests too.
#[path = "../../../chorus-api/tests/it/layers.rs"]
mod layers;
