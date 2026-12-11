//! A live check of every stream provider, the way chorusd builds them (each behind its guard):
//! one search, then a resolve of the first track, with timings. Talks to the providers.
//!
//! ```text
//! cargo run --release -p chorus-providers --example provider_smoke -- [QUERY] [--env extract/.venv --source extract/src]
//! ```

#![allow(clippy::expect_used, clippy::too_many_lines)] // a hand-run tool: a failure stops it

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use chorus_domain::stream::RemoteRef;
use chorus_providers::extract::Extractor;
use chorus_providers::extract::launch::{Launch, Sandbox};
use chorus_providers::stream::bandcamp::{self, Bandcamp};
use chorus_providers::stream::guard::Guarded;
use chorus_providers::stream::innertube::{DEFAULT_BASE, Innertube};
use chorus_providers::stream::soundcloud::SoundCloud;
use chorus_providers::stream::youtube::YouTube;
use chorus_providers::stream::ytmusic::YtMusic;
use chorus_providers::stream::{Kinds, SearchQuery, StreamProvider};

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let (mut query, mut env, mut source) =
        ("lofi beats".to_owned(), PathBuf::from("extract/.venv"), PathBuf::from("extract/src"));
    while let Some(k) = args.next() {
        match k.as_str() {
            "--env" => env = args.next().expect("DIR").into(),
            "--source" => source = args.next().expect("DIR").into(),
            q => q.clone_into(&mut query),
        }
    }
    let env = std::fs::canonicalize(env).expect("the environment");
    let source = std::fs::canonicalize(source).expect("the source");
    let cache = std::env::temp_dir().join("chorus-smoke-cache");
    let x = Extractor::new(Launch::for_env(&env, &source, &cache, Sandbox::detect()));
    let ytm = YtMusic::with_native(x.clone(), Innertube::new(DEFAULT_BASE).expect("the native client"));
    let providers: Vec<Arc<dyn StreamProvider>> = vec![
        Arc::new(Guarded::new(ytm)),
        Arc::new(Guarded::new(SoundCloud::new(x.clone()))),
        Arc::new(Guarded::new(Bandcamp::new(bandcamp::DEFAULT_BASE, Some(x.clone())).expect("Bandcamp"))),
        Arc::new(Guarded::new(YouTube::new(x.clone()))),
    ];
    let q = SearchQuery::new(&query, 5).expect("a query");
    println!("| provider | search ms | rows | resolve ms | format | expires in |\n|---|---:|---:|---:|---|---:|");
    let mut failed = false;
    for p in &providers {
        let t = Instant::now();
        let hits = match p.search(&q, Kinds::ALL).await {
            Ok(h) => h,
            Err(e) => {
                failed = true;
                println!("| {} | failed: {e} | | | | |", p.id());
                continue;
            }
        };
        let search_ms = t.elapsed().as_millis();
        let Some(stream) = hits.iter().find_map(|h| match &h.target {
            RemoteRef::Track { stream, .. } => Some(stream.clone()),
            _ => None,
        }) else {
            println!("| {} | {search_ms} | {} | no track | | |", p.id(), hits.len());
            continue;
        };
        let t = Instant::now();
        match p.resolve(&stream).await {
            Ok(r) => {
                let left = r.expires_at.map(|e| (e.0 - chorus_providers::http::now().0) / 60_000);
                println!(
                    "| {} | {search_ms} | {} | {} | {} {} kbps | {} |",
                    p.id(),
                    hits.len(),
                    t.elapsed().as_millis(),
                    r.container.unwrap_or_default(),
                    r.bitrate_kbps.unwrap_or_default(),
                    left.map_or_else(|| "?".to_owned(), |m| format!("{m} min")),
                );
            }
            Err(e) => {
                failed = true;
                println!("| {} | {search_ms} | {} | failed: {e} | | |", p.id(), hits.len());
            }
        }
    }
    if failed {
        std::process::exit(1);
    }
}
