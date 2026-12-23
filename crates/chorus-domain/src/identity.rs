//! When two recordings are one, and when two releases are editions of one album
//! (REFACTOR-base-schema.md §6; the owner's rules in decisions_owner.md §A3).
//!
//! Pure rules over facts the store gathers. Each judgement returns a [`Verdict`] and the typed
//! [`Evidence`] behind it, which the journal stores with the merge (or the review item).
//!
//! **Recordings**, in order:
//! 1. both carry MusicBrainz ids and share none → distinct (MusicBrainz already split them);
//! 2. a shared MBID → merge, and so when both were found to be one MusicBrainz recording (by an album's
//!    track list or an ISRC, never by name alone);
//! 3. a shared ISRC → merge (one-way key, research/09 A4: the same ISRC is the same recording,
//!    a different ISRC proves nothing);
//! 4. different artists, cores or versions → distinct; on one release together at two places →
//!    distinct (two tracks of one album, "Untitled" and "Untitled"). On one release where **one of
//!    them has no track number** (a stream or a download whose source printed none), they are that
//!    album's one song within [`REVIEW_LENGTH_MS`] → merge (owner, 2026-12-15: *Still Fools*,
//!    "Lord of Light" twice). At **one place of one release** (the CD's rip and a download of it),
//!    equal in name and within [`SAME_PLACE_MS`] → merge (owner, 2026-12-16: *Thick as a Brick*,
//!    whose 1997 remaster runs 10 s longer, was listed twice);
//!    So is one that stands at another song's place, within [`SAME_LENGTH_MS`]: a file made while only the
//!    album's singles were out (owner, 2026-12-23: two songs at place 1);
//!    A plain title on an album and on that album in other takes ("Untrue" and "Untrue (Instrumentals)",
//!    "(Remixes)", "(Acoustic)") → distinct, however equal the lengths;
//!    The credits needn't name the same people: "Song (feat. B)" by A is "Song" by A and B (owner,
//!    2026-12-23). Both must start with the same artist, name no guest against the other
//!    ([`crate::guests`]), be the plain take, and run within [`SAME_LENGTH_MS`]. A title that names the
//!    guest, one album or a single tells that only the credit differs; without any of these a singer beside
//!    the same singer with an orchestra is a question. Guests who disagree keep two songs apart even where
//!    the credits are equal: "(feat. B)" and "(feat. C)";
//!    A title in two scripts ("雨 - Ame") names the song that is only "雨" or only "Ame" elsewhere, for the plain
//!    take and within [`SAME_LENGTH_MS`];
//! 5. durations within [`SAME_LENGTH_MS`] → merge (the owner's "strict" rule: equal titles once a
//!    remaster suffix is gone, same artists, within 2 s). **But** when both carry ISRCs and they
//!    differ, only with a remaster word in a song or album title; otherwise review (owner,
//!    session 006: a new mix, such as Steven Wilson's King Crimson mixes, can be as long as the
//!    original, and different ISRCs are the hint; fingerprints settle it in M4/M5), **or** beside a
//!    compilation: a "Greatest Hits" reissues the song under an ISRC of its own, not a new mix;
//! 6. **one only on live albums, the other not** is never merged by rules 5 and 7, whatever the
//!    titles, ISRCs, remaster words and compilations say. Within [`SAME_LENGTH_MS`] → review: a
//!    concert rarely runs as long as the studio take to the second, so either the album's name
//!    misleads ("Live Through This" is a studio album) or it is chance, and only an ear can tell.
//!    Further apart → distinct when the other's albums are known, else review (a stream whose
//!    service named no album may be the concert);
//!    A song is live by its title or by its albums: "Epitaph - Live" and "Epitaph" on an album that is
//!    live throughout name one thing (owner, 2026-12-22: *Radical Action*, whose stream service wrote
//!    "- Live" behind every song). Two live takes further than [`SAME_LENGTH_MS`] apart on albums of
//!    different names are two evenings → distinct;
//! 7. within [`REVIEW_LENGTH_MS`] when one of them is only on compilations and no ISRCs differ →
//!    merge (owner, 2026-12-15: "The House of the Rising Sun" on two of them, 3.1 s apart);
//! 8. within [`REVIEW_LENGTH_MS`] when no ISRCs differ and the albums agree too → merge (owner,
//!    2026-12-16: "decide by itself when several signs agree"): both are on an album of one name, or
//!    one is only on a single named after the song, which is how an upload is filed;
//! 9. otherwise within [`REVIEW_LENGTH_MS`] → review; further apart → distinct (*Red* 388 s vs
//!    375 s are different mixes);
//! 10. a length unknown (Bandcamp tells none): on an album of one name → merge, on others →
//!     distinct. Nobody can answer without hearing both, and most were concerts and covers (39 of the
//!     owner's 63 questions). With no album known either → review.
//!
//! **Release groups** (editions of one album): a shared release-group MBID merges, two different
//! ones never do; otherwise the album artists and title cores must agree, and then shared
//! recordings or an edition word merge. Another version ("(Live)", "(… Remix)", "(Taylor's Version)")
//! without either is another album. Two plain equal titles go to review ("Peter Gabriel" is four
//! different albums), and so does an album called like its artist beside a "(Deluxe Edition)" of it: such
//! a name says only who plays, never which album it is (owner, 2026-12-23: two albums of a band, both
//! called like the band, stood as one). A stream whose service named no album is filed as a single called
//! like the song. That is no album: unless it is about as long as a song of the other, where it may be
//! that song, nobody is asked about it.

use serde::{Deserialize, Serialize};

use crate::guests::Guests;
use crate::key::NameKey;
use crate::release::SecondaryType;
use crate::title::{LIVE_ALBUM, RecordingVersion, Title, is_in_other_takes, mentions_live, names_compilation};

/// Recordings this close in length, otherwise equal, are one (owner: "within 2 s").
pub const SAME_LENGTH_MS: u64 = 2_000;
/// Up to this far apart they are worth a question; beyond it, another version.
pub const REVIEW_LENGTH_MS: u64 = 5_000;
/// Two copies at one place of one edition, equal in name, are one song up to this far apart: a
/// remaster fades out later.
pub const SAME_PLACE_MS: u64 = 15_000;

/// Which version of these rules produced a confidence (stored with every decision, so the
/// learned scorer of M5 can tell its training data apart).
pub const SCORER: &str = "rules-v5";

