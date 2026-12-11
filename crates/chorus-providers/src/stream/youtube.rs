//! YouTube (not YouTube Music) through the sidecar's yt-dlp: the last tier of merged search,
//! for uploads that aren't on YouTube Music (rips, live sets, DISCOVERY.md §4). Only tracks:
//! YouTube has no album or artist pages chorus uses. Streams resolve like YouTube Music's (the
//! same video ids, the same Opus 251).

use chorus_domain::stream::ProviderId;

use super::sidecar::{Resolver, TracksOnly};
use crate::extract::Extractor;
use crate::extract::protocol::{SearchScope, SidecarProvider};

/// The YouTube provider: the videos page, resolved by video id.
pub const fn new(x: Extractor) -> TracksOnly {
    TracksOnly::new(x, ProviderId::YouTube, SidecarProvider::YouTube, SearchScope::Videos, Resolver::Video)
}
