//! The stream matcher (DISCOVERY.md §10, G-170): how well a provider's row answers "this song".
//! One scorer for every use: ranking a search's rows, the on-play lookup, playlist imports,
//! captures. Pure and explained, so a wrong pick can be read off its parts.
//!
//! **What it weighs** (each a named constant below, measured on a real
//! listening history):
//! * **title** — the cores after [`Title::parse`] (decorations off: "(feat. …)", "- 2011
//!   Remaster", "(Live)"), compared folded; equal cores are 1.0, otherwise a normalised edit
//!   similarity;
//! * **version** — the typed [`RecordingVersion`] of both sides, never text: the same is full
//!   marks, `Unknown` on either side is neutral, any other difference conflicts (a live or
//!   karaoke row for a studio song) and costs a factor, not just a share;
//! * **artist** — every credited artist of the row against each part of the wanted credit
//!   ("A & B feat. C" → A, B, C): one part equal is full marks;
//! * **length** — within [`LENGTH_EXACT_MS`] is full marks, falling to nothing at
//!   [`LENGTH_FAR_MS`]; beyond [`LENGTH_CONFLICT_MS`] a factor (another edit or version);
//! * **album** — the cores compared like titles, a small share (editions and compilations
//!   differ legitimately);
//! * **kind** — a song row over a video: a tie-breaker only, never above a text difference.
//!
//! How often a row was played says nothing about whether it is the song (owner, 2026-12-15): it is no
//! part of the score, so the famous studio take can't beat the concert that was asked for.
//!
//! **What it decides** ([`StreamScore::pick`]): take the row, take it only once the user confirms
//! it ([`Pick::Confirm`]), or ask. An own copy needs an [`OwnPermit`], which can't be built from a
//! confirm-first pick without the user's [`UserConfirmation`] of that one stream (owner, 2026-12-11).
//!
//! **What it knows about names** comes through one port, [`NameEvidence`], so the metadata crate
//! can feed it later (DISCOVERY.md §21); [`Aliases`] is today's in-memory book.

use crate::key::NameKey;
use crate::stream_evidence::Reading;
use crate::title::{RecordingVersion, Title, mentions_live};

use titles::{contained, sim, title_score, work_key};

mod aliases;
mod composer;
mod guess;
mod heard;
mod pick;
mod poster;
mod text;
mod titles;

pub use text::text_key;

pub use crate::words::Thing;
pub use aliases::{AliasRelation, AliasSource, Aliases, NameEvidence};
pub use composer::{played_by_many, played_by_others, player_is_known};
pub use guess::{could_be, same_but_for_script};
pub use heard::{Heard, heard, same_album};
pub use pick::{ArtistBasis, ConfirmWhy, OwnBasis, OwnPermit, Pick, SongOrigin, UserConfirmation};
pub use poster::{Poster, kind_of, may_be_guessed, poster_of, says_it_is_other};
pub use titles::{credit_parts, only_ends_alike, same_title};

/// The floor of the owning tolerance: lengths this close are the same recording (rounding).
pub const LENGTH_EXACT_MS: u64 = 3_000;
/// The length share reaches 0 at the larger of this and three tolerances.
pub const LENGTH_FAR_MS: u64 = 10_000;
/// Further apart than the larger of this and [`LENGTH_CONFLICT_PERMILLE`] of the length, the row
/// is another edit: a factor applies.
pub const LENGTH_CONFLICT_MS: u64 = 30_000;
pub const LENGTH_CONFLICT_PERMILLE: u64 = 50;

/// Who asks (owner, 2026-12-11): **playing** a stream, where a slightly-off version costs little,
/// or **owning** a file (a download, a library match), where a wrong file costs more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchProfile {
    Stream,
    Own,
}

