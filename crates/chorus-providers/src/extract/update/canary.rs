//! The canary (DISCOVERY.md §5 step 4): a second sidecar on the NEW environment, beside the live
//! one, asked a few known questions before any swap: a search and a song to play of YouTube and of
//! SoundCloud, and a song of Bandcamp, which chorusd reads itself unless its page changed.
//!
//! The running set is asked only what the new one failed or was slow at ([`Report::doubted`]): a service gets few
//! requests, and none while nothing is updated.
//!
//! The targets are data (`<data>/extract/canary.json`, else [`Probes::default`]) so a deleted
//! video is replaced without a release.

use std::path::Path;
use std::time::{Duration, Instant};

use chorus_domain::stream::{BandcampItemUrl, SoundCloudTrackId, StreamRef, VideoId, WarningClass, classify_warning};
use serde::{Deserialize, Serialize};

use crate::extract::launch::Launch;
use crate::extract::protocol::{Resolve, ResolveItem, Resolved, Search, SearchScope, SidecarProvider};
use crate::extract::{Answered, Extractor};
use crate::stream::budget::{self, Session, What, Who};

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
    /// SoundCloud's API through yt-dlp internals, which an update may change). One of the first rows
    /// must play.
    #[serde(default = "default_soundcloud_query")]
    pub soundcloud_query: String,
    /// The page of a long-lived Bandcamp song that must play.
    #[serde(default = "default_bandcamp_track")]
    pub bandcamp_track: String,
    /// A probe that takes longer is compared with the running set's.
    #[serde(default = "default_slow_ms")]
    pub slow_ms: u64,
}

fn default_soundcloud_query() -> String {
    "lofi beats".into()
}

fn default_bandcamp_track() -> String {
    "https://c418.bandcamp.com/track/sweden".into()
}

