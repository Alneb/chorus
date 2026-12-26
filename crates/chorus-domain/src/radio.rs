//! What a radio plays next (docs/design/RADIO.md). Pure rules: the caller brings the music around the
//! start ([`World`]), what was played and how it went ([`Step`]), and gets the next songs with a reason
//! each. The same input gives the same songs, so a plan made again after a reload doesn't jump.
//!
//! * **What is near** comes from people who play both artists. Genres only keep a step from jumping.
//! * **The way goes on from songs that were heard**, never from a skipped one.
//! * **It opens slowly:** the freedom to leave the start grows song by song.
//! * **One skip is a weak hint.** It makes the artist a little rarer. A genre moves only when several of
//!   its artists went worse than the rest of the radio. Only what the user hid never plays.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};

use rand_pcg::Pcg64Mcg;
use rand_pcg::rand_core::Rng;
use serde::{Deserialize, Serialize};

use crate::listen::EndReason;
use crate::matching;
use crate::title::{RecordingVersion, Title};

/// Songs that stay as they are when the plan changes.
pub const FIXED: usize = 3;
/// Songs a plan shows, the fixed ones included.
pub const SHOWN: usize = 10;
/// Songs between two of one artist.
const RESTS: usize = 9;
/// And while nobody could come so: a radio among few artists would end with songs left. Never one twice in a row.
const RESTS_LESS: [usize; 3] = [5, 3, 2];
/// Fewest songs before the start's artist comes back, and how many more it may take.
const RETURNS_AFTER: usize = 3;
const RETURNS_WITHIN: u64 = 4;
/// Different artists of a genre before it says anything.
const GENRE_SAYS_AFTER: u32 = 3;
/// The best artists one of the next songs is drawn from.
const DRAWN_FROM: usize = 10;
/// Genres too wide to join two artists by.
const WIDE: [&str; 8] = ["rock", "pop", "alternative", "indie", "electronic", "world", "singer-songwriter", "pop rock"];
/// Words that make two genres family: "ska punk" and "punk rock".
const FAMILIES: [&str; 22] = [
    "ska",
    "punk",
    "folk",
    "celtic",
    "metal",
    "jazz",
    "flamenco",
    "progressive",
    "rap",
    "hip hop",
    "reggae",
    "psychedelic",
    "wave",
    "urbano",
    "soul",
    "funk",
    "blues",
    "country",
    "house",
    "techno",
    "classical",
    "indie",
];

/// Words of an upload that is about a song.
const TALK: [&str; 9] =
    ["reaction", "reaccion", "reacciona", "tutorial", "karaoke", "entrevista", "interview", "trailer", "podcast"];

/// The three controls, 0 to 100.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Controls {
    /// 0 stays close to the start, 100 is a journey.
    pub wander: u8,
    /// 0 plays what the user knows, 100 what they never met.
    pub fresh: u8,
    /// 0: any language. 100: the start's.
    pub language: u8,
}

impl Default for Controls {
    /// Mostly known music (owner, 2026-12-23): about two songs of three.
    fn default() -> Self {
        Self { wander: 35, fresh: 35, language: 30 }
    }
}

impl Controls {
    /// A radio for finding music: mostly songs they never heard, in any language.
    pub const DISCOVERS: Self = Self { wander: 60, fresh: 90, language: 0 };

    /// Each at most 100.
    #[must_use]
    pub fn checked(self) -> Self {
        Self { wander: self.wander.min(100), fresh: self.fresh.min(100), language: self.language.min(100) }
    }
}

crate::wire_enum! {
    /// What a radio started from.
    pub enum RadioFrom {
        Song = "song",
        Album = "album",
        Artist = "artist",
        Playlist = "playlist",
        Genre = "genre",
        /// The queue that ended.
        Queue = "queue",
        /// The whole taste of who listens: one favourite, another each time.
        Taste = "taste",
    }
}

crate::wire_enum! {
    /// How well the user knows a song.
    pub enum Known {
        /// Played a lot, lately too.
        Often = "often",
        /// Played a lot once.
        Once = "once",
        /// Heard a few times.
        Little = "little",
        /// A song they don't know by an artist they do.
        Artist = "artist",
        New = "new",
    }
}

impl Known {
    /// Whether the user heard the song before.
    pub const fn is_heard(self) -> bool {
        matches!(self, Self::Often | Self::Once | Self::Little)
    }

