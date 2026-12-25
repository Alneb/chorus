//! When two recordings are one, and when two releases are editions of one album
//! (docs/design/IDENTITY.md).
//!
//! Pure rules over facts the store gathers. Each judgement returns a [`Verdict`] and the typed
//! [`Evidence`] behind it, which the journal stores with the merge (or the review item).
//!
//! **Recordings**, in order:
//! 1. both carry MusicBrainz ids and share none → distinct (MusicBrainz already split them);
//! 2. a shared MBID → merge, and so when both were found to be one MusicBrainz recording (by an album's
//!    track list or an ISRC, never by name alone), or one was found to be the one the other's tag names;
//! 3. a shared ISRC → merge, unless the lengths are more than [`SAME_ISRC_MS`] apart (one-way key: the same
//!    ISRC is the same recording, a different ISRC proves nothing);
//! 4. different artists, cores or versions → distinct; on one release together at two places →
//!    distinct (two tracks of one album, "Untitled" and "Untitled"). On one release where **one of
//!    them has no track number** (a stream or a download whose source printed none), they are that
//!    album's one song within [`REVIEW_LENGTH_MS`] → merge (owner, 2026-12-15: *Still Fools*,
//!    "Lord of Light" twice). At **one place of one release** (the CD's rip and a download of it),
//!    equal in name and within [`SAME_PLACE_MS`] → merge (owner, 2026-12-16: *Thick as a Brick*,
//!    whose 1997 remaster runs 10 s longer, was listed twice);
//!    So is one that stands at another song's place, within [`SAME_LENGTH_MS`]: a file made while only the
//!    album's singles were out (owner, 2026-12-23: two songs at place 1);
//!    So is one that a source wrote with the album's name behind it ("Harbour - Tide Hall Sessions Volume
//!    1"), beside the plain title on that same album: within [`SAME_LENGTH_MS`] they are one, whatever their
//!    numbers, as some sources count on from one disc to the next;
//!    A plain title on an album and on that album in other takes ("Untrue" and "Untrue (Instrumentals)",
//!    "(Remixes)", "(Acoustic)") → distinct, however equal the lengths;
//!    The credits needn't name the same people: "Song (feat. B)" by A is "Song" by A and B (owner,
//!    2026-12-23). Both must start with the same artist, name no guest against the other
//!    ([`crate::guests`]), be the plain take, and run within [`SAME_LENGTH_MS`]. A title that names the
//!    guest (also as "(with B)", where the credit names B: [`less_guest`]), one album or a single tells
//!    that only the credit differs; without any of these a singer beside the same singer with an orchestra
//!    is a question. Guests who disagree keep two songs apart even where the credits are equal:
//!    "(feat. B)" and "(feat. C)";
//!    A title in two scripts ("雨 - Ame") names the song that is only "雨" or only "Ame" elsewhere, and one with
//!    an upload's words ("Rain (Official Audio)", "Topic - Rain") the song without them, for the plain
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
//! 10. a length unknown (Bandcamp tells none): on an album of one name → merge (of two that are only on
//!     concert albums it doesn't matter which name says "(Live)"), on others → distinct. Nobody can answer
//!     without hearing both, and most were concerts and covers (39 of the owner's 63 questions). With no
//!     album known either → review.
//!
//! **Release groups** (editions of one album): a shared release-group MBID merges, two different
//! ones never do; otherwise the album artists and title cores must agree, and then shared
//! recordings or an edition word merge. A source that names no album artist gives the album the artists of
//! its song, guests too, and shops print "- Single" or "(Original Soundtrack)" behind the name: where only
//! that differs, the songs they share have to be more than half of the larger one, or, under one title, all
//! of the smaller one. They never lead to a question, and "- Single" is never "- EP". Another version
//! ("(Live)", "(… Remix)", "(Taylor's Version)") without either is another album. Two plain equal titles go
//! to review ("Peter Gabriel" is four different albums), and so does an album called like its artist beside
//! a "(Deluxe Edition)" of it: such a name says only who plays, never which album it is (owner, 2026-12-23:
//! two albums of a band, both called like the band, stood as one). A stream whose service named no album is
//! filed as a single called like the song. That is no album: unless it is about as long as a song of the
//! other, where it may be that song, nobody is asked about it.

use std::time::Duration;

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
/// Further apart, a shared ISRC proves nothing: some labels gave one code to an edit and the full song. 0.3 % of the
/// catalogue's pairs with one ISRC are.
pub const SAME_ISRC_MS: u64 = 15_000;

