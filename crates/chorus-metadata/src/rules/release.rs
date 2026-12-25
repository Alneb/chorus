//! Which release of a source is one of ours (`Purpose::LinkSource`, METADATA.md §6.3–§6.4).
//!
//! 1. [`align`] pairs our tracks with the record's: by recording id, by ISRC, then by title and
//!    length (the Own profile).
//! 2. [`judge_release`] judges one record. **Sure** needs an id (the MBID in our tags, or ISRCs on
//!    at least half our tracks, or the barcode with all our tracks), or the album title, the artists and **every one of our tracks**
//!    agreeing in title and length, however few they are (owner, 2026-12-15: "1 of 1 songs agree" is
//!    no question). Equal titles are also sure with the artists (or a guest more) and **half** our
//!    tracks agreeing, or with one shared id (owner, 2026-12-16: decide when several signs agree): a
//!    bonus track or another mix of one song doesn't make it another album, and only the tracks that
//!    agree are linked. Short of that it is a question, and only when the titles agree or all our
//!    tracks do ([`PROOF_TRACKS`]): one song on an album of another name says nothing about ours, and
//!    neither do six of nine (a collection has songs of every album; owner, 2026-12-24).
//! 3. [`decide`] looks at all judged records together, because MusicBrainz lists an album once per
//!    edition: the sure ones name the **album** (release group), and more than half of them a recording; the edition is
//!    chosen only when something tells editions apart (our MBID, a barcode, the exact date).
//!    Of two albums both sure, the one more of our tracks agree with; then the one with exactly our
//!    tracks; then the only one that is a plain album (not a single, not a collection). Else a question.

use std::collections::BTreeSet;

use super::album_title::album_title;
use super::{ArtistAgreement, Evidence, Features, Judgement, LengthFit, LengthProfile, Purpose, Verdict};
use crate::aliases::AliasBook;
use crate::lookup::{Query, Record, Related};
use crate::model::{Facts, FieldId, RecordRef, ReleaseField, ReleaseGroupField};
use crate::normal::{RecordingVersion, Title, fold};

/// This many tracks agreeing, and none of ours left over, make an album of **another** name worth a
/// question.
pub const PROOF_TRACKS: usize = 3;

/// How a pair of tracks was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackFit {
    /// The same recording id or ISRC.
    Id,
    /// The same title and version, lengths within the Own profile.
    Aligned,
    /// The same title and version, but a length is unknown.
    Unmeasured,
    /// The same without a length, on a list that has all our titles at our places.
    Placed,
}

/// One of our tracks and the record's (indexes into the two lists).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackPair {
    pub ours: usize,
    pub theirs: usize,
    pub fit: TrackFit,
}

/// Two track lists compared.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Alignment {
    /// In our order; our tracks without a partner are missing.
    pub pairs: Vec<TrackPair>,
    pub ours: usize,
    pub theirs: usize,
}

impl Alignment {
    /// Pairs that prove something (an unmeasured one doesn't).
    pub fn agreeing(&self) -> usize {
        self.pairs.iter().filter(|p| p.fit != TrackFit::Unmeasured).count()
    }

    fn by_id(&self) -> usize {
        self.pairs.iter().filter(|p| p.fit == TrackFit::Id).count()
    }

    /// A list without lengths is proof where every one of our tracks has its title at the same place there.
    fn prove_by_place(&mut self, ours: &[Facts], theirs: &[Facts]) {
        let in_place = |p: &TrackPair| place(&ours[p.ours]) == place(&theirs[p.theirs]);
        if self.pairs.len() == self.ours && self.ours >= PROOF_TRACKS && self.pairs.iter().all(in_place) {
            for p in self.pairs.iter_mut().filter(|p| p.fit == TrackFit::Unmeasured) {
                p.fit = TrackFit::Placed;
            }
        }
    }

    /// Every one of our tracks agrees.
    pub fn is_full(&self) -> bool {
        self.ours > 0 && self.agreeing() == self.ours
    }

    /// The same number of tracks, all agreeing.
    fn is_exact(&self) -> bool {
        self.is_full() && self.ours == self.theirs
    }
}

/// Where a track is: its disc, and its place there.
fn place(f: &Facts) -> (u32, Option<u32>) {
    (f.disc.unwrap_or(1), f.track_position)
}

