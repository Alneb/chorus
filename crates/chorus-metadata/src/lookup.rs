//! The general metadata-lookup API's ports (METADATA.md §4 "Ports", §6.4).
//!
//! [`MetadataSource`] is the one trait every source adapter implements (MusicBrainz, the
//! catalogue, …; in `chorus-metadata-sources`, faked in tests): exact ids first ([`by_id`]), then
//! [`candidates`] for a [`Query`]. The adapters turn their source's quirks into [`Record`]s
//! (normalised facts plus the raw payload kept for the "open the source" view), so callers and
//! the rules never see a source's own format.
//!
//! [`by_id`]: MetadataSource::by_id
//! [`candidates`]: MetadataSource::candidates

use std::ops::Range;

use chorus_domain::retry::RetryClass;

use crate::model::{Facts, FieldId, RecordKind, RecordRef, Share, Source};
use crate::relations::Relations;

/// What is known when asking: built from an entity, an observation, or typed by a person.
#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    /// What kind of record is wanted.
    pub kind: RecordKind,
    /// The thing itself (a release's title, credit, barcode, track count…).
    pub facts: Facts,
    /// For a release: its tracks in order (titles, lengths, ISRCs), for alignment.
    pub tracks: Vec<Facts>,
    /// The tracks are some of the release's (songs that were streamed), not all we would have of it.
    pub partial: bool,
}

/// One field's value as a record states it. A MusicBrainz release states its own fields and its
/// release group's: the field names the entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stated {
    pub field: FieldId,
    /// In the field's canonical form (`model::Claim`).
    pub value: String,
    /// How strongly, among several values of one field.
    pub share: Share,
}

chorus_domain::wire_enum! {
    /// What a record another one names is to it.
    pub enum Related {
        /// A release's release group.
        Group = "group",
        /// An artist of the credit.
        CreditedArtist = "credited_artist",
        /// A member of this band.
        Member = "member",
        /// A band this person is in.
        MemberOf = "member_of",
        /// An artist the same people listen to.
        Similar = "similar",
        /// An artist credited on the same songs (the Spotify catalogue).
        SharedSongs = "shared_songs",
    }
}

/// A record named by another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelatedRecord {
    pub relation: Related,
    pub reference: RecordRef,
    /// The record's own name.
    pub name: String,
    /// The name as printed in the credit, when it differs from `name`.
    pub credited_as: Option<String>,
    /// How near, for [`Related::Similar`] (the nearest is 1); every other relation is plainly so.
    pub share: Share,
}

/// A source's record, normalised.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub reference: RecordRef,
    pub facts: Facts,
    /// A release's tracks in order (medium by medium); `mbid` holds the recording's id in the source.
    pub tracks: Vec<Facts>,
    pub stated: Vec<Stated>,
    pub related: Vec<RelatedRecord>,
    /// The source's own answer, verbatim, for the cache and the sources view. Empty for a search
    /// hit (only a full record is kept).
    pub payload: String,
}

impl Record {
    /// The record's release group, if it names one.
    pub fn group(&self) -> Option<&RelatedRecord> {
        self.related(Related::Group).next()
    }

    pub fn related(&self, relation: Related) -> impl Iterator<Item = &RelatedRecord> {
        self.related.iter().filter(move |r| r.relation == relation)
    }

    /// The values it states for one field.
    pub fn values(&self, field: FieldId) -> impl Iterator<Item = &str> {
        self.stated.iter().filter(move |s| s.field == field).map(|s| s.value.as_str())
    }
}

/// Which questions a source can answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub kinds: &'static [RecordKind],
    pub by_isrc: bool,
    pub by_barcode: bool,
    pub text_search: bool,
}

/// A failed source call: how to treat it, and a short text (no URL, no credential).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{origin}: {message}")]
pub struct SourceError {
    /// The source that failed (not `source`: thiserror reserves that name for a cause).
    pub origin: Source,
    pub class: RetryClass,
    pub message: String,
}

/// A genre as a source names it, and how strongly.
pub type GenreShare = (String, Share);

/// The album an audio CD is, and which of its discs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscFound {
    pub release: RecordRef,
    pub disc: u32,
}

/// Many questions, some at a time, for a service that answers several in one request but tells only so many
/// things at once. A part whose answers don't fit is halved; a question left alone is asked the ordinary way.
#[derive(Debug, Clone)]
pub struct Together(Vec<Range<usize>>);

impl Together {
    /// Questions in one request.
    pub const AT_ONCE: usize = 10;

