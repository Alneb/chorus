//! Pictures from outside sources (docs/design/COVER-ART.md §Fetched pictures): the port an image
//! source fills in, beside [`crate::lookup::MetadataSource`]. A picture is bytes plus what its
//! source asks to be shown with it (author, licence, page); which one is used is decided by the
//! store's precedence, never here.

use std::future::Future;

use crate::lookup::SourceError;
use crate::model::{RecordRef, Source};

/// One picture of a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub bytes: Vec<u8>,
    /// The page a person can open to see it at its source.
    pub page: Option<String>,
    /// Its author, when the source names one.
    pub credit: Option<String>,
    /// The licence's short name ("CC BY-SA 4.0"), when the source names one.
    pub licence: Option<String>,
}

/// One source of pictures.
pub trait PictureSource: Send + Sync {
    fn source(&self) -> Source;
    /// Whether it can have pictures of this kind of record.
    fn pictures(&self, reference: &RecordRef) -> bool;
    /// The record's main picture (an album's front, an artist's portrait), if there is one.
    fn front(&self, reference: &RecordRef) -> impl Future<Output = Result<Option<Picture>, SourceError>> + Send;
}
