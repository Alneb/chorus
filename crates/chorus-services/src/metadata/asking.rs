//! The questions about one of our albums ([`super::matching`]), exact to vague, and which of a source's answers are
//! worth reading whole.

use chorus_metadata::lookup::{Query, Record};
use chorus_metadata::model::{Facts, RecordKind, RecordRef, Source};
use chorus_metadata::normal::{NameKey, fold};
use chorus_metadata::rules::release::{PROOF_LENGTHS, PROOF_TRACKS, same_title, shares_barcode};

use super::{AnySource, MetadataError};

/// Search hits looked at per question, in one request: a well-known album has dozens of editions, and those with as many
/// songs as ours needn't be among the first.
const MAX_HITS: usize = 100;
/// Hits of the question by our tracks' ids that are looked at, in one request too: a well-known song is on dozens of
/// collections, and ours needn't be among the first.
const MAX_HOLDING: usize = 200;
/// Records of another title fetched because they hold our tracks. The rest of `matching::MAX_LOOKUPS` is for the question by
/// text: until 2026-12-24 collections with one famous song used them all up, and its own album was never read.
const MAX_UNTITLED: usize = 2;

/// Which hits of the question by text are read whole.
#[derive(Debug, Clone, Copy)]
pub(super) enum Read<'a> {
    /// The likeliest: a person looks at them.
    Any,
    /// Those with our title: no other can be linked. Among these, when the question was asked already.
    Titled(Option<&'a [Record]>),
}

/// The questions, exact to vague.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ask {
    TagId,
    Barcode,
    TrackIds,
    Text,
    /// The title alone, for an album credited to somebody else there (`release::PROOF_LENGTHS`).
    Title,
}

impl Ask {
    pub(super) const ALL: [Self; 5] = [Self::TagId, Self::Barcode, Self::TrackIds, Self::Text, Self::Title];

    /// The query holding only this question's facts; `None` when we don't know them.
    pub(super) fn query(self, q: &Query) -> Option<Query> {
        let f = &q.facts;
        let only = |facts, tracks| Some(Query { kind: q.kind, facts, tracks, partial: q.partial });
        match self {
            Self::TagId => None,
            // Asked with the text, as most streamed albums are ([`by_text`]).
            Self::Barcode if q.partial => None,
            Self::Barcode => only(Facts { barcode: Some(f.barcode.clone()?), ..Facts::default() }, Vec::new()),
            Self::TrackIds => {
                let known = q.tracks.iter().any(|t| !t.isrcs.is_empty() || t.mbid.is_some());
                known.then(|| Query {
                    kind: q.kind,
                    facts: Facts::default(),
                    tracks: q.tracks.clone(),
                    partial: q.partial,
                })
            }
            Self::Text => {
                let (title, artists) = (f.title.clone(), f.artists.clone());
                let artist_mbids = f.artist_mbids.clone();
                only(Facts { title, artists, artist_mbids, ..Facts::default() }, Vec::new())
            }
            Self::Title if q.partial || q.tracks.len() < PROOF_LENGTHS => None,
            Self::Title => only(Facts { title: Some(f.title.clone()?), ..Facts::default() }, Vec::new()),
        }
    }
}

/// The records one question names that are read whole; `None` when we don't know what it asks by.
pub(super) async fn to_read(
    source: &dyn AnySource,
    ask: Ask,
    ours: &Query,
    read: Read<'_>,
) -> Result<Option<Vec<RecordRef>>, MetadataError> {
    if let (Ask::TagId, Some(id)) = (ask, &ours.facts.mbid) {
        let reference = RecordRef::new(source.name(), RecordKind::Release, id.clone());
        return Ok(Some(reference.into_iter().collect()));
    }
    if ask == Ask::Title && source.name() != Source::MusicBrainz {
        return Ok(None);
    }
    let Some(q) = ask.query(ours) else { return Ok(None) };
    Ok(Some(match ask {
        Ask::Title => as_many_songs(ours, source.find(&q, MAX_HITS).await?),
        Ask::Text => by_text(source, ours, &q, read).await?,
        Ask::TrackIds => holding_ours(ours, source.find(&q, MAX_HOLDING).await?),
        Ask::TagId | Ask::Barcode => worth_reading(ours, source.find(&q, MAX_HITS).await?),
    }))
}

