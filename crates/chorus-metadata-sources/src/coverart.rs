//! The Cover Art Archive (<https://musicbrainz.org/doc/Cover_Art_Archive/API>, read 2026-12-12):
//! the front cover of a MusicBrainz release, or of a release group (the one its editors chose to
//! stand for all editions). `…/front-1200` answers a JPEG of at most 1200 pixels a side, through a
//! redirect to archive.org; 404 means there is no front. No key, no stated rate limit.
//!
//! The pictures are the artists' and labels' own; the archive states no licence for them, so each
//! server fetches them for its own library and chorus ships none.

use std::time::Duration;

use chorus_domain::id::Mbid;
use chorus_metadata::lookup::SourceError;
use chorus_metadata::model::{RecordKind, RecordRef, Source};
use chorus_metadata::picture::{Picture, PictureSource};
use chorus_providers::http::ProviderError;

use crate::web::Web;

pub const DEFAULT_BASE_URL: &str = "https://coverartarchive.org";
/// The largest size the archive scales to; the original can be tens of megabytes.
const SIZE: &str = "front-1200";

#[derive(Debug)]
pub struct CoverArtArchive {
    web: Web,
    base: String,
}

impl CoverArtArchive {
    pub fn new(base: &str, agent: &str, interval: Duration) -> Result<Self, ProviderError> {
        let web = Web::new(Source::CoverArtArchive, "the Cover Art Archive", agent, interval)?
            .at_once(crate::web::PICTURE_LANES);
        Ok(Self { web, base: base.trim_end_matches('/').to_owned() })
    }
}

/// The archive's name of a record kind it has covers of.
const fn path_of(kind: RecordKind) -> Option<&'static str> {
    match kind {
        RecordKind::Release => Some("release"),
        RecordKind::ReleaseGroup => Some("release-group"),
        RecordKind::Artist
        | RecordKind::Recording
        | RecordKind::Work
        | RecordKind::Track
        | RecordKind::Album
        | RecordKind::FileVersion
        | RecordKind::StreamRow => None,
    }
}

impl PictureSource for CoverArtArchive {
    fn source(&self) -> Source {
        Source::CoverArtArchive
    }

    fn pictures(&self, r: &RecordRef) -> bool {
        r.source == Source::MusicBrainz && path_of(r.kind).is_some()
    }

    async fn front(&self, r: &RecordRef) -> Result<Option<Picture>, SourceError> {
        let id = r.external_id();
        let Some(entity) = path_of(r.kind).filter(|_| Mbid::<()>::parse(id).is_ok()) else { return Ok(None) };
        let bytes = self.web.image(&format!("{}/{entity}/{id}/{SIZE}", self.base)).await?;
        let page = Some(format!("https://musicbrainz.org/{entity}/{id}/cover-art"));
        Ok(bytes.map(|bytes| Picture { bytes, page, credit: None, licence: None }))
    }
}
