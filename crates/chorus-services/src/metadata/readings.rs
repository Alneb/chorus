//! What the catalogue file calls a song of this ISRC or Spotify id, for whoever looks for a stream of it.

use chorus_domain::playlist::EntryHints;
use chorus_domain::stream_evidence::Reading;
use chorus_metadata::lookup::{Query, Record, Related};
use chorus_metadata::model::{Facts, RecordKind, RecordRef, Source};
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

    fn by_spotify<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Option<EntryHints>> {
        Box::pin(async move {
            let catalogue = self.source(Source::Catalogue).ok()?;
            let reference = RecordRef::new(Source::Catalogue, RecordKind::Track, id).ok()?;
            let record = match catalogue.fetch(&reference).await {
                Ok(record) => record?,
                Err(error) => {
                    debug!(%error, "the catalogue doesn't tell which song a link leads to");
                    return None;
                }
            };
            let Reading { title, artist, album, duration_ms } = reading(&record)?;
            let isrc = record.facts.isrcs.into_iter().next();
            Some(EntryHints {
                title: Some(title),
                artist: Some(artist),
                album,
                duration_ms,
                isrc,
                ..EntryHints::default()
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chorus_metadata::normal::Length;
    use chorus_store::testutil::store;

    use super::super::fixed::FixedSource;
    use super::*;

    #[tokio::test]
    async fn a_spotify_id_gives_the_song_the_catalogue_has() {
        const ID: &str = "4uLU6hMCjMI75M1A2tKUQC";
        let (store, _dir) = store().await;
        assert_eq!(Metadata::new(store.clone(), Vec::new()).by_spotify(ID).await, None, "no catalogue file");
        let facts = Facts {
            title: Some("Lucky".into()),
            artists: vec!["Radiohead".into()],
            release_title: Some("OK Computer".into()),
            isrcs: vec!["GBAYE9700096".into()],
            length: Some(Length::millis(259_000)),
            ..Facts::default()
        };
        let mut file = FixedSource::release(ID, "", "", &[]).unwrap();
        file.record.reference = RecordRef::new(Source::Catalogue, RecordKind::Track, ID).unwrap();
        file.record.facts = facts;
        let metadata = Metadata::new(store, vec![Arc::new(file)]);
        let song = EntryHints {
            title: Some("Lucky".into()),
            artist: Some("Radiohead".into()),
            album: Some("OK Computer".into()),
            duration_ms: Some(259_000),
            isrc: Some("GBAYE9700096".into()),
            ..EntryHints::default()
        };
        assert_eq!(metadata.by_spotify(ID).await, Some(song));
        assert_eq!(metadata.by_spotify("4uLU6hMCjMI75M1A2tKUQD").await, None);
    }
}