    const fn share(self) -> f64 {
        match self {
            Self::Often | Self::Once => 1.0,
            Self::Little => 0.8,
            Self::Artist => 0.4,
            Self::New => 0.0,
        }
    }
}

/// An artist around the start.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Around {
    pub name: String,
    /// What people say they play.
    pub genres: Vec<String>,
    /// What only a catalogue says, or their neighbours: a hint.
    pub hints: Vec<String>,
    pub languages: Vec<String>,
    /// How the user stands to them, -3 (skipped again and again) to 2 (heard, loved, "more").
    pub lean: f64,
    /// How much they are played by the user next to everybody else, 0 to 1.
    pub liked: f64,
}

/// A song that can play.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    /// Its artist in [`World::artists`].
    pub artist: usize,
    pub known: Known,
    /// Its own weight for the user, 1 neutral: loved more, heard an hour ago less.
    pub weight: f64,
    /// What it is called, as a number: another recording of a song isn't another song ([`Self::called`]).
    pub name: u64,
}

impl Song {
    /// The number of a title: the same for every recording and upload of a song, whatever stands behind its name, or
    /// before it when that is only the artist.
    pub fn called(title: &str, artist: &str) -> u64 {
        // What an upload's own page puts before the name.
        let title = title.strip_prefix("Topic - ").unwrap_or(title);
        let by = matching::fold(artist);
        let parts = [" - ", " \u{2013} ", " \u{b7} "]
            .into_iter()
            .fold(vec![title], |all, mark| all.into_iter().flat_map(|part| part.split(mark)).collect());
        let name = parts.iter().copied().find(|part| matching::fold(part) != by).unwrap_or(title);
        let name = name.split(['(', '[', '|']).next().filter(|n| !n.trim().is_empty()).unwrap_or(title);
        let mut hash = std::hash::DefaultHasher::new();
        Title::parse(name).core_key().hash(&mut hash);
        hash.finish()
    }

    /// How much a title promises the song itself, 1 for a plain one: a take on stage or a remix comes a little less,
    /// and somebody talking over it hardly.
    pub fn plain(title: &str) -> f64 {
        let words = matching::fold(title);
        if words.split_whitespace().any(|w| TALK.contains(&w)) {
            0.01
        } else if Title::parse(title).version() == RecordingVersion::Original {
            1.0
        } else {
            0.6
        }
    }
}

/// The music around a start.
#[derive(Debug, Clone, Default)]
pub struct World {
    pub artists: Vec<Around>,
    /// How near two artists are, 0 to about 1.5, by their places; both ways.
    pub near: HashMap<(usize, usize), f64>,
    pub songs: Vec<Song>,
    /// The artists it starts from: one, or the main ones of a playlist or genre.
    pub start: Vec<usize>,
    /// Genres the user moved by hand: above 0 more, below 0 less.
    pub moved: BTreeMap<String, f64>,
}

/// How a song went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Went {
    /// It plays, or nothing is known.
    Open,
    Loved,
    Heard,
    /// Skipped after a good part of it.
    Left,
    /// Skipped at once.
    Skipped,
    /// Taken out before it played.
    Removed,
    /// Moved nearer by hand, and it hasn't played yet: it could be good.
    Raised,
    /// Moved further away by hand, and it hasn't played yet.
    Lowered,
}

impl Went {
    /// What it says of the artist. A skip is a mood as often as an opinion (owner, 2026-12-26): it says about as much
    /// as a song heard to its end.
    pub const fn says(self) -> f64 {
        match self {
            Self::Open => 0.0,
            Self::Loved => 1.5,
            Self::Heard => 0.5,
            Self::Left | Self::Removed => -0.3,
            Self::Skipped => -0.6,
            Self::Raised => 0.2,
            Self::Lowered => -0.1,
        }
    }

    /// Whether the song had its chance: it played, or was turned away.
    const fn is_an_answer(self) -> bool {
        !matches!(self, Self::Open | Self::Raised | Self::Lowered)
    }
}

