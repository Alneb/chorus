//! All of chorus-jellyfin's integration tests, in one test binary.
//! Run one file's tests with `cargo test -p chorus-jellyfin --test it <module>::`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../../chorus-subsonic/tests/it/file_server.rs"]
mod file_server;
mod found;
mod http;
// The adapters reach the store only through chorus-services: the same check as chorus-api's.
#[path = "../../../chorus-api/tests/it/layers.rs"]
mod layers;
mod own_library;
