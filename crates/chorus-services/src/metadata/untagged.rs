//! Which song a file without tags is [G-134] (docs/design/TAGS-AND-RENAMER.md §Files without tags): asked in the
//! background, answered with a question in Tidy up that shows the tags a yes writes. Nothing is written here.
//!
//! The local catalogue and MusicBrainz are asked by what the file and its folders are called. Only when neither knows
//! it, and only where the owner chose it: AcoustID by its sound, then Discogs' track lists. `chorus_metadata::rules::untagged` judges and combines.
//!
//! Each file is asked about once: what became of it is remembered, and one nobody knew is due again after a week,
//! doubling (`lookup_cache`). It is another question once the file was changed or moved, or another source is on.

use chorus_domain::retry::RetryClass;
use chorus_domain::tags::TagField;
use chorus_metadata::aliases::AliasBook;
use chorus_metadata::lookup::{Query, Record, SourceError};
use chorus_metadata::model::{Facts, RecordKind, Source};
use chorus_metadata::normal::Length;
use chorus_metadata::rules::untagged as rule;
use chorus_store::{FileScope, LinkCandidate, LookupAnswer, StoreError, UntaggedFile};
use serde_json::json;
use tracing::warn;

use super::{Metadata, MetadataError};
use crate::library_files::ops::OpError;
use crate::library_files::table::held;
use crate::library_writes::permit;
use crate::scanner::UNKNOWN_ARTIST;

/// Whom such files are asked about.
const ASKED: [Source; 4] = [Source::Catalogue, Source::MusicBrainz, Source::AcoustId, Source::Discogs];
/// Of those, the ones that are asked only where the owner chose it: they are told a fingerprint, or folders' names.
const CHOSEN: [Source; 2] = [Source::AcoustId, Source::Discogs];
/// Hits read per question.
const MOST_HITS: usize = 25;
/// Discogs' editions of an album whose songs are looked through.
const MOST_EDITIONS: usize = 2;
/// The recordings AcoustID named that MusicBrainz is asked about.
const MOST_HEARD: usize = 2;

/// The fields a proposal may fill.
const FIELDS: [TagField; 10] = [
    TagField::Title,
    TagField::Artist,
    TagField::Artists,
    TagField::Album,
    TagField::AlbumArtist,
    TagField::TrackNumber,
    TagField::DiscNumber,
    TagField::Date,
    TagField::Isrc,
    TagField::RecordingMbid,
];

/// What a pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UntaggedReport {
    pub asked: usize,
    /// Of those, the ones the owner is asked about now.
    pub proposed: usize,
    /// Files left for the next pass.
    pub left: usize,
    /// Why it ended early: a source that is down.
    pub stopped: Option<String>,
}

/// What a file says of itself.
struct Song<'a> {
    file: &'a UntaggedFile,
    length: Length,
    readings: Vec<rule::Reading>,
    holds: Vec<TagField>,
}

/// What the sources say it is.
struct Found {
    song: rule::Identified,
    answers: Vec<rule::Answer>,
}

impl Metadata {
    /// Let AcoustID and Discogs, where they are on, be asked about files without tags in the background.
    #[must_use]
    pub fn asking_about_untagged(mut self, chosen: bool) -> Self {
        self.untagged_outside = chosen;
        self
    }

    /// Look for the songs of up to `limit` files without tags. A read-only library is left alone: nothing could be
    /// written into it. A passing failure ends the pass; the next one goes on.
    pub async fn identify_untagged(&self, limit: usize) -> Result<UntaggedReport, MetadataError> {
        let mut report = UntaggedReport::default();
        let on: Vec<Source> = self.on().into_iter().filter(|&s| ASKED.contains(&s) && self.may_ask(s)).collect();
        if on.is_empty() || permit(&self.store).await?.is_none() {
            return Ok(report);
        }
        let files = self.store.untagged_files(UNKNOWN_ARTIST).await?;
        let mut tx = self.store.write().await?;
        tx.expire_tag_proposals(&files).await?;
        tx.commit().await?;
        let kept = self.store.lookups_kept(Source::Auto).await?;
        let mut due: Vec<(String, &UntaggedFile)> = files.iter().map(|f| (key(f, &on), f)).collect();
        due.retain(|(key, _)| !kept.contains(key));
        if due.is_empty() {
            return Ok(report);
        }
        report.left = due.len();
        let book = self.alias_book().await?;
        for (key, file) in due.into_iter().take(limit) {
            let found = match self.look_for(file, &book).await {
                Ok(found) => found,
                Err(e) if e.is_passing() => {
                    report.stopped = Some(e.to_string());
                    break;
                }
                Err(e @ MetadataError::Store(_)) => return Err(e),
                Err(e) => {
                    warn!(file = file.file, error = %e, "a file without tags couldn't be asked about");
                    None
                }
            };
            report.asked += 1;
            report.left -= 1;
            report.proposed += usize::from(self.remember(&key, file, found).await?);
        }
        Ok(report)
    }