impl MatchProfile {
    /// How far apart two lengths may be and still be one recording: the larger of a floor and a
    /// share of the length, because a 21-minute side differs by more seconds than a 3-minute
    /// song for the same reasons (silence, fades, remasters). Chosen from the owner's history:
    /// of the 470 songs with a right row, 461 are within 3 s (rounding); the
    /// rest sit at 0.9–3.1 % (remasters, edits), then a gap to 6 % and over 20 % (other versions).
    /// Owning: max(3 s, 1 %). Streaming: max(6 s, 2.5 %).
    pub const fn length_tolerance_ms(self, len_ms: u64) -> u64 {
        let (floor, permille) = match self {
            Self::Own => (LENGTH_EXACT_MS, 10),
            Self::Stream => (6_000, 25),
        };
        let share = len_ms / 1000 * permille;
        if share > floor { share } else { floor }
    }
}

const W_TITLE: f64 = 0.40;
const W_ARTIST: f64 = 0.30;
const W_LENGTH: f64 = 0.25;
const W_ALBUM: f64 = 0.05;
/// Applied to the whole score when the versions conflict.
const VERSION_CONFLICT_FACTOR: f64 = 0.55;
/// Applied when the lengths are further apart than [`LENGTH_CONFLICT_MS`].
const LENGTH_CONFLICT_FACTOR: f64 = 0.6;
/// The tie-breaker, added after the factors.
const W_KIND: f64 = 0.02;

/// A score at or above this (with no conflict) is a sure match: the on-play lookup takes it
/// without asking. Tuned so the eval has no confident-wrong pick (DISCOVERY.md §10).
pub const AUTO_ACCEPT: f64 = 0.92;

/// What is wanted: a library recording, a listen, a playlist entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted<'a> {
    pub title: &'a str,
    /// The credit as one string ("A & B feat. C").
    pub artist: &'a str,
    pub album: Option<&'a str>,
    pub duration_ms: Option<u64>,
    pub origin: SongOrigin,
}

/// What a row is, by how far it says itself whose it is ([`kind_of`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferKind {
    /// An official song (an album track).
    Song,
    /// A page of a shop where artists and labels sell their own (Bandcamp).
    Page,
    /// A video or upload of a channel that is known by its name.
    Video,
    /// An upload whose account proves nothing.
    Upload,
}

/// One provider row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Offer<'a> {
    pub title: &'a str,
    pub artists: &'a [String],
    pub album: Option<&'a str>,
    pub duration_ms: Option<u64>,
    pub version: RecordingVersion,
    pub kind: OfferKind,
}

/// How the versions compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionAgreement {
    Same,
    /// One side doesn't say (`Unknown`).
    Neutral,
    Conflicting,
}

/// A row's score and its parts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamScore {
    pub total: f64,
    pub title: f64,
    pub artist: f64,
    pub length: Option<f64>,
    pub album: Option<f64>,
    pub version: VersionAgreement,
    pub length_conflict: bool,
    /// |wanted − offered| length, when both are known; and the wanted length.
    pub length_delta_ms: Option<u64>,
    pub wanted_ms: Option<u64>,
    pub kind: OfferKind,
    /// The strict rules hold: [`same_title`], and an [`ArtistBasis`] other than `Unmatched`. No
    /// edit distance.
    pub exact: bool,
    /// Why the artist counts (a fan upload is [`ArtistBasis::NamedInTitle`], shown as "upload").
    pub basis: ArtistBasis,
    pub poster: Poster,
    /// The row's own text says that it is something else ([`says_it_is_other`]): it is never taken.
    pub other: Option<Thing>,
}

impl StreamScore {
    /// The total with `profile`'s length curve (`total` is the owning one, used for ranking).
    pub fn total_for(&self, profile: MatchProfile) -> f64 {
        let length = self.length_delta_ms.zip(self.wanted_ms).map(|(d, w)| length_part(profile, w, d));
        combine(self, length)
    }

    /// The lengths agree within `profile`'s tolerance; `None` when one is unknown.
    pub fn length_ok(&self, profile: MatchProfile) -> Option<bool> {
        self.length_delta_ms.zip(self.wanted_ms).map(|(d, w)| d <= profile.length_tolerance_ms(w))
    }

