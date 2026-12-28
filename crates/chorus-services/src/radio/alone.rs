//! A radio around somebody nobody is known to be near: a mix of what the library has alike, and their own songs, from a
//! service where the library has few of them.

use std::collections::HashSet;
use std::time::Duration;

use chorus_domain::id::{TrackUid, UserId};
use chorus_domain::key::NameKey;
use chorus_domain::radio::Song;
use chorus_providers::stream::{Kinds, RemoteHit};
use chorus_store::{Named, RadioArtist, one_each};
use futures_util::future::join_all;
use tracing::warn;

use super::{MIX, Radio};
use crate::discover::hits::Wished;
use crate::error::Result;
use crate::playlists::Finder;
use crate::recommend::Recommend;

/// With fewer songs than this, the artist's others are looked for.
const FEW: usize = 6;
/// So many of theirs are taken from a service, and rows read for them.
const THEIRS: usize = 12;
const ROWS: u8 = 30;
/// Somebody waits for the first song meanwhile.
const LOOKS_FOR: Duration = Duration::from_secs(4);

impl Radio<'_> {
    /// Songs for a list around `from`, which nothing steers. Empty: there is nothing but the song it was asked for.
    pub(super) async fn alone(&self, user: UserId, from: Named, with: Finder<'_>) -> Result<Vec<TrackUid>> {
        let mix = Recommend { store: self.store }.mix_around(user, from, MIX, None).await?;
        let mut tracks: Vec<TrackUid> = mix.tracks.iter().map(|t| t.uid).collect();
        if tracks.len() < FEW
            && let Some(artist) = self.store.main_artists(from, 1).await?.pop()
        {
            let mut had: HashSet<u64> = mix.tracks.iter().map(|t| Song::called(&t.title, &t.artist)).collect();
            self.fetch_theirs(&artist, &had, with).await;
            let theirs = one_each(self.store.radio_candidates(user, &[artist.id]).await?);
            let rows = self.store.rows_to_play(&theirs.iter().map(|c| c.track).collect::<Vec<_>>()).await?;
            let new = rows.iter().filter(|t| had.insert(Song::called(&t.title, &t.artist)));
            tracks.extend(new.map(|t| t.uid).take(MIX));
        }
        if matches!(from, Named::Track(_)) && tracks.len() < 2 {
            tracks.clear();
        }
        Ok(tracks)
    }

    /// Give songs of `artist` that a service has their place here, but for those they `had`. What can't be asked is
    /// left out: the list is shorter then.
    async fn fetch_theirs(&self, artist: &RadioArtist, had: &HashSet<u64>, with: Finder<'_>) {
        let hits = match with.discover.search(&artist.name, Kinds::TRACKS, ROWS, LOOKS_FOR).await {
            Ok(answer) => answer.hits,
            Err(e) => {
                warn!(error = %e, "an artist's other songs could not be looked for");
                return;
            }
        };
        let theirs = by(artist, hits, had);
        let placed = join_all(theirs.iter().map(async |hit| {
            let wanted = Wished { title: &hit.title, artist: &artist.name };
            crate::guess::place(self.store, with, hit, wanted).await
        }))
        .await;
        for e in placed.into_iter().filter_map(std::result::Result::err) {
            warn!(error = %e, "a song for a radio could not be kept");
        }
    }
}

/// Of `hits` the songs by `artist` first of all, each once, but for those they `had`.
fn by(artist: &RadioArtist, hits: Vec<RemoteHit>, had: &HashSet<u64>) -> Vec<RemoteHit> {
    let mut seen = had.clone();
    let its = |h: &RemoteHit| h.artists.first().is_some_and(|a| NameKey::artist(a).as_str() == artist.key);
    let mut theirs: Vec<RemoteHit> =
        hits.into_iter().filter(|h| its(h) && seen.insert(Song::called(&h.title, &artist.name))).collect();
    theirs.truncate(THEIRS);
    theirs
}