    fn may_ask(&self, source: Source) -> bool {
        self.untagged_outside || !CHOSEN.contains(&source)
    }

    /// Ask the owner, and don't ask the sources again. Whether it is a new question.
    async fn remember(&self, key: &str, file: &UntaggedFile, found: Option<Found>) -> Result<bool, StoreError> {
        let mut tx = self.store.write().await?;
        let (asked, answer) = match &found {
            Some(f) => {
                let candidates = f.candidates();
                (tx.propose_tags(file, &f.song.tags, &candidates, &f.song.evidence).await?, LookupAnswer::Review)
            }
            None => (false, LookupAnswer::NotFound),
        };
        tx.put_lookup(Source::Auto, key, answer).await?;
        tx.commit().await?;
        Ok(asked)
    }

    async fn look_for(&self, file: &UntaggedFile, book: &AliasBook) -> Result<Option<Found>, MetadataError> {
        let Some(song) = self.nameless(file).await? else { return Ok(None) };
        let mut answers = self.by_name(Source::Catalogue, &song.readings, song.length, book).await?;
        answers.extend(self.by_name(Source::MusicBrainz, &song.readings, song.length, book).await?);
        if answers.is_empty() && self.may_ask(Source::AcoustId) {
            answers = self.by_sound(&song, book).await?;
        }
        if answers.is_empty() && self.may_ask(Source::Discogs) {
            answers = self.by_album(&song, book).await?;
        }
        let found = rule::combine(&song.readings, &answers, &song.holds, book);
        Ok(found.map(|song| Found { song, answers }))
    }

