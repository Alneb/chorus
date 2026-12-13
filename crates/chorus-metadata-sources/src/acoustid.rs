//! AcoustID: which MusicBrainz recordings sound like a fingerprint [G-017]. `POST /v2/lookup`
//! (<https://acoustid.org/webservice>, read 2026-12-12): at most 3 requests a second, an
//! application key, and from 2027-01-01 a user key too. Free for non-commercial use.
//!
//! Sends the fingerprint and the length, nothing else.

use std::fmt;
use std::time::Duration;

use chorus_metadata::hearing::{AudioLookup, AudioPrint, Heard};
use chorus_metadata::lookup::{Record, SourceError};
use chorus_metadata::model::{Facts, RecordKind, RecordRef, Source};
use chorus_metadata::normal::Length;
use chorus_providers::http::ProviderError;
use serde::Deserialize;

use crate::web::Web;

pub const DEFAULT_BASE_URL: &str = "https://api.acoustid.org";
/// Under the service's three a second.
pub const INTERVAL: Duration = Duration::from_millis(350);

pub struct AcoustId {
    web: Web,
    base: String,
    key: String,
    user_key: Option<String>,
}

/// Without the keys.
impl fmt::Debug for AcoustId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AcoustId").field("base", &self.base).finish_non_exhaustive()
    }
}

impl AcoustId {
    pub fn new(
        base: &str,
        key: String,
        user_key: Option<String>,
        agent: &str,
        interval: Duration,
    ) -> Result<Self, ProviderError> {
        let web = Web::new(Source::AcoustId, "AcoustID", agent, interval)?;
        Ok(Self { web, base: base.trim_end_matches('/').to_owned(), key, user_key })
    }
}

#[derive(Debug, Deserialize)]
struct Answer {
    #[serde(default)]
    results: Vec<Cluster>,
}

#[derive(Debug, Deserialize)]
struct Cluster {
    score: f64,
    #[serde(default)]
    recordings: Vec<Recording>,
}

/// Some clusters name a recording by id only (it was deleted or never filled in).
#[derive(Debug, Deserialize)]
struct Recording {
    id: String,
    title: Option<String>,
    /// Seconds.
    duration: Option<f64>,
    #[serde(default)]
    artists: Vec<Artist>,
}

#[derive(Debug, Deserialize)]
struct Artist {
    name: String,
    #[serde(default)]
    joinphrase: String,
}

impl Recording {
    fn record(self) -> Option<Record> {
        let reference = RecordRef::new(Source::MusicBrainz, RecordKind::Recording, &self.id).ok()?;
        let credit: String = self.artists.iter().flat_map(|a| [a.name.as_str(), a.joinphrase.as_str()]).collect();
        let length = self.duration.and_then(|s| Duration::try_from_secs_f64(s).ok());
        let facts = Facts {
            title: Some(self.title?),
            credit: (!credit.is_empty()).then_some(credit),
            artists: self.artists.into_iter().map(|a| a.name).collect(),
            mbid: Some(self.id),
            length: length.and_then(|d| u64::try_from(d.as_millis()).ok()).map(Length::millis),
            ..Facts::default()
        };
        // Not MusicBrainz's own document: nothing to keep (a linked recording's is fetched there).
        let payload = String::new();
        Some(Record { reference, facts, tracks: Vec::new(), stated: Vec::new(), related: Vec::new(), payload })
    }
}

impl AudioLookup for AcoustId {
    fn source(&self) -> Source {
        Source::AcoustId
    }

    async fn identify(&self, print: &AudioPrint) -> Result<Vec<Heard>, SourceError> {
        let seconds = print.seconds.to_string();
        // In the body: a fingerprint is longer than some proxies take in a URL, and keys don't
        // belong in one.
        let mut form = vec![
            ("client", self.key.as_str()),
            ("format", "json"),
            ("meta", "recordings"),
            ("duration", seconds.as_str()),
            ("fingerprint", print.fingerprint.as_str()),
        ];
        form.extend(self.user_key.as_deref().map(|k| ("user", k)));
        let request = self.web.http.post(format!("{}/v2/lookup", self.base)).form(&form);
        let Some(body) = self.web.text(request).await? else { return Ok(Vec::new()) };
        let mut out: Vec<Heard> = Vec::new();
        for c in self.web.parse::<Answer>(&body)?.results {
            let score = c.score.clamp(0.0, 1.0);
            for record in c.recordings.into_iter().filter_map(Recording::record) {
                // One recording can be in several clusters: its best score counts.
                match out.iter_mut().find(|h| h.record.reference == record.reference) {
                    Some(h) => h.score = h.score.max(score),
                    None => out.push(Heard { record, score }),
                }
            }
        }
        // Ties by id, so the same answer always reads the same.
        out.sort_by(|a, b| {
            let id = |h: &Heard| h.record.reference.external_id().to_owned();
            b.score.total_cmp(&a.score).then_with(|| id(a).cmp(&id(b)))
        });
        Ok(out)
    }
}
