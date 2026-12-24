//! The picture of a record that isn't the library's: an album on an artist's page, an artist or a song
//! suggested on Discover (owner, 2026-12-14: they showed a letter where a cover belongs).

use std::path::PathBuf;
use std::time::Duration;

use chorus_domain::retry::RetryClass;
use chorus_metadata::lookup::{Record, SourceError};
use chorus_metadata::model::{FieldId, RecordKind, RecordRef, ReleaseGroupField, Source};
use chorus_store::LookupAnswer;
use tracing::debug;

use super::super::{Metadata, MetadataError};
use super::{Gallery, picture_key};

/// Albums of an artist without a portrait that are asked for a cover.
const ALBUMS_TRIED: usize = 3;
/// How long "there is none" is believed of what just came out or is still to come: its cover arrives in these
/// days. Less than a day, so each day's suggestions ask once.
const NEW_FOR: Duration = Duration::from_secs(20 * 3600);

/// How long "there is none" is believed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Believed {
    /// A week, then longer (`lookup_cache`).
    Long,
    /// [`NEW_FOR`] (the art cache's markers).
    Briefly,
}

/// What a search for one picture goes by.
struct Search<'a> {
    gallery: &'a Gallery,
    believed: Believed,
    /// The first source that couldn't answer now.
    unanswered: Option<SourceError>,
}

impl Metadata {
    /// The picture, from the first source that has one, else from what the record names: an artist's
    /// Wikidata item and Spotify page (the catalogue file), and at last the cover of one of their
    /// albums. Fetched once and kept in the art cache; "none" is remembered like the background
    /// pass's (`lookup_cache`, the same keys), so a page shown again asks nobody. `None` when nobody
    /// has one, or pictures are off.
    ///
    /// # Errors
    /// A store error, or [`MetadataError::Source`] when a source that may have it couldn't answer
    /// now ([`MetadataError::is_passing`]) and no other had one: that is not "none" [G-440].
    pub async fn outside_picture(&self, reference: &RecordRef) -> Result<Option<PathBuf>, MetadataError> {
        self.outside(reference, Believed::Long).await
    }

    /// [`Metadata::outside_picture`] of a record that just came out or is still to come: "none" is
    /// believed for less than a day.
    pub async fn picture_of_new(&self, reference: &RecordRef) -> Result<Option<PathBuf>, MetadataError> {
        self.outside(reference, Believed::Briefly).await
    }

    async fn outside(&self, reference: &RecordRef, believed: Believed) -> Result<Option<PathBuf>, MetadataError> {
        let Some(g) = &self.gallery else { return Ok(None) };
        let key = picture_key(reference);
        if let Some(kept) = g.art.remembered(&key).await {
            return Ok(Some(kept));
        }
        let mut search = Search { gallery: g, believed, unanswered: None };
        if let Some(bytes) = self.fetch_outside(reference, &mut search).await? {
            return Ok(g.art.remember(&key, &bytes).await);
        }
        let stand_ins = match self.stand_in_records(reference).await {
            Ok(found) => found,
            Err(MetadataError::Source(e)) if e.class != RetryClass::Permanent => {
                search.unanswered.get_or_insert(e);
                Vec::new()
            }
            Err(e) => {
                debug!(error = %e, "no record to find a picture through");
                Vec::new()
            }
        };
        for r in &stand_ins {
            if let Some(bytes) = self.fetch_outside(r, &mut search).await? {
                return Ok(g.art.remember(&key, &bytes).await);
            }
        }
        if let Some(cover) = self.on_an_album(reference, &mut search).await? {
            return Ok(Some(cover));
        }
        search.unanswered.map_or(Ok(None), |e| Err(e.into()))
    }

    /// For an artist nobody has a portrait of: the cover of one of their albums, as an artist of the
    /// library is shown. Kept under a name of its own, so a portrait found later goes before it.
    async fn on_an_album(&self, artist: &RecordRef, search: &mut Search<'_>) -> Result<Option<PathBuf>, MetadataError> {
        if (artist.source, artist.kind) != (Source::MusicBrainz, RecordKind::Artist) {
            return Ok(None);
        }
        let gallery = search.gallery;
        let art = &gallery.art;
        let key = format!("album-of:{}", artist.external_id());
        if let Some(kept) = art.remembered(&key).await {
            return Ok(Some(kept));
        }
        if !self.store.lookup_due(Source::MusicBrainz, &key).await? {
            return Ok(None);
        }
        let mut albums = match self.albums_of_record(artist).await {
            Ok(albums) => albums,
            Err(MetadataError::Source(e)) => {
                debug!(error = %e, "an artist's albums can't be had now");
                if e.class != RetryClass::Permanent {
                    search.unanswered.get_or_insert(e);
                }
                return Ok(None);
            }
            Err(MetadataError::Off(_)) => return Ok(None),
            Err(e) => return Err(e),
        };
        albums.sort_by_key(|a| !is_album(a));
        for album in albums.iter().take(ALBUMS_TRIED) {
            if let Some(bytes) = self.fetch_outside(&album.reference, search).await? {
                return Ok(art.remember(&key, &bytes).await);
            }
        }
        // Somebody who couldn't answer may still have one.
        if search.unanswered.is_none() {
            let mut tx = self.store.write().await?;
            tx.put_lookup(Source::MusicBrainz, &key, LookupAnswer::NotFound).await?;
            tx.commit().await?;
        }
        Ok(None)
    }

    /// The bytes of `reference`'s picture from the first source that has it and isn't known to
    /// have none. A source that fails now is passed over and kept in `unanswered` (the first one).
    async fn fetch_outside(
        &self,
        reference: &RecordRef,
        search: &mut Search<'_>,
    ) -> Result<Option<Vec<u8>>, MetadataError> {
        let gallery = search.gallery;
        let key = picture_key(reference);
        for source in gallery.sources.iter().filter(|s| s.has(reference)) {
            let name = source.name();
            let marker = format!("none:{}:{key}", name.as_str());
            let due = match search.believed {
                Believed::Long => self.store.lookup_due(name, &key).await?,
                Believed::Briefly => !gallery.art.missed_within(&marker, NEW_FOR),
            };
            if !due {
                continue;
            }
            match source.fetch(reference).await {
                Ok(Some(p)) => return Ok(Some(p.bytes)),
                Ok(None) => {}
                Err(e) if e.class == RetryClass::Permanent => debug!(error = %e, "a picture can't be had"),
                Err(e) => {
                    debug!(source = %name, error = %e, "no picture now; asked again next time");
                    search.unanswered.get_or_insert(e);
                    continue;
                }
            }
            if search.believed == Believed::Briefly {
                gallery.art.miss(&marker);
                continue;
            }
            let mut tx = self.store.write().await?;
            tx.put_lookup(name, &key, LookupAnswer::NotFound).await?;
            tx.commit().await?;
        }
        Ok(None)
    }
}

fn is_album(r: &Record) -> bool {
    r.values(FieldId::ReleaseGroup(ReleaseGroupField::PrimaryType)).any(|k| k.eq_ignore_ascii_case("album"))
}
