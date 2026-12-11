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

use chorus_domain::retry::RetryClass;

use crate::model::{Facts, RecordKind, RecordRef, Source};

/// What is known when asking: built from an entity, an observation, or typed by a person.
#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    /// What kind of record is wanted.
    pub kind: RecordKind,
    /// The thing itself (a release's title, credit, barcode, track count…).
    pub facts: Facts,
    /// For a release: its tracks in order (titles, lengths, ISRCs), for alignment.
    pub tracks: Vec<Facts>,
}

/// A source's record, normalised.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub reference: RecordRef,
    pub facts: Facts,
    /// A release's tracks in order (medium by medium), each with its own record reference in
    /// `mbid` when the source has one.
    pub tracks: Vec<Facts>,
    /// Other records this one names (a release's release group, a recording's artists).
    pub related: Vec<RecordRef>,
    /// The source's own answer, kept verbatim (JSON) for the cache and the sources view.
    pub payload: serde_json::Value,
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

/// One metadata source.
pub trait MetadataSource: Send + Sync {
    fn source(&self) -> Source;
    fn capabilities(&self) -> Capabilities;
    /// The record with this reference (following the source's own redirects), if it exists.
    fn by_id(&self, reference: &RecordRef) -> impl Future<Output = Result<Option<Record>, SourceError>> + Send;
    /// Candidates for a query, the source's relevance order, at most `limit`.
    fn candidates(&self, query: &Query, limit: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> + Send;
}
