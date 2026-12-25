//! chorus-perf: checks PLAN §3.5's performance budgets against the **real release `chorusd`
//! binary** serving a synthetic library (100k tracks by default).
//!
//! ```sh
//! cargo build --release -p chorus-server -p chorus-perf
//! ./target/release/chorus-perf                 # or: bash docs/scripts/perf.sh
//! ```
//!
//! `--mode scrobbles` measures M2 instead (imports, submit-listens, the outbox, listen pages):
//! see `scrobbles.rs`; `--mode snapshot` and `--mode covers`: see `walks.rs`.
//!
//! Why a runner and not criterion: the budgets are about a whole process (cold start, peak RSS)
//! and about HTTP as clients see it (p99 under concurrent load, first audio byte), which an
//! in-process micro-benchmark can't observe. Stages are named and logged; the exit status is
//! non-zero when any budget is missed. Details and past results: `docs/design/PERF.md`.

mod scrobbles;
mod synth;
mod walks;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use chorus_auth::new_api_key;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::path::LibPath;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_store::{EditionFacts, LibraryCounts, NewLocalFile, ScanCounts, Store, StoreOptions, TagArtist, TagFacts};
use clap::Parser;
use futures_util::StreamExt;
use serde::Serialize;
use tokio::process::{Child, Command};

