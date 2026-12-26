//! Recommendations from what is kept: the user's listens and
//! marks, and the neighbours of artists. Reads the database only: no request waits for a source, and
//! what a source didn't answer is simply missing.

use std::collections::{HashMap, HashSet};

use chorus_domain::entity::Artist;
use chorus_domain::id::{ArtistId, Mbid, UserId};
use chorus_domain::recommend::{
    ArtistTaste, HeardThen, Neighbour, Played, Voice, blend, favourites, rediscover, sides, spread, suggest, vary,
};
use chorus_domain::time::UnixMs;
pub use chorus_metadata::lookup::Related;
use chorus_metadata::map::MapNear;
use chorus_metadata::model::Source;
use chorus_store::{ArtistEdge, Heard, KnownArtist, TrackRow};
use tracing::warn;

use crate::error::Result;
use crate::radio::Map;
use crate::services::{area, pass_write};

const DAY_MS: i64 = 86_400_000;
/// Artists whose neighbours are read for one user's suggestions. With 300 the many half-liked ones together
/// outvoted the favourites: 60 found a quarter more of the artists one listener took up later.
pub(crate) const SEEDS: usize = 120;
/// A song is worth finding again after this long, when it was played this often.
const FORGOTTEN_AFTER_MS: i64 = 270 * DAY_MS;
const PLAYED_OFTEN: u32 = 5;
const FORGOTTEN_POOL: u32 = 500;

/// An artist as a recommendation names them: in the library or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedArtist {
    pub mbid: Mbid<Artist>,
    pub name: String,
    pub known: Option<KnownArtist>,
}

/// What an artist is to another, and who says so.
#[derive(Debug, Clone, PartialEq)]
pub struct RelatedArtist {
    pub artist: NamedArtist,
    /// Every statement, the plainest first (a band before "similar").
    pub said: Vec<(Related, Source)>,
    /// The people both have had, or the bands both were in, by name.
    pub through: Vec<String>,
    /// The nearest of them, 0 to 1.
    pub near: f64,
}

/// An artist to try, and the artists of the user's that lead there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedArtist {
    pub artist: NamedArtist,
    pub because: Vec<NamedArtist>,
    /// Who proposed them.
    pub sources: Vec<String>,
}

/// Who says that artists are near each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Proposer {
    Source(Source),
    /// The map of music: people with the same artists.
    Map,
}

impl Proposer {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Source(s) => s.as_str(),
            Self::Map => "music_map",
        }
    }
}

/// Those who propose artists, each with its say. ListenBrainz found the most artists somebody took up later, but mostly
/// names everybody knows; the map names others. With more than half of ListenBrainz' say it cost right ones
/// (docs/design/DISCOVERY.md, "People with similar taste"). The catalogue's shared songs count a quarter, as the hold-out
/// test set, and so do Last.fm and YouTube Music, which weren't measured. The first two go by what people play, so
/// their reasons come first.
const VOICES: [(Proposer, f64); 6] = [
    (Proposer::Source(Source::ListenBrainz), 2.0),
    (Proposer::Map, 1.0),
    (Proposer::Source(Source::MusicBrainz), 0.5),
    (Proposer::Source(Source::Catalogue), 0.5),
    (Proposer::Source(Source::LastFm), 0.5),
    (Proposer::Source(Source::YouTubeMusic), 0.5),
];
/// Of so many suggestions in a row, so many at most of one side of the user's taste.
pub(crate) const ROW: usize = 20;
const OF_ONE_SIDE: usize = 4;
/// Artists each of them may propose.
const PROPOSED: usize = 100;
/// Suggestions led by the same favourite, whoever proposed them.
const MOST_PER_REASON: usize = 3;

area!(
    /// What to listen to next, and why.
    Recommend,
    recommend
);

/// How much a relation counts: being in the same band says a little less about the music than the
/// same people playing both. Each source has one kind of statement, so this only orders a list.
pub(crate) const fn strength(r: Related) -> f64 {
    match r {
        Related::Similar | Related::SharedSongs => 1.0,
        Related::Member | Related::MemberOf => 0.8,
        Related::Group | Related::CreditedArtist => 0.0,
    }
}

/// What a source's word that two artists are alike counts among an artist's related ones; the words of several add up.
/// ListenBrainz' most, as for suggestions. YouTube Music's list has no numbers, and the catalogue's counts who sang with
/// whom.
const fn word_of(source: Source) -> f64 {
    match source {
        Source::ListenBrainz => 1.0,
        Source::LastFm => 0.8,
        _ => 0.5,
    }
}

