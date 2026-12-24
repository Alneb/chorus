//! Capture YouTube Music's answers for a search-quality sample
//! (DISCOVERY.md §10). A tool run by hand: it talks to YouTube.
//!
//! ```text
//! cargo run --release -p chorus-providers --example search_capture -- SAMPLE.jsonl OUT_DIR \
//!     [--pause-ms 600] [--sidecar N --env extract/.venv --source extract/src]
//! ```
//!
//! `SAMPLE.jsonl` has one song per line (`{"n", "artist", "title", …}`). For each, the songs page
//! of "<artist> <title>" is asked through the native client and written to `OUT_DIR/<n>.json`
//! (the parsed rows, every row the page has). With `--sidecar N`, the first N songs are also
//! asked through the sidecar (`OUT_DIR/<n>.sidecar.json`) to check the native parser against
//! ytmusicapi. With `--videos N,N,…`, those songs' videos pages are captured too
//! (`OUT_DIR/<n>.videos.json`: the fallback when the songs page has no sure row). A song whose
//! capture exists is skipped, so an interrupted run resumes. Requests are paced at `--pause-ms`
//! (default 600: under 2 a second).
//!
//! The sample is the owner's listening history: keep it and the captures outside the repository.

#[path = "common/args.rs"]
mod args;
#[path = "common/launch.rs"]
mod launch;

use std::path::{Path, PathBuf};
use std::time::Duration;

use args::{Res, value};
use chorus_providers::extract::Extractor;
use chorus_providers::extract::protocol::{self as p, SearchScope, SidecarProvider};
use chorus_providers::stream::SearchQuery;
use chorus_providers::stream::innertube::{DEFAULT_BASE, Innertube};

/// Rows asked per page: a whole page (YouTube Music sends 20).
const ROWS: u8 = 20;

struct Args {
    sample: PathBuf,
    out: PathBuf,
    /// Also capture the videos page of these songs (`<n>.videos.json`).
    videos: Vec<u64>,
    pause: Duration,
    sidecar_n: u64,
    env: PathBuf,
    source: PathBuf,
}

fn args() -> Res<Args> {
    let mut it = std::env::args().skip(1);
    let mut a = Args {
        sample: value(&mut it, "SAMPLE.jsonl")?.into(),
        out: value(&mut it, "OUT_DIR")?.into(),
        videos: Vec::new(),
        pause: Duration::from_millis(600),
        sidecar_n: 0,
        env: "extract/.venv".into(),
        source: "extract/src".into(),
    };
    while let Some(k) = it.next() {
        match k.as_str() {
            "--pause-ms" => a.pause = Duration::from_millis(value(&mut it, "--pause-ms MS")?.parse()?),
            "--sidecar" => a.sidecar_n = value(&mut it, "--sidecar N")?.parse()?,
            "--env" => a.env = value(&mut it, "--env DIR")?.into(),
            "--source" => a.source = value(&mut it, "--source DIR")?.into(),
            "--videos" => {
                a.videos = value(&mut it, "--videos N,N,…")?
                    .split(',')
                    .filter(|n| !n.is_empty())
                    .map(str::parse)
                    .collect::<Result<_, _>>()?;
            }
            other => return Err(format!("unknown argument {other}").into()),
        }
    }
    Ok(a)
}

/// The run's counters.
#[derive(Default)]
struct Count {
    asked: usize,
    failed: usize,
}

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Res {
    let a = args()?;
    std::fs::create_dir_all(&a.out)?;
    let native = Innertube::new(DEFAULT_BASE)?;
    let x = if a.sidecar_n > 0 {
        Some(Extractor::new(launch::launch(&a.env, &a.source, &std::env::temp_dir().join("chorus-capture-cache"))?))
    } else {
        None
    };
    let mut count = Count::default();
    for line in std::fs::read_to_string(&a.sample)?.lines().filter(|l| !l.trim().is_empty()) {
        let song: serde_json::Value = serde_json::from_str(line)?;
        let n = song["n"].as_u64().ok_or("a song without its number n")?;
        let query = format!("{} {}", song["artist"].as_str().unwrap_or(""), song["title"].as_str().unwrap_or(""));
        capture_page(&native, &a, &mut count, &a.out.join(format!("{n}.json")), &query, SearchScope::Songs).await?;
        if a.videos.contains(&n) {
            let path = a.out.join(format!("{n}.videos.json"));
            capture_page(&native, &a, &mut count, &path, &query, SearchScope::Videos).await?;
        }
        let side = a.out.join(format!("{n}.sidecar.json"));
        if let Some(x) = x.as_ref().filter(|_| n < a.sidecar_n && !side.exists()) {
            let req = p::Search { provider: SidecarProvider::YtMusic, query, scope: SearchScope::Songs, limit: ROWS };
            match x.ask(&req).await {
                Ok(answer) => write(&side, &serde_json::to_value(&answer.value.items)?)?,
                Err(e) => eprintln!("{n}: sidecar failed: {e}"),
            }
            tokio::time::sleep(a.pause).await;
        }
        if count.asked > 0 && count.asked.is_multiple_of(50) {
            eprintln!("… {} asked, {} failed", count.asked, count.failed);
        }
    }
    if let Some(x) = x {
        x.shutdown().await;
    }
    eprintln!("done: {} asked, {} failed", count.asked, count.failed);
    Ok(())
}

/// One native page into `path`, unless it was captured already; then the pause.
async fn capture_page(
    native: &Innertube,
    a: &Args,
    count: &mut Count,
    path: &Path,
    query: &str,
    scope: SearchScope,
) -> Res {
    if path.exists() {
        return Ok(());
    }
    count.asked += 1;
    let q = SearchQuery::new(query, ROWS).ok_or("an empty query")?;
    match native.search(&q, scope).await {
        Ok(items) => write(path, &serde_json::to_value(&items)?)?,
        Err(e) => {
            count.failed += 1;
            eprintln!("{}: native {scope:?} failed: {e}", path.display());
        }
    }
    tokio::time::sleep(a.pause).await;
    Ok(())
}

fn write(path: &Path, v: &serde_json::Value) -> Res {
    std::fs::write(path, serde_json::to_vec(v)?)?;
    Ok(())
}