/// The question by the barcode of a streamed album, which goes with the one by text.
pub(super) fn told_barcode(q: &Query) -> Option<Query> {
    let barcode = q.facts.barcode.clone().filter(|_| q.partial)?;
    let facts = Facts { barcode: Some(barcode), ..Facts::default() };
    Some(Query { kind: q.kind, facts, tracks: Vec::new(), partial: true })
}

/// The hits of the question by text, and by the barcode of a streamed album, that are read whole.
async fn by_text(
    source: &dyn AnySource,
    ours: &Query,
    asked: &Query,
    read: Read<'_>,
) -> Result<Vec<RecordRef>, MetadataError> {
    let titled = |h: &Record| same_title(&ours.facts, &h.facts) || shares_barcode(ours, h);
    if let Read::Titled(Some(told)) = read {
        return Ok(worth_reading(ours, told.iter().filter(|h| titled(h)).cloned().collect()));
    }
    let mut hits = source.find(asked, MAX_HITS).await?;
    if let Some(barcode) = told_barcode(ours) {
        hits.extend(source.find(&barcode, MAX_HITS).await?);
    }
    if matches!(read, Read::Titled(_)) {
        hits.retain(titled);
    }
    Ok(worth_reading(ours, hits))
}

/// The hits of the question by our tracks' ids that are read whole: those with our title, and a few others when our
/// tracks are enough to ask a person about one (`rules::release`).
fn holding_ours(ours: &Query, hits: Vec<Record>) -> Vec<RecordRef> {
    let (titled, others): (Vec<Record>, Vec<Record>) =
        hits.into_iter().partition(|h| same_title(&ours.facts, &h.facts));
    let few = if ours.tracks.len() < PROOF_TRACKS { 0 } else { MAX_UNTITLED };
    let mut read = worth_reading(ours, titled);
    read.extend(worth_reading(ours, others).into_iter().take(few));
    read
}

/// The hits by title alone that are read whole: a few with our title and just as many songs.
fn as_many_songs(ours: &Query, hits: Vec<Record>) -> Vec<RecordRef> {
    let ours_long = |h: &Record| h.facts.track_count.is_some_and(|n| n as usize == ours.tracks.len());
    let like = hits.into_iter().filter(|h| same_title(&ours.facts, &h.facts) && ours_long(h));
    like.take(MAX_UNTITLED).map(|h| h.reference).collect()
}

/// The hits worth a full fetch, the likeliest first: our barcode, our title, then about as many tracks as ours.
/// Those by one of our artists go before the rest; the source's own order breaks ties.
fn worth_reading(ours: &Query, hits: Vec<Record>) -> Vec<RecordRef> {
    let core = |f: &Facts| {
        let title = chorus_metadata::rules::album_title::album_title(f.title.as_deref().unwrap_or_default());
        fold(title.core_key().as_str())
    };
    let wanted = core(&ours.facts);
    let count = u32::try_from(ours.tracks.len()).unwrap_or(u32::MAX);
    let key = |a: &String| fold(NameKey::artist(a).as_str());
    let artists: Vec<String> = ours.facts.artists.iter().map(key).collect();
    let mut hits: Vec<Record> = hits;
    hits.sort_by_key(|h| {
        let theirs = h.facts.track_count.unwrap_or(count);
        // Fewer tracks than ours can't be our edition.
        // How many of its songs were streamed says nothing about the album.
        let apart = if ours.partial { 0 } else { theirs.abs_diff(count) };
        let by_ours = h.facts.artists.iter().any(|a| artists.contains(&key(a)));
        (!shares_barcode(ours, h), core(&h.facts) != wanted, !by_ours, theirs < count, apart)
    });
    hits.into_iter().map(|h| h.reference).collect()
}
