//! All of chorus-metadata-sources' integration tests, in one test binary, against local servers
//! (never the real services).
#![allow(clippy::unwrap_used, clippy::expect_used)]

// The same scripted server as chorus-providers' tests, not a copy of it.
#[path = "../../../chorus-providers/tests/it/mock/mod.rs"]
mod mock;

mod acoustid;
mod catalogue;
mod discogs;
mod listenbrainz;
mod monthly;
mod musicbrainz_client;
mod musicbrainz_source;
mod pictures;
