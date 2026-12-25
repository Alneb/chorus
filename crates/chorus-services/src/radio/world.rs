//! The music around a radio's start: the map's word on who is near, the library's songs by them, and how the user
//! stands to each.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};

use chorus_domain::entity::Artist;
use chorus_domain::id::{Id, Mbid, TrackUid, UserId};
use chorus_domain::radio::{self, Around, Song, World};
use chorus_domain::rating::{ExclusionScope, Target};
use chorus_domain::shuffle::FOND_ONE;
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::Related;
use chorus_metadata::map::{MapArtist, MapName, Surroundings};
use chorus_store::{ArtistEdge, ArtistGenres, MixCandidate, RadioArtist, one_each};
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
/// With fewer of the library's artists around a start than this, those the user plays close to it and those of its
/// genres come along; so many of each, and that near at most.
const FEW: usize = 20;
const KIN: usize = 40;
const BESIDE: f64 = 0.6;
const ALIKE: f64 = 0.5;
/// How a genre set by hand counts: a "less" says more than what a radio finds out by itself.
const MORE_OF: f64 = 0.7;
const LESS_OF: f64 = -0.9;

/// What a song weighs that began another radio lately, once for each of them. It still comes where little else is near.
const TIRED: f64 = 0.2;
/// Radios it counts for at most.
const TIRED_MOST: i32 = 4;

/// What a world is made around.
#[derive(Debug, Clone, Default)]
pub(super) struct Start {
    pub(super) artists: Vec<RadioArtist>,
    /// Recordings that are there however little they were played: the song it begins with, and those it placed.
    pub(super) must: HashSet<i64>,
    /// The radio's own number: it says which of an artist's many songs are looked at.
    pub(super) seed: u64,
}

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

    /// These tracks and recordings don't play, nor another recording of the same song: the queue has them.
    pub(super) fn leave_out(&mut self, tracks: &HashSet<TrackUid>, recordings: &[i64]) {
        let recordings: HashSet<i64> = recordings.iter().copied().collect();
        let had = |(c, uid): &(MixCandidate, TrackUid)| tracks.contains(uid) || recordings.contains(&c.recording);
        let songs = &mut self.world.songs;
        let names: HashSet<u64> = songs.iter().zip(&self.songs).filter(|(_, c)| had(c)).map(|(s, _)| s.name).collect();
        for song in songs.iter_mut().filter(|s| names.contains(&s.name)) {
            song.weight = 0.0;
        }
    }

    /// These recordings began other radios lately: others that fit as well come before them, the more so the more
    /// radios one began.
    pub(super) fn tire(&mut self, recordings: &[i64]) {
        let mut times: HashMap<i64, i32> = HashMap::new();
        for r in recordings {
            *times.entry(*r).or_default() += 1;
        }
        let mut of: HashMap<u64, i32> = HashMap::new();
        for (song, (c, _)) in self.world.songs.iter().zip(&self.songs) {
            if let Some(n) = times.remove(&c.recording) {
                *of.entry(song.name).or_default() += n;
            }
        }
        for song in &mut self.world.songs {
            if let Some(n) = of.get(&song.name) {
                song.weight *= TIRED.powi((*n).min(TIRED_MOST));
            }
        }
    }

    pub(super) fn place_of(&self) -> HashMap<i64, usize> {
        self.songs.iter().enumerate().map(|(i, (c, _))| (c.recording, i)).collect()
    }
}

pub(super) fn days_ago(now: UnixMs, at: UnixMs) -> u32 {
    u32::try_from(now.0.saturating_sub(at.0) / DAY_MS).unwrap_or(0)
}

