//! All of chorus-server's integration tests, in ONE test binary (session 013).
//!
//! Each `tests/*.rs` used to be its own crate: every one recompiled the shared helpers and
//! monomorphised the whole stack again (16–28 s each for chorus-api's 28) and linked its own
//! ~140 MB binary. As modules of one crate they compile and link once.
//! Run one file's tests with `cargo test -p chorus-server --test it <module>::`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

// The providers' mock LB/Last.fm servers, shared by e2e and sinks (declared once: clippy duplicate_mod).
mod bandcamp;
mod e2e;
mod import;
mod lastfm_words;
#[path = "../../../chorus-providers/tests/it/mock/mod.rs"]
mod mock;
mod read_only;
mod sinks;
