//! Discogs' pages for the API ([`DiscogsPages`]), over the reader the metadata lookups use.

use chorus_api::ports::{BoxFuture, DiscogsPages};
use chorus_metadata_sources::discogs::Discogs;
use chorus_services::metadata::MetadataError;
use chorus_wire::discogs::{DiscogsList, DiscogsPage};

#[derive(Debug)]
pub struct Pages(pub Discogs);

impl DiscogsPages for Pages {
    fn page<'a>(&'a self, kind: &'a str, id: u64) -> BoxFuture<'a, Result<Option<DiscogsPage>, MetadataError>> {
        Box::pin(async move { Ok(self.0.page(kind, id).await?) })
    }

    fn list<'a>(
        &'a self,
        kind: &'a str,
        id: u64,
        page: u32,
    ) -> BoxFuture<'a, Result<Option<DiscogsList>, MetadataError>> {
        Box::pin(async move { Ok(self.0.list(kind, id, page).await?) })
    }

    fn search<'a>(&'a self, words: &'a str, page: u32) -> BoxFuture<'a, Result<DiscogsList, MetadataError>> {
        Box::pin(async move { Ok(self.0.search(words, page).await?) })
    }
}