    /// The parts of `n` questions.
    pub fn of(n: usize) -> Self {
        Self((0..n).step_by(Self::AT_ONCE).rev().map(|from| from..(from + Self::AT_ONCE).min(n)).collect())
    }

    /// The next questions to ask in one request, two at least.
    pub fn take(&mut self) -> Option<Range<usize>> {
        while let Some(part) = self.0.pop() {
            if part.len() > 1 {
                return Some(part);
            }
        }
        None
    }

    /// The answers to these didn't fit.
    pub fn halve(&mut self, part: &Range<usize>) {
        let middle = part.start + part.len() / 2;
        self.0.push(middle..part.end);
        self.0.push(part.start..middle);
    }
}

/// One metadata source.
pub trait MetadataSource: Send + Sync {
    fn source(&self) -> Source;
    fn capabilities(&self) -> Capabilities;
    /// The record with this reference (following the source's own redirects), if it exists.
    fn by_id(&self, reference: &RecordRef) -> impl Future<Output = Result<Option<Record>, SourceError>> + Send;
    /// Read a record's kept payload again (no request): what the cache and changed rules need.
    fn decode(&self, reference: &RecordRef, payload: &str) -> Result<Record, SourceError>;
    /// Candidates for a query, best first, at most `limit`. Only the most exact question the query
    /// allows is asked (barcode, then the tracks' ids, then text); a caller that wants a weaker
    /// one asks again without those facts. Candidates may be partial (no tracks).
    fn candidates(&self, query: &Query, limit: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> + Send;
    /// Every candidate of any of these queries, all of one kind, by their texts, in one request. `None`: the
    /// source can't, or there are too many to be told at once (see [`Together`]).
    fn candidates_of_any(
        &self,
        _queries: &[Query],
    ) -> impl Future<Output = Result<Option<Vec<Record>>, SourceError>> + Send {
        std::future::ready(Ok(None))
    }
    /// What a record holds, as partial records (no tracks), at most `limit`: an artist's own albums,
    /// an album's editions. Nothing by default: the source has no such list.
    fn contents(
        &self,
        _of: &RecordRef,
        _limit: usize,
    ) -> impl Future<Output = Result<Vec<Record>, SourceError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }
    /// An artist's songs as people know them, the most played first, with the album each is on.
    /// Nothing by default: the source can't tell.
    fn best_known(
        &self,
        _artist: &RecordRef,
        _limit: usize,
    ) -> impl Future<Output = Result<Vec<Record>, SourceError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }
    /// The album this audio CD is, by its MusicBrainz disc id; of several, the one with the disc's own `barcode`.
    /// Nothing by default: the source doesn't know discs.
    fn of_disc(
        &self,
        _disc_id: &str,
        _barcode: Option<&str>,
    ) -> impl Future<Output = Result<Option<DiscFound>, SourceError>> + Send {
        std::future::ready(Ok(None))
    }
    /// Which of the source's artists these web pages are (the page as asked, the artist's id).
    /// Pages it doesn't know are left out; nothing by default: the source has no such links.
    fn artists_at(&self, _pages: &[String]) -> impl Future<Output = Result<Vec<(String, String)>, SourceError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }
    /// How what the record is about belongs with other artists, recordings and works. `kept` is the record's payload
    /// when it is here and says it already; without it the source is asked. `None`: it knows no such record.
    fn relations(
        &self,
        _of: &RecordRef,
        _kept: Option<&str>,
    ) -> impl Future<Output = Result<Option<Relations>, SourceError>> + Send {
        std::future::ready(Ok(None))
    }
    /// The genres the source gives these records (its ids), each with its share of the most voted one's. Those it
    /// says nothing about are left out; nothing by default.
    fn genres(
        &self,
        _kind: RecordKind,
        _ids: &[String],
    ) -> impl Future<Output = Result<Vec<(String, Vec<GenreShare>)>, SourceError>> + Send {
        std::future::ready(Ok(Vec::new()))
    }
}

#[cfg(test)]
mod tests {
    use super::Together;

    #[test]
    fn a_part_that_is_too_much_is_halved_until_one_is_left() {
        let mut parts = Together::of(13);
        let first = parts.take().unwrap();
        assert_eq!(first, 0..10);
        parts.halve(&first);
        assert_eq!(parts.take(), Some(0..5));
        parts.halve(&(0..5));
        assert_eq!(parts.take(), Some(0..2));
        parts.halve(&(0..2));
        let rest: Vec<_> = std::iter::from_fn(|| parts.take()).collect();
        assert_eq!(rest, [2..5, 5..10, 10..13], "0 and 1 are each alone now");
        assert_eq!((Together::of(0).take(), Together::of(1).take()), (None, None));
    }
}
