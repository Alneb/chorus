//! Which song a file without usable tags is (`Purpose::IdentifyAudio`), and what to write into it [G-134]
//! (docs/design/TAGS-AND-RENAMER.md §Files without tags).
//!
//! * [`readings`]: the songs a path may name. A path is never believed by itself: it only asks.
//! * [`named`]: a source knows a song of that name, artist and length.
//! * [`heard`]: the sound is a song's, and the name doesn't speak against it.
//! * [`witnessed`]: a release's track list confirms the name. Nothing of the source is taken over.
//! * [`combine`]: one proposal from every answer, or none when two of them name different songs.

mod path;

use std::collections::BTreeSet;

use chorus_domain::id::Isrc;
use chorus_domain::tags::{TagField, TagSet};

pub use path::{Reading, Tagged, is_blank, readings};

use super::recording::best_recording;
use super::{ArtistAgreement, Evidence, LengthFit, Purpose, Verdict};
use crate::aliases::AliasBook;
use crate::hearing::Heard;
use crate::lookup::{Record, Related};
use crate::model::{Facts, RecordKind, Source};
use crate::normal::{Length, NameKey, Title};

/// How well the audio must match where the file's name says the same.
const HEARD: f64 = 0.9;
/// And where the name says nothing ("Track 03").
const HEARD_ALONE: f64 = 0.95;

/// A source's record that is the file's song.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub record: Record,
    /// How well the audio matched, where the sound told.
    pub heard: Option<f64>,
    pub evidence: Vec<Evidence>,
}

/// What a file's tags should say.
#[derive(Debug, Clone, PartialEq)]
pub struct Identified {
    /// Only fields the file holds nothing real in ([`is_blank`]).
    pub tags: Vec<TagSet>,
    /// The answer the names are taken from.
    pub best: usize,
    pub confidence: f64,
    pub evidence: Vec<Evidence>,
}

/// `record` is the song that `reading` names: the library's own rule for two recordings (artists, title, version,
/// and a length within two seconds).
pub fn named(reading: &Reading, length: Length, record: Record, book: &AliasBook) -> Option<Answer> {
    let mut ours = reading.facts(length)?;
    // "Ana & Luis" is one name until a source says they are two.
    if credit(&record.facts).is_some_and(|c| ours.credit.as_deref().map(NameKey::artist) == Some(NameKey::artist(&c))) {
        ours.artists.clone_from(&record.facts.artists);
    }
    let (_, verdict, evidence) = best_recording(&ours, std::slice::from_ref(&record), book)?;
    matches!(verdict, Verdict::Merge { .. }).then_some(Answer { record, heard: None, evidence })
}

/// The answers of a lookup by sound, when all that match well are one song and the file's name agrees or says
/// nothing.
pub fn heard(readings: &[Reading], length: Length, answers: Vec<Heard>, book: &AliasBook) -> Vec<Answer> {
    let fits = |f: &Facts| f.length.is_none_or(|l| Purpose::IdentifyAudio.profile().fit(length, l) == LengthFit::Same);
    let well: Vec<Heard> = answers.into_iter().filter(|h| h.score >= HEARD && fits(&h.record.facts)).collect();
    let Some(first) = well.first() else { return Vec::new() };
    if !well.iter().all(|h| one_song(&first.record.facts, &h.record.facts, book)) {
        return Vec::new();
    }
    let said: Vec<Said> = readings.iter().map(|r| said(r, &first.record.facts, book)).collect();
    let best = well.iter().map(|h| h.score).fold(0.0, f64::max);
    let sure = said.contains(&Said::Same) || best >= HEARD_ALONE && said.iter().all(|s| *s == Said::Nothing);
    if !sure {
        return Vec::new();
    }
    well.into_iter().map(|h| Answer { record: h.record, heard: Some(h.score), evidence: Vec::new() }).collect()
}

/// `release` has the song that `reading` names on its track list. The answer carries the reading's own words: the
/// source only vouches for them.
pub fn witnessed(reading: &Reading, length: Length, release: &Record, book: &AliasBook) -> Option<Answer> {
    let ours = reading.facts(length)?;
    if album_key(ours.release_title.as_deref()?) != album_key(release.facts.title.as_deref()?) {
        return None;
    }
    let track = release.tracks.iter().find(|t| {
        let whose = if t.artists.is_empty() { &release.facts.artists } else { &t.artists };
        same_title(&ours, t)
            && t.length.is_some_and(|l| Purpose::IdentifyAudio.profile().fit(length, l) == LengthFit::Same)
            && same_people(book.agreement(&ours.artists, whose))
    })?;
    let evidence = match track.length {
        Some(l) => vec![Evidence::Duration { delta_ms: length.delta_ms(l) }],
        None => Vec::new(),
    };
    let facts = Facts { length: None, ..ours };
    let record = Record {
        reference: release.reference.clone(),
        facts,
        tracks: Vec::new(),
        stated: Vec::new(),
        related: Vec::new(),
        payload: String::new(),
    };
    Some(Answer { record, heard: None, evidence })
}