    /// Sure enough to take without asking, for `profile`: [`Pick::Take`].
    pub fn sure(&self, profile: MatchProfile) -> bool {
        self.pick(profile) == Pick::Take
    }

    /// What to do with the row for `profile`.
    ///
    /// A video or upload is held to the strict match (owner, 2026-12-11: uploads complete the
    /// catalogue, but no false positives): exact title and artist, and a known length within the
    /// tolerance. A weak match on a video is never taken, whatever its total. One that the artist didn't post needs a
    /// person's yes: until then it is a guess (owner, 2026-12-26). A video-origin
    /// match from any uploader is taken for streaming and needs the user's yes for owning (owner,
    /// session 016). The album never decides (a compilation or a single holds the same
    /// recording): it is a small share only.
    pub fn pick(&self, profile: MatchProfile) -> Pick {
        let strict = self.exact && self.length_ok(profile) == Some(true);
        if !self.agrees(profile) || (self.kind != OfferKind::Song && !strict) {
            return Pick::Ask;
        }
        match (self.kind, self.basis, profile) {
            (OfferKind::Song, _, _) | (_, ArtistBasis::VideoOrigin, MatchProfile::Stream) => Pick::Take,
            (_, ArtistBasis::Unmatched, _) => Pick::Ask,
            (_, ArtistBasis::VideoOrigin, MatchProfile::Own) => Pick::Confirm(ConfirmWhy::VideoOrigin),
            _ if self.poster == Poster::Other => Pick::Confirm(ConfirmWhy::Upload),
            _ => Pick::Take,
        }
    }

    /// Whether it scores high enough and nothing speaks against it. A known length must agree: a sure pick is played
    /// (or kept) without asking.
    fn agrees(&self, profile: MatchProfile) -> bool {
        self.total_for(profile) >= AUTO_ACCEPT
            && self.version != VersionAgreement::Conflicting
            && !self.length_conflict
            && self.length_ok(profile) != Some(false)
            && self.other.is_none()
    }
}

/// The version wanted: the title's, or a live album's when the title names none (a track of
/// "Live in Paris" is live even when its title doesn't say so).
pub fn wanted_version(title: &str, album: Option<&str>) -> RecordingVersion {
    match Title::parse(title).version() {
        RecordingVersion::Original if mentions_live(title) || album.is_some_and(mentions_live) => {
            RecordingVersion::Live
        }
        v => v,
    }
}

/// The version a row is: its own, or live when only its album says so. A live album's song rows
/// carry the bare title ("The Court of the Crimson King" on "Radical Action … (Live)"), which read as
/// the studio version and lost to it (owner, 2026-12-14).
fn offer_version(o: &Offer<'_>) -> RecordingVersion {
    match o.version {
        RecordingVersion::Original | RecordingVersion::Unknown if o.album.is_some_and(mentions_live) => {
            RecordingVersion::Live
        }
        v => v,
    }
}

/// Share of an artist name contained, word-aligned, in a longer one ("Ana Ruiz" in "The Ana Ruiz
/// Quartet"): a band named after its leader, or a "feat." left in the name.
const CONTAINED_ARTIST: f64 = 0.9;

/// A video row (an upload: the artist is a channel) names the wanted artist or album in its
/// title, the uploaders' convention ("Artist - Title", "Title (Game OST)"). A soundtrack is named by its
/// work alone: nobody writes "(Original Game Soundtrack)" there.
pub fn upload_names(want_artist: &str, want_album: Option<&str>, offer_title: &str) -> bool {
    let t = text_key(offer_title);
    let album = want_album.map(work_key).filter(|a| a.contains(' '));
    credit_parts(want_artist).iter().chain(album.iter()).any(|n| contained(n, &t) && n.len() < t.len())
}

/// The artists agree by the strict rule (one part equal, or contained word-aligned), with alias
/// evidence (an empty book for none).
pub fn same_artist_with(want: &str, offer: &[String], aliases: &dyn NameEvidence) -> bool {
    artist_score_with(want, offer, aliases) >= CONTAINED_ARTIST
}

