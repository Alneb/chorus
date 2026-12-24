//! The stream providers' speed, measured against the real services.
//! It talks to YouTube, so it is a tool run by hand, never a test:
//!
//! ```text
//! cargo run --release -p chorus-providers --example stream_bench -- \
//!     --env extract/.venv --source extract/src --queries q.txt --ids ids.txt [--fresh-cache] [--pause-ms 600]
//! ```
//!
//! `q.txt` has one search per line, `ids.txt` one YouTube video id per line. It reports, each as
//! p50/p95 (and every sample in `--json`):
//! * **cold**: a new sidecar's first search (process start, Python imports, the handshake) and its
//!   first resolve (with `--fresh-cache`, yt-dlp's player cache empty too);
//! * **warm search**: one songs page through the sidecar, and through the native client;
//! * **burst**: 8 searches at once (three pages each, as `YtMusic::search` asks), sidecar vs
//!   native: the sidecar's four workers queue them;
//! * **warm resolve** through the sidecar, and a second resolve of the same ids through
//!   `Guarded` (the URL cache).
//!
//! Requests are paced (`--pause-ms`, default 600) to stay under 2 requests a second.

#[path = "common/args.rs"]
mod args;
#[path = "common/launch.rs"]
mod launch;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use args::{Res, value};
use chorus_domain::stream::{StreamRef, VideoId};
use chorus_providers::extract::Extractor;
use chorus_providers::extract::protocol::{self as p, SearchScope, SidecarProvider};
use chorus_providers::stream::guard::Guarded;
use chorus_providers::stream::innertube::{DEFAULT_BASE, Innertube};
use chorus_providers::stream::ytmusic::YtMusic;
use chorus_providers::stream::{Kinds, SearchQuery, StreamProvider};

struct Args {
    env: PathBuf,
    source: PathBuf,
    queries: Vec<String>,
    ids: Vec<VideoId>,
    fresh_cache: bool,
    pause: Duration,
    json: bool,
}

/// The non-empty lines of a file.
fn lines(path: &str) -> Res<Vec<String>> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    Ok(text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect())
}

fn args() -> Res<Args> {
    let mut it = std::env::args().skip(1);
    let mut out = Args {
        env: "extract/.venv".into(),
        source: "extract/src".into(),
        queries: Vec::new(),
        ids: Vec::new(),
        fresh_cache: false,
        pause: Duration::from_millis(600),
        json: false,
    };
    while let Some(k) = it.next() {
        match k.as_str() {
            "--env" => out.env = value(&mut it, "--env DIR")?.into(),
            "--source" => out.source = value(&mut it, "--source DIR")?.into(),
            "--queries" => out.queries = lines(&value(&mut it, "--queries FILE")?)?,
            "--ids" => {
                out.ids = lines(&value(&mut it, "--ids FILE")?)?
                    .iter()
                    .map(|id| VideoId::parse(id))
                    .collect::<Result<_, _>>()?;
            }
            "--fresh-cache" => out.fresh_cache = true,
            "--json" => out.json = true,
            "--pause-ms" => out.pause = Duration::from_millis(value(&mut it, "--pause-ms MS")?.parse()?),
            other => return Err(format!("unknown argument {other}").into()),
        }
    }
    if out.queries.is_empty() {
        return Err("--queries FILE: at least one query".into());
    }
    Ok(out)
}

/// Samples in milliseconds and their percentiles.
#[derive(Default)]
struct Samples {
    name: &'static str,
    ms: Vec<u128>,
    errors: usize,
}

impl Samples {
    const fn new(name: &'static str) -> Self {
        Self { name, ms: Vec::new(), errors: 0 }
    }

    fn add<T, E: std::fmt::Display>(&mut self, t: Instant, r: &Result<T, E>) {
        match r {
            Ok(_) => self.ms.push(t.elapsed().as_millis()),
            Err(e) => {
                self.errors += 1;
                eprintln!("  {}: error after {} ms: {e}", self.name, t.elapsed().as_millis());
            }
        }
    }

    /// Nearest rank: the smallest sample with at least `percent` % of them at or below it.
    fn pct(&self, percent: usize) -> Option<u128> {
        let mut v = self.ms.clone();
        v.sort_unstable();
        let rank = (percent * v.len()).div_ceil(100).clamp(1, v.len().max(1));
        v.get(rank - 1).copied()
    }

    fn row(&self) -> String {
        let f = |x: Option<u128>| x.map_or_else(|| "-".to_owned(), |v| v.to_string());
        format!("| {} | {} | {} | {} | {} |", self.name, self.ms.len(), f(self.pct(50)), f(self.pct(95)), self.errors)
    }
}

