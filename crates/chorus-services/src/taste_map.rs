//! One's music as a map (docs/design/TASTE-MAP.md): made in the background, shown with the plays counted afresh and the
//! day's suggestions beside whom they are suggested for.

use std::collections::{BTreeMap, HashMap, HashSet};

use chorus_domain::entity::Artist;
use chorus_domain::id::{Mbid, UserId};
use chorus_domain::key::NameKey;
use chorus_domain::taste_map::{Near, Spot, beside, lay_out};
use chorus_domain::time::UnixMs;
use chorus_metadata::map::MapName;
use chorus_store::ArtistYear;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::error::{Result, ServiceError};
use crate::radio::Map;
use crate::recommend::{NamedArtist, Recommend, strength};
use crate::services::write;

/// Artists with a place: the most played.
const PLACES: usize = 300;
/// Suggested artists shown among them.
const FRESH: usize = 20;
/// How large a suggested artist is.
const FRESH_RADIUS: f64 = 0.4;
/// An area is called by a genre that at least one in so many of its artists have.
const SHARED_BY: usize = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeptPlace {
    mbid: Mbid<Artist>,
    name: String,
    x: f64,
    y: f64,
    radius: f64,
    area: usize,
    /// The plays of each year, as they were then. None in a map from before they were kept.
    #[serde(default)]
    years: Vec<(i32, u32)>,
}

/// Counting the plays of every year takes a third of a second of a hundred thousand listens, and seconds on a busy
/// server: those of past years are kept, and only those since the year it was made in are counted when it is shown.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct KeptMap {
    /// The plays it was made from: with no more of them there is nothing new to draw.
    plays: u64,
    places: Vec<KeptPlace>,
    areas: Vec<Area>,
}

/// Artists who belong together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    /// The genre that tells it from the others, when there is one.
    pub genre: Option<String>,
    /// Its most played artists, two at most.
    pub artists: Vec<String>,
}

impl KeptMap {
    fn has_years(&self) -> bool {
        self.places.iter().any(|p| !p.years.is_empty())
    }
}

/// An artist's place.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub artist: NamedArtist,
    pub x: f64,
    pub y: f64,
    /// For all the plays together.
    pub radius: f64,
    /// Its place in [`TasteMap::areas`].
    pub area: usize,
    /// The plays of each year that has any.
    pub years: Vec<(i32, u32)>,
}