/// The best agreement of any part of the wanted credit, or any name known for it, with any part
/// of the row's credit. A `Same` alias counts as the name itself; a band/member relation is
/// capped at [`CONTAINED_ARTIST`] (strong, not identical).
fn artist_score_with(want: &str, offer: &[String], aliases: &dyn NameEvidence) -> f64 {
    let mut theirs: Vec<String> = offer.iter().flat_map(|a| credit_parts(a)).collect();
    theirs.push(text_key(&offer.join(" & ")));
    let one = |w: &str| {
        theirs
            .iter()
            .map(|o| if contained(w, o) && w != o { sim(w, o).max(CONTAINED_ARTIST) } else { sim(w, o) })
            .fold(0.0, f64::max)
    };
    credit_parts(want)
        .iter()
        .flat_map(|w| {
            std::iter::once((w.clone(), 1.0)).chain(aliases.related(w).into_iter().map(|(n, r)| (n, r.cap())))
        })
        .map(|(w, cap)| one(&w).min(cap))
        .fold(0.0, f64::max)
}

fn version_agreement(want: RecordingVersion, offer: RecordingVersion) -> VersionAgreement {
    match (want, offer) {
        (a, b) if a == b => VersionAgreement::Same,
        (RecordingVersion::Unknown, _) | (_, RecordingVersion::Unknown) => VersionAgreement::Neutral,
        _ => VersionAgreement::Conflicting,
    }
}

/// The wanted length and the difference, when both are known.
fn length_delta(want: Option<u64>, offer: Option<u64>) -> Option<(u64, u64)> {
    let (w, o) = (want.filter(|&w| w > 0)?, offer.filter(|&o| o > 0)?);
    Some((w, w.abs_diff(o)))
}

/// The length share: full within `profile`'s tolerance, falling to 0 at three tolerances (at
/// least [`LENGTH_FAR_MS`]).
fn length_part(profile: MatchProfile, want: u64, d: u64) -> f64 {
    let tol = profile.length_tolerance_ms(want);
    let far = LENGTH_FAR_MS.max(3 * tol);
    if d <= tol { 1.0 } else { 1.0 - ms_f64((d - tol).min(far - tol)) / ms_f64(far - tol) }
}

/// Milliseconds as a float: exact up to 49 days (`u32`), saturating beyond (no song is longer).
fn ms_f64(ms: u64) -> f64 {
    f64::from(u32::try_from(ms).unwrap_or(u32::MAX))
}

fn length_conflicts(want: u64, d: u64) -> bool {
    d > LENGTH_CONFLICT_MS.max(want / 1000 * LENGTH_CONFLICT_PERMILLE)
}

/// The weighted total of a score's parts, with `length` as the length share.
fn combine(s: &StreamScore, length: Option<f64>) -> f64 {
    let mut parts = vec![(W_TITLE, s.title), (W_ARTIST, s.artist)];
    if let Some(l) = length {
        parts.push((W_LENGTH, l));
    }
    if let Some(a) = s.album {
        parts.push((W_ALBUM, a));
    }
    let weight: f64 = parts.iter().map(|(w, _)| w).sum();
    let mut total = parts.iter().map(|(w, x)| w * x).sum::<f64>() / weight;
    if s.version == VersionAgreement::Conflicting {
        total *= VERSION_CONFLICT_FACTOR;
    }
    if s.length_conflict {
        total *= LENGTH_CONFLICT_FACTOR;
    }
    if s.other.is_some() && s.version != VersionAgreement::Conflicting {
        total *= VERSION_CONFLICT_FACTOR;
    }
    let kind = if s.kind == OfferKind::Song { 1.0 } else { 0.0 };
    total * (1.0 - W_KIND) + W_KIND * kind
}

/// Score one row, with no alias evidence.
pub fn score(w: &Wanted<'_>, o: &Offer<'_>) -> StreamScore {
    score_with(w, o, &Aliases::default())
}