/// Of a song: heard to here is a yes, left before here is a no (between them, a change of mood).
const HEARD_FROM: f64 = 0.8;
const SKIPPED_BEFORE: f64 = 0.35;
/// What was said of an artist counts half as much after this many days.
const FADES_DAYS: f64 = 45.0;
/// What is learned of an artist from plays stays between these, up and down. By hand it goes a step further down.
const LEARNED_MOST: f64 = 2.0;
/// All that a radio learned by itself together makes nobody more than twice as likely, nor less than half (as `ln`).
const AT_MOST_TWICE: f64 = std::f64::consts::LN_2;
/// Plays of one artist that count on one day: one evening is one opinion.
const COUNTED_A_DAY: usize = 2;
/// Played this often, a song is known well.
const OFTEN: u32 = 5;
/// Not played for so long, it was once.
const ONCE_AFTER_DAYS: u32 = 270;
/// An artist heard this often is known, whatever song comes.
const KNOWS_ARTIST: u32 = 8;

impl Went {
    /// How a playthrough went.
    pub fn of(ended: EndReason, heard_ms: u64, duration_ms: Option<u64>) -> Self {
        #[expect(clippy::cast_precision_loss, reason = "a song's length")]
        let part = duration_ms.filter(|d| *d > 0).map(|d| heard_ms as f64 / d as f64);
        match (ended, part) {
            (EndReason::Completed, _) => Self::Heard,
            (EndReason::Skipped, Some(p)) if p >= HEARD_FROM => Self::Heard,
            (EndReason::Skipped, Some(p)) if p >= SKIPPED_BEFORE => Self::Left,
            // Of unknown length: a minute isn't a skip at once.
            (EndReason::Skipped, None) if heard_ms >= 60_000 => Self::Left,
            (EndReason::Skipped, _) => Self::Skipped,
            // The app was closed, or the song failed: no opinion.
            (EndReason::Stopped | EndReason::Error, _) => Self::Open,
        }
    }
}

/// How the user stands to an artist ([`Around::lean`]) by how their songs went, `(days ago, how)`: what is old
/// fades, and an evening of one artist counts as a few songs.
pub fn lean(went: impl IntoIterator<Item = (u32, Went)>) -> f64 {
    let mut days: BTreeMap<u32, Vec<f64>> = BTreeMap::new();
    for (ago, w) in went {
        if w != Went::Open {
            days.entry(ago).or_default().push(w.says());
        }
    }
    let of_day = |(ago, says): (u32, Vec<f64>)| {
        let mean = says.iter().sum::<f64>() / count(says.len());
        mean * count(says.len().min(COUNTED_A_DAY)) * 0.5_f64.powf(f64::from(ago) / FADES_DAYS)
    };
    days.into_iter().map(of_day).sum::<f64>().clamp(-LEARNED_MOST, LEARNED_MOST)
}

/// What a [`lean`] does to an artist's weight outside the radio, in mixes and suggestions: a third more at best, a
/// third less at worst. It never hides anybody; only the user's own buttons do.
pub fn nudge(lean: f64) -> f64 {
    1.15_f64.powf(lean.clamp(-3.0, 2.0))
}

/// How well a song is known: its plays, the last one's age, and all plays of its artist.
pub const fn known(plays: u32, last_days_ago: Option<u32>, of_artist: u32) -> Known {
    match (plays, last_days_ago) {
        (OFTEN.., Some(ONCE_AFTER_DAYS..)) => Known::Once,
        (OFTEN.., _) => Known::Often,
        (1.., _) => Known::Little,
        (0, _) if of_artist >= KNOWS_ARTIST => Known::Artist,
        (0, _) => Known::New,
    }
}

/// A song the radio played, by its place in [`World::songs`]; one that is no longer there only counts as played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub song: usize,
    /// It was a return to the start.
    pub back: bool,
    pub went: Went,
}

/// Why a song is next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Reason {
    /// Back to where the radio began.
    Back { to: String },
    /// People who play `from` play this artist too.
    Near { from: String, both: Vec<String> },
}

/// A song of the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub song: usize,
    pub back: bool,
    pub why: Reason,
}

/// How a genre went in this radio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GenreWent {
    /// Different artists of it that were heard, and skipped.
    pub heard: u32,
    pub skipped: u32,
    /// -0.7 to 0.7, or what the user set.
    pub lean: f64,
    pub by_hand: bool,
}