fn songs(q: &str) -> p::Search {
    p::Search { provider: SidecarProvider::YtMusic, query: q.to_owned(), scope: SearchScope::Songs, limit: 10 }
}

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Res {
    let a = args()?;
    let dir = tempfile::tempdir()?;
    let cache = if a.fresh_cache { dir.path().join("cache") } else { std::env::temp_dir().join("chorus-bench-cache") };
    let x = Extractor::new(launch::launch(&a.env, &a.source, &cache)?);
    let native = Innertube::new(DEFAULT_BASE)?;
    let mut all = cold(&a, &x, &native).await;
    all.extend(warm_search(&a, &x, &native).await);
    all.push(burst(&a, Arc::new(YtMusic::new(x.clone())), "burst of 8 searches (3 pages): sidecar").await);
    tokio::time::sleep(Duration::from_secs(5)).await;
    let both = Arc::new(YtMusic::with_native(x.clone(), native.clone()));
    all.push(burst(&a, both, "burst of 8 searches (3 pages): native").await);
    all.extend(resolves(&a, &x).await);
    x.shutdown().await;

    println!("| measure | n | p50 ms | p95 ms | errors |\n|---|---:|---:|---:|---:|");
    for s in &all {
        println!("{}", s.row());
    }
    if a.json {
        for s in &all {
            println!("{{\"measure\":{:?},\"ms\":{:?},\"errors\":{}}}", s.name, s.ms, s.errors);
        }
    }
    Ok(())
}

/// A new process answers its first search, then its first resolve; the native client's first
/// connection (DNS and TLS, as the server does at start).
async fn cold(a: &Args, x: &Extractor, native: &Innertube) -> Vec<Samples> {
    let mut search = Samples::new("cold: first search (spawn + imports + handshake)");
    let started = Instant::now();
    let answer = x.ask(&songs(&a.queries[0])).await;
    search.add(started, &answer);
    let mut resolve = Samples::new("cold: first resolve");
    if let Some(video_id) = a.ids.first() {
        let started = Instant::now();
        let answer =
            x.ask(&p::Resolve { provider: SidecarProvider::YtMusic, video_id: video_id.clone(), cookies: false }).await;
        resolve.add(started, &answer);
    }
    let mut first = Samples::new("cold: native client's first connection");
    let started = Instant::now();
    let warmed = native.warm().await;
    first.add(started, &warmed);
    vec![search, resolve, first]
}

/// One songs page per query: through the sidecar, then through the native client.
async fn warm_search(a: &Args, x: &Extractor, native: &Innertube) -> [Samples; 2] {
    let mut side = Samples::new("warm search, songs page: sidecar");
    let mut nat = Samples::new("warm search, songs page: native");
    for q in &a.queries {
        let t = Instant::now();
        let r = x.ask(&songs(q)).await;
        side.add(t, &r);
        tokio::time::sleep(a.pause).await;
        let t = Instant::now();
        if let Some(q) = SearchQuery::new(q, 10) {
            nat.add(t, &native.search(&q, SearchScope::Songs).await);
        }
        tokio::time::sleep(a.pause).await;
    }
    [side, nat]
}

/// 8 full searches (three pages each) at once.
async fn burst(a: &Args, ytm: Arc<YtMusic>, name: &'static str) -> Samples {
    let mut s = Samples::new(name);
    let jobs: Vec<_> = a
        .queries
        .iter()
        .take(8)
        .filter_map(|q| SearchQuery::new(q, 10))
        .map(|sq| {
            let ytm = ytm.clone();
            tokio::spawn(async move {
                let t = Instant::now();
                let r = ytm.search(&sq, Kinds::ALL).await;
                (t, r.map(drop))
            })
        })
        .collect();
    for j in jobs {
        match j.await {
            Ok((t, r)) => s.add(t, &r),
            Err(e) => s.add(Instant::now(), &Err::<(), _>(e)),
        }
    }
    s
}

/// Warm resolves through `Guarded`, then the same ids again (its URL cache).
async fn resolves(a: &Args, x: &Extractor) -> [Samples; 2] {
    let guarded = Guarded::new(YtMusic::new(x.clone()));
    let mut warm = Samples::new("warm resolve: sidecar (yt-dlp)");
    let mut again = Samples::new("resolve again: URL cache");
    let refs: Vec<StreamRef> = a.ids.iter().skip(1).cloned().map(StreamRef::YtMusic).collect();
    for (pass, samples) in [(0, &mut warm), (1, &mut again)] {
        for r in &refs {
            let t = Instant::now();
            let out = guarded.resolve(r).await;
            samples.add(t, &out);
            if pass == 0 {
                tokio::time::sleep(a.pause).await;
            }
        }
    }
    [warm, again]
}
