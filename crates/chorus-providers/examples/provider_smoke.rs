//! A live check of every stream provider, the way chorusd builds them (each behind its guard):
//! one search, then a resolve of the first track, with timings. Talks to the providers.
//!
//! ```text
//! cargo run --release -p chorus-providers --example provider_smoke -- [QUERY] [--env extract/.venv --source extract/src]
//! ```

#[path = "common/args.rs"]
mod args;
#[path = "common/launch.rs"]
mod launch;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use args::{Res, value};
use chorus_domain::stream::RemoteRef;
use chorus_providers::extract::Extractor;
use chorus_providers::stream::bandcamp::{self, Bandcamp};
use chorus_providers::stream::guard::Guarded;
use chorus_providers::stream::innertube::{DEFAULT_BASE, Innertube};
use chorus_providers::stream::ytmusic::YtMusic;
use chorus_providers::stream::{Kinds, SearchQuery, StreamProvider, soundcloud, youtube};

#[tokio::main(flavor = "multi_thread")]
async fn main() -> Res {
    let mut args = std::env::args().skip(1);
    let (mut query, mut env, mut source) =
        ("lofi beats".to_owned(), PathBuf::from("extract/.venv"), PathBuf::from("extract/src"));
    while let Some(k) = args.next() {
        match k.as_str() {
            "--env" => env = value(&mut args, "--env DIR")?.into(),
            "--source" => source = value(&mut args, "--source DIR")?.into(),
            q => q.clone_into(&mut query),
        }
    }
    let cache = std::env::temp_dir().join("chorus-smoke-cache");
    let x = Extractor::new(launch::launch(&env, &source, &cache)?);
    let q = SearchQuery::new(&query, 5).ok_or("an empty query")?;
    println!("| provider | search ms | rows | resolve ms | format | expires in |\n|---|---:|---:|---:|---|---:|");
    let mut failed = false;
    for p in &providers(&x)? {
        failed |= !smoke(p.as_ref(), &q).await;
    }
    if failed {
        std::process::exit(1);
    }
    Ok(())
}

/// The providers in chorusd's order, each behind its guard.
fn providers(x: &Extractor) -> Res<Vec<Arc<dyn StreamProvider>>> {
    let ytm = YtMusic::with_native(x.clone(), Innertube::new(DEFAULT_BASE)?);
    Ok(vec![
        Arc::new(Guarded::new(ytm)),
        Arc::new(Guarded::new(soundcloud::new(x.clone()))),
        Arc::new(Guarded::new(Bandcamp::new(bandcamp::DEFAULT_BASE, Some(x.clone()))?)),
        Arc::new(Guarded::new(youtube::new(x.clone()))),
    ])
}

/// One search and one resolve of `p`, printed as a table row; `false` when either failed.
async fn smoke(p: &dyn StreamProvider, q: &SearchQuery) -> bool {
    let t = Instant::now();
    let hits = match p.search(q, Kinds::ALL).await {
        Ok(h) => h,
        Err(e) => {
            println!("| {} | failed: {e} | | | | |", p.id());
            return false;
        }
    };
    let search_ms = t.elapsed().as_millis();
    let Some(stream) = hits.iter().find_map(|h| match &h.target {
        RemoteRef::Track { stream, .. } => Some(stream.clone()),
        _ => None,
    }) else {
        println!("| {} | {search_ms} | {} | no track | | |", p.id(), hits.len());
        return true;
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
            true
        }
        Err(e) => {
            println!("| {} | {search_ms} | {} | failed: {e} | | |", p.id(), hits.len());
            false
        }
    }
}
