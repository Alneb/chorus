//! Capture YouTube Music's answers for a search-quality sample (research/19-stream-speed.md §5,
//! DISCOVERY.md §10). A tool run by hand: it talks to YouTube.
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
//! (`OUT_DIR/<n>.videos.json`: the fallback when the songs page has no sure row). A song whose capture exists is skipped, so an interrupted run resumes. Requests
//! are paced at `--pause-ms` (default 600: under 2 a second).
//!
//! The sample is the owner's listening history: keep it and the captures outside the repository.

// A hand-run tool: a bad argument or a broken service stops it with its message.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::many_single_char_names, clippy::too_many_lines)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use chorus_providers::extract::Extractor;
use chorus_providers::extract::launch::{Launch, Sandbox};
use chorus_providers::extract::protocol::{self as p, SearchScope, SidecarProvider};
use chorus_providers::stream::innertube::{DEFAULT_BASE, Innertube};

/// Rows asked per page: a whole page (YouTube Music sends 20).
const ROWS: u8 = 20;

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let sample = PathBuf::from(args.next().expect("SAMPLE.jsonl"));
    let out = PathBuf::from(args.next().expect("OUT_DIR"));
    // `--videos N,N,…`: also capture the videos page of these songs (`<n>.videos.json`).
    let mut videos: Vec<u64> = Vec::new();
    let (mut pause, mut sidecar_n, mut env, mut source) =
        (Duration::from_millis(600), 0usize, PathBuf::from("extract/.venv"), PathBuf::from("extract/src"));
    while let Some(k) = args.next() {
        match k.as_str() {
            "--pause-ms" => pause = Duration::from_millis(args.next().expect("ms").parse().expect("a number")),
            "--sidecar" => sidecar_n = args.next().expect("N").parse().expect("a number"),
            "--env" => env = args.next().expect("DIR").into(),
            "--source" => source = args.next().expect("DIR").into(),
            "--videos" => {
                videos = args
                    .next()
                    .expect("N,N,…")
                    .split(',')
                    .filter(|n| !n.is_empty())
                    .map(|n| n.parse().expect("a number"))
                    .collect();
            }
            other => panic!("unknown argument {other}"),
        }
    }
    std::fs::create_dir_all(&out).expect("the output folder");
    let native = Innertube::new(DEFAULT_BASE).expect("the native client");
    let x = (sidecar_n > 0).then(|| {
        let env = std::fs::canonicalize(env).expect("the environment");
        let source = std::fs::canonicalize(source).expect("the source");
        Extractor::new(Launch::for_env(
            &env,
            &source,
            &std::env::temp_dir().join("chorus-capture-cache"),
            Sandbox::detect(),
        ))
    });
    let lines = std::fs::read_to_string(&sample).expect("the sample");
    let (mut asked, mut failed) = (0usize, 0usize);
    for line in lines.lines().filter(|l| !l.trim().is_empty()) {
        let song: serde_json::Value = serde_json::from_str(line).expect("a JSON line");
        let n = song["n"].as_u64().expect("n");
        let query = format!("{} {}", song["artist"].as_str().unwrap_or(""), song["title"].as_str().unwrap_or(""));
        let path = out.join(format!("{n}.json"));
        if !path.exists() {
            asked += 1;
            match native.search(&query, SearchScope::Songs, ROWS).await {
                Ok(items) => write(&path, &serde_json::to_value(&items).expect("rows")),
                Err(e) => {
                    failed += 1;
                    eprintln!("{n}: native failed: {e}");
                }
            }
            tokio::time::sleep(pause).await;
        }
        let vpath = out.join(format!("{n}.videos.json"));
        if videos.contains(&n) && !vpath.exists() {
            asked += 1;
            match native.search(&query, SearchScope::Videos, ROWS).await {
                Ok(items) => write(&vpath, &serde_json::to_value(&items).expect("rows")),
                Err(e) => {
                    failed += 1;
                    eprintln!("{n}: native videos failed: {e}");
                }
            }
            tokio::time::sleep(pause).await;
        }
        let side = out.join(format!("{n}.sidecar.json"));
        if let Some(x) = x.as_ref().filter(|_| usize::try_from(n).is_ok_and(|n| n < sidecar_n) && !side.exists()) {
            let req = p::Search { provider: SidecarProvider::YtMusic, query, scope: SearchScope::Songs, limit: ROWS };
            match x.ask(&req).await {
                Ok(a) => write(&side, &serde_json::to_value(&a.value.items).expect("rows")),
                Err(e) => eprintln!("{n}: sidecar failed: {e}"),
            }
            tokio::time::sleep(pause).await;
        }
        if asked > 0 && asked.is_multiple_of(50) {
            eprintln!("… {asked} asked, {failed} failed");
        }
    }
    if let Some(x) = x {
        x.shutdown().await;
    }
    eprintln!("done: {asked} asked, {failed} failed");
}

fn write(path: &Path, v: &serde_json::Value) {
    std::fs::write(path, serde_json::to_vec(v).expect("JSON")).expect("the capture");
}