#[derive(Debug, Parser)]
#[command(about = "Check chorus's performance budgets (PLAN §3.5) against a synthetic library")]
struct Args {
    /// Synthetic library size.
    #[arg(long, default_value_t = 100_000)]
    tracks: usize,
    /// Where the cached synthetic database, the run copy and reports go.
    #[arg(long, default_value = "target/perf")]
    work_dir: PathBuf,
    /// The server binary under test (build it with `--release`).
    #[arg(long, default_value = "target/release/chorusd")]
    chorusd: PathBuf,
    /// Requests per endpoint kind.
    #[arg(long, default_value_t = 200)]
    requests: usize,
    /// Concurrent clients during the load stage.
    #[arg(long, default_value_t = 8)]
    concurrency: usize,
    /// Rebuild the synthetic database even if a cached one exists.
    #[arg(long)]
    rebuild: bool,
    /// What to measure: PLAN §3.5's budgets, M2's scrobble paths, a first sync, or a grid of covers
    /// (docs/design/PERF.md).
    #[arg(long, value_enum, default_value_t = Mode::Budgets)]
    mode: Mode,
    /// Scrobbles mode: listens in the synthetic ListenBrainz export to import.
    #[arg(long, default_value_t = 100_000)]
    listens: u64,
    /// Scrobbles mode: single listens submitted, then forwarded by the outbox.
    #[arg(long, default_value_t = 10_000)]
    pending: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Mode {
    Budgets,
    Scrobbles,
    Snapshot,
    Covers,
}

/// PLAN §3.5. Change them only with the owner's agreement: they are the product's promise.
const COLD_START: Duration = Duration::from_secs(1);
const P99: Duration = Duration::from_millis(30);
const FIRST_BYTE_DIRECT: Duration = Duration::from_millis(150);
const FIRST_BYTE_TRANSCODED: Duration = Duration::from_millis(400);
/// Checked against peak **PSS**, not RSS: see [`Memory`]. Raised from 200 by the owner on
/// 2026-12-08: the in-memory search index costs RAM and buys speed (docs/design/PERF.md).
const MEMORY_MIB: u64 = 256;

/// Real audio files added to the synthetic library, for the first-byte budgets.
const REAL_FILES: u32 = 3;

fn stage(name: &str) {
    eprintln!("\n== perf: {name}");
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    std::fs::create_dir_all(&args.work_dir)?;
    if !args.chorusd.exists() {
        bail!("{} not found: build it with `cargo build --release -p chorus-server`", args.chorusd.display());
    }

    stage("prepare the synthetic library (cached per size and generator version)");
    let cached = prepare(&args).await?;

    match args.mode {
        Mode::Budgets => {}
        Mode::Scrobbles => return scrobbles::run(&args, &cached).await,
        Mode::Snapshot => return walks::snapshot(&args, &cached).await,
        Mode::Covers => return walks::covers(&args, &cached).await,
    }
    let (run, db, key) = fresh_run(&args, &cached)?;
    let counts = {
        let store = Store::open(&db, &StoreOptions::default()).await?;
        store.counts().await?
    };
    eprintln!("library: {} files, {} releases, {} artists", counts.files, counts.releases, counts.artists);

    stage("cold start: spawn chorusd, time until the first authenticated answer");
    let port = free_port()?;
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().pool_max_idle_per_host(64).build()?;
    let started = Instant::now();
    let mut server = spawn(&args, &run, port, &[])?;
    let cold = wait_ready(&http, &base, &key, &mut server).await?;
    eprintln!("cold start: {} ms", cold.as_millis());
    let memory_watch = Memory::sample(server.id().context("chorusd exited")?);

    stage("load: mixed API + Subsonic requests from concurrent clients");
    let targets = Targets::read(&db, &counts).await?;
    let real = Targets::real_tracks(&db).await?;
    let samples = load(&http, &base, &key, targets, args.requests, args.concurrency).await?;
    let failures: Vec<_> = samples.iter().filter(|s| !s.ok).collect();
    if let Some(f) = failures.first() {
        eprintln!("{} requests failed; first: {} {}", failures.len(), f.kind, f.url);
    }

    stage("first audio byte: a direct file, then a cold transcode");
    let (direct, transcoded) = first_bytes(&http, &base, &key, &real).await?;

    stage("memory: peaks sampled every 50 ms through the whole run");
    let memory = memory_watch.finish().await?;
    eprintln!(
        "peak PSS {} MiB (budgeted), peak anonymous {} MiB, peak RSS {} MiB (counts mmapped DB pages once per connection)",
        memory.pss, memory.anon, memory.rss
    );
    stop(server).await?;
    eprintln!("total wall time with the server up: {:.1} s", started.elapsed().as_secs_f64());

    let report = Report::new(&args, cold, &samples, direct, transcoded, memory);
    report.print();
    let path = args.work_dir.join("report.json");
    std::fs::write(&path, serde_json::to_string_pretty(&report)?)?;
    eprintln!("\nreport: {}", path.display());
    if !failures.is_empty() {
        bail!("{} requests failed (see {})", failures.len(), run.join("chorusd.log").display());
    }
    if report.budgets.iter().any(|b| !b.met) {
        bail!("budgets missed");
    }
    eprintln!("== perf: all budgets met");
    Ok(())
}

/// A copy of the cached database in a fresh run directory (every run starts from the same
/// bytes): the directory, the database, the device key.
fn fresh_run(args: &Args, cached: &Path) -> Result<(PathBuf, PathBuf, String)> {
    stage("copy it to a fresh run directory (every run starts from the same bytes)");
    let run = args.work_dir.join("run");
    let _ = std::fs::remove_dir_all(&run);
    std::fs::create_dir_all(&run)?;
    for ext in ["db", "key", "device"] {
        std::fs::copy(cached.with_extension(ext), run.join(format!("chorus.{ext}")))?;
    }
    let key = std::fs::read_to_string(run.join("chorus.device"))?.trim().to_owned();
    Ok((run.clone(), run.join("chorus.db"), key))
}

/// The cached synthetic database for this size (`.db`, its `server.key` as `.key`, the device
/// key as `.device`), built when missing.
async fn prepare(args: &Args) -> Result<PathBuf> {
    let cached = args.work_dir.join(format!("synth-{}-v{}.db", args.tracks, synth::GENERATOR_VERSION));
    let lib = args.work_dir.join("lib");
    if cached.exists() && !args.rebuild {
        eprintln!("using {}", cached.display());
        return Ok(cached);
    }
    for ext in ["db", "db-wal", "db-shm", "key", "device"] {
        let _ = std::fs::remove_file(cached.with_extension(ext));
    }
    std::fs::create_dir_all(&lib)?;
    let root = std::fs::canonicalize(&lib)?.to_string_lossy().into_owned();
    synth::build(&cached, &root, args.tracks).await?;
    let store = Store::open(&cached, &StoreOptions::default()).await?;
    add_real_files(&store, &lib, &root).await?;
    let mut tx = store.write().await?;
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("perf")?, true).await?;
    let kind = DeviceKind::ChorusApp;
    let device = tx.create_device(owner, "perf-runner", kind, kind.default_scopes(), true).await?;
    let (key, hash) = new_api_key()?;
    tx.add_api_key(device, &hash).await?;
    tx.commit().await?;
    // Closing checkpoints the WAL into the main file, so copying `.db` alone is a full copy.
    store.close().await;
    // A throwaway credential for a throwaway database; written so reruns can reuse the cache.
    std::fs::write(cached.with_extension("device"), key.expose())?;
    chorus_auth::ServerKey::load_or_create(&cached.with_extension("key"))?;
    Ok(cached)
}