/// Why two things are thought to be one (stored as JSON in `event.evidence`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Evidence {
    Mbid {
        value: String,
    },
    Isrc {
        value: String,
    },
    /// Equal title cores and artists.
    Text {
        core: String,
    },
    Duration {
        delta_ms: u64,
    },
    /// Editions sharing this many recordings.
    SharedRecordings {
        count: usize,
    },
    /// An edition word ("Deluxe", "Remastered") on one of the titles.
    EditionWord,
    /// A file with no album tag sits in a folder whose tagged files are all on this one album.
    SameFolder {
        folder: String,
    },
    /// Two track lists compared: this many of our tracks agree (title and length, or a shared id).
    Tracks {
        agreeing: usize,
        of: usize,
    },
    /// Both are on one album, where one of them has no track number.
    SameAlbum,
    /// Both are on an album of this name, whichever edition.
    AlbumTitle,
    /// One of them is only on a single named after it, as uploads are filed.
    Single,
    /// One of them is only on compilations, which reissue songs.
    Compilation,
    /// One of them is only on live albums and the other isn't: what speaks against.
    LiveAlbum,
    /// The same barcode on both releases.
    Barcode {
        value: String,
    },
    User,
    /// The file was made from this song's own stream.
    Download,
    /// A person took this source's value for the field ("use this value", METADATA.md §11).
    Claim {
        source: crate::source::Source,
        value: String,
    },
}

impl Evidence {
    /// How the evidence that carries no value reads; `None` for the rest.
    pub const fn phrase(&self) -> Option<&'static str> {
        match self {
            Self::EditionWord => Some("an edition word"),
            Self::SameAlbum => Some("one album, one of them without a number of its own"),
            Self::AlbumTitle => Some("an album of the same name"),
            Self::Single => Some("one of them is a single or an upload of its own"),
            Self::Compilation => Some("one of them is from a compilation"),
            Self::LiveAlbum => Some("only one of them is from a live album"),
            Self::User => Some("a person decided"),
            Self::Download => Some("the file was made from its stream"),
            _ => None,
        }
    }
}

/// The outcome of a judgement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    Merge { confidence: f64 },
    Review { confidence: f64 },
    Distinct,
}

/// Where a recording stands on a release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub release: i64,
    /// Disc and track number; `None` when its source printed none.
    pub at: Option<(i64, i64)>,
    /// Another song's place: its number was given before the album had its order.
    pub misplaced: bool,
}

impl Placement {
    pub const fn at(release: i64, at: Option<(i64, i64)>) -> Self {
        Self { release, at, misplaced: false }
    }
}

/// One album a recording is on, as far as it says what kind of album it is. The default says nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlbumSays {
    pub title: String,
    pub types: Vec<SecondaryType>,
    /// Credited to none of the recording's artists ("Various Artists").
    pub others: bool,
}

/// What all the albums a recording is on say about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HeardOn {
    /// No album is known, or none that says anything.
    #[default]
    Unknown,
    /// A regular album among them.
    Regular,
    /// Live albums only.
    Live,
    /// Compilations only.
    Compilations,
}

impl HeardOn {
    pub fn of(albums: &[AlbumSays]) -> Self {
        let live = |a: &AlbumSays| a.types.contains(&SecondaryType::Live) || mentions_live(&a.title);
        let compiled =
            |a: &AlbumSays| a.others || a.types.contains(&SecondaryType::Compilation) || names_compilation(&a.title);
        let known: Vec<&AlbumSays> = albums.iter().filter(|a| **a != AlbumSays::default()).collect();
        if known.is_empty() {
            Self::Unknown
        } else if known.iter().all(|a| live(a)) {
            Self::Live
        } else if known.iter().all(|a| compiled(a) && !live(a)) {
            Self::Compilations
        } else {
            Self::Regular
        }
    }
}

/// What the store knows about one recording.
///
/// `A` is how its artists are identified: chorus artist ids inside the library (the default), or
/// artist name keys ([`crate::key::NameKey`]) when a library recording is compared with a Spotify
/// catalogue track, whose artist rowids are another id space (DISCOVERY.md §8, catalogue links).
#[derive(Debug, Clone)]
pub struct RecordingFacts<A = i64> {
    /// MusicBrainz recording ids (several after a MusicBrainz merge).
    pub mbids: Vec<String>,
    /// The MusicBrainz recordings it was found to be, by its album's track list or its ISRC. They join two rows,
    /// and never keep two apart: MusicBrainz lists many a song twice.
    pub linked: Vec<String>,
    pub isrcs: Vec<String>,
    /// The credited artists, sorted: the same people whatever the join phrases.
    pub artists: Vec<A>,
    /// The one the credit names first; `None` where the order isn't known.
    pub lead: Option<A>,
    /// Who else plays, by the credit and the title.
    pub guests: Guests,
    pub title: Title,
    pub duration_ms: Option<u64>,
    /// Where it stands on each release it appears on. Empty for a catalogue track: its album rowids are another
    /// id space, so "two tracks of one album" can't be told from them (and never applies to a
    /// library song against the catalogue anyway).
    pub releases: Vec<Placement>,
    pub heard_on: HeardOn,
    /// The names of its albums ([`crate::title::album_key`]). Empty when its source tells none.
    pub albums: Vec<String>,
    /// A remaster word in its title or one of its releases' titles ([`crate::title::mentions_remaster`]).
    pub remastered: bool,
}

impl<A> RecordingFacts<A> {
    /// A live take: its title says so, or it is on live albums only.
    fn is_live(&self) -> bool {
        self.title.version() == RecordingVersion::Live || self.heard_on == HeardOn::Live
    }

    /// On nothing but a release named after the song.
    fn is_single(&self) -> bool {
        let core = self.title.core_key();
        !self.albums.is_empty() && self.albums.iter().all(|a| a == core.as_str())
    }
}

fn shared<'a, T: PartialEq>(a: &'a [T], b: &'a [T]) -> Option<&'a T> {
    a.iter().find(|x| b.contains(x))
}

fn delta(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    Some(a?.abs_diff(b?))
}

/// How two recordings stand on the releases they share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Together {
    Nowhere,
    /// One has no number where the other has one: it may be the other.
    Unnumbered,
    /// One stands at another song's place, so its number says nothing.
    Misplaced,
    /// Both at one place of one release: two copies of that track.
    SamePlace,
    /// Two tracks of one release.
    Apart,
}

fn together(a: &[Placement], b: &[Placement]) -> Together {
    let mut found = Together::Nowhere;
    for (x, y) in a.iter().flat_map(|x| b.iter().map(move |y| (x, y))).filter(|(x, y)| x.release == y.release) {
        if x.at.is_some() && x.at == y.at {
            found = Together::SamePlace;
            continue;
        }
        if x.misplaced || y.misplaced {
            found = Together::Misplaced;
            continue;
        }
        if x.at.is_some() == y.at.is_some() {
            return Together::Apart;
        }
        if found == Together::Nowhere {
            found = Together::Unnumbered;
        }
    }
    found
}

/// Two tracks of one release, which are one only when something besides their names says so.
pub fn two_tracks<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> bool {
    together(&a.releases, &b.releases) == Together::Apart
}

/// The same kind of take. A plain title on live albums only is a live take, whose other source may say
/// so in the title (rule 6).
fn same_version<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> bool {
    use RecordingVersion::{Live, Original};
    match (a.title.version(), b.title.version()) {
        (Live, Original) => b.heard_on == HeardOn::Live,
        (Original, Live) => a.heard_on == HeardOn::Live,
        (x, y) => x == y,
    }
}

