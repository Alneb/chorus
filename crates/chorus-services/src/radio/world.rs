//! The music around a radio's start: the map's word on who is near, the library's songs by them, and how the user
//! stands to each.

use std::collections::{BTreeMap, HashMap, HashSet};

use chorus_domain::entity::Artist;
use chorus_domain::id::{Id, Mbid, TrackUid, UserId};
use chorus_domain::radio::{self, Around, Song, World};
use chorus_domain::shuffle::FOND_ONE;
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::Related;
use chorus_metadata::map::{MapArtist, MapName, Surroundings};
use chorus_store::{ArtistGenres, MixCandidate, RadioArtist, one_each};
use tracing::warn;

use super::{DAY_MS, Map, Radio, STOCKED, leans};
use crate::error::Result;
use crate::playlists::Finder;

/// Artists around a start.
const AROUND: usize = 170;
/// Songs of one artist that are looked at.
const SONGS_EACH: usize = 40;
/// Fewer artists with songs than this are no radio.
const ENOUGH: usize = 5;
const ENOUGH_FOR_A_GUEST: usize = 2;
/// Of the starts, how many whose people's other bands are looked at.
const FAMILIES: usize = 3;
/// How near somebody of the band is, or the band of somebody; and a band for each person it shares, that at most.
const OF_THE_BAND: f64 = 0.7;
const EACH_SHARED: f64 = 0.35;
/// How a genre set by hand counts: a "less" says more than what a radio finds out by itself.
const MORE_OF: f64 = 0.7;
const LESS_OF: f64 = -0.9;

/// The music around a start, and what its places are in the library.
pub(super) struct Here {
    /// A guest's: made of the songs they reached.
    pub(super) guest: bool,
    pub(super) world: World,
    /// By the song's place in the world.
    pub(super) songs: Vec<(MixCandidate, TrackUid)>,
    /// Artists of the map without a song here, the nearest first.
    pub(super) unmet: Vec<MapArtist>,
}

impl Here {
    /// Too few artists for a radio. A guest's grows out of what they played, and so begins with fewer.
    pub(super) fn thin(&self) -> bool {
        let artists: HashSet<usize> = self.world.songs.iter().map(|s| s.artist).collect();
        artists.len() < if self.guest { ENOUGH_FOR_A_GUEST } else { ENOUGH }
    }

    pub(super) fn place_of(&self) -> HashMap<i64, usize> {
        self.songs.iter().enumerate().map(|(i, (c, _))| (c.recording, i)).collect()
    }
}

pub(super) fn days_ago(now: UnixMs, at: UnixMs) -> u32 {
    u32::try_from(now.0.saturating_sub(at.0) / DAY_MS).unwrap_or(0)
}

