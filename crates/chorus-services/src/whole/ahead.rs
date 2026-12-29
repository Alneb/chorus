//! Pages, never sound, loaded before somebody opens them (docs/design/READ-AHEAD.md): what a page needs from the services stays in
//! [`Discover`]'s memory, so opening it asks nobody.

use chorus_domain::time::UnixMs;
use chorus_providers::extract;

use super::{AlbumAt, Whole};
use crate::budget::{self, Who};

/// Calls an hour nobody waits for, after which nothing is loaded ahead: the rest is for downloads and next songs, and
/// the fewer there are, the later YouTube refuses the server.
const LEAVES: u32 = 30;

impl Whole<'_> {
    /// Load the pages of these artists, by name, and of these albums, one after the other. What can't be loaded is
    /// left: whoever opens it hears why.
    pub async fn load_ahead(&self, artists: &[String], albums: &[AlbumAt], now: UnixMs) {
        let load = async {
            for name in artists {
                if !may_ask() {
                    return;
                }
                if let Err(e) = self.artist_named(name).await {
                    tracing::debug!("an artist's page isn't loaded ahead: {e}");
                }
                if let Err(e) = self.best_known_named(name, now).await {
                    tracing::debug!("an artist's songs aren't loaded ahead: {e}");
                }
            }
            let new = |at: &&AlbumAt| !matches!(at, AlbumAt::Provider(p) if self.discover.has_album(p));
            for at in albums.iter().filter(new) {
                if !may_ask() {
                    return;
                }
                if let Err(e) = self.album(at, now).await {
                    tracing::debug!("an album isn't loaded ahead: {e}");
                }
            }
        };
        extract::background(budget::asked_by(Who::Later, Box::pin(load))).await;
    }
}

pub(super) fn may_ask() -> bool {
    budget::shared().is_none_or(|b| {
        let spent = b.spent();
        spent.paused_until.is_none() && spent.hour_unattended < LEAVES
    })
}