/// On an album of one name. Between two live takes it doesn't matter that only one title says "(Live)".
fn album_in_common<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> bool {
    if a.is_live() && b.is_live() {
        let plain = |x: &String| x.trim_end_matches(LIVE_ALBUM).to_owned();
        let theirs: Vec<String> = b.albums.iter().map(plain).collect();
        return a.albums.iter().any(|x| theirs.contains(&plain(x)));
    }
    shared(&a.albums, &b.albums).is_some()
}

/// One on an album, the other on the same album in other takes (its instrumentals, its remixes), under a
/// plain title: the album says what the title leaves out, and the lengths are often the same.
fn in_other_takes<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> bool {
    let plain = a.title.version() == RecordingVersion::Original;
    plain
        && shared(&a.albums, &b.albums).is_none()
        && a.albums.iter().any(|x| b.albums.iter().any(|y| is_in_other_takes(x, y)))
}

/// The name two titles share: the core, or half of one written in two scripts, where the lengths agree.
fn one_title<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> Option<NameKey> {
    let name = a.title.name_in_common(&b.title)?;
    let plain = [a, b].iter().all(|r| r.title.version() == RecordingVersion::Original);
    let whole = a.title.core_key() == b.title.core_key();
    (whole || (plain && within_length(a, b))).then_some(name)
}

fn within_length<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> bool {
    delta(a.duration_ms, b.duration_ms).is_some_and(|d| d <= SAME_LENGTH_MS)
}

/// How two recordings of one title are credited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Credited {
    /// To the same artists.
    Alike,
    /// One leaves out a guest the other names, and something tells it is only left out.
    GuestLeftOut,
    /// One names more people, and nothing tells why.
    MorePeople,
}

/// The same artists, but for a guest one of them may leave out (rule 4).
fn credited<A: PartialEq>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> Option<Credited> {
    if !a.guests.agree(&b.guests) {
        return None;
    }
    if a.artists == b.artists {
        return Some(Credited::Alike);
    }
    let plain = [a, b].iter().all(|r| r.title.version() == RecordingVersion::Original && !r.is_live());
    if a.lead.is_none() || a.lead != b.lead || !plain || !within_length(a, b) {
        return None;
    }
    let told = [a, b].iter().any(|r| !r.title.guests().is_empty() || r.is_single());
    let one_album = album_in_common(a, b) || together(&a.releases, &b.releases) != Together::Nowhere;
    Some(if told || one_album { Credited::GuestLeftOut } else { Credited::MorePeople })
}

/// The same title core and version, by the same artists (rule 4).
fn same_name<A: PartialEq>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> Option<(Evidence, Credited)> {
    let name = one_title(a, b)?;
    if !same_version(a, b) {
        return None;
    }
    credited(a, b).map(|c| (Evidence::Text { core: name.into_string() }, c))
}

/// Their credits don't fit: never one song by way of a third that fits both.
pub fn credited_apart<A: PartialEq>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> bool {
    !matches!(credited(a, b), Some(Credited::Alike | Credited::GuestLeftOut))
}

/// Are these two recordings one? (Rules in the module docs.)
pub fn judge_recordings<A: PartialEq>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> (Verdict, Vec<Evidence>) {
    if let Some(m) = shared(&a.mbids, &b.mbids) {
        return (Verdict::Merge { confidence: 1.0 }, vec![Evidence::Mbid { value: m.clone() }]);
    }
    if !a.mbids.is_empty() && !b.mbids.is_empty() {
        return (Verdict::Distinct, Vec::new());
    }
    if let Some(m) = shared(&a.linked, &b.linked) {
        return (Verdict::Merge { confidence: 0.97 }, vec![Evidence::Mbid { value: m.clone() }]);
    }
    if let Some(i) = shared(&a.isrcs, &b.isrcs) {
        return (Verdict::Merge { confidence: 0.99 }, vec![Evidence::Isrc { value: i.clone() }]);
    }
    let Some((text, credited)) = same_name(a, b) else { return (Verdict::Distinct, Vec::new()) };
    if in_other_takes(a, b) {
        return (Verdict::Distinct, Vec::new());
    }
    let (same_album, at_most) = match together(&a.releases, &b.releases) {
        Together::Apart => return (Verdict::Distinct, Vec::new()),
        Together::SamePlace => (true, SAME_PLACE_MS),
        Together::Unnumbered => (true, REVIEW_LENGTH_MS),
        Together::Misplaced => (true, SAME_LENGTH_MS),
        Together::Nowhere => (false, REVIEW_LENGTH_MS),
    };
    let Some(d) = delta(a.duration_ms, b.duration_ms) else { return by_albums(a, b, text) };
    if d > at_most {
        return (Verdict::Distinct, Vec::new());
    }
    let one_live = a.is_live() != b.is_live();
    let (verdict, reason) = if same_album {
        (Verdict::Merge { confidence: 0.95 }, Some(Evidence::SameAlbum))
    } else if one_live {
        beside_a_live_one(a, b, d)
    } else {
        by_length(a, b, d)
    };
    let verdict = match verdict {
        Verdict::Merge { .. } if credited == Credited::MorePeople => Verdict::Review { confidence: 0.6 },
        other => other,
    };
    if verdict == Verdict::Distinct {
        return (verdict, Vec::new());
    }
    let mut evidence = vec![text, Evidence::Duration { delta_ms: d }];
    evidence.extend(reason);
    (verdict, evidence)
}

/// Equal in name, a length unknown (rule 10).
fn by_albums<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>, text: Evidence) -> (Verdict, Vec<Evidence>) {
    if shared(&a.albums, &b.albums).is_some() {
        (Verdict::Merge { confidence: 0.8 }, vec![text, Evidence::AlbumTitle])
    } else if a.albums.is_empty() || b.albums.is_empty() {
        (Verdict::Review { confidence: 0.5 }, vec![text])
    } else {
        (Verdict::Distinct, Vec::new())
    }
}

/// Equal in name, `d` apart, and only one of them is on live albums only (rule 6).
fn beside_a_live_one<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>, d: u64) -> (Verdict, Option<Evidence>) {
    let known = ![a.heard_on, b.heard_on].contains(&HeardOn::Unknown);
    if d > SAME_LENGTH_MS && known {
        (Verdict::Distinct, None)
    } else {
        (Verdict::Review { confidence: 0.5 }, Some(Evidence::LiveAlbum))
    }
}

/// One where the other is, or a single of it (rules 8 and 9).
fn by_place<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>, one_album: bool) -> Option<(Verdict, Option<Evidence>)> {
    if one_album {
        Some((Verdict::Merge { confidence: 0.85 }, Some(Evidence::AlbumTitle)))
    } else if a.is_single() || b.is_single() {
        Some((Verdict::Merge { confidence: 0.8 }, Some(Evidence::Single)))
    } else {
        None
    }
}

