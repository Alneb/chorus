//! SoundCloud through the sidecar (DISCOVERY.md §4, B2): search asks SoundCloud's own search API
//! through yt-dlp's extractor (which keeps the client id current); resolve is yt-dlp's
//! (AAC 160 over HLS). Rows are `upload`s keyed by the numeric track id. Tracks SoundCloud only
//! plays in its own apps (DRM, 30 s Go+ previews) are dropped by the sidecar, so every row plays.
//! No album or artist pages yet (SoundCloud's playlists and users: G-163).

use chorus_domain::stream::ProviderId;

use super::sidecar::{Resolver, TracksOnly};
use crate::extract::Extractor;
use crate::extract::protocol::{SearchScope, SidecarProvider};

/// The SoundCloud provider: its track search, resolved by track id.
pub const fn new(x: Extractor) -> TracksOnly {
    TracksOnly::new(x, ProviderId::SoundCloud, SidecarProvider::SoundCloud, SearchScope::Tracks, Resolver::Item)
}