impl Radio<'_> {
    /// The world around `starts`; for somebody with little music there, some is found first.
    pub(super) async fn grown(
        &self,
        map: Option<&Map>,
        user: UserId,
        starts: &[RadioArtist],
        with: Finder<'_>,
    ) -> Result<Option<Here>> {
        let Some(here) = self.around(map, user, starts, with.now).await? else { return Ok(None) };
        if !here.thin() {
            return Ok(Some(here));
        }
        let next: Vec<MapArtist> = here.unmet.iter().filter(|a| !a.songs.is_empty()).take(STOCKED).cloned().collect();
        if !self.found(user, here.guest, &next, with).await? {
            return Ok(None);
        }
        self.here(map, user, starts, with.now).await
    }

    /// The world around `starts`. `None`: too little is known around them.
    pub(super) async fn here(
        &self,
        map: Option<&Map>,
        user: UserId,
        starts: &[RadioArtist],
        now: UnixMs,
    ) -> Result<Option<Here>> {
        Ok(self.around(map, user, starts, now).await?.filter(|h| !h.thin()))
    }

    /// The world around `starts`, however small.
    async fn around(
        &self,
        map: Option<&Map>,
        user: UserId,
        starts: &[RadioArtist],
        now: UnixMs,
    ) -> Result<Option<Here>> {
        if starts.is_empty() {
            return Ok(None);
        }
        let guest = self.store.is_guest(user).await?;
        let mut around = self.surroundings(map, starts).await?;
        self.with_family(&mut around, starts).await?;
        let on_map: Vec<(Option<String>, String)> =
            around.artists.iter().map(|a| (a.mbid.clone(), a.key.clone())).collect();
        let mut ours = self.store.artists_on_map(&on_map).await?;
        // The start is itself, whatever the map calls it.
        for (at, artist) in places_of(&around, starts) {
            ours.entry(at).or_insert_with(|| artist.clone());
        }
        let place: HashMap<i64, usize> = ours.iter().map(|(at, a)| (a.id.raw(), *at)).collect();
        let ids: Vec<Id<Artist>> = ours.values().map(|a| a.id).collect();
        let candidates = one_each(self.store.radio_candidates(user, &ids).await?);
        let plays = self.store.play_counts(user).await?;
        let mut of_artist: HashMap<usize, u32> = HashMap::new();
        let mut lately: HashMap<usize, f64> = HashMap::new();
        for c in &candidates {
            if let (Some(at), Some((n, _))) = (c.artist.and_then(|a| place.get(&a)), plays.get(&c.track)) {
                *of_artist.entry(*at).or_default() += n;
                *lately.entry(*at).or_default() += f64::from(c.taste.fond) / f64::from(FOND_ONE);
            }
        }
        let mut each: BTreeMap<usize, Vec<(MixCandidate, Song)>> = BTreeMap::new();
        for c in candidates {
            let Some(at) = c.artist.and_then(|a| place.get(&a)).copied() else { continue };
            let played = plays.get(&c.track);
            let known = radio::known(
                played.map_or(0, |p| p.0),
                played.map(|p| days_ago(now, p.1)),
                of_artist.get(&at).copied().unwrap_or(0),
            );
            let song = Song { artist: at, known, weight: c.taste.weight().get(), sound: None, name: 0 };
            each.entry(at).or_default().push((c, song));
        }
        for songs in each.values_mut() {
            let rank =
                |s: &(MixCandidate, Song)| (plays.get(&s.0.track).map_or(0, |p| p.0), std::cmp::Reverse(s.0.track));
            songs.sort_by_key(|s| std::cmp::Reverse(rank(s)));
            songs.truncate(SONGS_EACH);
        }
        let unmet =
            around.artists.iter().enumerate().filter(|(i, _)| !each.contains_key(i)).map(|(_, a)| a.clone()).collect();
        let (candidates, songs): (Vec<_>, Vec<_>) = each.into_values().flatten().unzip();
        let rows = self.store.track_rows(&candidates.iter().map(|c| c.track).collect::<Vec<_>>()).await?;
        let mut uids: HashMap<i64, TrackUid> = rows.iter().map(|r| (r.id.raw(), r.uid)).collect();
        let named: HashMap<i64, (u64, f64)> =
            rows.iter().map(|r| (r.id.raw(), (Song::called(&r.title, &r.artist), Song::plain(&r.title)))).collect();
        if guest {
            // The track their stream is on, not the library's.
            let theirs = candidates.iter().map(|c| Id::from_raw(c.recording)).collect::<Vec<_>>();
            let theirs = self.store.guest_tracks(user, &theirs).await?;
            uids = candidates
                .iter()
                .filter_map(|c| Some((c.track, theirs.get(&Id::from_raw(c.recording))?.track)))
                .collect();
        }
        // A row that went meanwhile takes its song along.
        let (songs, candidates): (Vec<Song>, Vec<(MixCandidate, TrackUid)>) = songs
            .into_iter()
            .zip(candidates)
            .filter_map(|(s, c)| {
                let (name, plain) = *named.get(&c.track)?;
                Some((Song { name, weight: s.weight * plain, ..s }, (c, *uids.get(&c.track)?)))
            })
            .unzip();
        let leans = leans(self.store, user, now).await?;
        let genres = self.store.artist_genres(&ids).await?;
        // Lately counts double: on twelve dates it told who was played next a little better than all plays.
        let fond = |i: &usize| {
            2.0_f64.mul_add(
                lately.get(i).copied().unwrap_or(0.0).ln_1p(),
                f64::from(of_artist.get(i).copied().unwrap_or(0)).ln_1p(),
            )
        };
        let most = of_artist.keys().map(fond).fold(1.0, f64::max);
        let artists = around.artists.iter().enumerate().map(|(i, a)| {
            let own = ours.get(&i);
            let g = own.and_then(|o| genres.get(&o.id)).cloned().unwrap_or_default();
            let liked = fond(&i) / most;
            // How the library writes a name is not a guest's to know.
            around_of(
                own.filter(|_| !guest || a.name.is_empty()).map_or(&a.name, |o| &o.name),
                a,
                g,
                own.map_or(0.0, |o| leans.get(&o.id).map_or(0.0, |l| l.0)),
                liked,
            )
        });
        let moved = self.store.genre_says(user).await?;
        let world = World {
            artists: artists.collect(),
            near: around.near.iter().map(|(a, b, n)| ((*a, *b), *n)).collect(),
            songs,
            start: around.start.clone(),
            moved: moved.into_iter().map(|(g, s)| (g, if s > 0 { MORE_OF } else { LESS_OF })).collect(),
        };
        Ok(Some(Here { guest, world: both_ways(world), songs: candidates, unmet }))
    }

    /// Who is around the start: the map's word, or without one what the sources said of the library's artists.
    async fn surroundings(&self, map: Option<&Map>, starts: &[RadioArtist]) -> Result<Surroundings> {
        let names: Vec<MapName> = starts.iter().map(|a| MapName { mbid: a.mbid.clone(), key: a.key.clone() }).collect();
        if let Some(map) = map {
            match map.around(&names, AROUND).await {
                Ok(s) if s.artists.len() > ENOUGH => return Ok(s),
                Ok(_) => {}
                Err(e) => warn!(error = %e, "the music map could not be read"),
            }
        }
        let mut s = Surroundings::default();
        let mut place: HashMap<String, usize> = HashMap::new();
        for a in starts {
            let Some(mbid) = &a.mbid else { continue };
            place.insert(mbid.clone(), s.artists.len());
            s.start.push(s.artists.len());
            s.artists.push(MapArtist {
                mbid: a.mbid.clone(),
                key: a.key.clone(),
                name: a.name.clone(),
                ..MapArtist::default()
            });
        }
        // The start's neighbours, then theirs.
        for round in 0..2 {
            let from: Vec<Mbid<Artist>> =
                s.artists.iter().filter_map(|a| Mbid::parse(a.mbid.as_deref()?).ok()).collect();
            for e in self.store.artist_edges(&from).await? {
                let (a, b) = (e.from.to_string(), e.to.to_string());
                if !place.contains_key(&b) && s.artists.len() < AROUND && round == 0 {
                    place.insert(b.clone(), s.artists.len());
                    let key = chorus_domain::key::NameKey::artist(&e.name).as_str().to_owned();
                    s.artists.push(MapArtist { mbid: Some(b.clone()), key, name: e.name, ..MapArtist::default() });
                }
                if let (Some(a), Some(b)) = (place.get(&a), place.get(&b)) {
                    s.near.push((*a, *b, e.share));
                }
            }
        }
        Ok(s)
    }

    /// The bands of the start's people are near it, whoever plays them: who sang in one often sings in the other.
    async fn with_family(&self, around: &mut Surroundings, starts: &[RadioArtist]) -> Result<()> {
        for (at, start) in places_of(around, starts).into_iter().take(FAMILIES) {
            let Some(id) = start.mbid.as_deref().and_then(|m| Mbid::parse(m).ok()) else { continue };
            let mut kin: Vec<(String, String, f64)> = Vec::new();
            for e in self.store.artist_edges(&[id]).await? {
                if matches!(e.relation, Related::Member | Related::MemberOf) {
                    kin.push((e.to.to_string(), e.name, OF_THE_BAND));
                }
            }
            for s in self.store.shared_members(id).await? {
                let share = f64::from(u32::try_from(s.through.len()).unwrap_or(u32::MAX)) * EACH_SHARED;
                // The library's own name for them is shown.
                kin.push((s.artist.to_string(), String::new(), share.min(OF_THE_BAND)));
            }
            bring_near(around, at, kin);
        }
        Ok(())
    }
}