/// A few real FLAC files (a sine tone from ffmpeg) at the end of the library, so the stream
/// budgets measure real I/O and a real transcode. They get the highest track ids.
async fn add_real_files(store: &Store, lib: &Path, root: &str) -> Result<()> {
    let dir = lib.join("Perf/Tone/Real (2026)");
    std::fs::create_dir_all(&dir)?;
    let scan = store.begin_scan(store.seed_library_dir(root).await?).await?;
    let mut tx = store.write().await?;
    for n in 1..=REAL_FILES {
        let rel = format!("Perf/Tone/Real (2026)/{n:02} Tone {n}.flac");
        let out = lib.join(&rel);
        let status = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!("sine=frequency={}:duration=60", 220 * n))
            .args(["-ac", "2", "-ar", "44100", "-c:a", "flac"])
            .arg(&out)
            .status()
            .await
            .context("run ffmpeg (needed for the real stream files)")?;
        if !status.success() {
            bail!("ffmpeg failed making {}", out.display());
        }
        let artist = vec![TagArtist { name: "Perf Tone".into(), join: String::new(), mbid: None }];
        let file = NewLocalFile {
            path: LibPath::existing(&rel)?,
            codec: Codec::Flac,
            size: std::fs::metadata(&out)?.len(),
            mtime: UnixMs(1),
            duration: Some(DurationMs(60_000)),
            bitrate_kbps: Some(700),
            sample_rate: Some(44_100),
            channels: Some(2),
            has_lrc: false,
            raw_tags: None,
            tags: TagFacts {
                title: format!("Tone {n}"),
                artists: artist.clone(),
                album: "Real".into(),
                album_artists: artist,
                disc: None,
                track: Some(n),
                edition: EditionFacts::dated(2026),
                recording_mbid: None,
                release_mbid: None,
                isrcs: Vec::new(),
                people: Vec::new(),
                genres: Vec::new(),
            },
            explicit: false,
        };
        tx.upsert_local_file(&file, scan).await?;
    }
    tx.commit().await?;
    let n = u64::from(REAL_FILES);
    store.finish_scan(scan, ScanCounts { seen: n, read: n, new: n, gone: 0, errors: 0 }, None).await?;
    Ok(())
}

fn free_port() -> Result<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0")?;
    Ok(l.local_addr()?.port())
}

/// `chorusd serve` on the run directory; `global` flags go before the subcommand.
fn spawn(args: &Args, run: &Path, port: u16, global: &[&str]) -> Result<Child> {
    let log = std::fs::OpenOptions::new().create(true).append(true).open(run.join("chorusd.log"))?;
    let lib = args.work_dir.join("lib");
    let mut server = Command::new(&args.chorusd);
    // Another allocator, tried without building it in: only the server gets it.
    if let Some(preload) = std::env::var_os("CHORUS_PERF_PRELOAD").filter(|p| !p.is_empty()) {
        server.env("LD_PRELOAD", preload);
    }
    server
        .args(global)
        .arg("--db")
        .arg(run.join("chorus.db"))
        .arg("--server-key")
        .arg(run.join("chorus.key"))
        .arg("serve")
        .arg("--root")
        .arg(std::fs::canonicalize(&lib)?)
        .arg("--listen")
        .arg(format!("127.0.0.1:{port}"))
        .arg("--transcode-cache")
        .arg(run.join("cache"))
        .env("RUST_LOG", "info")
        .stdout(Stdio::null())
        .stderr(log)
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("spawn {}", args.chorusd.display()))
}