fn length_fit(profile: LengthProfile, a: &Facts, b: &Facts) -> Option<LengthFit> {
    Some(profile.fit(a.length?, b.length?))
}

fn shares_id(a: &Facts, b: &Facts) -> bool {
    if a.mbid.is_some() && a.mbid == b.mbid {
        return true;
    }
    // One ISRC is one recording, but registries hold mistakes: 30 s apart it isn't believed.
    let shared = a.isrcs.iter().any(|i| b.isrcs.contains(i));
    shared && length_fit(LengthProfile::Listen, a, b) != Some(LengthFit::Far)
}

/// How two tracks' texts fit; `None` when they are different songs or versions.
fn text_fit(a: &Facts, b: &Facts) -> Option<TrackFit> {
    let (ta, tb) = (Title::parse(a.title.as_deref()?), Title::parse(b.title.as_deref()?));
    let core = |t: &Title| fold(t.core_key().as_str());
    if core(&ta).is_empty() || ta.version() != tb.version() {
        return None;
    }
    let whole = core(&ta) == core(&tb);
    match length_fit(LengthProfile::Own, a, b) {
        // One name of a title in two scripts is enough where the lengths agree, as in the library.
        Some(LengthFit::Same) if whole || ta.name_in_common(&tb).is_some() => Some(TrackFit::Aligned),
        None if whole => Some(TrackFit::Unmeasured),
        _ => None,
    }
}

/// Pair our tracks with the record's, each used once: ids first over the whole list, so a text
/// match never takes the partner an id names. Equal fits take the same position, then the first.
pub fn align(ours: &[Facts], theirs: &[Facts]) -> Alignment {
    let mut free: BTreeSet<usize> = (0..theirs.len()).collect();
    let mut pairs: Vec<TrackPair> = Vec::with_capacity(ours.len());
    for wanted in [TrackFit::Id, TrackFit::Aligned, TrackFit::Unmeasured] {
        for (i, o) in ours.iter().enumerate() {
            if pairs.iter().any(|p| p.ours == i) {
                continue;
            }
            let fits = |j: &usize| match wanted {
                TrackFit::Id => shares_id(o, &theirs[*j]),
                by_text => text_fit(o, &theirs[*j]) == Some(by_text),
            };
            let found: Vec<usize> = free.iter().copied().filter(fits).collect();
            let same_place = found.iter().copied().find(|j| place(&theirs[*j]) == place(o));
            if let Some(j) = same_place.or(found.first().copied()) {
                free.remove(&j);
                pairs.push(TrackPair { ours: i, theirs: j, fit: wanted });
            }
        }
    }
    pairs.sort_unstable_by_key(|p| p.ours);
    Alignment { pairs, ours: ours.len(), theirs: theirs.len() }
}

/// A record judged, with its alignment (the recordings a link also names).
#[derive(Debug, Clone, PartialEq)]
pub struct Judged {
    pub judgement: Judgement,
    pub alignment: Alignment,
}

impl Judged {
    fn is_sure(&self) -> bool {
        matches!(self.judgement.verdict, Verdict::Merge { .. })
    }
}

/// The names a record's credit prints and means (MusicBrainz credits "Yuno Miyako" as "YUNO").
fn artists_agree(book: &AliasBook, ours: &[String], record: &Record) -> ArtistAgreement {
    let printed = book.agreement(ours, &record.facts.artists);
    if matches!(printed, ArtistAgreement::Same | ArtistAgreement::Alias | ArtistAgreement::BandMembers) {
        return printed;
    }
    let names: Vec<String> = record.related(Related::CreditedArtist).map(|r| r.name.clone()).collect();
    match book.agreement(ours, &names) {
        ArtistAgreement::None => printed,
        // Equal only through the source's own name for it: another spelling.
        ArtistAgreement::Same => ArtistAgreement::Alias,
        other => other,
    }
}

fn barcode(s: &str) -> Option<&str> {
    let digits = s.trim().trim_start_matches('0');
    (digits.len() >= 8 && digits.bytes().all(|b| b.is_ascii_digit())).then_some(digits)
}

