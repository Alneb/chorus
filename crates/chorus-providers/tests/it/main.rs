//! All of chorus-providers's integration tests, in ONE test binary (session 013).
//!
//! Each `tests/*.rs` used to be its own crate: every one recompiled the shared helpers and
//! monomorphised the whole stack again (16–28 s each for chorus-api's 28) and linked its own
//! ~140 MB binary. As modules of one crate they compile and link once.
//! Run one file's tests with `cargo test -p chorus-providers --test it <module>::`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod mock;

mod bandcamp_buys;
mod bounded_answers;
mod called;
mod extract_sidecar;
mod extract_update;
mod genius_client;
mod lastfm_sink;
mod listenbrainz_playlists;
mod listenbrainz_sink;
mod lrclib_client;
mod magazine_lists;
mod shop_covers;
mod soundcloud_cover;
mod stream_fetch;
