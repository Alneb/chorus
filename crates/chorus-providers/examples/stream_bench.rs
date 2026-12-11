//! The stream providers' speed, measured against the real services (research/19-stream-speed.md).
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

// A hand-run tool: a bad argument or a broken service stops it with its message.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::many_single_char_names, clippy::too_many_lines)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chorus_domain::stream::{StreamRef, VideoId};
use chorus_providers::extract::Extractor;
use chorus_providers::extract::launch::{Launch, Sandbox};
use chorus_providers::extract::protocol::{self as p, SearchScope, SidecarProvider};
use chorus_providers::stream::guard::Guarded;
use chorus_providers::stream::innertube::{DEFAULT_BASE, Innertube};
use chorus_providers::stream::ytmusic::YtMusic;
use chorus_providers::stream::{Kinds, SearchQuery, StreamProvider};

struct Args {
    env: PathBuf,
    source: PathBuf,
    queries: Vec<String>,
    ids: Vec<String>,
    fresh_cache: bool,
    pause: Duration,
    json: bool,
}

fn args() -> Args {
    let mut a = std::env::args().skip(1);
    let mut out = Args {
        env: "extract/.venv".into(),
        source: "extract/src".into(),
        queries: Vec::new(),
        ids: Vec::new(),
        fresh_cache: false,
        pause: Duration::from_millis(600),
        json: false,
    };
    let lines = |p: String| -> Vec<String> {
        std::fs::read_to_string(&p)
            .unwrap_or_else(|e| panic!("{p}: {e}"))
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect()
    };
    while let Some(k) = a.next() {
        match k.as_str() {
            "--env" => out.env = a.next().expect("--env DIR").into(),
            "--source" => out.source = a.next().expect("--source DIR").into(),
            "--queries" => out.queries = lines(a.next().expect("--queries FILE")),
            "--ids" => out.ids = lines(a.next().expect("--ids FILE")),
            "--fresh-cache" => out.fresh_cache = true,
            "--json" => out.json = true,
            "--pause-ms" => out.pause = Duration::from_millis(a.next().expect("ms").parse().expect("a number")),
            other => panic!("unknown argument {other}"),
        }
    }
    out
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

    fn pct(&self, q: f64) -> Option<u128> {
        let mut v = self.ms.clone();
        v.sort_unstable();
        // Nearest rank: the smallest sample with at least q of them at or below it.
        let n = v.len();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
        let rank = ((q * n as f64).ceil() as usize).clamp(1, n.max(1));
        v.get(rank - 1).copied()
    }

    fn row(&self) -> String {
        let f = |x: Option<u128>| x.map_or_else(|| "-".to_owned(), |v| v.to_string());
        format!(
            "| {} | {} | {} | {} | {} |",
            self.name,
            self.ms.len(),
            f(self.pct(0.5)),
            f(self.pct(0.95)),
            self.errors
        )
    }
}

fn launch(a: &Args, cache: &std::path::Path) -> Launch {
    let env = std::fs::canonicalize(&a.env).expect("the extractor environment");
    let source = std::fs::canonicalize(&a.source).expect("the extractor source");
    Launch::for_env(&env, &source, cache, Sandbox::detect())
}

fn songs(q: &str) -> p::Search {
    p::Search { provider: SidecarProvider::YtMusic, query: q.to_owned(), scope: SearchScope::Songs, limit: 10 }
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let a = args();
    let dir = tempfile::tempdir().expect("a temporary folder");
    let cache = if a.fresh_cache { dir.path().join("cache") } else { std::env::temp_dir().join("chorus-bench-cache") };
    let mut all: Vec<Samples> = Vec::new();

    // Cold: a new process answers its first search, then its first resolve.
    let x = Extractor::new(launch(&a, &cache));
    let mut cold_search = Samples::new("cold: first search (spawn + imports + handshake)");
    let t = Instant::now();
    let r = x.ask(&songs(a.queries.first().expect("a query"))).await;
    cold_search.add(t, &r);
    all.push(cold_search);
    let mut cold_resolve = Samples::new("cold: first resolve");
    if let Some(id) = a.ids.first() {
        let video_id = VideoId::parse(id).expect("a video id");
        let t = Instant::now();
        let r = x.ask(&p::Resolve { provider: SidecarProvider::YtMusic, video_id }).await;
        cold_resolve.add(t, &r);
    }
    all.push(cold_resolve);

    // Warm search: sidecar, then native.
    let native = Innertube::new(DEFAULT_BASE).expect("the native client");
    // As the server does at start: DNS and TLS before the first search.
    let t = Instant::now();
    let w = native.warm().await;
    let mut cold_native = Samples::new("cold: native client's first connection");
    cold_native.add(t, &w);
    all.push(cold_native);
    let mut side = Samples::new("warm search, songs page: sidecar");
    let mut nat = Samples::new("warm search, songs page: native");
    for q in &a.queries {
        let t = Instant::now();
        let r = x.ask(&songs(q)).await;
        side.add(t, &r);
        tokio::time::sleep(a.pause).await;
        let t = Instant::now();
        let r = native.search(q, SearchScope::Songs, 10).await;
        nat.add(t, &r);
        tokio::time::sleep(a.pause).await;
    }
    all.push(side);
    all.push(nat);

    // Burst: 8 full searches (three pages each) at once.
    let burst = |ytm: Arc<YtMusic>, name: &'static str| {
        let qs: Vec<String> = a.queries.iter().take(8).cloned().collect();
        async move {
            let mut s = Samples::new(name);
            let jobs: Vec<_> = qs
                .into_iter()
                .map(|q| {
                    let ytm = ytm.clone();
                    tokio::spawn(async move {
                        let sq = SearchQuery::new(&q, 10).expect("a query");
                        let t = Instant::now();
                        let r = ytm.search(&sq, Kinds::ALL).await;
                        (t, r.map(|_| ()))
                    })
                })
                .collect();
            for j in jobs {
                let (t, r) = j.await.expect("the task");
                s.add(t, &r);
            }
            s
        }
    };
    all.push(burst(Arc::new(YtMusic::new(x.clone())), "burst of 8 searches (3 pages): sidecar").await);
    tokio::time::sleep(Duration::from_secs(5)).await;
    all.push(
        burst(Arc::new(YtMusic::with_native(x.clone(), native.clone())), "burst of 8 searches (3 pages): native").await,
    );

    // Warm resolves, then the same ids again through the URL cache.
    let guarded = Guarded::new(YtMusic::new(x.clone()));
    let mut warm = Samples::new("warm resolve: sidecar (yt-dlp)");
    for id in a.ids.iter().skip(1) {
        let r = StreamRef::YtMusic(VideoId::parse(id).expect("a video id"));
        let t = Instant::now();
        let out = guarded.resolve(&r).await;
        warm.add(t, &out);
        tokio::time::sleep(a.pause).await;
    }
    all.push(warm);
    let mut again = Samples::new("resolve again: URL cache");
    for id in a.ids.iter().skip(1) {
        let r = StreamRef::YtMusic(VideoId::parse(id).expect("a video id"));
        let t = Instant::now();
        let out = guarded.resolve(&r).await;
        again.add(t, &out);
    }
    all.push(again);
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
}