/// The proposal the answers make together, without the fields the file `holds`. None when there is no answer, or
/// when two of them are different songs.
///
/// Who wins a field: MusicBrainz, then the catalogue, then the file's own name where a source only vouched for it.
/// The album is one that the file's folder (or tag) names and a source has the song on; its date and the song's
/// number come with it, unless two answers differ. A MusicBrainz id is written when a single record fits, an ISRC
/// when two sources state it.
pub fn combine(readings: &[Reading], answers: &[Answer], holds: &[TagField], book: &AliasBook) -> Option<Identified> {
    let facts = |i: usize| &answers[i].record.facts;
    let differ = |i: usize| (0..i).any(|j| !one_song(facts(j), facts(i), book));
    if (1..answers.len()).any(differ) {
        return None;
    }
    let album = Album::of(readings, answers);
    let titles: Vec<NameKey> = readings.iter().map(|r| NameKey::text(&r.title)).collect();
    let best = (0..answers.len()).min_by_key(|&i| {
        let r = &answers[i].record;
        let on_album = album.as_ref().is_some_and(|a| a.has(r));
        let as_named = r.facts.title.as_deref().is_some_and(|t| titles.contains(&NameKey::text(t)));
        (rank(r.reference.source), !on_album, !as_named)
    })?;
    let mut tags = song_tags(facts(best))?;
    if let Some(album) = &album {
        tags.extend(album.tags(readings, answers, facts(best), book));
    }
    tags.extend(ids(answers));
    tags.retain(|t| !holds.contains(&t.field));
    if tags.is_empty() {
        return None;
    }
    Some(Identified { tags, best, confidence: confidence(answers), evidence: evidence(answers, best) })
}

/// The first wins.
const fn rank(source: Source) -> u8 {
    match source {
        Source::MusicBrainz => 0,
        Source::Catalogue => 1,
        _ => 2,
    }
}

fn set(field: TagField, value: impl Into<String>) -> TagSet {
    TagSet { field, values: vec![value.into()] }
}

fn credit(f: &Facts) -> Option<String> {
    f.credit.clone().or_else(|| (!f.artists.is_empty()).then(|| f.artists.join(", ")))
}

fn song_tags(f: &Facts) -> Option<Vec<TagSet>> {
    let mut tags = vec![set(TagField::Title, f.title.clone()?), set(TagField::Artist, credit(f)?)];
    if f.artists.len() > 1 {
        tags.push(TagSet { field: TagField::Artists, values: f.artists.clone() });
    }
    Some(tags)
}

/// The album the file's place names, where a source has the song on it.
struct Album {
    key: NameKey,
    /// As the first source writes it.
    name: String,
}

impl Album {
    fn of(readings: &[Reading], answers: &[Answer]) -> Option<Self> {
        let wanted: Vec<NameKey> =
            readings.iter().filter_map(|r| r.album.as_deref()).map(album_key).filter(|k| !k.is_empty()).collect();
        let mut order: Vec<&Answer> = answers.iter().collect();
        order.sort_by_key(|a| rank(a.record.reference.source));
        order.into_iter().flat_map(|a| albums(&a.record)).find_map(|name| {
            let key = album_key(name);
            wanted.contains(&key).then(|| Self { key, name: name.to_owned() })
        })
    }

    fn has(&self, record: &Record) -> bool {
        albums(record).any(|a| album_key(a) == self.key)
    }

    fn tags(&self, readings: &[Reading], answers: &[Answer], song: &Facts, book: &AliasBook) -> Vec<TagSet> {
        let mut tags = vec![set(TagField::Album, self.name.clone())];
        let on: Vec<&Facts> = answers
            .iter()
            .map(|a| &a.record.facts)
            .filter(|f| f.release_title.as_deref().is_some_and(|t| album_key(t) == self.key))
            .collect();
        let here: Vec<&Reading> =
            readings.iter().filter(|r| r.album.as_deref().is_some_and(|a| album_key(a) == self.key)).collect();
        // "Ana feat. Luis" is on Ana's album, as its folder says.
        let owner = here.iter().find_map(|r| r.album_artist.as_deref());
        let owner = owner.and_then(|o| song.artists.iter().find(|a| book.same(o, a)));
        tags.extend(owner.map(|a| set(TagField::AlbumArtist, a.clone())));
        tags.extend(all_say(on.iter().filter_map(|f| f.date)).map(|d| set(TagField::Date, d.to_string())));

        let told: Vec<(Option<u32>, u32)> = on.iter().filter_map(|f| Some((f.disc, f.track_position?))).collect();
        let place = match here.iter().find_map(|r| Some((r.disc, r.track?))) {
            Some(ours) if told.is_empty() => Some(ours),
            // One edition numbers its songs so; another may not.
            Some((disc, track)) => told.iter().find(|(_, t)| *t == track).map(|(d, _)| (disc.or(*d), track)),
            None => all_say(told.into_iter()),
        };
        if let Some((disc, track)) = place {
            tags.push(set(TagField::TrackNumber, track.to_string()));
            tags.extend(disc.map(|d| set(TagField::DiscNumber, d.to_string())));
        }
        tags
    }
}