/// Ask the server to stop and wait for it: it closes its database, and an instrumented build writes what it counted.
async fn stop(mut server: Child) -> Result<()> {
    if let Some(pid) = server.id() {
        Command::new("kill").arg(pid.to_string()).status().await.context("run kill")?;
        if tokio::time::timeout(Duration::from_secs(20), server.wait()).await.is_err() {
            server.kill().await?;
        }
    }
    Ok(())
}

/// Poll `/api/me` every 2 ms until it answers 200; the elapsed time is the cold start
/// (process start → serving an authenticated request: migrations, warm-up, bind).
async fn wait_ready(http: &reqwest::Client, base: &str, key: &str, server: &mut Child) -> Result<Duration> {
    let t = Instant::now();
    loop {
        if let Ok(r) = http.get(format!("{base}/api/me")).bearer_auth(key).send().await
            && r.status().is_success()
        {
            return Ok(t.elapsed());
        }
        if let Some(status) = server.try_wait()? {
            bail!("chorusd exited during start-up ({status}); see target/perf/run/chorusd.log");
        }
        if t.elapsed() > Duration::from_secs(30) {
            bail!("chorusd did not answer within 30 s");
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

/// What the load stage asks for: public ids (uuids, as every client names things since the
/// public-ids refactor) sampled from the run database, and the sizes for paging.
#[derive(Debug, Clone)]
struct Targets {
    tracks: Vec<String>,
    /// Releases (the API's and Subsonic's "albums").
    albums: Vec<String>,
    artists: Vec<String>,
    /// Albums as works, and songs: what the newer clients ask by.
    groups: Vec<String>,
    songs: Vec<String>,
    album_count: u64,
    artist_count: u64,
    track_count: u64,
}

/// How many ids of each kind the load stage picks from.
const SAMPLED_IDS: i64 = 2000;

impl Targets {
    /// Sample ids from the run database (read-only, before chorusd opens it).
    async fn read(db: &Path, counts: &LibraryCounts) -> Result<Self> {
        let url = format!("sqlite://{}?mode=ro", db.display());
        let pool = sqlx::SqlitePool::connect(&url).await.context("opening the run database read-only")?;
        let sample = |sql: &'static str| {
            let pool = pool.clone();
            async move { sqlx::query_scalar::<_, String>(sql).bind(SAMPLED_IDS).fetch_all(&pool).await }
        };
        let t = Self {
            tracks: sample("SELECT uuid FROM track ORDER BY id LIMIT ?").await?,
            albums: sample("SELECT uuid FROM release ORDER BY id LIMIT ?").await?,
            artists: sample("SELECT uuid FROM artist ORDER BY id LIMIT ?").await?,
            groups: sample("SELECT uuid FROM release_group ORDER BY id LIMIT ?").await?,
            songs: sample("SELECT uuid FROM recording ORDER BY id LIMIT ?").await?,
            album_count: counts.releases,
            artist_count: counts.artists,
            track_count: counts.files,
        };
        pool.close().await;
        if [&t.tracks, &t.albums, &t.artists, &t.groups, &t.songs].iter().any(|ids| ids.is_empty()) {
            bail!("the run database has no tracks, releases or artists to ask for");
        }
        Ok(t)
    }

    /// The real tone files' tracks (the newest track rows: `add_real_files` adds them last).
    async fn real_tracks(db: &Path) -> Result<Vec<String>> {
        let url = format!("sqlite://{}?mode=ro", db.display());
        let pool = sqlx::SqlitePool::connect(&url).await?;
        let ids =
            sqlx::query_scalar::<_, String>("SELECT uuid FROM track ORDER BY id DESC LIMIT 2").fetch_all(&pool).await?;
        pool.close().await;
        Ok(ids)
    }
}

/// One measured request.
#[derive(Debug, Clone)]
struct Sample {
    kind: &'static str,
    url: String,
    took: Duration,
    ok: bool,
}

const SEARCH_WORDS: &[&str] =
    &["night", "swim", "riv", "glass", "summ", "gho", "lumiere", "oceano", "senal", "ar", "rós"];

/// Every request of the load stage, interleaved (so no endpoint gets a warm streak).
fn requests(t: &Targets, per_kind: usize, key: &str) -> Vec<(&'static str, String)> {
    let mut rng = synth::Rng::new(0x5eed);
    let mut out = Vec::new();
    let orders = ["newest", "name", "artist", "random"];
    for _ in 0..per_kind {
        let page = rng.next() % (t.album_count / 50).max(1) * 50;
        let order = *rng.pick(&orders);
        out.push(("albums page", format!("/api/library/albums?order={order}&offset={page}&limit=50")));
        out.push(("album", format!("/api/library/albums/{}", rng.pick(&t.albums))));
        let apage = rng.next() % (t.artist_count / 50).max(1) * 50;
        out.push(("artists page", format!("/api/library/artists?offset={apage}&limit=50")));
        out.push(("artist", format!("/api/library/artists/{}", rng.pick(&t.artists))));
        out.push(("track", format!("/api/library/tracks/{}", rng.pick(&t.tracks))));
        out.push(("search", format!("/api/search?q={}&limit=20", rng.pick(SEARCH_WORDS))));
        out.push(("sync page", format!("/api/sync?since={}&limit=500", rng.next() % t.track_count.max(1))));
        out.push(("groups page", format!("/api/library/release-groups?offset={page}&limit=50")));
        out.push(("group", format!("/api/library/release-groups/{}", rng.pick(&t.groups))));
        out.push(("edition", format!("/api/library/releases/{}", rng.pick(&t.albums))));
        out.push(("song", format!("/api/library/recordings/{}", rng.pick(&t.songs))));
        out.push(("artist profile", format!("/api/library/artists/{}/profile", rng.pick(&t.artists))));
        out.push(("queue", "/api/queue".to_owned()));
        let sub = format!("apiKey={key}&f=json&v=1.16.1&c=perf");
        out.push(("subsonic albumList2", format!("/rest/getAlbumList2?type=newest&size=50&offset={page}&{sub}")));
        out.push(("subsonic album", format!("/rest/getAlbum?id=al-{}&{sub}", rng.pick(&t.albums))));
        out.push(("subsonic artists", format!("/rest/getArtists?{sub}")));
        out.push(("subsonic search3", format!("/rest/search3?query={}&{sub}", rng.pick(SEARCH_WORDS))));
    }
    out
}

async fn load(
    http: &reqwest::Client,
    base: &str,
    key: &str,
    t: Targets,
    per_kind: usize,
    concurrency: usize,
) -> Result<Vec<Sample>> {
    let reqs = Arc::new(requests(&t, per_kind, key));
    let next = Arc::new(AtomicUsize::new(0));
    let total = reqs.len();
    let t0 = Instant::now();
    let mut workers = Vec::new();
    for _ in 0..concurrency.max(1) {
        let (http, base, key, reqs, next) = (http.clone(), base.to_owned(), key.to_owned(), reqs.clone(), next.clone());
        workers.push(tokio::spawn(async move {
            let mut mine = Vec::new();
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((kind, path)) = reqs.get(i) else { break };
                let url = format!("{base}{path}");
                let t = Instant::now();
                let ok = match http.get(&url).bearer_auth(&key).send().await {
                    // The whole body: a client hasn't got its answer until it has all of it.
                    Ok(r) => {
                        let fine = r.status().is_success() || r.status() == reqwest::StatusCode::NOT_FOUND;
                        r.bytes().await.is_ok() && fine
                    }
                    Err(_) => false,
                };
                mine.push(Sample { kind, url: path.clone(), took: t.elapsed(), ok });
            }
            mine
        }));
    }
    let mut all = Vec::with_capacity(total);
    for w in workers {
        all.extend(w.await?);
    }
    let secs = t0.elapsed().as_secs_f64();
    let rate = u128::try_from(total).unwrap_or(0) * 1000 / t0.elapsed().as_millis().max(1);
    eprintln!("{total} requests in {secs:.1} s ({rate} req/s)");
    Ok(all)
}

/// Time to the first body byte of a direct stream and of a cold transcode, on the real files
/// (the last `REAL_FILES` track ids).
async fn first_bytes(http: &reqwest::Client, base: &str, key: &str, real: &[String]) -> Result<(Duration, Duration)> {
    let [newest, older] = real else { bail!("expected the two real tone tracks, found {}", real.len()) };
    let stream_url = |id: String| async move {
        let v: serde_json::Value =
            http.get(format!("{base}/api/library/tracks/{id}")).bearer_auth(key).send().await?.json().await?;
        let title = v["title"].as_str().unwrap_or_default().to_owned();
        if !title.starts_with("Tone") {
            bail!("track {id} is {title:?}, not one of the real tone files");
        }
        let url = v["stream_url"].as_str().context("no stream_url")?.to_owned();
        Ok::<_, anyhow::Error>(format!("{base}{url}"))
    };
    let first = |url: String| async move {
        let t = Instant::now();
        let resp = http.get(&url).send().await?.error_for_status()?;
        let mut body = resp.bytes_stream();
        body.next().await.context("empty stream")??;
        Ok::<_, anyhow::Error>(t.elapsed())
    };
    let direct = first(stream_url(newest.clone()).await?).await?;
    let transcoded = first(stream_url(older.clone()).await? + "&format=opus&max_kbps=96").await?;
    eprintln!("first byte: direct {} ms, transcoded {} ms", direct.as_millis(), transcoded.as_millis());
    Ok((direct, transcoded))
}

/// The server's memory: peaks over the run, sampled every 50 ms.
///
/// **Why PSS and not RSS.** SQLite memory-maps the database, and each of the store's connections
/// (1 writer + 8 readers) maps it separately. RSS counts a file page once *per mapping*, so a
/// 97 MB database read by every connection shows up to ~900 MB of "RSS" while using 97 MB of
/// (reclaimable) page cache. Measured at 100k tracks: anonymous memory 8–39 MiB, `RssFile` up to
/// 475 MiB. PSS divides each page among its mappings, so it adds up to the real footprint; the
/// budget is checked against peak PSS. Peak RSS (`VmHWM`) is still reported.
///
/// All three are peaks, in MiB.
#[derive(Debug, Clone, Copy, Serialize)]
struct Memory {
    pss: u64,
    anon: u64,
    rss: u64,
}

/// A running sampler (see [`Memory::sample`]).
struct Sampler {
    stop: tokio::sync::oneshot::Sender<()>,
    task: tokio::task::JoinHandle<Result<Memory>>,
}

impl Memory {
    fn sample(pid: u32) -> Sampler {
        let (stop, mut stopped) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            let mut peak = Self { pss: 0, anon: 0, rss: 0 }; // all fields are peaks
            loop {
                // A process that exited (an import finishing) ends the sampling with its peaks.
                let (Ok(rollup), Ok(status)) = (
                    std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")),
                    std::fs::read_to_string(format!("/proc/{pid}/status")),
                ) else {
                    return Ok(peak);
                };
                if rollup.trim().is_empty() {
                    return Ok(peak);
                }
                peak.pss = peak.pss.max(kib(&rollup, "Pss:")? / 1024);
                peak.anon = peak.anon.max(kib(&status, "RssAnon:")? / 1024);
                peak.rss = peak.rss.max(kib(&status, "VmHWM:")? / 1024);
                tokio::select! {
                    _ = &mut stopped => return Ok(peak),
                    () = tokio::time::sleep(Duration::from_millis(50)) => {}
                }
            }
        });
        Sampler { stop, task }
    }
}