const fn default_slow_ms() -> u64 {
    6000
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
            bandcamp_track: default_bandcamp_track(),
            slow_ms: default_slow_ms(),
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
    /// Failed, but it doesn't block (`passed` is then true): the active set failed it too, so it is the
    /// target's fault and not the update's, or another service matters more ([`Report::excuse`]).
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

    /// Whether YouTube's refusal of this server is all that failed, which says nothing of the set.
    pub fn only_refused(&self) -> bool {
        !self.passed() && self.failures().iter().all(|p| budget::refuses(&p.detail))
    }

    pub fn failures(&self) -> Vec<&ProbeResult> {
        self.probes.iter().filter(|p| !p.passed).collect()
    }

    /// The probes to ask the running set too: those that failed or were slow. `None`: no need to ask.
    pub fn doubted(&self, slow_ms: u64) -> Option<Asked> {
        let doubt = |names: &[&str]| {
            self.probes.iter().any(|p| names.contains(&p.probe.as_str()) && (!p.passed || p.took_ms > slow_ms))
        };
        // Which question brought a warning isn't known.
        let all = doubt(&[WARNINGS_PROBE]);
        let asked = Asked {
            search: all || doubt(&[SEARCH_PROBE]),
            resolve: all || doubt(&[RESOLVE_PROBE]),
            soundcloud: all || doubt(&[SOUNDCLOUD_PROBE, SOUNDCLOUD_PLAY_PROBE]),
            bandcamp: all || doubt(&[BANDCAMP_PROBE]),
        };
        (asked != Asked::default()).then_some(asked)
    }

    /// Leave out of the verdict what isn't the new set's fault: a probe the running set fails too, and, while the
    /// extractor is `broken` (YouTube doesn't play for anybody), whatever isn't YouTube's.
    pub fn excuse(&mut self, before: &Self, broken: bool) {
        for p in self.probes.iter_mut().filter(|p| !p.passed) {
            let elsewhere = [SOUNDCLOUD_PROBE, SOUNDCLOUD_PLAY_PROBE, BANDCAMP_PROBE].contains(&p.probe.as_str());
            let too = before.probes.iter().any(|b| b.probe == p.probe && !b.passed);
            if too || (broken && elsewhere) {
                p.passed = true;
                p.excused = true;
            }
        }
    }

    /// The probes that passed, but slowly, and took more than twice as long as in `before`, where they passed too.
    pub fn slower(&self, before: &Self, slow_ms: u64) -> Vec<String> {
        let than = |p: &ProbeResult| {
            let was = before.probes.iter().find(|b| b.probe == p.probe && b.passed)?.took_ms;
            (p.passed && !p.excused && p.took_ms > slow_ms && p.took_ms > was.saturating_mul(2)).then_some(was)
        };
        let told = |p: &ProbeResult| than(p).map(|was| format!("{}: {} ms, {was} ms before", p.probe, p.took_ms));
        self.probes.iter().filter_map(told).collect()
    }

    /// Take the faster time of each probe that `again` passed too, and fail those that stay slower than `before`.
    pub fn judge_speed(&mut self, again: &Self, before: &Self, slow_ms: u64) {
        for p in &mut self.probes {
            if let Some(a) = again.probes.iter().find(|a| a.probe == p.probe && a.passed) {
                p.took_ms = p.took_ms.min(a.took_ms);
            }
        }
        let slower = self.slower(before, slow_ms);
        for p in &mut self.probes {
            if let Some(why) = slower.iter().find(|s| s.starts_with(&format!("{}:", p.probe))) {
                p.passed = false;
                p.detail = format!("much slower than the running set ({why})");
            }
        }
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
const SOUNDCLOUD_PLAY_PROBE: &str = "soundcloud resolve";
const BANDCAMP_PROBE: &str = "bandcamp resolve";
const WARNINGS_PROBE: &str = "warnings";

fn degrading<T>(a: &Answered<T>) -> Vec<String> {
    a.warnings.iter().filter(|w| classify_warning(w) == WarningClass::Degrading).cloned().collect()
}

/// Which questions are asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(clippy::struct_excessive_bools, reason = "one for each question")]
pub struct Asked {
    search: bool,
    resolve: bool,
    soundcloud: bool,
    bandcamp: bool,
}

impl Asked {
    pub const ALL: Self = Self { search: true, resolve: true, soundcloud: true, bandcamp: true };
}

/// Ask a fresh sidecar from `launch`, then stop it.
pub async fn run(launch: Launch, probes: &Probes, http: &reqwest::Client, asked: Asked) -> Report {
    let x = Extractor::new(launch);
    let mut report = Report::default();
    let mut warnings = Vec::new();
    let mut add = |name: &str, v: Verdict| report.probes.push(probe(name, v));
    if asked.search {
        add(SEARCH_PROBE, counted(What::Look, search_probe(&x, probes, &mut warnings)).await);
    }
    if asked.resolve {
        add(RESOLVE_PROBE, counted(What::Play, resolve_probe(&x, probes, http, &mut warnings)).await);
    }
    if asked.soundcloud {
        let (found, rows) = soundcloud_probe(&x, probes, &mut warnings).await;
        let any = found.passed;
        add(SOUNDCLOUD_PROBE, found);
        if any {
            add(SOUNDCLOUD_PLAY_PROBE, first_that_plays(&x, &rows, http, &mut warnings).await);
        }
    }
    if asked.bandcamp {
        let v = match BandcampItemUrl::parse(&probes.bandcamp_track) {
            Ok(page) => item_probe(&x, &StreamRef::Bandcamp(page), http, &mut warnings).await,
            Err(e) => Verdict::new(false, format!("canary.json: {e}"), Duration::ZERO),
        };
        add(BANDCAMP_PROBE, v);
    }
    let detail = if warnings.is_empty() { "none".into() } else { warnings.join(" | ") };
    add(WARNINGS_PROBE, Verdict::new(warnings.is_empty(), detail, Duration::ZERO));
    x.shutdown().await;
    report
}

/// Whether a probe passed, what it saw, and how long the extractor and the service took, without the waits chorus
/// adds itself.
struct Verdict {
    passed: bool,
    detail: String,
    took: Duration,
}

impl Verdict {
    const fn new(passed: bool, detail: String, took: Duration) -> Self {
        Self { passed, detail, took }
    }
}

/// A probe of YouTube, within its budget. The updater starts none while chorus itself may not ask.
async fn counted(what: What, probe: impl Future<Output = Verdict>) -> Verdict {
    let Some(b) = budget::shared() else { return probe.await };
    if b.turn(Who::Person, what, Session::Stranger).await.is_err() {
        return Verdict::new(false, "not asked: YouTube refused chorus just before".into(), Duration::ZERO);
    }
    let v = probe.await;
    if !v.passed && budget::refuses(&v.detail) {
        b.told_off(what, Session::Stranger, &v.detail);
    }
    v
}

/// The known YouTube Music song is found, with its artist, album and length.
async fn search_probe(x: &Extractor, probes: &Probes, warnings: &mut Vec<String>) -> Verdict {
    let search = Search {
        provider: SidecarProvider::YtMusic,
        query: probes.search_query.clone(),
        scope: SearchScope::Songs,
        limit: 10,
    };
    let t = Instant::now();
    let a = x.ask(&search).await;
    let took = t.elapsed();
    let a = match a {
        Ok(a) => a,
        Err(e) => return Verdict::new(false, e.to_string(), took),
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
        Some(i) => Verdict::new(true, format!("found {} ({})", i.title, i.id), took),
        None => Verdict::new(false, format!("no matching row among {}", a.value.items.len()), took),
    }
}

/// The known video resolves to Opus, and its first bytes download.
async fn resolve_probe(x: &Extractor, probes: &Probes, http: &reqwest::Client, warnings: &mut Vec<String>) -> Verdict {
    let id = match VideoId::parse(&probes.resolve_video) {
        Ok(id) => id,
        Err(e) => return Verdict::new(false, format!("canary.json: {e}"), Duration::ZERO),
    };
    let t = Instant::now();
    let a = x.ask(&Resolve { provider: SidecarProvider::YouTube, video_id: id, cookies: false }).await;
    let took = t.elapsed();
    match a {
        Ok(a) => {
            warnings.extend(degrading(&a));
            if a.value.acodec.as_deref() != Some("opus") {
                return Verdict::new(false, format!("no Opus format (got {:?})", a.value.acodec), took);
            }
            plays(http, a.value, took).await
        }
        Err(e) => Verdict::new(false, e.to_string(), took),
    }
}

/// SoundCloud's search answers at least one playable row; and those rows.
async fn soundcloud_probe(x: &Extractor, probes: &Probes, warnings: &mut Vec<String>) -> (Verdict, Vec<StreamRef>) {
    let sc = Search {
        provider: SidecarProvider::SoundCloud,
        query: probes.soundcloud_query.clone(),
        scope: SearchScope::Tracks,
        limit: 5,
    };
    let t = Instant::now();
    let a = x.ask(&sc).await;
    let took = t.elapsed();
    match a {
        Ok(a) => {
            warnings.extend(degrading(&a));
            let ids = a.value.items.iter().filter_map(|i| SoundCloudTrackId::parse(&i.id).ok());
            let rows: Vec<StreamRef> = ids.map(StreamRef::SoundCloud).collect();
            let detail =
                if rows.is_empty() { "no playable row".into() } else { format!("{} playable rows", rows.len()) };
            (Verdict::new(!rows.is_empty(), detail, took), rows)
        }
        Err(e) => (Verdict::new(false, e.to_string(), took), Vec::new()),
    }
}

/// One of the first two rows plays: a single one may be closed to this country or for subscribers.
async fn first_that_plays(
    x: &Extractor,
    rows: &[StreamRef],
    http: &reqwest::Client,
    warnings: &mut Vec<String>,
) -> Verdict {
    let mut last = Verdict::new(false, "no row".into(), Duration::ZERO);
    for row in rows.iter().take(2) {
        last = item_probe(x, row, http, warnings).await;
        if last.passed {
            break;
        }
    }
    last
}

/// A song of SoundCloud or Bandcamp resolves through yt-dlp, and its first bytes download.
async fn item_probe(x: &Extractor, song: &StreamRef, http: &reqwest::Client, warnings: &mut Vec<String>) -> Verdict {
    let Some(ask) = ResolveItem::of(song) else {
        return Verdict::new(false, "not a song of these services".into(), Duration::ZERO);
    };
    let t = Instant::now();
    let a = x.ask(&ask).await;
    let took = t.elapsed();
    match a {
        Ok(a) => {
            warnings.extend(degrading(&a));
            plays(http, a.value, took).await
        }
        Err(e) => Verdict::new(false, e.to_string(), took),
    }
}

/// What was resolved in `took` really streams.
async fn plays(http: &reqwest::Client, r: Resolved, took: Duration) -> Verdict {
    wait_until_available(r.available_at).await;
    // The list of a song's pieces is no file one can read a part of.
    let pieces = r.protocol.as_deref().is_some_and(|p| p.contains("m3u8"));
    let t = Instant::now();
    let (passed, said) = first_bytes(http, &r, pieces).await;
    let detail = if passed { format!("{}, {said}", r.acodec.as_deref().unwrap_or("sound")) } else { said };
    Verdict::new(passed, detail, took + t.elapsed())
}

fn probe(name: &str, v: Verdict) -> ProbeResult {
    let took_ms = u64::try_from(v.took.as_millis()).unwrap_or(u64::MAX);
    ProbeResult { probe: name.into(), passed: v.passed, excused: false, detail: v.detail, took_ms }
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

/// A file's first 64 KiB answer `206 Partial Content`; a list of pieces is one.
async fn first_bytes(http: &reqwest::Client, r: &Resolved, pieces: bool) -> (bool, String) {
    let mut req = http.get(&r.url).timeout(Duration::from_secs(10));
    if !pieces {
        req = req.header("Range", format!("bytes=0-{}", RANGE_BYTES - 1));
    }
    for (k, v) in &r.http_headers {
        req = req.header(k.as_str(), v.as_str());
    }
    let resp = match req.send().await {
        Ok(resp) => resp,
        Err(e) => return (false, format!("its first bytes didn't come: {e}")),
    };
    let status = resp.status();
    if !pieces {
        return match status.as_u16() {
            206 => (true, "the first 64 KiB answer 206".into()),
            _ => (false, format!("a ranged GET answered {status}")),
        };
    }
    match resp.text().await {
        Ok(list) if status.is_success() && list.starts_with("#EXTM3U") => (true, "its list of pieces answers".into()),
        Ok(_) => (false, format!("no list of pieces ({status})")),
        Err(e) => (false, format!("no list of pieces: {e}")),
    }
}