impl Recommend<'_> {
    pass_write! {
        /// Never suggest this artist to the user again, or do again; `false` if nothing changed.
        fn dismiss_artist(user: UserId, artist: Mbid<Artist>, on: bool) -> bool;
    }

    /// Whose music is near an artist of the library: the library's artists with people in common first, then the
    /// similar ones and those sharing songs, the ones several sources name before the others. A band's members and an
    /// artist's bands are in [`crate::info::About`] instead: most have no music of their own, and they filled the whole
    /// row (owner, 2026-12-26). Nobody the user turned away is among the similar ones.
    pub async fn related_artists(&self, user: UserId, artist: ArtistId, most: usize) -> Result<Vec<RelatedArtist>> {
        let Some(mbid) = self.store.artist_mbid(artist).await? else { return Ok(Vec::new()) };
        let mut words: HashMap<Mbid<Artist>, f64> = HashMap::new();
        let mut found: Vec<RelatedArtist> = Vec::new();
        for e in self.store.artist_edges(&[mbid]).await? {
            let said = (e.relation, e.source);
            *words.entry(e.to).or_default() += word_of(e.source) * e.share;
            if let Some(r) = found.iter_mut().find(|r| r.artist.mbid == e.to) {
                r.said.push(said);
                r.near = r.near.max(e.share);
            } else {
                let artist = NamedArtist { mbid: e.to, name: e.name, known: None };
                found.push(RelatedArtist { artist, said: vec![said], through: Vec::new(), near: e.share });
            }
        }
        // Only the library's: a session player's every band would bury the rest.
        let family = self.store.shared_members(mbid).await?;
        let ours = self.store.known_artists(&family.iter().map(|f| f.artist).collect::<Vec<_>>()).await?;
        for f in family {
            if let Some(r) = found.iter_mut().find(|r| r.artist.mbid == f.artist) {
                r.through = f.through;
            } else if let Some(known) = ours.get(&f.artist) {
                let artist = NamedArtist { mbid: f.artist, name: known.name.clone(), known: None };
                found.push(RelatedArtist { artist, said: Vec::new(), through: f.through, near: 1.0 });
            }
        }
        let person = |r: &RelatedArtist| r.said.iter().any(|(is, _)| matches!(is, Related::Member | Related::MemberOf));
        found.retain(|r| !person(r));
        let plain = |r: &(Related, Source)| matches!(r.0, Related::Similar | Related::SharedSongs);
        for r in &mut found {
            r.said.sort_by_key(plain);
        }
        let place = |r: &RelatedArtist| u8::from(r.through.is_empty());
        let refused = self.refused_artists(user).await?;
        found.retain(|r| place(r) == 0 || !refused.contains(&r.artist.mbid));
        let word = |r: &RelatedArtist| words.get(&r.artist.mbid).copied().unwrap_or(r.near);
        found.sort_by(|a, b| {
            (place(a).cmp(&place(b)))
                .then_with(|| word(b).total_cmp(&word(a)))
                .then_with(|| a.artist.name.cmp(&b.artist.name))
        });
        found.truncate(most);
        let known = self.store.known_artists(&found.iter().map(|r| r.artist.mbid).collect::<Vec<_>>()).await?;
        for r in &mut found {
            r.artist.known = known.get(&r.artist.mbid).cloned();
        }
        Ok(found)
    }

    /// Whom the user never wants suggested: dismissed, left out of recommendations, or with a single star.
    pub(crate) async fn refused_artists(&self, user: UserId) -> Result<HashSet<Mbid<Artist>>> {
        let mut refused: HashSet<_> = self.store.dismissed_artists(user).await?.into_iter().collect();
        let marks = self.store.artist_marks(user).await?;
        refused.extend(marks.iter().filter(|m| m.excluded || m.stars == Some(1)).map(|m| m.artist));
        Ok(refused)
    }

    /// Everything known of the user's feelings about artists, by MusicBrainz id.
    pub async fn artist_taste(&self, user: UserId, now: UnixMs) -> Result<HashMap<Mbid<Artist>, ArtistTaste>> {
        let mut taste: HashMap<Mbid<Artist>, ArtistTaste> = HashMap::new();
        for h in self.store.artists_heard(user, now).await? {
            taste
                .entry(h.artist)
                .or_default()
                .hear(h.periods_ago, HeardThen { listens: h.listens, days: h.days, counted: h.counted });
        }
        for m in self.store.artist_marks(user).await? {
            let t = taste.entry(m.artist).or_default();
            (t.loved_songs, t.stars, t.starred, t.refused) = (m.loved_songs, m.stars, m.starred, m.excluded);
        }
        for m in self.store.dismissed_artists(user).await? {
            taste.entry(m).or_default().refused = true;
        }
        // What radios and skips taught: gently.
        let leans = crate::radio::leans(self.store, user, now).await?;
        for (artist, mbid) in self.store.mbids_of_artists(&leans.keys().copied().collect::<Vec<_>>()).await? {
            taste.entry(mbid).or_default().lean = leans.get(&artist).map_or(0.0, |l| l.0);
        }
        Ok(taste)
    }

    /// What the map says of these artists; nothing without one.
    pub(crate) async fn near_on(map: Option<&Map>, artists: &[Mbid<Artist>]) -> Vec<MapNear> {
        let Some(map) = map else { return Vec::new() };
        let ids: Vec<String> = artists.iter().map(ToString::to_string).collect();
        map.near_each(&ids).await.unwrap_or_else(|e| {
            warn!(error = %e, "the music map could not be read");
            Vec::new()
        })
    }

    /// Artists the user may like and doesn't know, with why. The map of music, where there is one, has its say beside
    /// the sources, and the list then shows the different sides of the user's taste.
    pub async fn artists_for(
        &self,
        map: Option<&Map>,
        user: UserId,
        now: UnixMs,
        most: usize,
    ) -> Result<Vec<SuggestedArtist>> {
        let taste = self.artist_taste(user, now).await?;
        let order = Mbid::uuid;
        let liked = favourites(&taste, order, SEEDS);
        let edges = self.store.artist_edges(&liked).await?;
        let on_map = Self::near_on(map, &liked).await;
        let id = |mbid: &str| Mbid::<Artist>::parse(mbid).ok();
        let beside: Vec<Neighbour<Mbid<Artist>>> = on_map
            .iter()
            .filter_map(|n| Some(Neighbour { from: id(&n.from)?, to: id(&n.to)?, near: n.near }))
            .collect();
        let mut name_of: HashMap<Mbid<Artist>, &str> = HashMap::new();
        for n in &on_map {
            name_of.extend(id(&n.from).map(|m| (m, n.from_name.as_str())));
            name_of.extend(id(&n.to).map(|m| (m, n.name.as_str())));
        }
        name_of.extend(edges.iter().map(|e| (e.to, e.name.as_str())));
        let near = |by: Proposer| -> Vec<Neighbour<Mbid<Artist>>> {
            let Proposer::Source(source) = by else { return beside.clone() };
            let its = edges.iter().filter(|e: &&ArtistEdge| e.source == source);
            its.map(|e| Neighbour { from: e.from, to: e.to, near: e.share * strength(e.relation) }).collect()
        };
        let mut why: HashMap<Mbid<Artist>, Vec<Mbid<Artist>>> = HashMap::new();
        let voices = VOICES.map(|(source, weight)| {
            let ranked = suggest(&taste, near(source), order, PROPOSED).into_iter().map(|s| {
                // The reasons of the source that leads.
                why.entry(s.artist).or_insert(s.because);
                s.artist
            });
            Voice { source, weight, ranked: ranked.collect() }
        });
        let because = |artist: &Mbid<Artist>| why.get(artist).map(Vec::as_slice).unwrap_or_default();
        let mut found = blend(&voices, PROPOSED * 2);
        spread(&mut found, MOST_PER_REASON, |p| because(&p.item).first().copied());
        if !beside.is_empty() {
            let pairs: HashSet<(Mbid<Artist>, Mbid<Artist>)> = beside.iter().map(|n| (n.from, n.to)).collect();
            let side = sides(&liked, |a, b| pairs.contains(&(a, b)));
            found = vary(found, ROW, OF_ONE_SIDE, |p| side.get(because(&p.item).first()?).copied());
        }
        found.truncate(most);
        let named: Vec<Mbid<Artist>> =
            found.iter().flat_map(|p| std::iter::once(p.item).chain(because(&p.item).iter().copied())).collect();
        let known = self.store.known_artists(&named).await?;
        // A favourite outside the library may have no name here; the suggestion then has one reason less.
        let name = |mbid: Mbid<Artist>| {
            let known = known.get(&mbid).cloned();
            let name = known.as_ref().map(|k| k.name.clone()).or_else(|| Some((*name_of.get(&mbid)?).to_owned()))?;
            Some(NamedArtist { mbid, name, known })
        };
        Ok(found
            .into_iter()
            .filter_map(|s| {
                let because = because(&s.item).iter().copied().filter_map(name).collect();
                Some(SuggestedArtist {
                    artist: name(s.item)?,
                    because,
                    sources: s.sources.iter().map(|p| p.as_str().to_owned()).collect(),
                })
            })
            .collect())
    }

    /// Songs the user played a lot and not for long; others every day.
    pub async fn songs_to_rediscover(&self, user: UserId, now: UnixMs, most: usize) -> Result<Vec<Heard<TrackRow>>> {
        let before = UnixMs(now.0 - FORGOTTEN_AFTER_MS);
        let pool = self.store.forgotten_songs(user, before, PLAYED_OFTEN, FORGOTTEN_POOL).await?;
        let songs: Vec<Played> =
            pool.iter().map(|f| Played { song: f.track, artist: f.artist, plays: f.plays }).collect();
        let day = u64::try_from(now.0 / DAY_MS).unwrap_or(0);
        let picked = rediscover(&songs, day, most);
        let picked: Vec<_> = picked.iter().filter_map(|id| pool.iter().find(|f| f.track == *id).copied()).collect();
        Ok(self.store.heard_again(&picked).await?)
    }
}