/// Whether a record has our barcode, leading zeros aside.
pub fn shares_barcode(q: &Query, r: &Record) -> bool {
    let of = |f: &Facts| f.barcode.as_deref().and_then(barcode).map(str::to_owned);
    of(&q.facts).is_some() && of(&q.facts) == of(&r.facts)
}

/// Its title as compared.
fn titled(f: &Facts) -> Title {
    album_title(f.title.as_deref().unwrap_or_default())
}

/// Whether two albums have one title, as they are compared. Without it, and without the ids of our tracks, a record
/// is never ours: a hit of another title needn't be read whole.
pub fn same_title(a: &Facts, b: &Facts) -> bool {
    let core = |f: &Facts| fold(titled(f).core_key().as_str());
    let ours = core(a);
    !ours.is_empty() && ours == core(b)
}

/// Judge one release record against our release (module docs).
pub fn judge_release(query: &Query, record: &Record, book: &AliasBook) -> Judged {
    let mut alignment = align(&query.tracks, &record.tracks);
    let (ours, theirs) = (titled(&query.facts), titled(&record.facts));
    let core = fold(ours.core_key().as_str());
    let one_title = same_title(&query.facts, &record.facts);
    let live = |t: &Title| t.version() == RecordingVersion::Live;
    let artists = artists_agree(book, &query.facts.artists, record);
    let same_artists = matches!(artists, ArtistAgreement::Same | ArtistAgreement::Alias | ArtistAgreement::BandMembers);
    let named = one_title && live(&ours) == live(&theirs) && same_artists;
    if named {
        alignment.prove_by_place(&query.tracks, &record.tracks);
    }
    let tagged = query.facts.mbid.is_some() && query.facts.mbid.as_deref() == Some(record.reference.external_id());
    let coded = shares_barcode(query, record);
    let (agreeing, by_id) = (alignment.agreeing(), alignment.by_id());

    let mut evidence = Vec::new();
    if tagged {
        evidence.push(Evidence::Mbid { value: record.reference.external_id().to_owned() });
    }
    if let Some(value) = query.facts.barcode.clone().filter(|_| coded) {
        evidence.push(Evidence::Barcode { value });
    }
    if one_title {
        evidence.push(Evidence::Text { core });
    }
    evidence.push(Evidence::Tracks { agreeing, of: alignment.ours });

    let half = |n: usize| n * 2 >= alignment.ours && n > 0;
    let verdict = if tagged && (half(agreeing) || alignment.ours == 0) {
        Verdict::Merge { confidence: 1.0 }
    } else if named && alignment.is_full() && (coded || half(by_id)) {
        Verdict::Merge { confidence: 0.98 }
    } else if coded && alignment.is_full() {
        // The title or the artist is written in another way there.
        Verdict::Merge { confidence: 0.95 }
    } else if named && alignment.is_full() {
        Verdict::Merge { confidence: if agreeing >= PROOF_TRACKS { 0.95 } else { 0.9 } }
    } else if one_title
        && ((same_artists && (by_id > 0 || (tagged && agreeing > 0)))
            || half(by_id)
            || (live(&ours) == live(&theirs) && (same_artists || artists == ArtistAgreement::Subset) && half(agreeing)))
    {
        Verdict::Merge { confidence: 0.88 }
    } else if tagged
        || (named && half(alignment.pairs.len()))
        || (one_title && half(agreeing))
        || (alignment.is_full() && half(by_id) && agreeing >= PROOF_TRACKS)
    {
        #[expect(clippy::cast_precision_loss, reason = "track counts are small")]
        let share = agreeing as f64 / alignment.ours.max(1) as f64;
        Verdict::Review { confidence: 0.3 + 0.5 * share }
    } else {
        Verdict::Distinct
    };
    let count = |n: usize| u32::try_from(n).ok();
    let features = Features {
        artists: Some(artists),
        album_core_equal: Some(one_title),
        shared_mbid: query.facts.mbid.is_some().then_some(tagged),
        shared_isrc: Some(by_id > 0),
        tracks_compared: count(alignment.ours),
        tracks_agreeing: count(agreeing),
        ..Features::default()
    };
    let purpose = Purpose::LinkSource(record.reference.source);
    Judged { judgement: Judgement::new(purpose, verdict, evidence, features), alignment }
}