fn around_of(name: &str, map: &MapArtist, own: ArtistGenres, lean: f64, liked: f64) -> Around {
    let lower = |g: Vec<String>| g.into_iter().map(|g| g.to_lowercase()).collect::<Vec<_>>();
    let own = ArtistGenres { said: lower(own.said), hinted: lower(own.hinted) };
    let (genres, mut hints) =
        if own.said.is_empty() { (map.genres.clone(), Vec::new()) } else { (own.said, own.hinted) };
    hints.extend(map.genres.iter().filter(|g| !genres.contains(g)).cloned());
    Around {
        name: name.to_owned(),
        genres,
        hints,
        languages: map.languages.clone(),
        lean,
        liked: liked.clamp(0.0, 1.0),
    }
}

/// Where each of `starts` is around; one the map lacks is nowhere.
fn places_of<'a>(around: &Surroundings, starts: &'a [RadioArtist]) -> Vec<(usize, &'a RadioArtist)> {
    let is = |a: &MapArtist, s: &RadioArtist| (s.mbid.is_some() && s.mbid == a.mbid) || s.key == a.key;
    let place = |at: &usize| {
        let there = around.artists.get(*at)?;
        Some((*at, starts.iter().find(|s| is(there, s))?))
    };
    around.start.iter().filter_map(place).collect()
}