/// A suggested artist, beside those they are suggested for.
#[derive(Debug, Clone, PartialEq)]
pub struct FreshPlace {
    pub artist: NamedArtist,
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    pub because: Vec<Mbid<Artist>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TasteMap {
    /// `None`: not made yet.
    pub made_at: Option<UnixMs>,
    /// The most played first.
    pub places: Vec<Place>,
    pub areas: Vec<Area>,
    pub fresh: Vec<FreshPlace>,
}

/// An artist the user played, all years together.
struct Played {
    mbid: Mbid<Artist>,
    name: String,
    plays: u32,
}

/// The first moment of the year `at` is in, and that year (UTC).
fn year_of(at: UnixMs) -> (UnixMs, i32) {
    let date = at.date();
    let year = date.split('-').next().unwrap_or_default();
    (UnixMs::of_date(year).unwrap_or(UnixMs(0)), year.parse().unwrap_or_default())
}

type Years = HashMap<Mbid<Artist>, Vec<(i32, u32)>>;

fn by_artist(years: &[ArtistYear]) -> Years {
    let mut of = Years::new();
    for y in years {
        of.entry(y.artist).or_default().push((y.year, y.listens));
    }
    of
}

/// The most played first.
fn most_played(years: Vec<ArtistYear>) -> Vec<Played> {
    let mut all: HashMap<Mbid<Artist>, Played> = HashMap::new();
    for y in years {
        let of = all.entry(y.artist).or_insert(Played { mbid: y.artist, name: y.name, plays: 0 });
        of.plays = of.plays.saturating_add(y.listens);
    }
    let mut all: Vec<Played> = all.into_values().collect();
    all.sort_by(|a, b| b.plays.cmp(&a.plays).then_with(|| a.mbid.uuid().cmp(&b.mbid.uuid())));
    all.truncate(PLACES);
    all
}

/// The areas in the order of their most played artist, and each spot's place in that list.
fn numbered(spots: &[Spot]) -> (usize, Vec<usize>) {
    let mut order: HashMap<usize, usize> = HashMap::new();
    let of = spots
        .iter()
        .map(|s| {
            let next = order.len();
            *order.entry(s.area).or_insert(next)
        })
        .collect();
    (order.len(), of)
}

/// What to call each area: the genre that is common in it and rare elsewhere, each genre once.
fn named(areas: usize, of: &[usize], played: &[Played], genres: &HashMap<String, Vec<String>>) -> Vec<Area> {
    let none = Vec::new();
    let its = |p: &Played| genres.get(&p.mbid.to_string()).unwrap_or(&none).iter().collect::<HashSet<_>>();
    let mut everywhere: BTreeMap<&String, usize> = BTreeMap::new();
    for g in played.iter().flat_map(its) {
        *everywhere.entry(g).or_default() += 1;
    }
    let mut taken: HashSet<&String> = HashSet::new();
    let mut out = Vec::new();
    for area in 0..areas {
        let here: Vec<&Played> = of.iter().zip(played).filter(|(a, _)| **a == area).map(|(_, p)| p).collect();
        let mut count: BTreeMap<&String, usize> = BTreeMap::new();
        for g in here.iter().flat_map(|p| its(p)) {
            *count.entry(g).or_default() += 1;
        }
        let genre = count
            .into_iter()
            .filter(|(g, n)| *n >= 2 && n * SHARED_BY >= here.len() && !taken.contains(g))
            // n²/all: how much of the area it covers, times how much of the genre is here. The products compare exactly.
            .max_by(|(a, n), (b, m)| (n * n * everywhere[b]).cmp(&(m * m * everywhere[a])).then_with(|| b.cmp(a)))
            .map(|(g, _)| g);
        taken.extend(genre);
        out.push(Area { genre: genre.cloned(), artists: here.iter().take(2).map(|p| p.name.clone()).collect() });
    }
    out
}

impl Recommend<'_> {
    /// Whom each of these artists is near to, by a number that is the same for the same artist, and the number of each.
    async fn nearness(&self, map: Option<&Map>, ids: &[Mbid<Artist>]) -> Result<(Vec<u64>, Vec<Vec<Near>>)> {
        let mut number: HashMap<String, u64> = HashMap::new();
        let mut of = |mbid: String| {
            let next = u64::try_from(number.len()).unwrap_or(u64::MAX);
            *number.entry(mbid).or_insert(next)
        };
        let me: Vec<u64> = ids.iter().map(|m| of(m.to_string())).collect();
        let mut near = vec![Vec::new(); ids.len()];
        let mut tell = |from: u64, to: u64, how: f64| {
            // The ids were numbered first, so a number is also the place in the list.
            if let Some(list) = usize::try_from(from).ok().and_then(|i| near.get_mut(i)) {
                list.push((to, how));
            }
        };
        let on_map = Self::near_on(map, ids).await;
        if on_map.is_empty() {
            for e in self.store.artist_edges(ids).await? {
                tell(of(e.from.to_string()), of(e.to.to_string()), e.share * strength(e.relation));
            }
        } else {
            for n in on_map {
                tell(of(n.from), of(n.to), n.near);
            }
        }
        Ok((me, near))
    }

    /// The genres the map of music files these artists under, by MusicBrainz id.
    async fn genres_on(map: Option<&Map>, played: &[Played]) -> HashMap<String, Vec<String>> {
        let Some(map) = map else { return HashMap::new() };
        let names: Vec<MapName> = played
            .iter()
            .map(|p| MapName { mbid: Some(p.mbid.to_string()), key: NameKey::artist(&p.name).to_string() })
            .collect();
        match map.around(&names, names.len()).await {
            Ok(all) => all.artists.into_iter().filter_map(|a| Some((a.mbid?, a.genres))).collect(),
            Err(e) => {
                warn!(error = %e, "the music map could not be read");
                HashMap::new()
            }
        }
    }

    async fn kept_map(&self, user: UserId) -> Result<Option<(UnixMs, KeptMap)>> {
        let Some((at, map)) = self.store.taste_map(user).await? else { return Ok(None) };
        // One an older chorus made is made again.
        Ok(serde_json::from_str(&map).ok().map(|m| (at, m)))
    }

