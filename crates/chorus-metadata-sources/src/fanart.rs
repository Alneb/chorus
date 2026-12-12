//! fanart.tv (<https://fanart.tv/api-docs/music-api/>, read 2026-12-12): artist portraits by
//! MusicBrainz artist id, `GET /v3/music/{mbid}?api_key=…`. The key is the project's, held by the
//! server (METADATA.md §9.5); it travels in the query, so no URL of this service is ever logged.

use std::fmt;
use std::time::Duration;

use chorus_domain::id::Mbid;
use chorus_metadata::lookup::SourceError;
use chorus_metadata::model::{RecordKind, RecordRef, Source};
use chorus_metadata::picture::{Picture, PictureSource};
use chorus_providers::http::ProviderError;
use serde::Deserialize;

use crate::web::Web;

pub const DEFAULT_BASE_URL: &str = "https://webservice.fanart.tv";

pub struct Fanart {
    web: Web,
    base: String,
    key: String,
}

/// Without the key.
impl fmt::Debug for Fanart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fanart").field("base", &self.base).finish_non_exhaustive()
    }
}

impl Fanart {
    pub fn new(base: &str, key: String, agent: &str, interval: Duration) -> Result<Self, ProviderError> {
        let web = Web::new(Source::Fanart, "fanart.tv", agent, interval)?;
        Ok(Self { web, base: base.trim_end_matches('/').to_owned(), key })
    }
}

#[derive(Debug, Deserialize)]
struct Answer {
    /// Portraits (1000 × 1000), the most liked first.
    #[serde(default)]
    artistthumb: Vec<Thumb>,
}

#[derive(Debug, Deserialize)]
struct Thumb {
    url: String,
}

impl PictureSource for Fanart {
    fn source(&self) -> Source {
        Source::Fanart
    }

    fn pictures(&self, r: &RecordRef) -> bool {
        (r.source, r.kind) == (Source::MusicBrainz, RecordKind::Artist)
    }

    async fn front(&self, r: &RecordRef) -> Result<Option<Picture>, SourceError> {
        let id = r.external_id();
        if !self.pictures(r) || Mbid::<()>::parse(id).is_err() {
            return Ok(None);
        }
        let url = format!("{}/v3/music/{id}", self.base);
        let Some(body) = self.web.text(self.web.http.get(url).query(&[("api_key", &self.key)])).await? else {
            return Ok(None);
        };
        let answer: Answer = self.web.parse(&body)?;
        let Some(thumb) = answer.artistthumb.first() else { return Ok(None) };
        let bytes = self.web.image(&thumb.url).await?;
        let page = Some(format!("https://fanart.tv/artist/{id}/"));
        Ok(bytes.map(|bytes| Picture { bytes, page, credit: Some("fanart.tv".to_owned()), licence: None }))
    }
}