/// The one value all of them say.
fn all_say<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|v| v == first).then_some(first)
}

/// The albums a song's record says it is on.
fn albums(record: &Record) -> impl Iterator<Item = &str> {
    record.related(Related::Group).map(|g| g.name.as_str()).chain(record.facts.release_title.as_deref())
}

fn album_key(title: &str) -> NameKey {
    Title::parse(title).core_key()
}

/// The ids that are beyond doubt.
fn ids(answers: &[Answer]) -> Vec<TagSet> {
    let mut tags = Vec::new();
    let of = |s: Source| answers.iter().map(|a| &a.record).filter(move |r| r.reference.source == s);
    let isrcs = |s: Source| of(s).flat_map(|r| &r.facts.isrcs).filter(|i| Isrc::parse(i).is_ok());
    let known: BTreeSet<&String> = isrcs(Source::Catalogue).collect();
    if let Some(isrc) = isrcs(Source::MusicBrainz).find(|i| known.contains(i)) {
        tags.push(set(TagField::Isrc, isrc.clone()));
    }
    let recordings: BTreeSet<&str> = of(Source::MusicBrainz)
        .filter(|r| r.reference.kind == RecordKind::Recording)
        .map(|r| r.reference.external_id())
        .collect();
    if recordings.len() == 1 {
        tags.extend(recordings.first().map(|id| set(TagField::RecordingMbid, *id)));
    }
    tags
}

fn confidence(answers: &[Answer]) -> f64 {
    let sources: BTreeSet<Source> = answers.iter().map(|a| a.record.reference.source).collect();
    let by_name = answers.iter().any(|a| a.heard.is_none());
    match answers.iter().filter_map(|a| a.heard).reduce(f64::max) {
        Some(_) if by_name => 0.97,
        Some(score) => score.min(0.95),
        None if sources.len() > 1 => 0.95,
        None => 0.9,
    }
}

/// What the best answer was judged by, and who says so.
fn evidence(answers: &[Answer], best: usize) -> Vec<Evidence> {
    let mut out = answers[best].evidence.clone();
    let mut told = BTreeSet::new();
    let sound = answers.iter().filter(|a| a.heard.is_some()).map(|a| (Source::AcoustId, a));
    for (source, a) in sound.chain(answers.iter().map(|a| (a.record.reference.source, a))) {
        let f = &a.record.facts;
        if told.insert(source)
            && let (Some(title), Some(by)) = (&f.title, credit(f))
        {
            out.push(Evidence::Claim { source, value: format!("{title} \u{2014} {by}") });
        }
    }
    out
}

/// What a file's name says about a song.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Same,
    Another,
    Nothing,
}

fn said(reading: &Reading, song: &Facts, book: &AliasBook) -> Said {
    let same_artist = |a: &str| song.artists.iter().any(|s| book.same(a, s)) || credit(song).as_deref() == Some(a);
    let other_artist = !reading.unsure && reading.artist.as_deref().is_some_and(|a| !same_artist(a));
    if other_artist {
        return Said::Another;
    }
    if reading.is_silent() {
        return Said::Nothing;
    }
    let title = Facts { title: Some(reading.title.clone()), ..Facts::default() };
    if same_title(&title, song) { Said::Same } else { Said::Another }
}

fn same_title(a: &Facts, b: &Facts) -> bool {
    let (Some(a), Some(b)) = (a.title.as_deref(), b.title.as_deref()) else { return false };
    let (a, b) = (Title::parse(a), Title::parse(b));
    a.version() == b.version() && a.name_in_common(&b).is_some()
}

const fn same_people(agreement: ArtistAgreement) -> bool {
    matches!(agreement, ArtistAgreement::Same | ArtistAgreement::Alias | ArtistAgreement::BandMembers)
}

/// Two sources' names of one song. One may credit a guest the other leaves out.
fn one_song(a: &Facts, b: &Facts, book: &AliasBook) -> bool {
    let agree = |x: &Facts, y: &Facts| book.agreement(&x.artists, &y.artists) != ArtistAgreement::None;
    same_title(a, b) && (agree(a, b) || agree(b, a))
}

#[cfg(test)]
mod tests;