/// The state a plan walks through.
#[derive(Debug, Clone)]
struct Walk {
    /// The songs that played, and what they are called: another band's cover isn't new either.
    used: HashSet<usize>,
    names: HashSet<u64>,
    last: HashMap<usize, usize>,
    /// The artists the way goes on from, the newest last.
    trail: Vec<usize>,
    known: Vec<f64>,
    since: usize,
    due: usize,
    len: usize,
}

struct Radio<'a> {
    world: &'a World,
    wander: f64,
    fresh: f64,
    language: f64,
    seed: u64,
    genres: BTreeMap<String, GenreWent>,
    /// Genres of what was heard here.
    heard: BTreeSet<&'a str>,
}

/// The next songs after `past`: first `keep` as they are, then new ones until there are `most`. Fewer when
/// nothing near is left.
pub fn plan(world: &World, controls: Controls, past: &[Step], keep: &[Pick], most: usize, seed: u64) -> Vec<Pick> {
    let share = |v: u8| f64::from(v.min(100)) / 100.0;
    let radio = Radio {
        world,
        wander: share(controls.wander),
        fresh: share(controls.fresh),
        language: share(controls.language),
        seed,
        genres: genres(world, past),
        heard: past
            .iter()
            .filter(|s| s.went.says() > 0.0)
            .filter_map(|s| world.artist_of(s.song))
            .flat_map(|a| a.genres.iter().map(String::as_str).filter(|g| !is_wide(g)))
            .collect(),
    };
    let mut walk = radio.begin();
    for s in past {
        radio.step(&mut walk, s.song, s.back, s.went);
    }
    let mut out: Vec<Pick> = Vec::with_capacity(most);
    for p in keep.iter().take(most) {
        // A planned song counts as if it will be heard.
        radio.step(&mut walk, p.song, p.back, Went::Heard);
        out.push(p.clone());
    }
    while out.len() < most {
        let Some(p) = radio.pick(&walk) else { break };
        radio.step(&mut walk, p.song, p.back, Went::Heard);
        out.push(p);
    }
    out
}

/// How each genre went, those with enough to say. Against the rest of this radio: somebody who skips half of
/// everything has nothing against a genre of which they skip half.
pub fn genres(world: &World, past: &[Step]) -> BTreeMap<String, GenreWent> {
    // Each artist speaks once, with how they went last.
    let mut said: BTreeMap<usize, bool> = BTreeMap::new();
    for s in past.iter().filter(|s| s.went.is_an_answer()) {
        if let Some(song) = world.songs.get(s.song).filter(|g| !world.start.contains(&g.artist)) {
            said.insert(song.artist, s.went.says() > 0.0);
        }
    }
    let mut of: BTreeMap<&str, (u32, u32)> = BTreeMap::new();
    let (mut heard, mut skipped) = (0_u32, 0_u32);
    for (artist, good) in said {
        let each: BTreeSet<&str> =
            world.artists.get(artist).into_iter().flat_map(|a| a.genres.iter().map(String::as_str)).collect();
        if good {
            heard += 1;
        } else {
            skipped += 1;
        }
        for g in each {
            let n = of.entry(g).or_default();
            if good { n.0 += 1 } else { n.1 += 1 }
        }
    }
    let usual = (f64::from(heard) + 1.0) / (f64::from(heard + skipped) + 2.0);
    let mut out: BTreeMap<String, GenreWent> = of
        .into_iter()
        .filter(|(_, (h, k))| h + k >= GENRE_SAYS_AFTER)
        .map(|(g, (h, k))| {
            let rate = 2.0_f64.mul_add(usual, f64::from(h)) / (f64::from(h + k) + 2.0);
            let lean = (2.0 * (rate - usual)).clamp(-0.7, 0.7);
            (g.to_owned(), GenreWent { heard: h, skipped: k, lean, by_hand: false })
        })
        .collect();
    for (g, lean) in &world.moved {
        let was = out.get(g).copied();
        out.insert(
            g.clone(),
            GenreWent {
                heard: was.map_or(0, |w| w.heard),
                skipped: was.map_or(0, |w| w.skipped),
                lean: *lean,
                by_hand: true,
            },
        );
    }
    out
}

fn is_wide(genre: &str) -> bool {
    WIDE.contains(&genre)
}

fn families<'a>(genres: impl Iterator<Item = &'a String> + Clone) -> impl Iterator<Item = &'static str> {
    FAMILIES.into_iter().filter(move |f| genres.clone().any(|g| g.contains(f)))
}