impl Sampler {
    async fn finish(self) -> Result<Memory> {
        let _ = self.stop.send(());
        self.task.await?
    }
}

/// A `Field:   1234 kB` value from a /proc file, in KiB.
fn kib(text: &str, field: &str) -> Result<u64> {
    text.lines()
        .find_map(|l| l.strip_prefix(field))
        .and_then(|v| v.split_whitespace().next())
        .and_then(|v| v.parse::<u64>().ok())
        .with_context(|| format!("{field} missing from /proc"))
}

#[derive(Debug, Serialize)]
struct Percentiles {
    kind: String,
    n: usize,
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    max_ms: f64,
}

impl Percentiles {
    fn of(kind: &str, mut d: Vec<Duration>) -> Self {
        d.sort_unstable();
        // Nearest-rank, in per-mille so it stays integer: the smallest sample with at least that
        // share of the samples at or below it.
        let at = |per_mille: usize| {
            let rank = (per_mille * d.len()).div_ceil(1000);
            d.get(rank.saturating_sub(1)).map_or(0.0, |x| x.as_secs_f64() * 1000.0)
        };
        Self { kind: kind.to_owned(), n: d.len(), p50_ms: at(500), p95_ms: at(950), p99_ms: at(990), max_ms: at(1000) }
    }