    /// What the file's path and tags say. `None` for one that can't be written, or that names artist and title
    /// after all.
    async fn nameless<'a>(&self, file: &'a UntaggedFile) -> Result<Option<Song<'a>>, MetadataError> {
        let Some(length) = file.duration else { return Ok(None) };
        let rows = match held(&self.store, &[FileScope::Recording(file.recording)], &FIELDS).await {
            Ok(rows) => rows,
            Err(OpError::Store(e)) => return Err(e.into()),
            // It is gone since the list was made.
            Err(_) => return Ok(None),
        };
        let row = rows.into_iter().find(|r| r.file == file.file && r.note.is_none());
        let Some(mut row) = row else { return Ok(None) };
        row.tags.retain(|t| !rule::is_blank(t.field, &t.values));
        let mut holds: Vec<TagField> = row.tags.iter().map(|t| t.field).collect();
        let held = |field: TagField| row.tags.iter().find(|t| t.field == field).map(|t| &t.values);
        let first = |field: TagField| held(field).and_then(|v| v.first()).cloned();
        let artist = held(TagField::Artist).or_else(|| held(TagField::Artists)).map(|names| names.join(", "));
        if artist.is_some() {
            if holds.contains(&TagField::Title) {
                return Ok(None);
            }
            // Whoever wrote the one name meant it: the other field isn't filled beside it.
            holds.extend([TagField::Artist, TagField::Artists]);
        }
        let tagged = rule::Tagged { title: first(TagField::Title), artist, album: first(TagField::Album) };
        let readings = rule::readings(file.at.path().as_path(), &tagged);
        Ok(Some(Song { file, length: Length::millis(length.0), readings, holds }))
    }

    /// The records of `source` that are the song one of `readings` names. None when the source is off.
    async fn by_name(
        &self,
        source: Source,
        readings: &[rule::Reading],
        length: Length,
        book: &AliasBook,
    ) -> Result<Vec<rule::Answer>, MetadataError> {
        let Ok(from) = self.source(source) else { return Ok(Vec::new()) };
        let kind = if source == Source::Catalogue { RecordKind::Track } else { RecordKind::Recording };
        let (mut answers, mut asked) = (Vec::<rule::Answer>::new(), Vec::<Facts>::new());
        for reading in readings {
            let Some(ours) = reading.facts(length) else { continue };
            let words = Facts { title: ours.title, artists: ours.artists, length: ours.length, ..Facts::default() };
            if asked.contains(&words) {
                continue;
            }
            let hits = told(from.find(&question(kind, words.clone()), MOST_HITS).await)?;
            asked.push(words);
            for hit in hits {
                if !answers.iter().any(|a| a.record.reference == hit.reference) {
                    answers.extend(rule::named(reading, length, hit, book));
                }
            }
        }
        Ok(answers)
    }

    /// The song it sounds like, with what MusicBrainz and the catalogue say of that song.
    async fn by_sound(&self, song: &Song<'_>, book: &AliasBook) -> Result<Vec<rule::Answer>, MetadataError> {
        let heard = match self.identify(song.file.recording, Source::AcoustId).await {
            Ok(heard) => heard,
            Err(MetadataError::Off(_) | MetadataError::NotFound(_)) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut answers = rule::heard(&song.readings, song.length, heard, book);
        // AcoustID says who and what; the recording itself names its albums.
        for a in answers.iter_mut().take(MOST_HEARD) {
            let kept = self.record(&a.record.reference).await;
            match kept {
                Ok(Some(full)) if full.facts.title.is_some() => a.record = full,
                Ok(_) | Err(MetadataError::Off(_)) => {}
                Err(e) => return Err(e),
            }
        }
        let known = answers.first().map(|a| &a.record.facts).and_then(|f| {
            let artist = f.credit.clone().or_else(|| f.artists.first().cloned());
            Some(rule::Reading { title: f.title.clone()?, artist, ..rule::Reading::default() })
        });
        if let Some(known) = known {
            answers.extend(self.by_name(Source::Catalogue, &[known], song.length, book).await?);
        }
        Ok(answers)
    }

    /// Whether Discogs has the song on the album whose folder the file is in.
    async fn by_album(&self, song: &Song<'_>, book: &AliasBook) -> Result<Vec<rule::Answer>, MetadataError> {
        let Ok(from) = self.source(Source::Discogs) else { return Ok(Vec::new()) };
        let sure = song.readings.iter().filter(|r| !r.unsure);
        let named = sure.filter_map(|r| Some((r, r.facts(song.length)?))).find(|(_, f)| f.release_title.is_some());
        let Some((reading, ours)) = named else { return Ok(Vec::new()) };
        let album = Facts { title: ours.release_title, artists: ours.artists, ..Facts::default() };
        let editions = told(from.find(&question(RecordKind::Release, album), MOST_EDITIONS).await)?;
        for edition in &editions {
            let Some(release) = self.record(&edition.reference).await? else { continue };
            if let Some(answer) = rule::witnessed(reading, song.length, &release, book) {
                return Ok(vec![answer]);
            }
        }
        Ok(Vec::new())
    }
}

impl Found {
    /// The records behind it, one of each source, the one that gave the names first.
    fn candidates(&self) -> Vec<LinkCandidate> {
        let mut shown: Vec<LinkCandidate> = Vec::new();
        for a in self.answers.get(self.song.best).into_iter().chain(&self.answers) {
            let (record, facts) = (&a.record.reference, &a.record.facts);
            if shown.iter().any(|c| c.record.source == record.source) {
                continue;
            }
            shown.push(LinkCandidate {
                record: record.clone(),
                confidence: self.song.confidence,
                shown: json!({
                    "title": facts.title,
                    "artist": facts.credit.clone().or_else(|| facts.artists.first().cloned()),
                    "date": facts.date.map(|d| d.to_string()),
                    "url": record.web_url(),
                }),
            });
        }
        shown
    }
}

const fn question(kind: RecordKind, facts: Facts) -> Query {
    Query { kind, facts, tracks: Vec::new(), partial: false }
}

/// The hits; a question the source refuses for good has none.
fn told(hits: Result<Vec<Record>, SourceError>) -> Result<Vec<Record>, SourceError> {
    match hits {
        Err(e) if e.class == RetryClass::Permanent => {
            warn!(error = %e, "a source refused a question about a file without tags");
            Ok(Vec::new())
        }
        hits => hits,
    }
}

/// What a file is asked about by, for `lookup_cache`: the same file at the same place, and the same sources.
fn key(file: &UntaggedFile, on: &[Source]) -> String {
    let mut all = blake3::Hasher::new();
    let on: Vec<&str> = on.iter().map(|s| s.as_str()).collect();
    let (path, mtime) = (file.at.path().as_path().to_string_lossy(), file.mtime.0);
    all.update(format!("{path}\n{mtime}\n{:?}\n{}", file.duration, on.join(" ")).as_bytes());
    format!("untagged:{}", all.finalize().to_hex())
}