/// Which version of these rules produced a confidence (stored with every decision, so the
/// learned scorer of M5 can tell its training data apart).
pub const SCORER: &str = "rules-v7";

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
    /// Two streamed albums of one name with the very same picture.
    SameCover,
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
    /// How the evidence that names nothing (no id, title, folder or source) reads, the same wherever it is
    /// shown; `None` for the rest, which each reader words at its own length.
    pub fn phrase(&self) -> Option<String> {
        let words = match self {
            Self::Duration { delta_ms } => {
                return Some(format!("lengths {:.1} s apart", Duration::from_millis(*delta_ms).as_secs_f64()));
            }
            Self::Tracks { agreeing, of } => return Some(format!("{agreeing} of {of} tracks agree")),
            Self::EditionWord => "an edition word",
            Self::SameAlbum => "one album, one of them without a number of its own",
            Self::SameCover => "the same name and the same cover",
            Self::AlbumTitle => "an album of the same name",
            Self::Single => "one of them is a single or an upload of its own",
            Self::Compilation => "one of them is from a compilation",
            Self::LiveAlbum => "only one of them is from a live album",
            Self::User => "a person decided",
            Self::Download => "the file was made from its stream",
            Self::Mbid { .. }
            | Self::Isrc { .. }
            | Self::Text { .. }
            | Self::SharedRecordings { .. }
            | Self::SameFolder { .. }
            | Self::Barcode { .. }
            | Self::Claim { .. } => return None,
        };
        Some(words.to_owned())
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
    /// The song's name alone, where its title ends in the name of an album it is on
    /// ([`crate::title::without_album`]).
    pub less_album: Option<NameKey>,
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

/// On one release, and only one of the titles has that release's name behind the song.
fn album_behind<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> Option<NameKey> {
    let name = a.less_album.as_ref().or(b.less_album.as_ref())?;
    let called = |r: &RecordingFacts<A>| r.less_album.clone().unwrap_or_else(|| r.title.core_key());
    let one = a.less_album.is_some() != b.less_album.is_some() && called(a) == called(b);
    (one && together(&a.releases, &b.releases) != Together::Nowhere && within_length(a, b)).then(|| name.clone())
}

/// The song's name where its title ends in "(with B)" and its credit names B: whom it is with, and no part of
/// the name, as "(With You)" is.
pub fn less_guest<A>(song: &RecordingFacts<A>) -> Option<NameKey> {
    let (name, inside) = song.title.core().strip_suffix([')', ']'])?.rsplit_once(['(', '['])?;
    let (with, whom) = inside.trim().split_once(' ')?;
    let says = ["with", "con"].iter().any(|w| with.eq_ignore_ascii_case(w)) && song.guests.include(whom);
    says.then(|| Title::parse(name).core_key()).filter(|name| !name.is_empty())
}

/// One title says "(with B)" behind the song's name and the other doesn't: the plain take, as long.
fn guest_behind<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> Option<NameKey> {
    let (ours, theirs) = (less_guest(a), less_guest(b));
    let plain = [a, b].iter().all(|r| r.title.version() == RecordingVersion::Original);
    if (ours.is_none() && theirs.is_none()) || !plain || !within_length(a, b) {
        return None;
    }
    let name = ours.unwrap_or_else(|| a.title.core_key());
    (name == theirs.unwrap_or_else(|| b.title.core_key())).then_some(name)
}

/// One writes in two words what the other writes in one ("Big Foot", "Bigfoot"): the plain take, as long.
fn broken_otherwise<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> Option<NameKey> {
    let plain = [a, b].iter().all(|r| r.title.version() == RecordingVersion::Original);
    let name = a.title.core_key();
    let one = !name.is_empty() && name.joined() == b.title.core_key().joined();
    (one && plain && within_length(a, b)).then_some(name)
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
    let told = [a, b].iter().any(|r| !r.title.guests().is_empty() || less_guest(r).is_some() || r.is_single());
    let one_album = album_in_common(a, b) || together(&a.releases, &b.releases) != Together::Nowhere;
    Some(if told || one_album { Credited::GuestLeftOut } else { Credited::MorePeople })
}

/// The same title core and version, by the same artists (rule 4).
fn same_name<A: PartialEq>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> Option<(Evidence, Credited)> {
    let name = one_title(a, b)
        .or_else(|| album_behind(a, b))
        .or_else(|| guest_behind(a, b))
        .or_else(|| broken_otherwise(a, b))?;
    if !same_version(a, b) {
        return None;
    }
    credited(a, b).map(|c| (Evidence::Text { core: name.into_string() }, c))
}

/// Who plays along on one is another than on the other: never one song by way of a third.
pub fn guests_disagree<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> bool {
    !a.guests.agree(&b.guests)
}

/// What their ids alone say (rules 1 to 3).
fn by_id<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> Option<(Verdict, Vec<Evidence>)> {
    let merge = |confidence, evidence| Some((Verdict::Merge { confidence }, vec![evidence]));
    if let Some(m) = shared(&a.mbids, &b.mbids) {
        return merge(1.0, Evidence::Mbid { value: m.clone() });
    }
    if !a.mbids.is_empty() && !b.mbids.is_empty() {
        return Some((Verdict::Distinct, Vec::new()));
    }
    // One's tag may name what the other was found to be.
    let found = shared(&a.linked, &b.linked).or_else(|| shared(&a.mbids, &b.linked));
    if let Some(m) = found.or_else(|| shared(&a.linked, &b.mbids)) {
        return merge(0.97, Evidence::Mbid { value: m.clone() });
    }
    // One code given to two versions, or to two songs of a concert: the names and lengths decide.
    if delta(a.duration_ms, b.duration_ms).is_some_and(|d| d > SAME_ISRC_MS) {
        return None;
    }
    shared(&a.isrcs, &b.isrcs).and_then(|i| merge(0.99, Evidence::Isrc { value: i.clone() }))
}

/// Whether they are one album's song, and how far apart their lengths may be then (rule 5). `None`: two songs
/// of one album.
fn apart_at_most<A>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> Option<(bool, u64)> {
    match together(&a.releases, &b.releases) {
        Together::Apart => album_behind(a, b).map(|_| (true, SAME_LENGTH_MS)),
        Together::SamePlace => Some((true, SAME_PLACE_MS)),
        Together::Unnumbered => Some((true, REVIEW_LENGTH_MS)),
        Together::Misplaced => Some((true, SAME_LENGTH_MS)),
        Together::Nowhere => Some((false, REVIEW_LENGTH_MS)),
    }
}

/// Are these two recordings one? (Rules in the module docs.)
pub fn judge_recordings<A: PartialEq>(a: &RecordingFacts<A>, b: &RecordingFacts<A>) -> (Verdict, Vec<Evidence>) {
    if let Some(judged) = by_id(a, b) {
        return judged;
    }
    let Some((text, credited)) = same_name(a, b) else { return (Verdict::Distinct, Vec::new()) };
    if in_other_takes(a, b) {
        return (Verdict::Distinct, Vec::new());
    }
    let Some((same_album, at_most)) = apart_at_most(a, b) else { return (Verdict::Distinct, Vec::new()) };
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
    let concerts = a.heard_on == HeardOn::Live && b.heard_on == HeardOn::Live;
    if shared(&a.albums, &b.albums).is_some() || (concerts && album_in_common(a, b)) {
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
    /// The one the credit names first.
    pub lead: Option<i64>,
    /// The title of one of its releases (the default edition's).
    pub title: Title,
    /// The same without what sources print differently: the format ("- Single"), and that it is a soundtrack.
    pub short: Title,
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
    let one_title = !core.is_empty() && core == b.title.core_key();
    let common = a.recordings.iter().filter(|r| b.recordings.binary_search(r).is_ok()).count();
    if a.artists == b.artists && one_title {
        let text = Evidence::Text { core: core.into_string() };
        if common > 0 {
            return (Verdict::Merge { confidence: 0.95 }, vec![text, Evidence::SharedRecordings { count: common }]);
        }
        return by_album_name(a, b, text);
    }
    let (fewer, more) = (a.recordings.len().min(b.recordings.len()), a.recordings.len().max(b.recordings.len()));
    let enough = common > 0 && (common * 2 > more || (one_title && common == fewer));
    if enough && printed_otherwise(a, b) {
        let text = Evidence::Text { core: a.short.core_key().into_string() };
        return (Verdict::Merge { confidence: 0.9 }, vec![text, Evidence::SharedRecordings { count: common }]);
    }
    (Verdict::Distinct, Vec::new())
}

/// Whether one credit names everybody the other does.
fn one_names_all(a: &GroupFacts, b: &GroupFacts) -> bool {
    let all_in = |x: &GroupFacts, y: &GroupFacts| x.artists.iter().all(|i| y.artists.contains(i));
    all_in(a, b) || all_in(b, a)
}

/// The format printed behind an album's name.
fn format(g: &GroupFacts) -> Option<&'static str> {
    let core = g.title.core_key();
    ["single", "ep"].into_iter().find(|f| core.as_str().rsplit_once(' ').is_some_and(|(_, last)| last == *f))
}

/// Two albums that differ only in the guests their credits name, or in what their sources print behind the name.
fn printed_otherwise(a: &GroupFacts, b: &GroupFacts) -> bool {
    let name = a.short.core_key();
    let one_name = !name.is_empty() && name == b.short.core_key() && a.short.version() == b.short.version();
    let one_lead = a.artists == b.artists || (a.lead.is_some() && a.lead == b.lead);
    let one_format = format(a).zip(format(b)).is_none_or(|(x, y)| x == y);
    one_name && one_format && one_lead && one_names_all(a, b)
}

/// By one artist with other guests on each: never one album by way of a third that names none.
pub fn album_guests_disagree(a: &GroupFacts, b: &GroupFacts) -> bool {
    a.lead.is_some() && a.lead == b.lead && !one_names_all(a, b)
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
#[path = "identity_tests.rs"]
mod tests;
