//! The canary (DISCOVERY.md §5 step 4): a second sidecar on the NEW environment, beside the live
//! one, asked a few known questions before any swap. Phase B1 covers YouTube Music and YouTube
//! (SoundCloud and Bandcamp probes come with their adapters, B2).
//!
//! The targets are data (`<data>/extract/canary.json`, else [`Probes::default`]) so a deleted
//! video is replaced without a release.

use std::path::Path;
use std::time::{Duration, Instant};

use chorus_domain::stream::{VideoId, WarningClass, classify_warning};
use serde::{Deserialize, Serialize};

use crate::extract::launch::Launch;
use crate::extract::protocol::{Resolve, Search, SearchScope, SidecarProvider};
use crate::extract::{Answered, Extractor};
use crate::stream::budget::{self, What, Who};

/// What the canary asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Probes {
    /// A YouTube Music songs search that must find `title` by `artist`, on an album, lasting
    /// `duration_s` ± 3 s.
    pub search_query: String,
    pub search_title: String,
    pub search_artist: String,
    pub search_duration_s: u32,
    /// A long-lived public video to resolve: an Opus format whose first 64 KiB answer 206.
    pub resolve_video: String,
    /// A SoundCloud search that must answer at least one playable row (the sidecar reaches
    /// SoundCloud's API through yt-dlp internals, which an update may change).
    #[serde(default = "default_soundcloud_query")]
    pub soundcloud_query: String,
}

fn default_soundcloud_query() -> String {
    "lofi beats".into()
}

impl Default for Probes {
    fn default() -> Self {
        Self {
            search_query: "Radiohead Karma Police".into(),
            search_title: "Karma Police".into(),
            search_artist: "Radiohead".into(),
            search_duration_s: 264,
            resolve_video: "4IJI6soiQhI".into(),
            soundcloud_query: default_soundcloud_query(),
        }
    }
}

impl Probes {
    /// `canary.json` in `dir` when it parses, else the defaults.
    pub fn load(dir: &Path) -> Self {
        std::fs::read(dir.join("canary.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
}

/// Each probe's verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeResult {
    pub probe: String,
    pub passed: bool,
    /// Failed on the new set AND on the active one: the target's fault, not the update's, so it
    /// doesn't block (`passed` is then true).
    #[serde(default)]
    pub excused: bool,
    pub detail: String,
    pub took_ms: u64,
}

/// The canary's report.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Report {
    pub probes: Vec<ProbeResult>,
}

impl Report {
    pub fn passed(&self) -> bool {
        self.probes.iter().all(|p| p.passed)
    }

    pub fn failures(&self) -> Vec<&ProbeResult> {
        self.probes.iter().filter(|p| !p.passed).collect()
    }

