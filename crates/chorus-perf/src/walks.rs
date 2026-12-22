//! Two walks a budget says nothing about, timed as a client makes them (research/16):
//! * `--mode snapshot`: every page of the five snapshot routes, one after the other: a new device's first sync;
//! * `--mode covers`: a grid's thumbnails, `COVERS` albums with a picture beside them, cold and then kept.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use futures_util::{StreamExt, TryStreamExt, stream};
use tokio::process::Command;

use super::{Args, Memory, Percentiles, free_port, fresh_run, spawn, stage, stop, wait_ready};

/// What a first sync walks, in its order.
const ROUTES: [&str; 5] = ["artists", "release-groups", "releases", "recordings", "recording-copies"];
const PAGE: u32 = 500;
const COVERS: usize = 300;
/// A phone's grid asks for this edge.
const EDGE: u32 = 256;

pub async fn snapshot(args: &Args, cached: &Path) -> Result<()> {
    let (run, _, key) = fresh_run(args, cached)?;
    let (http, base, server) = serve(args, &run, &key).await?;
    let memory = Memory::sample(server.id().context("chorusd exited")?);
    stage("every snapshot route, page after page");
    println!("\n| route | items | pages | MiB | s | slowest page ms |\n|---|---:|---:|---:|---:|---:|");
    let started = Instant::now();
    for route in ROUTES {
        let (mut after, mut items, mut bytes, mut pages, mut slowest) = (None, 0, 0, 0, Duration::ZERO);
        let t = Instant::now();
        loop {
            let from = after.map_or_else(String::new, |a: u64| format!("&after={a}"));
            let url = format!("{base}/api/sync/snapshot/{route}?limit={PAGE}{from}");
            let asked = Instant::now();
            let body = http.get(url).bearer_auth(&key).send().await?.error_for_status()?.bytes().await?;
            slowest = slowest.max(asked.elapsed());
            let page: serde_json::Value = serde_json::from_slice(&body)?;
            items += page["items"].as_array().context("a page without items")?.len();
            bytes += body.len();
            pages += 1;
            after = page["next"].as_u64();
            if after.is_none() {
                break;
            }
        }
        let (mib, took) = (bytes / (1 << 20), t.elapsed().as_secs_f64());
        println!("| {route} | {items} | {pages} | {mib} | {took:.2} | {:.0} |", slowest.as_secs_f64() * 1000.0);
    }
    let memory = memory.finish().await?;
    println!("\nThe whole walk: {:.2} s, peak PSS {} MiB.", started.elapsed().as_secs_f64(), memory.pss);
    stop(server).await?;
    Ok(())
}

pub async fn covers(args: &Args, cached: &Path) -> Result<()> {
    let (run, db, key) = fresh_run(args, cached)?;
    stage("a picture beside the music of some albums");
    let albums = with_pictures(args, &db).await?;
    let (http, base, server) = serve(args, &run, &key).await?;
    let memory = Memory::sample(server.id().context("chorusd exited")?);
    let mut urls = Vec::with_capacity(albums.len());
    for id in &albums {
        let album = http.get(format!("{base}/api/library/albums/{id}")).bearer_auth(&key).send().await?;
        let album: serde_json::Value = album.error_for_status()?.json().await?;
        let url = album["album"]["cover_url"].as_str().context("an album without a cover_url")?;
        urls.push(format!("{base}{url}&size={EDGE}"));
    }
    println!(
        "\n| thumbnails | n | p50 ms | p95 ms | p99 ms | max ms | together s |\n|---|---:|---:|---:|---:|---:|---:|"
    );
    for name in ["cold", "kept"] {
        stage(name);
        let started = Instant::now();
        let took: Vec<Duration> = stream::iter(&urls)
            .map(|url| {
                let http = Arc::clone(&http);
                async move {
                    let t = Instant::now();
                    http.get(url).send().await?.error_for_status()?.bytes().await?;
                    Ok::<_, reqwest::Error>(t.elapsed())
                }
            })
            .buffer_unordered(args.concurrency.max(1))
            .try_collect()
            .await?;
        let (all, p) = (started.elapsed().as_secs_f64(), Percentiles::of(name, took));
        println!(
            "| {} | {} | {:.1} | {:.1} | {:.1} | {:.1} | {all:.1} |",
            p.kind, p.n, p.p50_ms, p.p95_ms, p.p99_ms, p.max_ms
        );
    }
    println!("\nPeak PSS {} MiB.", memory.finish().await?.pss);
    stop(server).await?;
    Ok(())
}

async fn serve(args: &Args, run: &Path, key: &str) -> Result<(Arc<reqwest::Client>, String, tokio::process::Child)> {
    let port = free_port()?;
    let base = format!("http://127.0.0.1:{port}");
    let http = Arc::new(reqwest::Client::new());
    let mut server = spawn(args, run, port, &[])?;
    wait_ready(&http, &base, key, &mut server).await?;
    Ok((http, base, server))
}

/// Put `cover.jpg` into the folders of [`COVERS`] albums of the synthetic library, each its own picture:
/// their ids.
async fn with_pictures(args: &Args, db: &Path) -> Result<Vec<String>> {
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}?mode=ro", db.display())).await?;
    let albums: Vec<(String, String)> = sqlx::query_as(
        // The file whose folder the server looks in: the album's first scanned (SQLite gives `path` from
        // the row of the `min`). Two albums can share a name and a year, and so be one of two folders.
        "SELECT uuid, path FROM (SELECT r.id, r.uuid, f.path, min(f.id) FROM release r JOIN track t ON t.release_id = r.id
         JOIN copy c ON c.track_id = t.id JOIN file f ON f.id = c.file_id GROUP BY r.id) ORDER BY id LIMIT ?",
    )
    .bind(i64::try_from(COVERS)?)
    .fetch_all(&pool)
    .await?;
    pool.close().await;
    if albums.is_empty() {
        bail!("the run database has no albums");
    }
    let lib = args.work_dir.join("lib");
    for (n, (_, file)) in albums.iter().enumerate() {
        let folder = lib.join(Path::new(file).parent().context("a song outside any folder")?);
        let cover = folder.join("cover.jpg");
        if cover.exists() {
            continue;
        }
        std::fs::create_dir_all(&folder)?;
        // Noise over a colour: as heavy to decode as a photograph, unlike a flat one.
        let picture = format!("color=c=0x{:06x}:s=1000x1000,noise=alls=40:all_seed={n}", (n * 7919) % 0x00ff_ffff);
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", &picture, "-frames:v", "1"])
            .arg(&cover)
            .status()
            .await?;
        if !made.success() {
            bail!("ffmpeg failed making {}", cover.display());
        }
    }
    Ok(albums.into_iter().map(|(id, _)| id).collect())
}