/// Put artists (id, name, how near) near the one at `at`: those on the map come no less near than that.
fn bring_near(around: &mut Surroundings, at: usize, kin: Vec<(String, String, f64)>) {
    for (mbid, name, share) in kin {
        let there = around.artists.iter().position(|a| a.mbid.as_deref() == Some(mbid.as_str()));
        let place = there.unwrap_or_else(|| {
            let key = chorus_domain::key::NameKey::artist(&name).as_str().to_owned();
            around.artists.push(MapArtist { mbid: Some(mbid), key, name, ..MapArtist::default() });
            around.artists.len() - 1
        });
        if place == at {
            continue;
        }
        match around.near.iter_mut().find(|n| (n.0, n.1) == (at, place)) {
            Some(n) => n.2 = n.2.max(share),
            None => around.near.push((at, place, share)),
        }
    }
}

/// Being near is mutual: each pair gets the stronger of its two words, a little less when only one says so.
fn both_ways(mut w: World) -> World {
    let mut near: HashMap<(usize, usize), f64> = HashMap::with_capacity(w.near.len() * 2);
    for ((a, b), n) in &w.near {
        let n = w.near.get(&(*b, *a)).map_or(n * 0.8, |m| n.max(*m));
        near.insert((*a, *b), n);
        near.insert((*b, *a), n);
    }
    w.near = near;
    w
}

/// The song a radio begins with when it isn't started from one: one of the start's that the user plays most.
pub(super) fn first_song(here: &Here, seed: u64) -> Option<usize> {
    let main = here.world.start.first()?;
    let own: Vec<usize> = (0..here.songs.len())
        .filter(|i| here.world.songs[*i].artist == *main && here.world.songs[*i].weight > 0.0)
        .collect();
    let any = || (0..here.songs.len()).find(|i| here.world.start.contains(&here.world.songs[*i].artist));
    let few = own.len().min(5);
    let at = usize::try_from(seed % u64::try_from(few.max(1)).unwrap_or(1)).unwrap_or(0);
    own.get(at).copied().or_else(any)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_the_map_lacks_moves_no_other() {
        let of = |id: i64, key: &str| RadioArtist {
            id: Id::from_raw(id),
            mbid: None,
            name: key.to_owned(),
            key: key.to_owned(),
        };
        let on_map = |key: &str| MapArtist { key: key.to_owned(), ..MapArtist::default() };
        let around = Surroundings { artists: ["b", "c"].map(on_map).to_vec(), near: Vec::new(), start: vec![0, 1] };
        let starts = [of(1, "a"), of(2, "b"), of(3, "c")];
        let places: Vec<_> = places_of(&around, &starts).into_iter().map(|(at, a)| (at, a.id.raw())).collect();
        assert_eq!(places, [(0, 2), (1, 3)]);
    }

    #[test]
    fn the_bands_of_a_bands_people_are_near_it() {
        let on_map = |id: &str| MapArtist { mbid: Some(id.to_owned()), name: id.to_owned(), ..MapArtist::default() };
        let mut around = Surroundings {
            artists: ["start", "far", "close"].map(on_map).to_vec(),
            near: vec![(0, 1, 0.2), (0, 2, 1.1)],
            start: vec![0],
        };
        let kin = ["far", "close", "singer", "start"].map(|id| (id.to_owned(), id.to_owned(), OF_THE_BAND));
        bring_near(&mut around, 0, kin.to_vec());
        assert_eq!(around.artists.len(), 4, "only the singer is new");
        assert_eq!(around.near, [(0, 1, OF_THE_BAND), (0, 2, 1.1), (0, 3, OF_THE_BAND)]);
    }
}