/// Score one row, with everything known about the names ([`Aliases`]).
pub fn score_with(w: &Wanted<'_>, o: &Offer<'_>, aliases: &dyn NameEvidence) -> StreamScore {
    // Context for decorations: every credit, and both album names.
    let mut credits: Vec<String> = o.artists.to_vec();
    credits.extend(credit_parts(w.artist));
    credits.extend(w.album.iter().chain(o.album.iter()).map(|a| (*a).to_owned()));
    let title = title_score(w.title, o.title, &credits);
    let poster = poster_of(o.kind, o.artists, w.artist, aliases);
    // "NightForestVEVO" is Night Forest.
    let own_channel = poster == Poster::Artist;
    let mut artist = if own_channel { 1.0 } else { artist_score_with(w.artist, o.artists, aliases) };
    let basis = artist_basis(w, o, artist);
    if matches!(basis, ArtistBasis::NamedInTitle | ArtistBasis::VideoOrigin) {
        artist = CONTAINED_ARTIST;
    }
    // A shop's page is a service's own only for whom it credits.
    let poster = if o.kind == OfferKind::Page && basis != ArtistBasis::Credited { Poster::Other } else { poster };
    let exact = same_title(w.title, o.title, &credits) && basis != ArtistBasis::Unmatched;
    let delta = length_delta(w.duration_ms, o.duration_ms);
    // The album is weak evidence only (owner, 2026-12-11): a compilation, a single or a deluxe
    // edition holds the same recording, so a different album lowers the score a little and
    // never vetoes.
    let album = match (w.album, o.album) {
        (Some(a), Some(b)) => Some(title_score(a, b, &credits)),
        _ => None,
    };
    let mut s = StreamScore {
        total: 0.0,
        title,
        artist,
        length: delta.map(|(w, d)| length_part(MatchProfile::Own, w, d)),
        album,
        version: version_agreement(wanted_version(w.title, w.album), offer_version(o)),
        length_conflict: delta.is_some_and(|(w, d)| length_conflicts(w, d)),
        length_delta_ms: delta.map(|(_, d)| d),
        wanted_ms: delta.map(|(w, _)| w),
        kind: o.kind,
        exact,
        basis,
        poster,
        other: says_it_is_other(w, o.title, o.artists, o.kind),
    };
    s.total = s.total_for(MatchProfile::Own);
    s
}

/// Why the row's artist counts, given its artist agreement `artist`.
fn artist_basis(w: &Wanted<'_>, o: &Offer<'_>, artist: f64) -> ArtistBasis {
    match (artist >= CONTAINED_ARTIST, o.kind, w.origin) {
        (true, _, _) => ArtistBasis::Credited,
        (false, OfferKind::Song, _) => ArtistBasis::Unmatched,
        (false, _, _) if upload_names(w.artist, w.album, o.title) => ArtistBasis::NamedInTitle,
        (false, _, SongOrigin::Video) => ArtistBasis::VideoOrigin,
        (false, _, SongOrigin::Release) => ArtistBasis::Unmatched,
    }
}

/// The wanted song in a reading's words. Only its names are taken: our length stays, and a reading of
/// another version or length is another recording, whatever its ISRC says (shared ISRCs are common).
pub fn read_as<'a>(w: &Wanted<'a>, r: &'a Reading) -> Option<Wanted<'a>> {
    let same = wanted_version(w.title, w.album) == wanted_version(&r.title, r.album.as_deref());
    let near = length_delta(w.duration_ms, r.duration_ms)
        .is_none_or(|(len, d)| d <= MatchProfile::Own.length_tolerance_ms(len));
    (same && near).then_some(Wanted {
        title: &r.title,
        artist: &r.artist,
        album: r.album.as_deref(),
        duration_ms: w.duration_ms.or(r.duration_ms),
        origin: w.origin,
    })
}

