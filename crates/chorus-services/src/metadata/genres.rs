//! Genres from the sources beside the files and MusicBrainz's records (docs/design/GENRES.md) [G-330]: ListenBrainz
//! for artists, albums and songs with a MusicBrainz id, the catalogue for artists; then people's words
//! ([`super::words`]) for what is still without any. Each source's word stays its own claim. Discogs is only shown
//! live: its terms allow keeping nothing of its API.

use std::collections::HashMap;

use chorus_domain::entity::Artist;
use chorus_domain::id::Mbid;
use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::GenreShare;
use chorus_metadata::model::{ArtistField, FieldId, RecordKind, RecordRef, RecordingField, ReleaseGroupField, Source};
use chorus_metadata::weblink::WebLink;
use chorus_store::{LookupAnswer, genre_key};
use tracing::info;

use super::{Metadata, MetadataError};

/// Ids in one question to ListenBrainz.
const TOGETHER: usize = 25;
/// Asked again after this long: votes move slowly.
const FRESH_MS: i64 = 180 * 24 * 3600 * 1000;
const KINDS: [(RecordKind, FieldId); 3] = [
    (RecordKind::Artist, FieldId::Artist(ArtistField::Genre)),
    (RecordKind::ReleaseGroup, FieldId::ReleaseGroup(ReleaseGroupField::Genre)),
    (RecordKind::Recording, FieldId::Recording(RecordingField::Genre)),
];

impl Metadata {
    /// Ask for the genres of up to `limit` artists, albums and songs each; whether more are waiting. While
    /// ListenBrainz refuses, the catalogue is still asked; people's words wait, as it comes first.
    pub async fn genres_pass(&self, limit: u32) -> Result<bool, MetadataError> {
        let now = crate::scrobble::now();
        self.forget_words(now, limit).await?;
        let (mut more, mut down) = (false, None);
        for (kind, field) in KINDS {
            match self.listenbrainz_genres(kind, field, limit).await {
                Ok(waiting) => more |= waiting,
                // It was down for hours at a time, and the others, who had answers, weren't asked meanwhile.
                Err(e) => {
                    down = Some(e);
                    break;
                }
            }
        }
        more |= self.catalogue_genres(limit).await?;
        if let Some(e) = down {
            return Err(e);
        }
        if !more {
            self.ask_for_words(now, limit).await?;
        }
        Ok(more)
    }

    async fn listenbrainz_genres(&self, kind: RecordKind, field: FieldId, limit: u32) -> Result<bool, MetadataError> {
        const SOURCE: Source = Source::ListenBrainz;
        let Ok(source) = self.source(SOURCE) else { return Ok(false) };
        let due = self.genres_due(SOURCE, kind, limit).await?;
        let mut named = 0;
        for ids in due.chunks(TOGETHER) {
            let said = match source.genres_of(kind, ids).await {
                Ok(said) => said,
                // An id it can't take spoils the question for the others: they count as unanswered for a while.
                Err(e) if e.class == RetryClass::Permanent => Vec::new(),
                Err(e) => return Err(e.into()),
            };
            for id in ids {
                let genres = said.iter().find(|(of, _)| of == id).map_or(&[][..], |(_, g)| g);
                named += u32::from(!genres.is_empty());
                self.keep_genres(SOURCE, kind, field, id, genres).await?;
            }
        }
        if !due.is_empty() {
            info!(source = %SOURCE, kind = kind.as_str(), asked = due.len(), named, "genres");
        }
        Ok(due.len() == limit as usize)
    }

    /// What people say these artists play (MusicBrainz ids), the strongest five words each; nothing is kept here.
    pub(crate) async fn genres_of_artists(
        &self,
        ids: &[String],
    ) -> Result<HashMap<String, Vec<String>>, MetadataError> {
        let Ok(source) = self.source(Source::ListenBrainz) else { return Ok(HashMap::new()) };
        let mut out = HashMap::new();
        for some in ids.chunks(TOGETHER) {
            let said = match source.genres_of(RecordKind::Artist, some).await {
                Err(e) if e.class == RetryClass::Permanent => Vec::new(),
                said => said?,
            };
            out.extend(said.into_iter().map(|(id, genres)| {
                // One vote among twenty is a joke or a mistake.
                let strong = genres.into_iter().filter(|(_, share)| share.get() >= 0.25);
                (id, strong.map(|(name, _)| name).take(5).collect())
            }));
        }
        Ok(out)
    }

    /// The catalogue knows artists by their Spotify page, which MusicBrainz names.
    async fn catalogue_genres(&self, limit: u32) -> Result<bool, MetadataError> {
        const SOURCE: Source = Source::Catalogue;
        const KIND: RecordKind = RecordKind::Artist;
        let (Ok(catalogue), Ok(_)) = (self.source(SOURCE), self.source(Source::MusicBrainz)) else { return Ok(false) };
        let due = self.genres_due(SOURCE, KIND, limit).await?;
        for id in &due {
            let mut genres: Vec<GenreShare> = Vec::new();
            if let Ok(artist) = Mbid::<Artist>::parse(id)
                && let Some(page) = self.spotify_page(artist).await?
            {
                genres = catalogue.genres_of(KIND, &[page]).await?.into_iter().flat_map(|(_, g)| g).collect();
            }
            self.keep_genres(SOURCE, KIND, FieldId::Artist(ArtistField::Genre), id, &genres).await?;
        }
        Ok(due.len() == limit as usize)
    }

    /// The artist's id at Spotify, by the links of their MusicBrainz record.
    pub(super) async fn spotify_page(&self, artist: Mbid<Artist>) -> Result<Option<String>, MetadataError> {
        let Ok(ours) = RecordRef::new(Source::MusicBrainz, RecordKind::Artist, artist.to_string()) else {
            return Ok(None);
        };
        let Some(record) = self.record(&ours).await? else { return Ok(None) };
        let pages = record.values(FieldId::Artist(ArtistField::Link)).filter_map(WebLink::parse);
        Ok(pages.filter_map(|p| p.spotify_artist().map(str::to_owned)).min())
    }

    async fn genres_due(&self, source: Source, kind: RecordKind, limit: u32) -> Result<Vec<String>, MetadataError> {
        let now = crate::scrobble::now();
        Ok(self.store.mbids_to_ask_genres(source, kind, now, UnixMs(now.0 - FRESH_MS), limit).await?)
    }

    async fn keep_genres(
        &self,
        source: Source,
        kind: RecordKind,
        field: FieldId,
        id: &str,
        genres: &[GenreShare],
    ) -> Result<(), MetadataError> {
        let key = genre_key(id);
        let mut tx = self.store.write().await?;
        // Named by its question: the same source's artist record is its list of neighbours.
        if let Ok(reference) = RecordRef::new(source, kind, key.clone()) {
            tx.put_genres(&reference, field, id, genres).await?;
        }
        let answer = if genres.is_empty() { LookupAnswer::NotFound } else { LookupAnswer::Linked };
        tx.put_lookup(source, &key, answer).await?;
        tx.commit().await?;
        Ok(())
    }
}