/// How well two artists go together by their genres: 1 and more, one in common; 0.75, only a hint, or nothing
/// known; 0, nothing.
fn fits(a: &Around, b: &Around) -> f64 {
    if a.genres.is_empty() || b.genres.is_empty() {
        return 0.75;
    }
    let (of_a, of_b): (Vec<_>, Vec<_>) = (families(a.genres.iter()).collect(), families(b.genres.iter()).collect());
    let mut both = of_a.iter().filter(|f| of_b.contains(f)).peekable();
    if both.peek().is_some() {
        // "Indie" is said of half of everything.
        return if both.any(|f| *f != "indie") { 1.3 } else { 0.8 };
    }
    if b.genres.iter().any(|g| !is_wide(g) && a.genres.contains(g)) {
        return if of_a.is_empty() { 1.0 } else { 0.65 };
    }
    // A hint counts only against a real genre of the other: two hints that meet say nothing.
    let hinted =
        families(a.hints.iter()).any(|f| of_b.contains(&f)) || families(b.hints.iter()).any(|f| of_a.contains(&f));
    if hinted { 0.75 } else { 0.0 }
}

fn is_metal(a: &Around) -> bool {
    a.genres.iter().any(|g| g.contains("metal"))
}

#[expect(clippy::cast_precision_loss, reason = "a radio's length and its counts are small")]
const fn count(n: usize) -> f64 {
    n as f64
}

impl World {
    fn artist_of(&self, song: usize) -> Option<&Around> {
        self.artists.get(self.songs.get(song)?.artist)
    }

    fn nearness(&self, a: usize, b: usize) -> f64 {
        self.near.get(&(a, b)).copied().unwrap_or(0.0)
    }

    /// Near the start: of several, the three nearest speak.
    fn near_start(&self, b: usize) -> f64 {
        let mut all: Vec<f64> = self.start.iter().map(|s| self.nearness(*s, b)).collect();
        all.sort_by(|x, y| y.total_cmp(x));
        all.truncate(3);
        if all.is_empty() { 0.0 } else { all.iter().sum::<f64>() / count(all.len()) }
    }
}

