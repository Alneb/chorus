//! Similar artists from ListenBrainz' data sets (<https://labs.api.listenbrainz.org/similar-artists>,
//! read 2026-12-13): the artists the same people play in one sitting, with how often. CC0 data, no
//! key. "Labs" is ListenBrainz' word for endpoints that may change, so an answer that doesn't read
//! is a passing failure, and everything built on this works without it.
//!
//! An artist record here is only its neighbours: no names or facts are stated.

use std::collections::HashMap;
use std::time::Duration;

use chorus_domain::id::Mbid;
use chorus_metadata::lookup::{
    Capabilities, GenreShare, MetadataSource, Query, Record, Related, RelatedRecord, SourceError,
};
use chorus_metadata::model::{Facts, RecordKind, RecordRef, Share, Source};
use chorus_providers::http::ProviderError;
use serde::Deserialize;

use crate::web::Web;

pub const DEFAULT_BASE_URL: &str = "https://labs.api.listenbrainz.org";
/// The stable API: genres and their votes (`/1/metadata/…`).
pub const DEFAULT_API_URL: &str = "https://api.listenbrainz.org";
/// ListenBrainz asks for at most one request a second.
pub const INTERVAL: Duration = Duration::from_secs(1);
/// The data set ListenBrainz' own artist pages use: 7500 days of sittings (songs at most 300 s
/// apart), one listener counting at most 5 times, at least 10 in common, the best 100.
const ALGORITHM: &str = "session_based_days_7500_session_300_contribution_5_threshold_10_limit_100_filter_True_skip_30";

#[derive(Debug)]
pub struct SimilarArtists {
    web: Web,
    base: String,
    /// ListenBrainz proper, for genres.
    api: String,
}

impl SimilarArtists {
    pub fn new(base: &str, agent: &str, interval: Duration) -> Result<Self, ProviderError> {
        let web = Web::new(Source::ListenBrainz, "ListenBrainz", agent, interval)?;
        Ok(Self { web, base: base.trim_end_matches('/').to_owned(), api: DEFAULT_API_URL.to_owned() })
    }
}

#[derive(Debug, Deserialize)]
struct Row {
    /// `null` in some rows, as the name is: those say nothing, the others still do.
    artist_mbid: Option<String>,
    name: Option<String>,
    score: u32,
}

/// What `/1/metadata/…?inc=tag` says of one record.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Tagged {
    artist_mbid: Option<String>,
    tag: Tags,
}

/// Its own tags beside those of its artists and its album.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Tags {
    artist: Vec<Tag>,
    recording: Vec<Tag>,
    release_group: Vec<Tag>,
}

#[derive(Debug, Deserialize)]
struct Tag {
    #[serde(rename = "tag")]
    name: String,
    #[serde(default)]
    count: i64,
    /// Only the tags that are genres have one ("seen live" hasn't).
    #[serde(default)]
    genre_mbid: Option<String>,
}

/// The genres among `tags`, each with its share of the most voted one's; those voted down are left out.
fn shares(tags: &[Tag]) -> Vec<GenreShare> {
    let votes = |t: &Tag| u32::try_from(t.count).ok().filter(|n| *n > 0 && t.genre_mbid.is_some());
    let top = tags.iter().filter_map(votes).max().unwrap_or(1);
    tags.iter().filter_map(|t| Some((t.name.clone(), Share::of(votes(t)?, top)))).collect()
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

    async fn genres(&self, kind: RecordKind, ids: &[String]) -> Result<Vec<(String, Vec<GenreShare>)>, SourceError> {
        let (path, name) = match kind {
            RecordKind::Artist => ("artist", "artist_mbids"),
            RecordKind::ReleaseGroup => ("release_group", "release_group_mbids"),
            RecordKind::Recording => ("recording", "recording_mbids"),
            _ => return Ok(Vec::new()),
        };
        let url = format!("{}/1/metadata/{path}/", self.api);
        let joined = ids.join(",");
        let asked = self.web.http.get(url).query(&[(name, joined.as_str()), ("inc", "tag")]);
        let Some(body) = self.web.text(asked).await? else { return Ok(Vec::new()) };
        if kind == RecordKind::Artist {
            let rows: Vec<Tagged> = self.web.parse(&body)?;
            return Ok(rows.into_iter().filter_map(|r| Some((r.artist_mbid?, shares(&r.tag.artist)))).collect());
        }
        let rows: HashMap<String, Tagged> = self.web.parse(&body)?;
        let of = |t: Tagged| if kind == RecordKind::Recording { t.tag.recording } else { t.tag.release_group };
        Ok(rows.into_iter().map(|(id, t)| (id, shares(&of(t)))).collect())
    }

    fn candidates(&self, _: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> {
        std::future::ready(Ok(Vec::new()))
    }
}