    /// One line per probe, for the history: "ytmusic search ok 812 ms (found …) · …".
    pub fn summary(&self) -> String {
        let verdict = |p: &ProbeResult| match (p.passed, p.excused) {
            (true, false) => "ok",
            (true, true) => "excused",
            (false, _) => "FAILED",
        };
        let lines: Vec<String> =
            self.probes.iter().map(|p| format!("{} {} {} ms ({})", p.probe, verdict(p), p.took_ms, p.detail)).collect();
        lines.join(" · ")
    }
}

const RANGE_BYTES: u64 = 64 * 1024;
const SEARCH_PROBE: &str = "ytmusic search";
const RESOLVE_PROBE: &str = "youtube resolve";
const SOUNDCLOUD_PROBE: &str = "soundcloud search";
const WARNINGS_PROBE: &str = "warnings";

fn degrading<T>(a: &Answered<T>) -> Vec<String> {
    a.warnings.iter().filter(|w| classify_warning(w) == WarningClass::Degrading).cloned().collect()
}

/// Run every probe on a fresh sidecar from `launch`, then stop it.
pub async fn run(launch: Launch, probes: &Probes, http: &reqwest::Client) -> Report {
    let x = Extractor::new(launch);
    let mut report = Report::default();
    let mut warnings = Vec::new();
    let t = Instant::now();
    let (passed, detail) = counted(What::Look, search_probe(&x, probes, &mut warnings)).await;
    report.probes.push(probe(SEARCH_PROBE, passed, detail, t.elapsed()));
    let t = Instant::now();
    let (passed, detail) = counted(What::Play, resolve_probe(&x, probes, http, &mut warnings)).await;
    report.probes.push(probe(RESOLVE_PROBE, passed, detail, t.elapsed()));
    let t = Instant::now();
    let (passed, detail) = soundcloud_probe(&x, probes, &mut warnings).await;
    report.probes.push(probe(SOUNDCLOUD_PROBE, passed, detail, t.elapsed()));
    let detail = if warnings.is_empty() { "none".into() } else { warnings.join(" | ") };
    report.probes.push(probe(WARNINGS_PROBE, warnings.is_empty(), detail, Duration::ZERO));
    x.shutdown().await;
    report
}

/// A probe's verdict and what it saw.
type Verdict = (bool, String);

/// A probe of YouTube, within its budget. The updater starts none while chorus itself may not ask.
async fn counted(what: What, probe: impl Future<Output = Verdict>) -> Verdict {
    let Some(b) = budget::shared() else { return probe.await };
    if b.turn(Who::Person, what).await.is_err() {
        return (false, "not asked: YouTube refused chorus just before".into());
    }
    let (passed, detail) = probe.await;
    if !passed && budget::refuses(&detail) {
        b.told_off(what, &detail);
    }
    (passed, detail)
}

/// The known YouTube Music song is found, with its artist, album and length.
async fn search_probe(x: &Extractor, probes: &Probes, warnings: &mut Vec<String>) -> Verdict {
    let search = Search {
        provider: SidecarProvider::YtMusic,
        query: probes.search_query.clone(),
        scope: SearchScope::Songs,
        limit: 10,
    };
    let a = match x.ask(&search).await {
        Ok(a) => a,
        Err(e) => return (false, e.to_string()),
    };
    warnings.extend(degrading(&a));
    let want = |s: &str, w: &str| s.eq_ignore_ascii_case(w);
    let hit = a.value.items.iter().find(|i| {
        want(&i.title, &probes.search_title)
            && i.artists.iter().any(|ar| want(&ar.name, &probes.search_artist))
            && i.album.is_some()
            && i.duration_s.is_some_and(|d| d.abs_diff(probes.search_duration_s) <= 3)
    });
    match hit {
        Some(i) => (true, format!("found {} ({})", i.title, i.id)),
        None => (false, format!("no matching row among {}", a.value.items.len())),
    }
}

/// The known video resolves to Opus, and its first bytes download.
async fn resolve_probe(x: &Extractor, probes: &Probes, http: &reqwest::Client, warnings: &mut Vec<String>) -> Verdict {
    let id = match VideoId::parse(&probes.resolve_video) {
        Ok(id) => id,
        Err(e) => return (false, format!("canary.json: {e}")),
    };
    let a = match x.ask(&Resolve { provider: SidecarProvider::YouTube, video_id: id }).await {
        Ok(a) => a,
        Err(e) => return (false, e.to_string()),
    };
    warnings.extend(degrading(&a));
    let r = a.value;
    if r.acodec.as_deref() != Some("opus") {
        return (false, format!("no Opus format (got {:?})", r.acodec));
    }
    wait_until_available(r.available_at).await;
    ranged_get(http, &r.url, &r.http_headers).await
}

/// SoundCloud's search answers at least one playable row.
async fn soundcloud_probe(x: &Extractor, probes: &Probes, warnings: &mut Vec<String>) -> Verdict {
    let sc = Search {
        provider: SidecarProvider::SoundCloud,
        query: probes.soundcloud_query.clone(),
        scope: SearchScope::Tracks,
        limit: 5,
    };
    match x.ask(&sc).await {
        Ok(a) if !a.value.items.is_empty() => {
            warnings.extend(degrading(&a));
            (true, format!("{} playable rows", a.value.items.len()))
        }
        Ok(_) => (false, "no playable row".into()),
        Err(e) => (false, e.to_string()),
    }
}

fn probe(name: &str, passed: bool, detail: String, took: Duration) -> ProbeResult {
    let took_ms = u64::try_from(took.as_millis()).unwrap_or(u64::MAX);
    ProbeResult { probe: name.into(), passed, excused: false, detail, took_ms }
}

/// The longest the canary waits for a URL's `available_at`.
const MAX_AVAILABLE_WAIT: Duration = Duration::from_secs(15);

/// YouTube's URLs answer 403 until their `available_at` (a few seconds after the resolve).
async fn wait_until_available(at: Option<i64>) {
    let Some(at) = at else { return };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let wait = u64::try_from(at).unwrap_or(0).saturating_sub(now) + 1;
    tokio::time::sleep(Duration::from_secs(wait).min(MAX_AVAILABLE_WAIT)).await;
}

/// The resolved URL really streams: its first 64 KiB answer `206 Partial Content`.
async fn ranged_get(
    http: &reqwest::Client,
    url: &str,
    headers: &std::collections::BTreeMap<String, String>,
) -> (bool, String) {
    let mut req = http.get(url).header("Range", format!("bytes=0-{}", RANGE_BYTES - 1));
    for (k, v) in headers {
        req = req.header(k.as_str(), v.as_str());
    }
    match tokio::time::timeout(Duration::from_secs(10), req.send()).await {
        Ok(Ok(resp)) if resp.status().as_u16() == 206 => (true, "Opus, the first 64 KiB answer 206".into()),
        Ok(Ok(resp)) => (false, format!("a ranged GET answered {}", resp.status())),
        Ok(Err(e)) => (false, format!("a ranged GET failed: {e}")),
        Err(_) => (false, "a ranged GET took over 10 s".into()),
    }
}