/// Equal in name and `d` apart, at most [`REVIEW_LENGTH_MS`] (rules 5 and 7 to 9).
fn by_length<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>, d: u64) -> (Verdict, Option<Evidence>) {
    let close = d <= SAME_LENGTH_MS;
    let isrcs_differ = !a.isrcs.is_empty() && !b.isrcs.is_empty();
    let compiled = [a.heard_on, b.heard_on].contains(&HeardOn::Compilations);
    let one_album = album_in_common(a, b);
    let live = a.is_live() && b.is_live();
    if close && (!isrcs_differ || a.remastered || b.remastered) {
        (Verdict::Merge { confidence: 0.9 }, None)
    } else if live && one_album {
        // Nobody mixes a concert anew for its download: there the codes differ by who sells it, and the
        // lengths by where the applause is cut.
        (Verdict::Merge { confidence: 0.9 }, Some(Evidence::AlbumTitle))
    } else if compiled && (close || !isrcs_differ) {
        (Verdict::Merge { confidence: 0.85 }, Some(Evidence::Compilation))
    } else if let Some(found) = (!isrcs_differ).then(|| by_place(a, b, one_album)).flatten() {
        found
    } else if live && !close && !a.albums.is_empty() && !b.albums.is_empty() {
        (Verdict::Distinct, None)
    } else {
        (Verdict::Review { confidence: if close { 0.7 } else { 0.6 } }, None)
    }
}

/// The best of several candidates for one recording, by [`judge_recordings`]: a merge beats a
/// review, then the earlier candidate wins (callers order them: the catalogue by popularity, so
/// the album copy beats a compilation copy of the same recording that happens to be 0.7 s
/// closer). `None` when every candidate is distinct.
///
/// This is the catalogue's text fallback (DISCOVERY.md §8): a library song whose ISRC the
/// catalogue lacks is looked up by artist + title + length, so a 1999 remaster's ISRC still finds
/// the 2014 remix's track — merged only with a remaster word in a song or album title, otherwise
/// a review item (the owner's rule, module docs step 5).
pub fn best_match<A: PartialEq>(
    one: &RecordingFacts<A>,
    candidates: &[RecordingFacts<A>],
) -> Option<(usize, Verdict, Vec<Evidence>)> {
    let mut best: Option<(usize, Verdict, Vec<Evidence>)> = None;
    for (i, c) in candidates.iter().enumerate() {
        let (verdict, evidence) = judge_recordings(one, c);
        match verdict {
            // The first merge is final; the first review only holds the place until one comes.
            Verdict::Merge { .. } => return Some((i, verdict, evidence)),
            Verdict::Review { .. } if best.is_none() => best = Some((i, verdict, evidence)),
            Verdict::Review { .. } | Verdict::Distinct => {}
        }
    }
    best
}

/// What the store knows about one release group.
#[derive(Debug, Clone)]
pub struct GroupFacts {
    pub mbid: Option<String>,
    /// The group credit's artist ids, sorted.
    pub artists: Vec<i64>,
    /// The title of one of its releases (the default edition's).
    pub title: Title,
    /// Every recording on any of its releases, sorted.
    pub recordings: Vec<i64>,
    /// The lengths of those recordings; `None` where one isn't known.
    pub lengths_ms: Vec<Option<u64>>,
    /// Called like its artist.
    pub self_titled: bool,
    /// Made up for a stream whose service named no album: a single called like the song.
    pub stand_in: bool,
}

/// Whether one of `a`'s songs is about as long as one of `b`'s, or may be.
fn songs_of_a_length(a: &GroupFacts, b: &GroupFacts) -> bool {
    a.lengths_ms.iter().any(|x| b.lengths_ms.iter().any(|y| delta(*x, *y).is_none_or(|d| d <= REVIEW_LENGTH_MS)))
}

/// Are these two release groups one album? (Rules in the module docs.)
pub fn judge_groups(a: &GroupFacts, b: &GroupFacts) -> (Verdict, Vec<Evidence>) {
    match (&a.mbid, &b.mbid) {
        (Some(x), Some(y)) if x == y => {
            return (Verdict::Merge { confidence: 1.0 }, vec![Evidence::Mbid { value: x.clone() }]);
        }
        (Some(_), Some(_)) => return (Verdict::Distinct, Vec::new()),
        _ => {}
    }
    let core = a.title.core_key();
    if a.artists != b.artists || core.is_empty() || core != b.title.core_key() {
        return (Verdict::Distinct, Vec::new());
    }
    let text = Evidence::Text { core: core.into_string() };
    let common = a.recordings.iter().filter(|r| b.recordings.binary_search(r).is_ok()).count();
    if common > 0 {
        return (Verdict::Merge { confidence: 0.95 }, vec![text, Evidence::SharedRecordings { count: common }]);
    }
    by_album_name(a, b, text)
}