    /// The table of a report.
    fn print(all: &[Self]) {
        println!("\n| endpoint | n | p50 ms | p95 ms | p99 ms | max ms |\n|---|---:|---:|---:|---:|---:|");
        for e in all {
            println!(
                "| {} | {} | {:.1} | {:.1} | {:.1} | {:.1} |",
                e.kind, e.n, e.p50_ms, e.p95_ms, e.p99_ms, e.max_ms
            );
        }
    }
}

/// A budget and how this run did against it.
#[derive(Debug, Serialize)]
struct Budget {
    name: &'static str,
    limit: String,
    measured: String,
    met: bool,
}

impl Budget {
    fn time(name: &'static str, limit: Duration, measured: Duration) -> Self {
        Self {
            name,
            limit: format!("{} ms", limit.as_millis()),
            measured: format!("{:.1} ms", measured.as_secs_f64() * 1000.0),
            met: measured <= limit,
        }
    }
}

#[derive(Debug, Serialize)]
struct Report {
    tracks: usize,
    requests: usize,
    concurrency: usize,
    memory: Memory,
    endpoints: Vec<Percentiles>,
    budgets: Vec<Budget>,
}

impl Report {
    fn new(
        args: &Args,
        cold: Duration,
        samples: &[Sample],
        direct: Duration,
        transcoded: Duration,
        memory: Memory,
    ) -> Self {
        let mut kinds: Vec<&str> = samples.iter().map(|s| s.kind).collect();
        kinds.sort_unstable();
        kinds.dedup();
        let mut endpoints: Vec<Percentiles> = kinds
            .iter()
            .map(|k| Percentiles::of(k, samples.iter().filter(|s| s.kind == *k).map(|s| s.took).collect()))
            .collect();
        let all = Percentiles::of("ALL", samples.iter().map(|s| s.took).collect());
        let p99 = Duration::from_secs_f64(all.p99_ms / 1000.0);
        endpoints.push(all);
        let budgets = vec![
            Budget::time("cold start", COLD_START, cold),
            Budget::time("p99 API latency (all requests)", P99, p99),
            Budget::time("first audio byte, direct", FIRST_BYTE_DIRECT, direct),
            Budget::time("first audio byte, transcoded", FIRST_BYTE_TRANSCODED, transcoded),
            Budget {
                name: "peak memory (PSS)",
                limit: format!("{MEMORY_MIB} MiB"),
                measured: format!("{} MiB", memory.pss),
                met: memory.pss <= MEMORY_MIB,
            },
        ];
        Self { tracks: args.tracks, requests: samples.len(), concurrency: args.concurrency, memory, endpoints, budgets }
    }

    fn print(&self) {
        Percentiles::print(&self.endpoints);
        println!("\n| budget | limit | measured | |\n|---|---:|---:|---|");
        for b in &self.budgets {
            println!("| {} | {} | {} | {} |", b.name, b.limit, b.measured, if b.met { "ok" } else { "**MISSED**" });
        }
    }
}
