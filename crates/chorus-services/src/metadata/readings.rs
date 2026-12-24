//! What the catalogue file calls a song of this ISRC, for whoever looks for a stream of it.

use chorus_domain::stream_evidence::Reading;
use chorus_metadata::lookup::{Query, Record, Related};
use chorus_metadata::model::{Facts, RecordKind, Source};
use chorus_providers::stream::BoxFuture;
use tracing::debug;

use super::Metadata;
use crate::discover::readings::SongNames;

/// One recording is on several albums, mostly under one name.
const AT_MOST: usize = 8;

fn reading(r: &Record) -> Option<Reading> {
    let f = &r.facts;
    let artist = f.credit.clone().or_else(|| f.artists.first().cloned())?;
    let album = f.release_title.clone().or_else(|| r.related(Related::Group).next().map(|g| g.name.clone()));
    Some(Reading { title: f.title.clone()?, artist, album, duration_ms: f.length.map(|l| l.ms) })
}

impl SongNames for Metadata {
    fn by_isrc<'a>(&'a self, isrc: &'a str) -> BoxFuture<'a, Vec<Reading>> {
        Box::pin(async move {
            let Ok(catalogue) = self.source(Source::Catalogue) else { return Vec::new() };
            let facts = Facts { isrcs: vec![isrc.to_owned()], ..Facts::default() };
            let query = Query { kind: RecordKind::Track, facts, tracks: Vec::new(), partial: false };
            match catalogue.find(&query, AT_MOST).await {
                Ok(records) => records.iter().filter_map(reading).collect(),
                Err(error) => {
                    debug!(%error, "the catalogue doesn't tell what else a song is called");
                    Vec::new()
                }
            }
        })
    }
}