    /// Make the user's map again, from the places of the one before. `false`: nothing was played since.
    pub async fn make_taste_map(&self, map: Option<&Map>, user: UserId) -> Result<bool> {
        let years = self.store.artist_years(user, UnixMs(i64::MIN)).await?;
        let plays = years.iter().map(|y| u64::from(y.listens)).sum();
        let before = self.kept_map(user).await?.map(|(_, m)| m).unwrap_or_default();
        if before.plays == plays && (before.places.is_empty() || before.has_years()) {
            return Ok(false);
        }
        let mut of_year = by_artist(&years);
        let played = most_played(years);
        let ids: Vec<Mbid<Artist>> = played.iter().map(|p| p.mbid).collect();
        let (me, near) = self.nearness(map, &ids).await?;
        let stood: HashMap<Mbid<Artist>, (f64, f64)> = before.places.iter().map(|p| (p.mbid, (p.x, p.y))).collect();
        let stood: Vec<Option<(f64, f64)>> = ids.iter().map(|m| stood.get(m).copied()).collect();
        let counts: Vec<u32> = played.iter().map(|p| p.plays).collect();
        let spots = tokio::task::spawn_blocking(move || lay_out(&counts, &me, &near, &stood))
            .await
            .map_err(|e| ServiceError::Refused(format!("the music map broke off: {e}")))?;
        let (areas, of) = numbered(&spots);
        let areas = named(areas, &of, &played, &Self::genres_on(map, &played).await);
        let place = |((p, s), area): ((Played, Spot), usize)| KeptPlace {
            years: of_year.remove(&p.mbid).unwrap_or_default(),
            mbid: p.mbid,
            name: p.name,
            x: s.x,
            y: s.y,
            radius: s.radius,
            area,
        };
        let places: Vec<KeptPlace> = played.into_iter().zip(spots).zip(of).map(place).collect();
        info!(user = user.raw(), artists = places.len(), areas = areas.len(), "music map made");
        let made = serde_json::to_string(&KeptMap { plays, places, areas })
            .map_err(|e| ServiceError::Refused(format!("the music map can't be kept: {e}")))?;
        write(self.store, async |tx| tx.put_taste_map(user, &made).await).await?;
        Ok(true)
    }

    /// The user's map as it was last made, with today's plays and suggestions.
    pub async fn taste_map(&self, map: Option<&Map>, user: UserId, now: UnixMs) -> Result<TasteMap> {
        let Some((at, kept)) = self.kept_map(user).await? else { return Ok(TasteMap::default()) };
        let ids: Vec<Mbid<Artist>> = kept.places.iter().map(|p| p.mbid).collect();
        let mut known = self.store.known_artists(&ids).await?;
        // From the year it was made in, not the one it is now: the plays since then are in neither, at New Year.
        let (since, this) = year_of(at);
        let since = if kept.has_years() { since } else { UnixMs(i64::MIN) };
        let mut new = by_artist(&self.store.artist_years(user, since).await?);
        let at_of: HashMap<Mbid<Artist>, (f64, f64)> = kept.places.iter().map(|p| (p.mbid, (p.x, p.y))).collect();
        let mut full: Vec<(f64, f64, f64)> = kept.places.iter().map(|p| (p.x, p.y, p.radius)).collect();
        let mut fresh = Vec::new();
        for s in self.artists_to_try(map, user, now, FRESH).await? {
            let because: Vec<Mbid<Artist>> =
                s.because.iter().map(|a| a.mbid).filter(|m| at_of.contains_key(m)).collect();
            // Beside the strongest reason: between two far from each other would be beside neither.
            let Some(near) = because.first().and_then(|m| at_of.get(m)) else { continue };
            if at_of.contains_key(&s.artist.mbid) {
                continue;
            }
            let (x, y) = beside(&full, *near, FRESH_RADIUS);
            full.push((x, y, FRESH_RADIUS));
            fresh.push(FreshPlace { artist: s.artist, x, y, radius: FRESH_RADIUS, because });
        }
        let place = |p: KeptPlace| {
            let known = known.remove(&p.mbid);
            let name = known.as_ref().map_or(p.name, |k| k.name.clone());
            let mut years: Vec<(i32, u32)> = p.years.into_iter().filter(|(year, _)| *year < this).collect();
            years.extend(new.remove(&p.mbid).unwrap_or_default());
            let artist = NamedArtist { mbid: p.mbid, name, known };
            Place { artist, x: p.x, y: p.y, radius: p.radius, area: p.area, years }
        };
        Ok(TasteMap {
            made_at: Some(at),
            places: kept.places.into_iter().map(place).collect(),
            areas: kept.areas,
            fresh,
        })
    }
}