/// Our track's recording in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingLink {
    /// Index into the query's tracks.
    pub ours: usize,
    pub external_id: String,
    pub fit: TrackFit,
}

/// A sure answer.
#[derive(Debug, Clone, PartialEq)]
pub struct SureMatch {
    /// The album.
    pub group: RecordRef,
    /// The record it rests on (index into the judged records); its claims are the album's.
    pub basis: usize,
    /// Whether the basis is also the **edition** we have, not only the album.
    pub edition: bool,
    /// The recordings of the edition we have; while that isn't known, those most sure records of the album agree on.
    pub recordings: Vec<RecordingLink>,
}

/// What all judged records together say.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Sure(SureMatch),
    /// A person must choose: indexes of the candidates, best first.
    Review(Vec<usize>),
    NoMatch,
}

/// An album, and neither a collection, a concert nor any other special kind.
pub fn is_plain_album(r: &Record) -> bool {
    let said = |f| r.values(FieldId::ReleaseGroup(f));
    said(ReleaseGroupField::PrimaryType).next() == Some("album")
        && said(ReleaseGroupField::SecondaryType).next().is_none()
}

/// The decision over every judged record (module docs, step 3).
pub fn decide(query: &Query, records: &[Record], judged: &[Judged]) -> Decision {
    let mut sure: Vec<usize> = (0..judged.len()).filter(|i| judged[*i].is_sure()).collect();
    // The MBID in our tags settles both album and edition.
    if let Some(i) = sure.iter().copied().find(|i| judged[*i].judgement.features.shared_mbid == Some(true)) {
        sure = vec![i];
    }
    let group_of = |i: &usize| records[*i].group().map(|g| g.reference.clone());
    let groups =
        |of: &[usize]| of.iter().filter_map(group_of).map(|g| g.external_id().to_owned()).collect::<BTreeSet<_>>();
    if groups(&sure).len() > 1 {
        let most = sure.iter().map(|i| judged[*i].alignment.agreeing()).max().unwrap_or_default();
        sure.retain(|i| judged[*i].alignment.agreeing() == most);
        // The single or the album it is on: the one with exactly our tracks, if only one has.
        let exact: Vec<usize> = sure.iter().copied().filter(|i| judged[*i].alignment.is_exact()).collect();
        let plain: Vec<usize> = sure.iter().copied().filter(|i| is_plain_album(&records[*i])).collect();
        if groups(&exact).len() == 1 {
            sure = exact;
        } else if groups(&plain).len() == 1 {
            sure = plain;
        }
    }
    if let (1, Some(group)) = (groups(&sure).len(), sure.iter().find_map(group_of)) {
        let (basis, edition) = edition(query, records, judged, &sure);
        // The edition we have tells its songs by itself.
        let of_songs = if edition { vec![basis] } else { sure };
        return Decision::Sure(SureMatch {
            group,
            basis,
            edition,
            recordings: agreed_recordings(query, records, judged, &of_songs),
        });
    }
    let mut open: Vec<usize> =
        (0..judged.len()).filter(|i| !matches!(judged[*i].judgement.verdict, Verdict::Distinct)).collect();
    // Nobody is asked which album a song they only streamed is on.
    if open.is_empty() || query.partial {
        return Decision::NoMatch;
    }
    open.sort_by(|a, b| judged[*b].judgement.confidence().total_cmp(&judged[*a].judgement.confidence()));
    Decision::Review(open)
}

/// The edition we have, when one record stands out; else the record to read the album from.
fn edition(query: &Query, records: &[Record], judged: &[Judged], sure: &[usize]) -> (usize, bool) {
    if let [only] = sure
        && judged[*only].judgement.features.shared_mbid == Some(true)
    {
        return (*only, true);
    }
    let only = |f: &dyn Fn(usize) -> bool| {
        let mut it = sure.iter().copied().filter(|i| f(*i));
        it.next().filter(|_| it.next().is_none())
    };
    // A date with a day names an edition; a year alone is shared by several.
    let dated = |i: usize| {
        let ours = query.facts.date.filter(|d| d.day().is_some());
        ours.is_some() && ours == records[i].facts.date && judged[i].alignment.is_exact()
    };
    if let Some(i) = only(&|i| shares_barcode(query, &records[i])).or_else(|| only(&dated)) {
        return (i, true);
    }
    // The album's facts are best read from a record like ours: exact, official, the earliest.
    let key = |i: &usize| {
        let status = records[*i].values(FieldId::Release(ReleaseField::Status)).next() == Some("official");
        (
            !judged[*i].alignment.is_exact(),
            !status,
            records[*i].facts.date.map_or_else(|| "9999".into(), |d| d.to_string()),
        )
    };
    (sure.iter().min_by_key(|i| key(i)).copied().unwrap_or_default(), false)
}