impl Radio<'_> {
    fn begin(&self) -> Walk {
        Walk {
            used: HashSet::new(),
            names: HashSet::new(),
            last: HashMap::new(),
            trail: self.world.start.clone(),
            known: Vec::new(),
            since: 0,
            due: self.due(0),
            len: 0,
        }
    }

    /// A generator of its own for each place in the radio: the next song doesn't depend on how many times the
    /// plan was made.
    fn random(&self, at: usize) -> Pcg64Mcg {
        let place = u128::try_from(at).unwrap_or_default();
        Pcg64Mcg::new((u128::from(self.seed) << 64) ^ (place << 1) ^ 0x9e37_79b9_7f4a_7c15)
    }

    fn due(&self, at: usize) -> usize {
        let more = self.random(at).next_u64() >> 32;
        RETURNS_AFTER + usize::try_from(more % RETURNS_WITHIN).unwrap_or(0)
    }

    fn step(&self, walk: &mut Walk, song: usize, back: bool, went: Went) {
        let Some(s) = self.world.songs.get(song) else {
            // Gone from the world, but it had its place.
            walk.len += 1;
            walk.since += 1;
            return;
        };
        walk.used.insert(song);
        walk.names.insert(s.name);
        walk.last.insert(s.artist, walk.len);
        walk.len += 1;
        walk.known.push(s.known.share());
        if back || self.world.start.contains(&s.artist) {
            walk.since = 0;
            walk.due = self.due(walk.len);
        } else {
            walk.since += 1;
            if went.says() > 0.0 && walk.trail.last() != Some(&s.artist) {
                walk.trail.push(s.artist);
            }
        }
    }

    /// Whether the start's artist is due.
    fn returns(&self, walk: &Walk) -> bool {
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 8")]
        let later = (12.0 * (self.wander - 0.4).max(0.0)).round() as usize;
        walk.len > 0 && walk.since >= walk.due + later
    }

    fn pick(&self, walk: &Walk) -> Option<Pick> {
        // A start with nothing left to play makes way.
        let back = self.returns(walk).then(|| self.draw(walk, true, RESTS)).flatten();
        back.or_else(|| std::iter::once(RESTS).chain(RESTS_LESS).find_map(|rests| self.draw(walk, false, rests)))
    }

    fn draw(&self, walk: &Walk, back: bool, rests: usize) -> Option<Pick> {
        let at = count(walk.len);
        let open = (at / 38.0_f64.mul_add(-self.wander, 45.0)).mul_add(1.0, 0.25).min(1.0);
        let had = walk.known.iter().rev().take(6).copied().collect::<Vec<_>>();
        let had = if had.is_empty() { 0.5 } else { had.iter().sum::<f64>() / count(had.len()) };
        let artists: Vec<f64> = (0..self.world.artists.len())
            .map(|b| if back { self.at_the_start(b) } else { self.artist(walk, b, open, rests) })
            .collect();
        // The best song of each artist.
        let mut best: BTreeMap<usize, (f64, usize)> = BTreeMap::new();
        for (i, s) in self.world.songs.iter().enumerate() {
            let e = artists.get(s.artist).copied().unwrap_or(0.0);
            if e <= 0.0 || s.weight <= 0.0 || walk.used.contains(&i) || walk.names.contains(&s.name) {
                continue;
            }
            // The control sets the share of known songs; what played lately corrects it, strongly: a radio that has
            // played nothing new for a while is due some. Far from the start, what is known is the safer step.
            let want = 1.0 - self.fresh;
            let far = (1.0 - self.world.near_start(s.artist)).max(0.0);
            let pull = 3.0_f64.mul_add(want - 0.5, 6.0_f64.mul_add(want - had, far * open));
            let know = if back { 1.0 } else { ((s.known.share() - 0.5) * pull).exp() };
            let once = if s.known == Known::Once { 1.15 } else { 1.0 };
            let q = e * know * once * s.weight.sqrt();
            // Among songs that fit alike, another one each time: a radio started twice isn't the same.
            let q = q * self.wobble(s.name);
            let b = best.entry(s.artist).or_insert((q, i));
            if q > b.0 {
                *b = (q, i);
            }
        }
        let mut top: Vec<(f64, usize)> = best.into_values().collect();
        top.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
        top.truncate(DRAWN_FROM);
        let sum: f64 = top.iter().map(|t| t.0.powf(2.5)).sum();
        #[expect(clippy::cast_precision_loss, reason = "53 random bits")]
        let mut left = (self.random(walk.len).next_u64() >> 11) as f64 / (1_u64 << 53) as f64 * sum;
        let song = top.iter().find(|t| {
            left -= t.0.powf(2.5);
            left <= 0.0
        });
        let song = song.or_else(|| top.first())?.1;
        Some(Pick { song, back, why: self.why(walk, song, back) })
    }

    /// 0.85 to 1.15 for a song in this radio, by what it is called: its place in the world moves with every play.
    fn wobble(&self, name: u64) -> f64 {
        let mut r = Pcg64Mcg::new((u128::from(self.seed) << 64) ^ (u128::from(name) << 17) ^ 0x2545_f491);
        0.3_f64.mul_add(f64::from(u32::try_from(r.next_u64() >> 32).unwrap_or(0)) / f64::from(u32::MAX), 0.85)
    }

    fn at_the_start(&self, b: usize) -> f64 {
        if self.world.start.contains(&b) { 1.0 } else { 0.0 }
    }

    /// How near the last artists stand to `b`; `w`: how far the radio goes by now.
    fn led_to(&self, walk: &Walk, b: usize, w: f64) -> f64 {
        // One who stands far from the start leads on less: else a single step aside becomes the whole way.
        let guides = |t: usize| {
            if self.world.start.contains(&t) { 1.0 } else { (1.0 - w).mul_add(self.world.near_start(t).min(1.0), w) }
        };
        let trail: Vec<f64> = walk
            .trail
            .iter()
            .rev()
            .take(3)
            .map(|t| guides(*t) * if *t == b { 1.0 } else { self.world.nearness(*t, b) })
            .collect();
        let says = [0.6, 0.25, 0.15];
        trail.iter().zip(says).map(|(n, s)| n * s).sum::<f64>() / says.iter().take(trail.len()).sum::<f64>().max(0.1)
    }

    /// How the artist's genres go with those of the start, or of who played last: a radio that goes far may leave the
    /// start's behind, but each song goes with the one before it. And their languages with the start's.
    fn of_a_kind(&self, walk: &Walk, it: &Around, w: f64, open: f64) -> f64 {
        let of = |s: &usize| self.world.artists.get(*s);
        let from = self.world.start.iter().filter_map(of);
        let fit = from.clone().map(|s| fits(s, it)).fold(0.0, f64::max);
        let before = walk.trail.last().and_then(of).map_or(0.0, |s| fits(s, it));
        let fit = fit.max(w * before);
        let heard = it.genres.iter().any(|g| self.heard.contains(g.as_str()));
        let mut e = if fit > 0.0 && (fit - 0.75).abs() < 1e-9 {
            // A hint opens up as the radio goes on.
            0.6_f64.mul_add(open, 0.3)
        } else if fit > 0.0 {
            fit
        } else if heard {
            0.75
        } else {
            0.15
        };
        if from.clone().all(|s| is_metal(s) != is_metal(it)) {
            e *= 0.6_f64.mul_add(w, 0.3);
        }
        let mut speaks = from.flat_map(|s| s.languages.iter()).peekable();
        if speaks.peek().is_some() && !it.languages.is_empty() && !speaks.any(|l| it.languages.contains(l)) {
            e *= 0.8_f64.mul_add(-self.language, 1.0);
        }
        e
    }

    /// How good the artist would be now; 0 if they can't come. `rests`: songs between two of theirs.
    fn artist(&self, walk: &Walk, b: usize, open: f64, rests: usize) -> f64 {
        let Some(it) = self.world.artists.get(b) else { return 0.0 };
        let resting = walk.last.get(&b).is_some_and(|at| walk.len - at < rests);
        if resting || (self.world.start.contains(&b) && self.world.start.len() == 1) {
            return 0.0;
        }
        let (w0, w) = (self.wander, self.wander * open);
        let near = self.led_to(walk, b, w);
        let start = self.world.near_start(b);
        if start.mul_add(1.0 - w, near) < 0.15 {
            return 0.0;
        }
        let gone = (count(walk.len) / 25.0_f64.mul_add(-w0, 30.0)).min(1.0);
        let mut e = near.mul_add(0.8_f64.mul_add(w, 0.3), start * 1.35_f64.mul_add(1.0 - w, -0.7 * w * gone));
        if e <= 0.02 {
            return 0.0;
        }
        e *= self.of_a_kind(walk, it, w, open);
        let genre = |by_hand: bool| {
            let leans =
                || it.genres.iter().filter_map(|g| self.genres.get(g)).filter(|g| g.by_hand == by_hand).map(|g| g.lean);
            leans().fold(0.0, f64::max) + leans().fold(0.0, f64::min)
        };
        let learned = 0.22_f64.mul_add(it.lean.clamp(-3.0, 2.0), genre(false)).clamp(-AT_MOST_TWICE, AT_MOST_TWICE);
        // Never down to nothing: only what the user hid is gone. Who is played most gets little more than the others:
        // every radio would end at the favourites.
        e * 0.2_f64.mul_add(it.liked, 0.9) * (learned + genre(true)).exp()
    }

    fn why(&self, walk: &Walk, song: usize, back: bool) -> Reason {
        let Some(s) = self.world.songs.get(song) else { return Reason::Back { to: String::new() } };
        let name = |a: usize| self.world.artists.get(a).map(|x| x.name.clone()).unwrap_or_default();
        if back {
            return Reason::Back { to: name(s.artist) };
        }
        let near = |a: &usize| self.world.nearness(*a, s.artist);
        let last = walk.trail.last().copied();
        let start = self.world.start.iter().copied().max_by(|x, y| near(x).total_cmp(&near(y)));
        let from = match (last, start) {
            (Some(l), Some(b)) if near(&b) * (1.0 - self.wander) > near(&l) => b,
            (Some(l), _) => l,
            (None, b) => b.unwrap_or(s.artist),
        };
        let genres = |a: usize| self.world.artists.get(a).map(|x| x.genres.as_slice()).unwrap_or_default();
        let both =
            genres(s.artist).iter().filter(|g| !is_wide(g) && genres(from).contains(g)).take(2).cloned().collect();
        Reason::Near { from: name(from), both }
    }
}

#[cfg(test)]
#[path = "radio_tests.rs"]
mod tests;
