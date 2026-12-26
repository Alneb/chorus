//! A radio that needs nothing to start from (docs/design/RADIO.md): it begins at one favourite, from another side of the
//! user's taste each time, and its controls ask for new music.

use std::collections::{HashMap, HashSet};

use chorus_domain::entity::Artist;
use chorus_domain::id::{Mbid, UserId};
use chorus_domain::radio::{Controls, RadioFrom};
use chorus_domain::recommend::{corners, favourites, sides};
use chorus_domain::time::UnixMs;
use chorus_store::RadioArtist;
use uuid::Uuid;

use super::world::{Start, first_song};
use super::{Map, Planned, Radio, RadioOf};
use crate::error::Result;
use crate::library::fresh_seed;
use crate::playlists::Finder;
use crate::recommend::{Recommend, SEEDS};

/// Artists it begins around. With more, no two songs in a row have much to do with each other: with eight it was "just
/// very random songs" (owner, 2026-12-26). From one it is a way, each song near the last.
const CORNERS: usize = 1;
/// What it is called wherever a radio's start is named.
const NAME: &str = "Something new";

type ArtistId = Mbid<Artist>;

impl Radio<'_> {
    /// `None`: the user played too little for a taste, or nothing near it is known.
    pub(super) async fn plan_taste(
        &self,
        map: Option<&Map>,
        user: UserId,
        controls: Option<Controls>,
        with: Finder<'_>,
    ) -> Result<Option<Planned>> {
        let seed = fresh_seed().0;
        let artists = self.corners(map, user, seed, with.now).await?;
        if artists.is_empty() {
            return Ok(None);
        }
        let start = Start { artists, seed, ..Start::default() };
        let Some(here) = self.grown(map, user, &start, with).await? else { return Ok(None) };
        let Some(first) = first_song(&here, seed) else { return Ok(None) };
        let of = RadioOf { kind: RadioFrom::Taste, item: Uuid::nil(), name: NAME.to_owned() };
        let controls = controls.unwrap_or(Controls::DISCOVERS).checked();
        self.set_up(user, of, controls, (start, here, first), with.now).await.map(Some)
    }

    /// A favourite that is in the library, from any side of the user's taste.
    async fn corners(&self, map: Option<&Map>, user: UserId, seed: u64, now: UnixMs) -> Result<Vec<RadioArtist>> {
        let taste = Recommend { store: self.store }.artist_taste(user, now).await?;
        let mut liked = favourites(&taste, Mbid::uuid, SEEDS);
        let here = self.store.artists_by_mbid(&liked).await?;
        liked.retain(|a| here.contains_key(a));
        let near: HashSet<(ArtistId, ArtistId)> = Recommend::near_on(map, &liked)
            .await
            .iter()
            .filter_map(|n| Some((Mbid::parse(&n.from).ok()?, Mbid::parse(&n.to).ok()?)))
            .collect();
        let side: HashMap<ArtistId, ArtistId> = sides(&liked, |a, b| near.contains(&(a, b)));
        let weighed: Vec<(ArtistId, f64)> = liked.iter().filter_map(|a| Some((*a, taste.get(a)?.weight()))).collect();
        let row = |a: ArtistId| here.get(&a).map_or(0, |known| known.id.raw());
        let ids: Vec<i64> = corners(&weighed, &side, seed, row, CORNERS).into_iter().map(row).collect();
        Ok(self.store.radio_artists(&ids).await?)
    }
}
