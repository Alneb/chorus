//! Similar artists from ListenBrainz' data sets (<https://labs.api.listenbrainz.org/similar-artists>,
//! read 2026-12-13): the artists the same people play in one sitting, with how often. CC0 data, no
//! key. "Labs" is ListenBrainz' word for endpoints that may change, so an answer that doesn't read
//! is a passing failure, and everything built on this works without it.
//!
//! An artist record here is only its neighbours: no names or facts are stated.

use std::time::Duration;

use chorus_domain::id::Mbid;
use chorus_metadata::lookup::{Capabilities, MetadataSource, Query, Record, Related, RelatedRecord, SourceError};
use chorus_metadata::model::{Facts, RecordKind, RecordRef, Share, Source};
use chorus_providers::http::ProviderError;
use serde::Deserialize;

use crate::web::Web;

pub const DEFAULT_BASE_URL: &str = "https://labs.api.listenbrainz.org";
/// ListenBrainz asks for at most one request a second.
pub const INTERVAL: Duration = Duration::from_secs(1);
/// The data set ListenBrainz' own artist pages use: 7500 days of sittings (songs at most 300 s
/// apart), one listener counting at most 5 times, at least 10 in common, the best 100.
const ALGORITHM: &str = "session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30";

#[derive(Debug)]
pub struct SimilarArtists {
    web: Web,
    base: String,
}

impl SimilarArtists {
    pub fn new(base: &str, agent: &str, interval: Duration) -> Result<Self, ProviderError> {
        let web = Web::new(Source::ListenBrainz, "ListenBrainz", agent, interval)?;
        Ok(Self { web, base: base.trim_end_matches('/').to_owned() })
    }
}

#[derive(Debug, Deserialize)]
struct Row {
    /// `null` in some rows, as the name is: those say nothing, the others still do.
    artist_mbid: Option<String>,
    name: Option<String>,
    score: u32,
}

impl MetadataSource for SimilarArtists {
    fn source(&self) -> Source {
        Source::ListenBrainz
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Artist], by_isrc: false, by_barcode: false, text_search: false }
    }

    async fn by_id(&self, reference: &RecordRef) -> Result<Option<Record>, SourceError> {
        let id = reference.external_id();
        if reference.kind != RecordKind::Artist || Mbid::<()>::parse(id).is_err() {
            return Ok(None);
        }
        let url = format!("{}/similar-artists/json", self.base);
        let asked = self.web.http.get(url).query(&[("artist_mbids", id), ("algorithm", ALGORITHM)]);
        let Some(body) = self.web.text(asked).await? else { return Ok(None) };
        self.decode(reference, &body).map(Some)
    }

    fn decode(&self, reference: &RecordRef, payload: &str) -> Result<Record, SourceError> {
        let rows: Vec<Row> = self.web.parse(payload)?;
        let best = rows.iter().map(|r| r.score).max().unwrap_or(0);
        let related = rows
            .into_iter()
            .filter(|r| r.score > 0)
            .filter_map(|r| {
                Some(RelatedRecord {
                    relation: Related::Similar,
                    reference: RecordRef::new(Source::MusicBrainz, RecordKind::Artist, r.artist_mbid?).ok()?,
                    name: r.name?,
                    credited_as: None,
                    share: Share::of(r.score, best),
                })
            })
            .collect();
        Ok(Record {
            reference: reference.clone(),
            facts: Facts::default(),
            tracks: Vec::new(),
            stated: Vec::new(),
            related,
            payload: payload.to_owned(),
        })
    }

    fn candidates(&self, _: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> {
        std::future::ready(Ok(Vec::new()))
    }
}