/// Two albums of one artist and name without a song in common.
fn by_album_name(a: &GroupFacts, b: &GroupFacts, text: Evidence) -> (Verdict, Vec<Evidence>) {
    let stand_in = [a, b].iter().any(|g| g.stand_in && g.mbid.is_none());
    if stand_in && !songs_of_a_length(a, b) {
        return (Verdict::Distinct, Vec::new());
    }
    let (one, other) = (a.title.version(), b.title.version());
    let live = [one, other].contains(&RecordingVersion::Live);
    let edition = a.title.has_edition_word() || b.title.has_edition_word();
    if one != other && (live || !edition) {
        // "Radical Action … (Live)" beside the studio album: only shared recordings would say so.
        return (Verdict::Distinct, Vec::new());
    }
    if edition && !a.self_titled && !stand_in {
        return (Verdict::Merge { confidence: 0.85 }, vec![text, Evidence::EditionWord]);
    }
    (Verdict::Review { confidence: 0.5 }, vec![text])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(title: &str, ms: Option<u64>) -> RecordingFacts {
        RecordingFacts {
            mbids: vec![],
            linked: Vec::new(),
            isrcs: vec![],
            artists: vec![1],
            lead: Some(1),
            guests: Guests::of(&[], Title::parse(title).guests()),
            title: Title::parse(title),
            duration_ms: ms,
            releases: vec![],
            heard_on: HeardOn::Unknown,
            albums: vec![],
            remastered: crate::title::mentions_remaster(title),
        }
    }

    fn on(title: &str, ms: Option<u64>, album: &str) -> RecordingFacts {
        RecordingFacts { albums: vec![crate::title::album_key(album)], ..rec(title, ms) }
    }

    /// The owner's questions of 2026-12-16: an upload a few seconds off, and Bandcamp's rows, which
    /// have no length.
    #[test]
    fn albums_that_agree_decide_what_a_length_leaves_open() {
        let owned = on("Echoes", Some(438_000), "Breathless");
        let edition = on("Echoes (Remastered 2023)", Some(441_500), "Breathless (2023 Remastered & Expanded Edition)");
        assert!(matches!(verdict(&owned, &edition), Verdict::Merge { .. }), "one album, two editions");
        let upload = on("Echoes", Some(441_500), "Echoes");
        assert!(matches!(verdict(&owned, &upload), Verdict::Merge { .. }), "an upload filed as a single");
        let sessions = on("Echoes", Some(441_500), "The Barn Sessions");
        assert!(matches!(verdict(&owned, &sessions), Verdict::Review { .. }), "another album: another take?");
        let coded = |r: &RecordingFacts, i: &str| RecordingFacts { isrcs: vec![i.into()], ..r.clone() };
        let (a, b) = (coded(&owned, "A"), coded(&on("Echoes", Some(441_500), "Breathless"), "B"));
        assert!(matches!(verdict(&a, &b), Verdict::Review { .. }), "different ISRCs: another mix?");

        assert!(matches!(verdict(&owned, &on("Echoes", None, "Breathless")), Verdict::Merge { .. }));
        assert_eq!(verdict(&owned, &on("Echoes", None, "Live at the Barn")), Verdict::Distinct);
        assert_eq!(verdict(&owned, &on("Echoes", None, "Breathless (Live)")), Verdict::Distinct);
        assert_eq!(verdict(&owned, &on("Echoes", None, "Echoes")), Verdict::Distinct);
    }

    /// By artist 1 and these guests, in the credit.
    fn with(r: RecordingFacts, guests: &[(i64, &str)]) -> RecordingFacts {
        let names: Vec<String> = guests.iter().map(|(_, n)| (*n).to_owned()).collect();
        let artists = [1].into_iter().chain(guests.iter().map(|(id, _)| *id)).collect();
        RecordingFacts { artists, guests: Guests::of(&names, r.title.guests()), ..r }
    }

    /// Owner, 2026-12-23: a file credits the guest, the stream of it writes them in the title.
    #[test]
    fn a_guest_named_in_one_title_only_is_the_same_song() {
        let file = with(on("Paper Moon", Some(240_160), "Lanterns"), &[(2, "Ana Ríos")]);
        for title in ["Paper Moon (feat. Ana Ríos)", "Paper Moon (feat. Ana Rios de Los Faroles)", "Paper Moon"] {
            let stream = on(title, Some(241_000), "Lanterns");
            assert!(matches!(verdict(&file, &stream), Verdict::Merge { .. }), "{title}");
        }
        let told = on("Paper Moon (feat. Ana Ríos)", Some(241_000), "Another Album");
        assert!(matches!(verdict(&file, &told), Verdict::Merge { .. }), "the title names her, on whichever album");
    }

    #[test]
    fn a_guest_joins_nothing_that_is_another_take_or_another_guests() {
        let file = with(on("Paper Moon", Some(240_000), "Lanterns"), &[(2, "Ana Ríos")]);
        let of = |title: &str, ms| on(title, Some(ms), "Lanterns");
        assert_eq!(verdict(&file, &of("Paper Moon (feat. Leo)", 240_000)), Verdict::Distinct, "another guest");
        assert_eq!(
            verdict(&of("Paper Moon (feat. Ana Ríos)", 240_000), &of("Paper Moon (feat. Leo)", 240_000)),
            Verdict::Distinct
        );
        assert_eq!(verdict(&file, &of("Paper Moon (feat. Ana Ríos)", 242_500)), Verdict::Distinct, "2.5 s apart");
        let unknown = on("Paper Moon (feat. Ana Ríos)", None, "Lanterns");
        assert_eq!(verdict(&file, &unknown), Verdict::Distinct, "a length unknown");
        for other in ["Paper Moon (feat. Ana Ríos) [Live]", "Paper Moon (feat. Ana Ríos) (Night Remix)"] {
            assert_eq!(verdict(&file, &of(other, 240_000)), Verdict::Distinct, "{other}");
        }
        let live = |r: RecordingFacts| RecordingFacts { heard_on: HeardOn::Live, ..r };
        assert_eq!(verdict(&live(file.clone()), &live(of("Paper Moon (feat. Ana Ríos)", 240_000))), Verdict::Distinct);
        let led = RecordingFacts { lead: Some(2), ..of("Paper Moon (feat. Ana Ríos)", 240_000) };
        assert_eq!(verdict(&file, &led), Verdict::Distinct, "another first artist");
        let known = |r: &RecordingFacts, m: &str| RecordingFacts { mbids: vec![m.into()], ..r.clone() };
        let stream = of("Paper Moon (feat. Ana Ríos)", 240_000);
        assert_eq!(verdict(&known(&file, "a"), &known(&stream, "b")), Verdict::Distinct, "MusicBrainz has two");
    }

    /// A singer's old recording under a new orchestra runs as long: only a person can tell.
    #[test]
    fn more_people_on_another_album_are_a_question() {
        let orchestra = with(on("Paper Moon", Some(240_000), "Symphonic"), &[(2, "City Orchestra")]);
        let song = on("Paper Moon", Some(241_500), "Lanterns");
        assert!(matches!(verdict(&orchestra, &song), Verdict::Review { .. }));
        let single = on("Paper Moon", Some(241_500), "Paper Moon");
        assert!(matches!(verdict(&orchestra, &single), Verdict::Merge { .. }), "an upload names one artist");
    }

    /// YouTube Music writes a Japanese title in both scripts, a file in one.
    #[test]
    fn a_title_in_two_scripts_is_the_song_in_either() {
        let both = rec("雨の夜 - Ame no Yoru", Some(256_000));
        for one in ["雨の夜", "Ame no Yoru"] {
            assert!(matches!(verdict(&both, &rec(one, Some(255_500))), Verdict::Merge { .. }), "{one}");
            assert_eq!(verdict(&both, &rec(one, Some(252_000))), Verdict::Distinct, "{one}: another cut");
            assert_eq!(verdict(&both, &rec(one, None)), Verdict::Distinct, "{one}: a length unknown");
        }
        assert_eq!(verdict(&both, &rec("雨の夜 (Live)", Some(256_000))), Verdict::Distinct);
        for (a, b) in [
            ("Paper Moon", "Paper Moon (Leo & Ana Reinterpretation)"),
            ("Paper Moon", "Paper Moon (1981 Re-recording)"),
            ("Paper Moon", "Paper Moon - With sing"),
        ] {
            assert_eq!(verdict(&rec(a, Some(200_000)), &rec(b, Some(200_000))), Verdict::Distinct, "{b}");
        }
    }

    /// An album's instrumentals run exactly as long as its songs, under the same titles.
    #[test]
    fn an_album_of_other_takes_is_not_the_album() {
        let song = on("Archangel", Some(238_000), "Untrue");
        for other in ["Untrue (Instrumentals)", "Untrue (Instrumental)", "Untrue (Acoustic)", "Untrue (Remix)"] {
            assert_eq!(verdict(&song, &on("Archangel", Some(238_000), other)), Verdict::Distinct, "{other}");
        }
        // An edition of the album, and an album that only sounds like one, are judged as ever.
        for same in ["Untrue (2017 Remix / Expanded Edition)", "Untrue (Deluxe)", "Rival Dealer"] {
            assert!(matches!(verdict(&song, &on("Archangel", Some(238_000), same)), Verdict::Merge { .. }), "{same}");
        }
    }

    fn verdict(a: &RecordingFacts, b: &RecordingFacts) -> Verdict {
        let one = judge_recordings(a, b).0;
        assert_eq!(one, judge_recordings(b, a).0, "symmetric");
        one
    }

    #[test]
    fn identifiers_decide_first() {
        let (mut a, mut b) = (rec("A", Some(100_000)), rec("Totally different", Some(300_000)));
        a.isrcs = vec!["GBAYE1800888".into()];
        b.isrcs = vec!["GBAYE1800888".into(), "X".into()];
        assert!(matches!(verdict(&a, &b), Verdict::Merge { .. }), "a shared ISRC");
        a.mbids = vec!["m1".into()];
        b.mbids = vec!["m2".into()];
        assert_eq!(verdict(&a, &b), Verdict::Distinct, "MusicBrainz split them");
        b.mbids.push("m1".into());
        assert_eq!(judge_recordings(&a, &b).1, vec![Evidence::Mbid { value: "m1".into() }]);
    }

    /// The owner's strict rule (decisions_owner.md §A3), on research/09's Kate Bush pair.
    #[test]
    fn a_remaster_within_two_seconds_merges() {
        let (a, b) = (rec("Cloudbusting", Some(309_000)), rec("Cloudbusting - 2018 Remaster", Some(310_000)));
        assert!(matches!(verdict(&a, &b), Verdict::Merge { .. }));
        let far = rec("Cloudbusting - 2018 Remaster", Some(313_000));
        assert!(matches!(verdict(&a, &far), Verdict::Review { .. }), "4 s apart: ask");
        let other = rec("Cloudbusting - 2018 Remaster", Some(330_000));
        assert_eq!(verdict(&a, &other), Verdict::Distinct);
        assert!(matches!(verdict(&a, &rec("Cloudbusting", None)), Verdict::Review { .. }), "no length: ask");
    }

    /// Owner (session 006): different ISRCs merge on name + length only with a remaster word.
    #[test]
    fn different_isrcs_need_a_remaster_word() {
        let mut a = rec("Moonchild (including The Dream and The Illusion)", Some(733_080));
        let mut b = rec("Moonchild - Including \"The Dream\" and \"The Illusion\"", Some(732_807));
        a.isrcs = vec!["GBCTX9900194".into()];
        b.isrcs = vec!["GBCTX1400803".into()];
        assert!(matches!(verdict(&a, &b), Verdict::Review { .. }), "a new mix could look like this");
        b.remastered = true; // its album: "(Expanded & Remastered Original Album Mix)"
        assert!(matches!(verdict(&a, &b), Verdict::Merge { .. }));
        b.isrcs.clear();
        b.remastered = false;
        assert!(matches!(verdict(&a, &b), Verdict::Merge { .. }), "one side without an ISRC: the length rule");
    }

    /// The catalogue's text fallback: a merge beats a review, then the earlier candidate wins.
    #[test]
    fn best_match_prefers_a_merge_then_the_closest_length() {
        let mut song = rec("Echoes", Some(441_000));
        song.isrcs = vec!["FR6V80444766".into()];
        let with = |title: &str, ms: u64, isrc: &str, remastered: bool| {
            let mut c = rec(title, Some(ms));
            c.isrcs = vec![isrc.into()];
            c.remastered = remastered;
            c
        };
        let reissue = with("Echoes", 441_000, "GBF077820290", false);
        let remaster = with("Echoes - Remastered 2023", 442_500, "GBUM72301060", true);
        let other = with("Song Within A Song", 441_000, "GBF077621300", false);
        let (i, v, _) = best_match(&song, &[other.clone(), reissue.clone(), remaster.clone()]).unwrap();
        assert_eq!(i, 2, "the remaster merges, so it beats the closer plain reissue (a review)");
        assert!(matches!(v, Verdict::Merge { .. }));
        let (i, v, _) = best_match(&song, &[with("Echoes", 444_000, "X", false), reissue]).unwrap();
        assert_eq!(i, 0, "two reviews: the earlier (more popular) one");
        assert!(matches!(v, Verdict::Review { .. }));
        assert!(best_match(&song, &[other]).is_none());
        // Name keys work as the artist identity too (the catalogue's artists are not chorus ids).
        let keyed = |title: &str, artist: &str| RecordingFacts {
            linked: Vec::new(),
            mbids: vec![],
            isrcs: vec![],
            artists: vec![crate::key::NameKey::artist(artist)],
            lead: None,
            guests: Guests::default(),
            title: Title::parse(title),
            duration_ms: Some(200_000),
            releases: vec![],
            heard_on: HeardOn::Unknown,
            albums: vec![],
            remastered: false,
        };
        let one = keyed("Cloudbusting", "Kate Bush");
        assert!(best_match(&one, &[keyed("Cloudbusting", "KATE BUSH")]).is_some());
        assert!(best_match(&one, &[keyed("Cloudbusting", "Kate Bushes")]).is_none());
    }

    #[test]
    fn versions_artists_and_shared_releases_keep_recordings_apart() {
        let a = rec("Red", Some(388_000));
        assert_eq!(verdict(&a, &rec("Red - Live", Some(388_500))), Verdict::Distinct);
        let mut other_artist = rec("Red", Some(388_000));
        other_artist.artists = vec![2];
        assert_eq!(verdict(&a, &other_artist), Verdict::Distinct);
        let (mut x, mut y) = (rec("Untitled", Some(60_000)), rec("Untitled", Some(60_500)));
        x.releases = vec![Placement::at(7, Some((1, 1)))];
        y.releases = vec![Placement::at(7, Some((1, 2)))];
        assert_eq!(verdict(&x, &y), Verdict::Distinct, "two tracks of one album");
    }

    /// Owner, 2026-12-15, *Still Fools*: an OPUS with no track number (5:33) beside the FLAC track 1
    /// (5:32) was a second row of the album.
    #[test]
    fn an_unnumbered_copy_is_the_albums_song() {
        let on = |title: &str, ms: u64, at: Option<(i64, i64)>| {
            let mut r = rec(title, Some(ms));
            r.releases = vec![Placement::at(7, at)];
            r
        };
        let flac = on("Lord Of Light", 332_000, Some((1, 1)));
        let (v, why) = judge_recordings(&on("Lord of Light", 333_000, None), &flac);
        assert!(matches!(v, Verdict::Merge { .. }), "{v:?}");
        assert!(why.contains(&Evidence::SameAlbum));
        assert!(matches!(verdict(&on("Lord of Light", 336_500, None), &flac), Verdict::Merge { .. }), "a silent tail");
        assert_eq!(verdict(&on("Lord of Light", 360_000, None), &flac), Verdict::Distinct, "another take");
        assert_eq!(verdict(&on("Lord of Light (Live)", 332_000, None), &flac), Verdict::Distinct);
        assert_eq!(
            verdict(&on("Lord of Light", 332_000, None), &on("Lord of Light", 332_000, None)),
            Verdict::Distinct
        );
    }

    /// A download made before the album was out numbers its singles 1 and 2.
    #[test]
    fn a_copy_at_another_songs_place_is_the_albums_song() {
        let on = |title: &str, ms: u64, number: i64, misplaced: bool| {
            let at = Placement { misplaced, ..Placement::at(7, Some((1, number))) };
            RecordingFacts { releases: vec![at], ..rec(title, Some(ms)) }
        };
        let own = on("Marea", 308_354, 2, false);
        assert!(matches!(verdict(&on("Marea", 308_400, 1, true), &own), Verdict::Merge { .. }));
        assert_eq!(verdict(&on("Marea", 308_400, 1, false), &own), Verdict::Distinct, "two songs of one name");
        assert_eq!(verdict(&on("Marea", 311_000, 1, true), &own), Verdict::Distinct, "another cut");
    }

    /// Owner, 2026-12-16, *Thick as a Brick*: the CD's two parts and the download of its remaster,
    /// each at the same place, with other ISRCs and up to 10 s longer, were four rows.
    #[test]
    fn two_copies_at_one_place_of_an_album_are_one_song() {
        let on = |title: &str, ms: u64, number: i64, isrc: &str| {
            let mut r = rec(title, Some(ms));
            r.releases = vec![Placement::at(1, Some((1, number)))];
            r.isrcs = vec![isrc.parse().unwrap()];
            r
        };
        let cd = on("Thick as a Brick (Part 2)", 1_260_000, 2, "GBAYK1200122");
        let remaster = on("Thick as a Brick (Pt. II) - 1997 Remaster", 1_270_040, 2, "GBAYK9700044");
        assert!(matches!(verdict(&cd, &remaster), Verdict::Merge { .. }));
        let first = on("Thick as a Brick (Pt. I) - 1997 Remaster", 1_260_000, 1, "GBAYK9700043");
        assert_eq!(verdict(&cd, &first), Verdict::Distinct);
        let edit = on("Thick as a Brick (Part 2)", 169_000, 2, "GBAYK9700045");
        assert_eq!(verdict(&cd, &edit), Verdict::Distinct, "an excerpt");
    }

    fn only_on(title: &str, ms: u64, albums: &[AlbumSays]) -> RecordingFacts {
        RecordingFacts { heard_on: HeardOn::of(albums), ..rec(title, Some(ms)) }
    }

    fn album(title: &str) -> AlbumSays {
        AlbumSays { title: title.into(), ..AlbumSays::default() }
    }

    /// Tidy up's real questions (owner, 2026-12-15): the trivial one is decided, the open one is asked.
    #[test]
    fn a_compilation_reissues_the_song() {
        let british = AlbumSays { others: true, ..album("British 60s Pop") };
        let one = only_on("The House of the Rising Sun", 269_000, &[british]);
        let hits = album("Rock 'n' Roll - The Greatest Years - 1963-64, Vol. 1");
        let mut other = only_on("The House of the Rising Sun", 272_100, &[hits]);
        let (v, why) = judge_recordings(&one, &other);
        assert!(matches!(v, Verdict::Merge { .. }), "{v:?}");
        assert!(why.contains(&Evidence::Compilation), "it says why");
        // Two ISRCs 3 s apart may be a new recording for the compilation: still a question.
        let mut coded = one.clone();
        coded.isrcs = vec!["GBAYE6400001".into()];
        other.isrcs = vec!["USA370500001".into()];
        assert!(matches!(verdict(&coded, &other), Verdict::Review { .. }));
        other.duration_ms = Some(270_000);
        assert!(matches!(verdict(&coded, &other), Verdict::Merge { .. }), "of one length, an ISRC is only a reissue's");
        // Neither album is a compilation: "Nights" 5:00 and "Brasilian Skies" 4:55 is a real question.
        let nights = only_on("Nights", 300_000, &[album("Nights")]);
        assert!(matches!(
            verdict(&nights, &only_on("Nights", 295_000, &[album("Brasilian Skies")])),
            Verdict::Review { .. }
        ));
    }

    #[test]
    fn a_live_albums_song_is_not_asked_about_beside_the_studio_one() {
        let live =
            AlbumSays { types: vec![SecondaryType::Live], ..album("Radical Action to Unseat the Hold of Monkey Mind") };
        let concert = only_on("Red", 388_000, &[live]);
        assert_eq!(verdict(&concert, &only_on("Red", 384_500, &[album("Red")])), Verdict::Distinct);
        let hits = only_on("Red", 384_500, &[album("The Essential King Crimson")]);
        assert_eq!(verdict(&concert, &hits), Verdict::Distinct, "nor merged with a compilation's studio take");
    }

    /// A concert as long as the other take, to the second: nothing but a person merges them, however
    /// the ISRCs, a remaster word or a compilation would explain the rest.
    #[test]
    fn a_live_albums_song_of_the_same_length_is_asked_about() {
        let coded = |r: RecordingFacts, isrc: &str| RecordingFacts { isrcs: vec![isrc.into()], ..r };
        let concert = only_on("Red", 388_000, &[album("Live in Toronto")]);
        let others = [album("Greatest Hits"), album("Red"), album("Red (Remastered)"), AlbumSays::default()];
        for other in others {
            let remastered = crate::title::mentions_remaster(&other.title);
            let studio = RecordingFacts { remastered, ..only_on("Red", 389_000, std::slice::from_ref(&other)) };
            let (v, why) = judge_recordings(&concert, &studio);
            assert!(matches!(v, Verdict::Review { .. }), "{other:?}: {v:?}");
            assert!(why.contains(&Evidence::LiveAlbum), "it says why");
            let v = verdict(&coded(concert.clone(), "GBAAA7400001"), &coded(studio, "GBAAA9600001"));
            assert!(matches!(v, Verdict::Review { .. }), "ISRCs differ, {other:?}: {v:?}");
        }
        let again = only_on("Red", 389_000, &[album("Live at Orpheum")]);
        assert!(matches!(verdict(&concert, &again), Verdict::Merge { .. }), "both are live: the usual rules");
        let shared = [coded(concert, "GBAAA7400001"), coded(only_on("Red", 389_000, &[album("Red")]), "GBAAA7400001")];
        assert!(matches!(verdict(&shared[0], &shared[1]), Verdict::Merge { .. }), "one ISRC is one recording");
    }

    /// A stream whose service named no album may be the concert: it isn't ruled out.
    #[test]
    fn a_live_albums_plain_title_is_the_take_that_says_live() {
        let monkey = "Radical Action (To Unseat the Hold of Monkey Mind)";
        let cd = AlbumSays { types: vec![SecondaryType::Live], ..album(monkey) };
        let live = |title: &str, ms, a: &AlbumSays, isrc: &str| RecordingFacts {
            isrcs: vec![isrc.to_owned()],
            albums: vec![crate::title::album_key(&a.title)],
            ..only_on(title, ms, std::slice::from_ref(a))
        };
        let other = album("Radical Action (To Unseat the Hold of Monkey Mind) (Live)");
        let one = live("Epitaph", 520_000, &cd, "GBCTX1600001");
        assert!(matches!(
            verdict(&one, &live("Epitaph - Live", 521_000, &other, "GBCTX1600099")),
            Verdict::Merge { .. }
        ));
        let applause = live("Epitaph - Live", 524_500, &other, "GBCTX1600099");
        assert!(matches!(verdict(&one, &applause), Verdict::Merge { .. }), "cut elsewhere in the applause");
        let evening = album("Live in Chicago");
        assert_eq!(verdict(&one, &live("Epitaph - Live", 524_000, &evening, "GBCTX1600001x")), Verdict::Distinct);
        let studio = live("Epitaph", 520_000, &album("In the Court of the Crimson King"), "GBCTX6900001");
        assert_eq!(verdict(&studio, &live("Epitaph - Live", 520_000, &other, "GBCTX1600099")), Verdict::Distinct);
    }

    #[test]
    fn a_song_of_no_known_album_is_not_ruled_out_beside_a_live_one() {
        let concert = only_on("Red", 388_000, &[album("Live in Toronto")]);
        assert!(matches!(verdict(&concert, &only_on("Red", 384_500, &[])), Verdict::Review { .. }));
        assert_eq!(verdict(&concert, &only_on("Red", 360_000, &[])), Verdict::Distinct);
    }

    #[test]
    fn one_regular_album_makes_a_recording_regular() {
        let hits = album("Greatest Hits");
        assert_eq!(HeardOn::of(std::slice::from_ref(&hits)), HeardOn::Compilations);
        assert_eq!(HeardOn::of(&[hits, album("Hounds of Love")]), HeardOn::Regular);
        assert_eq!(HeardOn::of(&[album("Live in Paris")]), HeardOn::Live);
        assert_eq!(HeardOn::of(&[]), HeardOn::Unknown);
        assert_eq!(HeardOn::of(&[AlbumSays::default()]), HeardOn::Unknown);
        assert_eq!(HeardOn::of(&[AlbumSays::default(), album("Live in Paris")]), HeardOn::Live);
    }

    fn group(title: &str, recordings: &[i64]) -> GroupFacts {
        GroupFacts {
            mbid: None,
            artists: vec![1],
            title: Title::parse(title),
            recordings: recordings.to_vec(),
            lengths_ms: vec![Some(200_000); recordings.len()],
            self_titled: false,
            stand_in: false,
        }
    }

    /// The name of a self-titled album is only the band's: another album of it may be "the deluxe edition".
    #[test]
    fn an_album_called_like_its_artist_needs_more_than_its_name() {
        let own = |title: &str, songs: &[i64]| GroupFacts { self_titled: true, ..group(title, songs) };
        let (first, deluxe) = (own("The Lanterns", &[1, 2]), own("The Lanterns (Deluxe Edition)", &[3, 4]));
        assert!(matches!(judge_groups(&first, &deluxe).0, Verdict::Review { .. }));
        assert!(matches!(judge_groups(&deluxe, &first).0, Verdict::Review { .. }));
        let shares = own("The Lanterns (Deluxe Edition)", &[2, 3]);
        assert!(matches!(judge_groups(&first, &shares).0, Verdict::Merge { .. }), "a song in common");
        let known = |g: &GroupFacts| GroupFacts { mbid: Some("m".into()), ..g.clone() };
        assert!(matches!(judge_groups(&known(&first), &known(&deluxe)).0, Verdict::Merge { .. }), "one record");
    }

    /// The inbox of 2026-12-23: 29 questions, 21 of them an upload beside the album or single of its name.
    #[test]
    fn an_upload_filed_alone_is_no_album_to_ask_about() {
        let long = |g: GroupFacts, ms: Option<u64>| GroupFacts { lengths_ms: vec![ms], ..g };
        let upload = |title: &str, ms| GroupFacts { stand_in: true, ..long(group(title, &[9]), ms) };
        let album = GroupFacts { mbid: Some("m".into()), ..long(group("Paper Moon", &[1]), Some(240_000)) };
        let judge = |a: &GroupFacts, b: &GroupFacts| {
            let one = judge_groups(a, b).0;
            assert_eq!(one, judge_groups(b, a).0, "symmetric");
            one
        };
        assert_eq!(judge(&album, &upload("Paper Moon", Some(169_000))), Verdict::Distinct);
        assert_eq!(judge(&album, &upload("Paper Moon (Deluxe Edition)", Some(169_000))), Verdict::Distinct);
        // It may be the album's song under another credit: a person tells.
        assert!(matches!(judge(&album, &upload("Paper Moon", Some(241_000))), Verdict::Review { .. }));
        assert!(matches!(judge(&album, &upload("Paper Moon", None)), Verdict::Review { .. }));
        let edition = upload("Paper Moon (Deluxe Edition)", Some(241_000));
        assert!(matches!(judge(&album, &edition), Verdict::Review { .. }), "its word makes it no edition");
        // The same song after all: one recording.
        let same = GroupFacts { recordings: vec![1], ..upload("Paper Moon", Some(240_000)) };
        assert!(matches!(judge(&album, &same), Verdict::Merge { .. }));
        // An album of its own is asked about as ever.
        let other = long(group("Paper Moon", &[5]), Some(169_000));
        assert!(matches!(judge(&album, &other), Verdict::Review { .. }));
    }

    #[test]
    fn editions_group_on_edition_words_or_shared_recordings() {
        let plain = group("Meliora", &[1, 2]);
        assert!(matches!(judge_groups(&plain, &group("Meliora (Deluxe Edition)", &[8, 9])).0, Verdict::Merge { .. }));
        let live = group("Radical Action (Live)", &[5]);
        assert_eq!(judge_groups(&group("Radical Action", &[6]), &live).0, Verdict::Distinct);
        for other in ["Meliora (Dark Remix)", "Meliora (Taylor's Version)", "Meliora (Acoustic Version)"] {
            assert_eq!(judge_groups(&plain, &group(other, &[7])).0, Verdict::Distinct, "{other}");
        }
        let remixed = group("Meliora (2004 Remix / Expanded Edition)", &[7]);
        assert!(matches!(judge_groups(&plain, &remixed).0, Verdict::Merge { .. }), "an edition, remixed");
        assert!(matches!(judge_groups(&group("Radical Action", &[5]), &live).0, Verdict::Merge { .. }));
        assert!(
            matches!(
                judge_groups(&group("Peter Gabriel", &[1]), &group("Peter Gabriel", &[2])).0,
                Verdict::Review { .. }
            ),
            "two plain equal titles: ask"
        );
        let mut a = group("Meliora", &[1]);
        let mut b = group("Meliora (Deluxe Edition)", &[1]);
        a.mbid = Some("g1".into());
        b.mbid = Some("g2".into());
        assert_eq!(judge_groups(&a, &b).0, Verdict::Distinct);
    }
}
