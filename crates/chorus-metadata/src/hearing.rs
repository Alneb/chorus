//! The port of sources that know a recording by its sound (AcoustID). Their own cluster ids are
//! never identity (many-to-many with recordings, METADATA.md §9.3): what they answer with is
//! another source's records, and how well the audio matched.

use std::future::Future;

use crate::lookup::{Record, SourceError};
use crate::model::Source;

/// A file's fingerprint as lookups want it: Chromaprint's compressed text, and its length.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioPrint {
    pub seconds: u32,
    pub fingerprint: String,
}

/// A recording that sounds like it.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub record: Record,
    /// 0 to 1.
    pub score: f64,
}

pub trait AudioLookup: Send + Sync {
    fn source(&self) -> Source;
    /// The recordings that match, best first.
    fn identify(&self, print: &AudioPrint) -> impl Future<Output = Result<Vec<Heard>, SourceError>> + Send;
}