impl Radio<'_> {
    /// The world around `start`; for somebody with little music there, some is found first.
    pub(super) async fn grown(
        &self,
        map: Option<&Map>,
        user: UserId,
        start: &Start,
        with: Finder<'_>,
    ) -> Result<Option<Here>> {
        let Some(here) = self.around(map, user, start, with.now).await? else { return Ok(None) };
        if !here.thin() {
            return Ok(Some(here));
        }
        let next: Vec<MapArtist> = here.unmet.iter().filter(|a| !a.songs.is_empty()).take(STOCKED).cloned().collect();
        if !self.found(user, here.guest, &next, with).await? {
            return Ok(None);
        }
        self.here(map, user, start, with.now).await
    }

    /// The world around `start`. `None`: too little is known around them.
    pub(super) async fn here(
        &self,
        map: Option<&Map>,
        user: UserId,
        start: &Start,
        now: UnixMs,
    ) -> Result<Option<Here>> {
        Ok(self.around(map, user, start, now).await?.filter(|h| !h.thin()))
    }

    /// The world around `start`, however small: what a radio that runs already goes on with.
    pub(super) async fn around(
        &self,
        map: Option<&Map>,
        user: UserId,
        start: &Start,
        now: UnixMs,
    ) -> Result<Option<Here>> {
        let starts = &start.artists[..];
        if starts.is_empty() {
            return Ok(None);
        }
        let guest = self.store.is_guest(user).await?;
        let mut around = self.surroundings(map, starts).await?;
        self.with_family(&mut around, starts).await?;
        let mut ours = self.ours(&around, starts).await?;
        self.with_kin(&mut around, &mut ours, user, guest).await?;
        let place = place_each(&around.start, &ours);
        let ids: Vec<Id<Artist>> = ours.values().map(|a| a.id).collect();
        let candidates = with_must(self.store.radio_candidates(user, &ids).await?, &start.must);
        let (of_artist, lately) = plays_of(&candidates, &place);
        let mut each: BTreeMap<usize, Vec<(MixCandidate, Song)>> = BTreeMap::new();
        for c in candidates {
            let Some(at) = c.artist.and_then(|a| place.get(&a)).copied() else { continue };
            let known = radio::known(
                c.taste.heard,
                c.taste.heard_ago_ms.map(|ms| u32::try_from(ms / DAY_MS.unsigned_abs()).unwrap_or(u32::MAX)),
                of_artist.get(&at).copied().unwrap_or(0),
            );
            let song = Song { artist: at, known, weight: c.taste.weight().get(), name: 0 };
            each.entry(at).or_default().push((c, song));
        }
        for songs in each.values_mut() {
            looked_at(songs, start);
        }
        // One the library has under another of the map's names is met; one the user turned away isn't looked for.
        let refused = self.store.exclusions(user, ExclusionScope::ShuffleRadio).await?;
        let known = |a: &RadioArtist| {
            place.get(&a.id.raw()).is_some_and(|at| each.contains_key(at)) || refused.contains(&Target::Artist(a.id))
        };
        let unmet = around.artists.iter().enumerate().filter(|(i, _)| !ours.get(i).is_some_and(known));
        let unmet = unmet.map(|(_, a)| a.clone()).collect();
        let (songs, candidates) = self.named(user, guest, each).await?;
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
            near: strongest(&around.near),
            songs,
            start: around.start.clone(),
            moved: moved.into_iter().map(|(g, s)| (g, if s > 0 { MORE_OF } else { LESS_OF })).collect(),
        };
        Ok(Some(Here { guest, world: both_ways(world), songs: candidates, unmet }))
    }

    /// Where nobody says who is near: the artists the user plays close to the start's, and those of the main one's
    /// genres. They are the library's, so none of them is looked for. What shares a genre isn't a guest's to know.
    async fn with_kin(
        &self,
        around: &mut Surroundings,
        ours: &mut HashMap<usize, RadioArtist>,
        user: UserId,
        guest: bool,
    ) -> Result<()> {
        if ours.len() >= FEW {
            return Ok(());
        }
        let starts: Vec<Id<Artist>> = around.start.iter().filter_map(|at| Some(ours.get(at)?.id)).collect();
        let mut pairs: Vec<(Id<Artist>, Id<Artist>, f64)> = Vec::new();
        for start in starts.iter().take(FAMILIES) {
            let beside = self.store.artists_beside(user, *start, KIN).await?;
            pairs.extend(beside.into_iter().map(|(a, near)| (*start, a, near * BESIDE)));
        }
        if let Some(main) = starts.first().filter(|_| !guest) {
            let also: Vec<Id<Artist>> = pairs.iter().map(|p| p.1).collect();
            let alike = self.store.artists_alike(*main, &also, KIN).await?;
            pairs.extend(alike.into_iter().map(|(a, b, near)| (a, b, near * ALIKE)));
        }
        let mut place: HashMap<i64, usize> = ours.iter().map(|(at, a)| (a.id.raw(), *at)).collect();
        let new: Vec<i64> =
            pairs.iter().flat_map(|p| [p.0.raw(), p.1.raw()]).filter(|a| !place.contains_key(a)).collect();
        for a in self.store.radio_artists(&new).await? {
            if place.contains_key(&a.id.raw()) {
                continue;
            }
            let at = around.artists.len();
            place.insert(a.id.raw(), at);
            let (mbid, key, name) = (a.mbid.clone(), a.key.clone(), a.name.clone());
            around.artists.push(MapArtist { mbid, key, name, ..MapArtist::default() });
            ours.insert(at, a);
        }
        let at = |a: Id<Artist>| place.get(&a.raw()).copied();
        around.near.extend(pairs.iter().filter_map(|(a, b, near)| Some((at(*a)?, at(*b)?, *near))));
        Ok(())
    }

    /// The library's artists around a start, by their places. The start is itself, whatever the map calls it.
    async fn ours(&self, around: &Surroundings, starts: &[RadioArtist]) -> Result<HashMap<usize, RadioArtist>> {
        let on_map: Vec<(Option<String>, String)> =
            around.artists.iter().map(|a| (a.mbid.clone(), a.key.clone())).collect();
        let mut ours = self.store.artists_on_map(&on_map).await?;
        for (at, artist) in places_of(around, starts) {
            ours.entry(at).or_insert_with(|| artist.clone());
        }
        Ok(ours)
    }

    /// The songs with what they are called and the tracks they play as, by their artists.
    async fn named(
        &self,
        user: UserId,
        guest: bool,
        each: BTreeMap<usize, Vec<(MixCandidate, Song)>>,
    ) -> Result<(Vec<Song>, Vec<(MixCandidate, TrackUid)>)> {
        let (candidates, songs): (Vec<_>, Vec<_>) = each.into_values().flatten().unzip();
        let rows = self.store.track_rows(&candidates.iter().map(|c| c.track).collect::<Vec<_>>()).await?;
        let mut uids: HashMap<i64, TrackUid> = rows.iter().map(|r| (r.id.raw(), r.uid)).collect();
        let called: HashMap<i64, (u64, f64)> =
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
        let named = songs
            .into_iter()
            .zip(candidates)
            .filter_map(|(s, c)| {
                let (name, plain) = *called.get(&c.track)?;
                Some((Song { name, weight: s.weight * plain, ..s }, (c, *uids.get(&c.track)?)))
            })
            .unzip();
        Ok(named)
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
            if let Some(mbid) = &a.mbid {
                place.insert(mbid.clone(), s.artists.len());
            }
            s.start.push(s.artists.len());
            s.artists.push(MapArtist {
                mbid: a.mbid.clone(),
                key: a.key.clone(),
                name: a.name.clone(),
                ..MapArtist::default()
            });
        }
        // The start's neighbours: of several artists each has a turn, the nearest of each first.
        let from: Vec<Mbid<Artist>> = s.artists.iter().filter_map(|a| Mbid::parse(a.mbid.as_deref()?).ok()).collect();
        let mut of_each: BTreeMap<usize, Vec<ArtistEdge>> = BTreeMap::new();
        for e in self.store.artist_edges(&from).await? {
            if let Some(at) = place.get(&e.from.to_string()) {
                of_each.entry(*at).or_default().push(e);
            }
        }
        for e in in_turns(of_each) {
            let id = e.to.to_string();
            if s.artists.len() < AROUND && !place.contains_key(&id) {
                place.insert(id.clone(), s.artists.len());
                let key = chorus_domain::key::NameKey::artist(&e.name).as_str().to_owned();
                s.artists.push(MapArtist { mbid: Some(id), key, name: e.name, ..MapArtist::default() });
            }
        }
        // And how near all of them are to each other.
        let all: Vec<Mbid<Artist>> = s.artists.iter().filter_map(|a| Mbid::parse(a.mbid.as_deref()?).ok()).collect();
        for e in self.store.artist_edges(&all).await? {
            if let (Some(a), Some(b)) = (place.get(&e.from.to_string()), place.get(&e.to.to_string())) {
                s.near.push((*a, *b, e.share));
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

/// Where each artist of the library is around: one the map has twice (two of its names lead to one artist) at the
/// start if that is one of its places, else at the nearest.
fn place_each(start: &[usize], ours: &HashMap<usize, RadioArtist>) -> HashMap<i64, usize> {
    let mut at: Vec<usize> = ours.keys().copied().collect();
    at.sort_unstable_by_key(|i| (!start.contains(i), *i));
    let mut place = HashMap::with_capacity(at.len());
    for i in at {
        if let Some(a) = ours.get(&i) {
            place.entry(a.id.raw()).or_insert(i);
        }
    }
    place
}

/// One track of each song ([`one_each`]), where a song of `must` is there as that very recording.
fn with_must(mut all: Vec<MixCandidate>, must: &HashSet<i64>) -> Vec<MixCandidate> {
    let songs: HashSet<i64> = all.iter().filter(|c| must.contains(&c.recording)).map(|c| c.song).collect();
    all.retain(|c| must.contains(&c.recording) || !songs.contains(&c.song));
    one_each(all)
}

/// How often each artist's songs were heard, all in all and [lately](chorus_domain::shuffle::Taste::fond), by place.
fn plays_of(all: &[MixCandidate], place: &HashMap<i64, usize>) -> (HashMap<usize, u32>, HashMap<usize, f64>) {
    let (mut ever, mut lately) = (HashMap::<usize, u32>::new(), HashMap::<usize, f64>::new());
    for c in all {
        if let Some(at) = c.artist.and_then(|a| place.get(&a)) {
            *ever.entry(*at).or_default() += c.taste.heard;
            *lately.entry(*at).or_default() += f64::from(c.taste.fond) / f64::from(FOND_ONE);
        }
    }
    (ever, lately)
}

/// Leave the songs of an artist that are looked at: those that must be there, then the most played; of those played
/// alike, others in every radio.
fn looked_at(songs: &mut Vec<(MixCandidate, Song)>, start: &Start) {
    songs.sort_by_cached_key(|(c, _)| {
        let mut lot = std::hash::DefaultHasher::new();
        (start.seed, c.recording).hash(&mut lot);
        (!start.must.contains(&c.recording), std::cmp::Reverse(c.taste.heard), lot.finish(), c.track)
    });
    songs.truncate(SONGS_EACH);
}

/// How near each pair is; of two words on it the stronger.
fn strongest(near: &[(usize, usize, f64)]) -> HashMap<(usize, usize), f64> {
    let mut out: HashMap<(usize, usize), f64> = HashMap::with_capacity(near.len());
    for (a, b, n) in near {
        let said = out.entry((*a, *b)).or_insert(*n);
        *said = said.max(*n);
    }
    out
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

/// The nearest of each, then the second of each, and so on.
fn in_turns(of_each: BTreeMap<usize, Vec<ArtistEdge>>) -> Vec<ArtistEdge> {
    let mut turns: Vec<(usize, ArtistEdge)> = Vec::new();
    for mut edges in of_each.into_values() {
        edges.sort_by(|a, b| b.share.total_cmp(&a.share).then_with(|| a.to.to_string().cmp(&b.to.to_string())));
        turns.extend(edges.into_iter().enumerate());
    }
    turns.sort_by_key(|t| t.0);
    turns.into_iter().map(|t| t.1).collect()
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

    fn candidate(recording: i64, song: i64, heard: u32) -> MixCandidate {
        let taste = chorus_domain::shuffle::Taste { heard, ..Default::default() };
        MixCandidate { track: recording, artist: Some(1), album: 1, recording, song, plain: recording == song, taste }
    }

    #[test]
    fn a_song_that_began_another_radio_weighs_less_whatever_recording_it_is_and_still_comes() {
        let song = |name: u64| Song { artist: 0, known: radio::Known::New, weight: 1.0, name };
        // The first two are recordings of one song.
        let world = World { songs: vec![song(1), song(1), song(2)], ..World::default() };
        let songs = (1..=3).map(|i| (candidate(i, i, 0), TrackUid::from_u128(1))).collect();
        let mut here = Here { guest: false, world, songs, unmet: Vec::new() };
        here.tire(&[1]);
        assert_eq!(here.world.songs.iter().map(|s| s.weight).collect::<Vec<_>>(), [TIRED, TIRED, 1.0]);
        here.leave_out(&HashSet::new(), &[3]);
        assert_eq!(here.world.songs.iter().map(|s| s.weight).collect::<Vec<_>>(), [TIRED, TIRED, 0.0]);
        for s in &mut here.world.songs {
            s.weight = 1.0;
        }
        // In two radios, once as its other recording; and in more than count.
        here.tire(&[1, 2, 3, 3, 3, 3, 3, 3]);
        let twice = TIRED.powi(2);
        let most = TIRED.powi(TIRED_MOST);
        assert_eq!(here.world.songs.iter().map(|s| s.weight).collect::<Vec<_>>(), [twice, twice, most]);
    }

    #[test]
    fn a_song_that_must_be_there_is_however_little_it_was_played() {
        let song = Song { artist: 0, known: radio::Known::New, weight: 1.0, name: 0 };
        let left = |start: &Start| -> Vec<i64> {
            // Ten are played, the others never.
            let all = (1..=100).map(|i| candidate(i, i, if i <= 10 { 2 } else { 0 }));
            let mut songs: Vec<_> = all.map(|c| (c, song.clone())).collect();
            looked_at(&mut songs, start);
            songs.iter().map(|s| s.0.recording).collect()
        };
        let one = left(&Start { must: HashSet::from([77]), seed: 1, ..Start::default() });
        assert_eq!((one.len(), one[0]), (SONGS_EACH, 77));
        assert!((1..=10).all(|i| one.contains(&i)), "then what is played");
        let other = left(&Start { seed: 2, ..Start::default() });
        assert_ne!(one[11..], other[10..], "of the rest others each time");
    }

    #[test]
    fn a_radio_from_a_concerts_take_begins_with_that_take() {
        let all = vec![candidate(1, 1, 5), candidate(2, 1, 0), candidate(3, 3, 0)];
        let left = |must: &[i64]| -> Vec<i64> {
            with_must(all.clone(), &must.iter().copied().collect()).iter().map(|c| c.recording).collect()
        };
        assert_eq!(left(&[]), [1, 3]);
        assert_eq!(left(&[2]), [2, 3]);
    }

    #[test]
    fn an_artist_the_map_has_twice_has_one_place() {
        let of = |id: i64| RadioArtist { id: Id::from_raw(id), mbid: None, name: String::new(), key: String::new() };
        let ours = HashMap::from([(2, of(1)), (5, of(1)), (3, of(2)), (4, of(2))]);
        assert_eq!(place_each(&[5], &ours), HashMap::from([(1, 5), (2, 3)]));
    }

    #[test]
    fn of_two_words_on_a_pair_the_stronger_counts() {
        let near = strongest(&[(0, 1, 0.9), (0, 1, 0.2), (1, 0, 0.1)]);
        assert_eq!(near, HashMap::from([((0, 1), 0.9), ((1, 0), 0.1)]));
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