/// For each of our tracks, the recording that more than half of the sure records pair it with: one edition with another
/// mix, or entered twice, has no say against the others. Without a majority (a remix album's "same" song under two
/// ids) the track stays unlinked.
fn agreed_recordings(query: &Query, records: &[Record], judged: &[Judged], sure: &[usize]) -> Vec<RecordingLink> {
    let mut out = Vec::new();
    for ours in 0..query.tracks.len() {
        let found: Vec<(&str, TrackFit)> = sure
            .iter()
            .filter_map(|i| {
                let p = judged[*i].alignment.pairs.iter().find(|p| p.ours == ours && p.fit != TrackFit::Unmeasured)?;
                Some((records[*i].tracks[p.theirs].mbid.as_deref()?, p.fit))
            })
            .collect();
        let by_id: Vec<_> = found.iter().filter(|(_, fit)| *fit == TrackFit::Id).copied().collect();
        // An id beats a title: only its records have a say.
        let votes = if by_id.is_empty() { found } else { by_id };
        let most = votes.iter().find(|(id, _)| votes.iter().filter(|(v, _)| v == id).count() * 2 > votes.len());
        if let Some((id, fit)) = most {
            out.push(RecordingLink { ours, external_id: (*id).to_owned(), fit: *fit });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lookup::RelatedRecord;
    use crate::model::Share;
    use crate::model::{RecordKind, Source};
    use crate::normal::Length;
    use chorus_domain::release::PartialDate;

    fn track(n: u32, title: &str, secs: u64) -> Facts {
        Facts {
            title: Some(title.into()),
            length: Some(Length::millis(secs * 1000)),
            track_position: Some(n),
            disc: Some(1),
            ..Facts::default()
        }
    }

    fn with_isrc(mut f: Facts, isrc: &str) -> Facts {
        f.isrcs = vec![isrc.into()];
        f
    }

    fn query(title: &str, artist: &str, tracks: Vec<Facts>) -> Query {
        let facts = Facts { title: Some(title.into()), artists: vec![artist.into()], ..Facts::default() };
        Query { kind: RecordKind::Release, facts, tracks, partial: false }
    }

    /// A record whose recordings are `<group>-1`, `<group>-2`…
    fn record(id: &str, group: &str, title: &str, artist: &str, tracks: Vec<Facts>) -> Record {
        let reference = |kind, id: &str| RecordRef::new(Source::MusicBrainz, kind, id).unwrap();
        let tracks = tracks
            .into_iter()
            .enumerate()
            .map(|(i, t)| Facts { mbid: Some(format!("{group}-{}", i + 1)), ..t })
            .collect();
        Record {
            reference: reference(RecordKind::Release, id),
            facts: Facts { title: Some(title.into()), artists: vec![artist.into()], ..Facts::default() },
            tracks,
            stated: vec![],
            related: vec![RelatedRecord {
                relation: Related::Group,
                reference: reference(RecordKind::ReleaseGroup, group),
                name: title.into(),
                credited_as: None,
                share: Share::FULL,
            }],
            payload: String::new(),
        }
    }

    fn run(q: &Query, records: &[Record]) -> Decision {
        let book = AliasBook::default();
        let judged: Vec<Judged> = records.iter().map(|r| judge_release(q, r, &book)).collect();
        decide(q, records, &judged)
    }

    fn untrue() -> Vec<Facts> {
        vec![track(1, "Untitled", 48), track(2, "Archangel", 238), track(3, "Near Dark", 234), track(4, "Raver", 300)]
    }

    #[test]
    fn a_full_track_list_is_proof_and_two_editions_leave_the_edition_open() {
        let q = query("Untrue", "Burial", untrue());
        let (cd, lp) =
            (record("cd", "g", "Untrue", "Burial", untrue()), record("lp", "g", "Untrue", "Burial", untrue()));
        let Decision::Sure(m) = run(&q, &[cd, lp]) else { panic!() };
        assert_eq!((m.group.external_id(), m.edition, m.recordings.len()), ("g", false, 4));
    }

    #[test]
    fn a_title_in_two_scripts_is_the_song_that_has_one_of_its_names() {
        let ours = [track(1, "雨の夜 - Ame no Yoru", 256), track(2, "戦い - Battle", 200)];
        let theirs = [track(1, "雨の夜", 257), track(2, "戦い - War", 200)];
        let found = align(&ours, &theirs);
        assert_eq!(found.pairs, [TrackPair { ours: 0, theirs: 0, fit: TrackFit::Aligned }], "two songs share a half");
        assert!(align(&ours, &[track(1, "雨の夜", 300)]).pairs.is_empty(), "another length");
        assert!(align(&ours, &[track(1, "雨の夜 (Live)", 256)]).pairs.is_empty(), "another take");
        let unmeasured = Facts { length: None, ..track(1, "雨の夜", 0) };
        assert!(align(&ours, &[unmeasured]).pairs.is_empty(), "nothing proves it");
    }

    #[test]
    fn a_barcode_or_an_exact_date_names_the_edition() {
        let mut q = query("Untrue", "Burial", untrue());
        let mut cd = record("cd", "g", "Untrue", "Burial", untrue());
        let mut lp = record("lp", "g", "Untrue", "Burial", untrue());
        (cd.facts.date, lp.facts.date) = (PartialDate::parse("2007-11-05"), PartialDate::parse("2007-12-01"));
        q.facts.date = PartialDate::parse("2007-12-01");
        let both = [cd.clone(), lp.clone()];
        assert!(matches!(run(&q, &both), Decision::Sure(SureMatch { basis: 1, edition: true, .. })));
        cd.facts.barcode = Some("0666017173023".into());
        q.facts.barcode = Some("666017173023".into());
        assert!(matches!(run(&q, &[cd, lp]), Decision::Sure(SureMatch { basis: 0, edition: true, .. })));
    }

    #[test]
    fn a_barcode_and_every_song_are_proof_whatever_the_album_is_called() {
        let mut q = query("Untrue", "Burial", untrue());
        let mut r = record("r", "g", "アントゥルー", "ブリアル", untrue());
        (q.facts.barcode, r.facts.barcode) = (Some("666017173023".into()), Some("0666017173023".into()));
        assert!(matches!(run(&q, &[r.clone()]), Decision::Sure(SureMatch { edition: true, .. })));
        r.tracks.pop();
        assert!(!matches!(run(&q, &[r]), Decision::Sure(_)), "a song of ours is missing there");
    }

    /// King Crimson's Red: the same titles, lengths of another mix.
    #[test]
    fn a_song_of_another_length_is_not_linked_to_the_album_it_is_on() {
        let ours = vec![track(1, "Red", 388), track(2, "Fallen Angel", 360), track(3, "One More Red Nightmare", 427)];
        let theirs = vec![track(1, "Red", 375), track(2, "Fallen Angel", 360), track(3, "One More Red Nightmare", 427)];
        let q = query("Red", "King Crimson", ours);
        let Decision::Sure(m) = run(&q, &[record("r", "g", "Red", "King Crimson", theirs.clone())]) else { panic!() };
        assert_eq!(m.recordings.iter().map(|r| r.ours).collect::<Vec<_>>(), [1, 2], "the album, not that song");
        let other = vec![track(1, "Red", 300), track(2, "Fallen Angel", 300), theirs[2].clone()];
        let asked = run(&q, &[record("r", "g", "Red", "King Crimson", other)]);
        assert!(matches!(asked, Decision::Review(_) | Decision::NoMatch), "one of three is too few");
    }

    /// Tidy up, 2026-12-16: "Devil Trigger" by Casey Edwards is MusicBrainz's "Casey Edwards feat. …".
    #[test]
    fn a_guest_more_or_a_shared_code_is_the_same_album() {
        let q = query("Four", "A", vec![track(1, "Four", 200), track(2, "Four (Demo)", 190)]);
        let mut guest = record("r", "g", "Four", "A", vec![track(1, "Four", 200)]);
        guest.facts.artists.push("B".into());
        assert!(matches!(run(&q, &[guest]), Decision::Sure(_)));
        let coded = query("Four", "A", vec![with_isrc(track(1, "Four", 200), "X")]);
        let band = record("r", "g", "Four", "The A Experience", vec![with_isrc(track(1, "Four", 200), "X")]);
        assert!(matches!(run(&coded, &[band]), Decision::Sure(_)));
    }

    /// Tidy up asked "1 of 1 songs agree, 80 % sure" (owner, 2026-12-15: "super van vacation"). The
    /// title, the artist and the only song agreeing, length included, is an answer.
    #[test]
    fn a_lone_song_agreeing_in_everything_is_sure() {
        let q = query("Super Van Vacation", "Band", vec![track(1, "Super Van Vacation", 238)]);
        let single = |title: &str, secs| record("s", "g", title, "Band", vec![track(1, "Super Van Vacation", secs)]);
        assert!(matches!(run(&q, &[single("Super Van Vacation", 239)]), Decision::Sure(_)));
        assert!(!matches!(run(&q, &[single("Super Van Vacation", 260)]), Decision::Sure(_)), "another length");
        let shop = query("Super Van Vacation - Single", "Band", q.tracks.clone());
        assert!(matches!(run(&shop, &[single("Super Van Vacation", 238)]), Decision::Sure(_)), "a shop's title");
    }

    #[test]
    fn a_soundtrack_is_the_same_album_whatever_each_calls_it() {
        let ours = query("Untrue (Original Soundtrack)", "Burial", untrue());
        let theirs = record("r", "g", "Untrue: Original Motion Picture Soundtrack", "Burial", untrue());
        assert!(matches!(run(&ours, &[theirs]), Decision::Sure(_)));
    }

    /// "1 of 1 songs agree" with no name in common: the song is on that compilation too, which says
    /// nothing about the album we have. Nobody is asked.
    #[test]
    fn a_lone_song_on_an_album_of_another_name_is_no_question() {
        let song = || with_isrc(track(1, "Archangel", 238), "GBAYE0601498");
        let q = query("Untrue", "Burial", vec![song()]);
        let other = record("c", "g", "Dubstep Allstars", "Burial", vec![song(), track(2, "Other", 200)]);
        assert_eq!(run(&q, &[other]), Decision::NoMatch);
    }

    /// A "best of" was asked to be the album most of its songs are from: three of its songs aren't on it.
    #[test]
    fn a_collection_is_not_the_album_most_of_its_songs_are_from() {
        let songs = |of: std::ops::RangeInclusive<u32>| {
            of.map(|n| with_isrc(track(n, &format!("Song {n}"), 200), &format!("CODE{n}"))).collect::<Vec<_>>()
        };
        let album = record("r", "g", "Harbour", "Band", songs(1..=12));
        assert_eq!(
            run(&query("The Best of Band", "Band", songs(7..=15)), std::slice::from_ref(&album)),
            Decision::NoMatch
        );
        let all = run(&query("The Best of Band", "Band", songs(4..=9)), std::slice::from_ref(&album));
        assert!(matches!(all, Decision::Review(_)), "every song is on it: perhaps the album under another name");
        assert!(matches!(run(&query("Harbour", "Band", songs(7..=15)), &[album]), Decision::Sure(_)));
    }

    /// "Four" the single and "Four" the album share the song: ours has one track, so the single.
    #[test]
    fn a_title_track_prefers_the_release_with_exactly_our_tracks() {
        let song = || with_isrc(track(1, "Four", 200), "X");
        let album = record("a", "album", "Four", "A", vec![song(), track(2, "Five", 210)]);
        let single = record("s", "single", "Four", "A", vec![song()]);
        let q = query("Four", "A", vec![song()]);
        let Decision::Sure(m) = run(&q, &[album.clone(), single]) else { panic!() };
        assert_eq!(m.group.external_id(), "single");
        let other = record("b", "other", "Four", "A", vec![song(), track(2, "Six", 210)]);
        assert!(matches!(run(&q, &[album, other]), Decision::Review(v) if v.len() == 2), "two albums: a question");
    }

    #[test]
    fn another_artist_or_a_live_album_is_not_sure() {
        let q = query("Untrue", "Burial", untrue());
        assert!(!matches!(run(&q, &[record("r", "g", "Untrue", "Someone", untrue())]), Decision::Sure(_)));
        assert!(!matches!(run(&q, &[record("r", "g", "Untrue (Live)", "Burial", untrue())]), Decision::Sure(_)));
        let other = vec![track(1, "A", 100), track(2, "B", 100), track(3, "C", 100)];
        assert_eq!(run(&q, &[record("r", "g", "Other", "Burial", other)]), Decision::NoMatch);
    }

    /// The MBID in our tags wins over every other edition, unless the tracks deny it.
    #[test]
    fn a_tagged_mbid_is_believed_when_the_tracks_agree() {
        let mut q = query("Untrue", "Burial", untrue());
        q.facts.mbid = Some("lp".into());
        let (cd, lp) =
            (record("cd", "g", "Untrue", "Burial", untrue()), record("lp", "g", "Untrue", "Burial", untrue()));
        assert!(matches!(run(&q, &[cd, lp]), Decision::Sure(SureMatch { basis: 1, edition: true, .. })));
        let wrong = record("lp", "g", "Untrue", "Burial", vec![track(1, "X", 1), track(2, "Y", 2)]);
        assert!(matches!(run(&q, &[wrong]), Decision::Review(_)));
    }

    /// Many small albums have no lengths at MusicBrainz.
    #[test]
    fn all_titles_in_their_places_are_proof_without_lengths() {
        let unmeasured = |mut all: Vec<Facts>| {
            all.iter_mut().for_each(|t| t.length = None);
            all
        };
        let q = query("Untrue", "Burial", untrue());
        let Decision::Sure(m) = run(&q, &[record("a", "g", "Untrue", "Burial", unmeasured(untrue()))]) else {
            panic!()
        };
        assert_eq!(m.recordings.len(), 4);

        let mut moved = unmeasured(untrue());
        (moved[0].track_position, moved[1].track_position) = (Some(2), Some(1));
        assert!(!matches!(run(&q, &[record("a", "g", "Untrue", "Burial", moved)]), Decision::Sure(_)));
        let another = record("a", "g", "Untrue", "Somebody", unmeasured(untrue()));
        assert!(!matches!(run(&q, &[another]), Decision::Sure(_)));
        let two = query("Untrue", "Burial", untrue()[..2].to_vec());
        let short = record("a", "g", "Untrue", "Burial", unmeasured(untrue()));
        assert!(!matches!(run(&two, &[short]), Decision::Sure(_)), "two titles are too few");
    }

    /// Editions that give a song two recordings leave it unlinked while nothing tells which is ours.
    #[test]
    fn only_recordings_most_editions_agree_on_are_linked() {
        let q = query("Untrue", "Burial", untrue());
        let a = record("a", "g", "Untrue", "Burial", untrue());
        let mut b = record("b", "g", "Untrue", "Burial", untrue());
        b.tracks[3].mbid = Some("another".into());
        let both = [a, b];
        let Decision::Sure(m) = run(&q, &both) else { panic!() };
        assert_eq!(m.recordings.iter().map(|r| r.ours).collect::<Vec<_>>(), [0, 1, 2]);

        // Two of three name the same recording: the odd one is an edition with another mix.
        let c = record("c", "g", "Untrue", "Burial", untrue());
        let [a, b] = both;
        let all = [b, a, c];
        let Decision::Sure(m) = run(&q, &all) else { panic!() };
        assert_eq!(
            (m.recordings.len(), m.recordings[3].external_id.as_str()),
            (4, all[1].tracks[3].mbid.as_deref().unwrap())
        );

        // Once the barcode says which edition is ours, the other one has no say.
        let [mut b, a, _] = all;
        b.facts.barcode = Some("0666017173023".into());
        let coded = Query { facts: Facts { barcode: Some("666017173023".into()), ..q.facts.clone() }, ..q };
        let Decision::Sure(m) = run(&coded, &[a, b]) else { panic!() };
        assert_eq!((m.edition, m.recordings.len()), (true, 4));
        assert_eq!(m.recordings[3].external_id, "another");
    }
}
