//! Recommendations from what is kept: the user's listens and
//! marks, and the neighbours of artists. Reads the database only: no request waits for a source, and
//! what a source didn't answer is simply missing.

use std::collections::HashMap;

use chorus_domain::entity::Artist;
use chorus_domain::id::{ArtistId, Mbid, UserId};
use chorus_domain::recommend::{
    ArtistTaste, HeardThen, Neighbour, Played, Suggestion, Voice, blend, favourites, rediscover, spread, suggest,
};
use chorus_domain::time::UnixMs;
pub use chorus_metadata::lookup::Related;
use chorus_metadata::model::Source;
use chorus_store::{ArtistEdge, Heard, KnownArtist, TrackRow};

use crate::error::Result;
use crate::services::{area, pass_write};

const DAY_MS: i64 = 86_400_000;
/// Artists whose neighbours are read for one user's suggestions. With 300 the many half-liked ones together
/// outvoted the favourites: 60 found a quarter more of the artists one listener took up later.
const SEEDS: usize = 120;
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
    pub sources: Vec<Source>,
}

/// The sources of near artists, each with its say: ListenBrainz
/// alone found the most artists somebody took up later, so it leads; the catalogue's shared songs
/// count a quarter of it, as the hold-out test set.
const VOICES: [(Source, f64); 3] = [(Source::ListenBrainz, 2.0), (Source::MusicBrainz, 0.5), (Source::Catalogue, 0.5)];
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
const fn strength(r: Related) -> f64 {
    match r {
        Related::Similar | Related::SharedSongs => 1.0,
        Related::Member | Related::MemberOf => 0.8,
        Related::Group | Related::CreditedArtist => 0.0,
    }
}

impl Recommend<'_> {
    pass_write! {
        /// Never suggest this artist to the user again, or do again; `false` if nothing changed.
        fn dismiss_artist(user: UserId, artist: Mbid<Artist>, on: bool) -> bool;
    }

    /// Who is near an artist of the library: bands and members first, then the library's artists with
    /// people in common, then the similar ones and those sharing songs.
    pub async fn related_artists(&self, artist: ArtistId, most: usize) -> Result<Vec<RelatedArtist>> {
        let Some(mbid) = self.store.artist_mbid(artist).await? else { return Ok(Vec::new()) };
        let mut found: Vec<RelatedArtist> = Vec::new();
        for e in self.store.artist_edges(&[mbid]).await? {
            let said = (e.relation, e.source);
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
        let plain = |r: &(Related, Source)| matches!(r.0, Related::Similar | Related::SharedSongs);
        for r in &mut found {
            r.said.sort_by_key(plain);
        }
        let place = |r: &RelatedArtist| match (r.said.first(), r.through.is_empty()) {
            (Some(said), _) if !plain(said) => 0,
            (_, false) => 1,
            _ => 2,
        };
        found.sort_by(|a, b| {
            (place(a).cmp(&place(b)))
                .then_with(|| b.near.total_cmp(&a.near))
                .then_with(|| a.artist.name.cmp(&b.artist.name))
        });
        found.truncate(most);
        let known = self.store.known_artists(&found.iter().map(|r| r.artist.mbid).collect::<Vec<_>>()).await?;
        for r in &mut found {
            r.artist.known = known.get(&r.artist.mbid).cloned();
        }
        Ok(found)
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

    /// Artists the user may like and doesn't know, with why.
    pub async fn artists_for(&self, user: UserId, now: UnixMs, most: usize) -> Result<Vec<SuggestedArtist>> {
        let taste = self.artist_taste(user, now).await?;
        let order = Mbid::uuid;
        let edges = self.store.artist_edges(&favourites(&taste, order, SEEDS)).await?;
        let name_of: HashMap<Mbid<Artist>, &str> = edges.iter().map(|e| (e.to, e.name.as_str())).collect();
        let near = |source| {
            let its = edges.iter().filter(move |e: &&ArtistEdge| e.source == source);
            its.map(|e| Neighbour { from: e.from, to: e.to, near: e.share * strength(e.relation) })
        };
        let mut why: HashMap<Mbid<Artist>, Vec<Mbid<Artist>>> = HashMap::new();
        let voices = VOICES.map(|(source, weight)| {
            let ranked = suggest(&taste, near(source), order, PROPOSED).into_iter().map(|s: Suggestion<_>| {
                // The reasons of the source that leads.
                why.entry(s.artist).or_insert(s.because);
                s.artist
            });
            Voice { source, weight, ranked: ranked.collect() }
        });
        let because = |artist: &Mbid<Artist>| why.get(artist).map(Vec::as_slice).unwrap_or_default();
        let mut found = blend(&voices, PROPOSED);
        spread(&mut found, MOST_PER_REASON, |p| because(&p.item).first().copied());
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
                Some(SuggestedArtist { artist: name(s.item)?, because, sources: s.sources })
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