crate::wire_enum! {
    /// What a row of the same song is to the recording asked about.
    #[derive(PartialOrd, Ord)]
    pub enum Kin {
        /// The same recording, at a service.
        Same = "same",
        /// The song by its artist, sung or mixed another time.
        Version = "version",
        /// Somebody else's.
        Cover = "cover",
    }
}

/// Longer than this beside the song asked for, a row is a whole concert or album that names it.
const WHOLE_CONCERT_MS: u64 = 10 * 60 * 1000;

/// Whether the row is so much longer (or shorter) than the song that it is another thing of its name.
fn is_concert(s: &StreamScore) -> bool {
    s.length_delta_ms.zip(s.wanted_ms).is_some_and(|(by, wanted)| by > WHOLE_CONCERT_MS.max(wanted))
}

fn kin(w: &Wanted<'_>, o: &Offer<'_>, s: &StreamScore) -> Kin {
    if offer_version(o) == RecordingVersion::Cover {
        return Kin::Cover;
    }
    // Without a length only the whole title tells: "(Lake Hall Sessions)" is not the album's take.
    let alike = s.length_ok(MatchProfile::Stream).unwrap_or_else(|| NameKey::text(w.title) == NameKey::text(o.title));
    if matches!(s.other, Some(Thing::Cover | Thing::Tribute | Thing::Karaoke)) {
        return Kin::Cover;
    }
    if alike && s.version != VersionAgreement::Conflicting && s.other.is_none() { Kin::Same } else { Kin::Version }
}

/// The rows of the same song (same title, the artist's), for a song's "other versions" list: the
/// same recording first, then other versions, covers last; within each, the wanted version, then rows
/// that don't say, then the closest length first. The total alone put a studio take above the live one asked for when its
/// album weighed more than the version (owner, 2026-12-14: Radical Action's "The Court of
/// the Crimson King", 6:57, listed after the 1969 studio takes, 7:14 and 10:03).
pub fn rank_versions(w: &Wanted<'_>, offers: &[Offer<'_>]) -> Vec<(usize, Kin)> {
    let mut same: Vec<(usize, StreamScore)> =
        rank(w, offers).into_iter().filter(|(_, s)| s.exact && !is_concert(s)).collect();
    let fit = |v: VersionAgreement| match v {
        VersionAgreement::Same => 0,
        VersionAgreement::Neutral => 1,
        VersionAgreement::Conflicting => 2,
    };
    // A stable sort: equal keys keep the score's order.
    same.sort_by_key(|(i, s)| (kin(w, &offers[*i], s), fit(s.version), s.length_delta_ms.unwrap_or(u64::MAX)));
    same.into_iter().map(|(i, s)| (i, kin(w, &offers[i], &s))).collect()
}

/// The rows' indices, best first; equal scores keep the provider's order.
pub fn rank(w: &Wanted<'_>, offers: &[Offer<'_>]) -> Vec<(usize, StreamScore)> {
    rank_with(w, &[], offers, &Aliases::default())
}

/// [`rank`] with alias evidence and other readings of the wanted song: a row counts as well as it
/// fits the best of them.
pub fn rank_with(
    w: &Wanted<'_>,
    readings: &[Reading],
    offers: &[Offer<'_>],
    aliases: &dyn NameEvidence,
) -> Vec<(usize, StreamScore)> {
    let readings: Vec<Wanted<'_>> = readings.iter().filter_map(|r| read_as(w, r)).collect();
    // Our own names are kept unless a reading fits better.
    let best = |o: &Offer<'_>| {
        let ours = score_with(w, o, aliases);
        let others = readings.iter().map(|r| score_with(r, o, aliases));
        others.fold(ours, |best, s| if s.total > best.total { s } else { best })
    };
    let mut scored: Vec<(usize, StreamScore)> = offers.iter().enumerate().map(|(i, o)| (i, best(o))).collect();
    scored.sort_by(|a, b| b.1.total.total_cmp(&a.1.total).then(a.0.cmp(&b.0)));
    scored
}

#[cfg(test)]
mod tests;
