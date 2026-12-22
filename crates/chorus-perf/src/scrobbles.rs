//! `chorus-perf --mode scrobbles`: M2 (scrobbles) measured at the 100k-track synthetic library,
//! against the real release `chorusd`. Stages (each named and logged):
//!
//! 1. **Import:** a synthetic ListenBrainz export (`--listens`, default 100k lines; 80 % texts of
//!    library tracks with a skewed popularity, 20 % texts the library doesn't have) through
//!    `chorusd import listenbrainz`: wall time and the child's peak PSS.
//! 2. **Submit:** `--pending` (default 10k) `single` listens to `POST /1/submit-listens` from
//!    `--concurrency` clients while `chorusd serve` runs with a ListenBrainz account pointing at a
//!    local mock that answers 503 (so every listen stays pending and the outbox keeps trying, as
//!    during an outage): p50/p99.
//! 3. **Paging:** `GET /api/listens?before=…` at random depths and `GET /api/listens/unlinked`
//!    at random offsets, over the 100k+ listens: p50/p99.
//! 4. **Outbox:** stop the server, make the mock accept, make every delivery due
//!    (`chorusd sink retry`), start the server again and time until the mock has acknowledged
//!    every pending listen: throughput.
//!
//! The budgets are **proposals** for the owner (PLAN §3.5 has none for scrobbles): a miss is
//! printed, but only failures (an error answer, a lost listen) fail the run. Details and results:
//! docs/design/PERF.md §"Scrobbles at 100k".

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use chorus_domain::id::{Id, TrackId};
use chorus_store::{Store, StoreOptions};
use serde::Serialize;
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::{Args, Memory, Percentiles, free_port, fresh_run, spawn, stage, synth, wait_ready};

/// Proposed budgets (docs/design/PERF.md): not PLAN §3.5's, so a miss doesn't fail the run.
const PROPOSED_SUBMIT_P99: Duration = Duration::from_millis(30);
const PROPOSED_PAGE_P99: Duration = Duration::from_millis(30);
const PROPOSED_IMPORT_100K: Duration = Duration::from_secs(60);
const PROPOSED_IMPORT_PSS_MIB: u64 = 256;
const PROPOSED_OUTBOX_PER_S: f64 = 1_000.0;

/// Distinct library tracks the synthetic history draws from (a real history plays a minority of
/// a big library), and distinct texts the library doesn't have.
const PLAYED_TRACKS: u64 = 20_000;
const UNKNOWN_TEXTS: u64 = 5_000;
/// Requests per paging kind.
const PAGE_REQUESTS: usize = 400;

#[derive(Debug, Serialize)]
struct Proposal {
    name: &'static str,
    proposed: String,
    measured: String,
    within: bool,
}

#[derive(Debug, Serialize)]
struct ScrobbleReport {
    tracks: usize,
    listens_imported: u64,
    import_secs: f64,
    import_peak_pss_mib: u64,
    import_peak_rss_mib: u64,
    pending: usize,
    outbox_secs: f64,
    outbox_listens_per_s: f64,
    serve_peak_pss_mib: u64,
    endpoints: Vec<Percentiles>,
    proposals: Vec<Proposal>,
}

/// One library track's text, as the synthetic history quotes it.
/// What `chorusd import` did.
struct Imported {
    listens: u64,
    took: Duration,
    memory: Memory,
}

/// How fast the outbox was sent.
struct Outbox {
    took: Duration,
    /// Listens a second.
    rate: f64,
}

struct Text {
    artist: String,
    title: String,
    release: Option<String>,
}

pub async fn run(args: &Args, cached: &Path) -> Result<()> {
    let (run, db, key) = fresh_run(args, cached)?;

    stage("scrobbles: read library texts for the synthetic history");
    let texts = library_texts(&db).await?;
    eprintln!("{} library texts", texts.len());

    stage(&format!("scrobbles: write a synthetic ListenBrainz export of {} listens", args.listens));
    let export = run.join("listens.jsonl");
    write_export(&export, &texts, args.listens)?;
    eprintln!("{} ({} MB)", export.display(), std::fs::metadata(&export)?.len() / 1_000_000);

    stage("scrobbles: chorusd import listenbrainz (wall time, peak PSS)");
    let imported = import(args, &run, &export).await?;
    eprintln!(
        "import: {} listens stored in {:.1} s, peak PSS {} MiB (RSS {} MiB)",
        imported.listens,
        imported.took.as_secs_f64(),
        imported.memory.pss,
        imported.memory.rss
    );

    stage("scrobbles: a mock ListenBrainz (down: every submit answers 503)");
    let mock = MockLb::start().await?;
    let token = Command::new(&args.chorusd)
        .args(base_args(&run, &mock.base))
        .args(["sink", "lb", "set", "perf", "--token-stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let mut token = token;
    token.stdin.take().context("stdin")?.write_all(b"perf-throwaway-token\n").await?;
    ensure!(token.wait().await?.success(), "chorusd sink lb set failed");

    stage("scrobbles: serve; submit-listens (single) from concurrent clients");
    let port = free_port()?;
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().pool_max_idle_per_host(64).build()?;
    let mut server = spawn(args, &run, port, &["--lb-url", &mock.base])?;
    wait_ready(&http, &base, &key, &mut server).await?;
    let mem = Memory::sample(server.id().context("chorusd exited")?);
    let mut samples = submit_listens(&http, &base, &key, &texts, args.pending, args.concurrency).await?;
    let ok = samples.iter().filter(|s| s.1).count();
    ensure!(ok == args.pending, "{} of {} submits failed", args.pending - ok, args.pending);

    stage("scrobbles: listen pages and the unlinked report at 100k+ listens");
    samples.extend(paging(&http, &base, &key, args.concurrency).await?);
    ensure!(samples.iter().all(|s| s.1), "a page request failed");
    let serve_mem = mem.finish().await?;
    let _ = server.kill().await;
    let _ = server.wait().await;
    eprintln!("mock saw {} refused submits while down", mock.state.refused.load(Ordering::Relaxed));

    let outbox = drain(args, &run, port, &mock).await?;

    let report = ScrobbleReport::new(args, &imported, &outbox, serve_mem.pss, &samples);
    report.print();
    let path = args.work_dir.join("scrobbles-report.json");
    std::fs::write(&path, serde_json::to_string_pretty(&report)?)?;
    eprintln!("\nreport: {}", path.display());
    Ok(())
}

/// The outbox once the mock accepts: how long until everything pending is acknowledged.
async fn drain(args: &Args, run: &Path, port: u16, mock: &MockLb) -> Result<Outbox> {
    stage("scrobbles: outbox: the mock accepts, every delivery due, serve again until all are acknowledged");
    mock.state.up.store(true, Ordering::Relaxed);
    let requests_before = mock.state.requests.load(Ordering::Relaxed);
    let retry = Command::new(&args.chorusd)
        .args(base_args(run, &mock.base))
        .args(["sink", "retry", "perf", "lb"])
        .stdout(Stdio::null())
        .status()
        .await?;
    ensure!(retry.success(), "chorusd sink retry failed");
    let t = Instant::now();
    let mut server = spawn(args, run, port, &["--lb-url", &mock.base])?;
    loop {
        let n = mock.state.accepted.load(Ordering::Relaxed);
        if n >= args.pending {
            break;
        }
        if let Some(status) = server.try_wait()? {
            bail!("chorusd exited during the outbox stage ({status})");
        }
        if t.elapsed() > Duration::from_secs(300) {
            bail!("only {n} of {} listens acknowledged after 300 s", args.pending);
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let outbox_took = t.elapsed();
    let _ = server.kill().await;
    let accepted = mock.state.accepted.load(Ordering::Relaxed);
    ensure!(accepted == args.pending, "the mock acknowledged {accepted}, expected {}", args.pending);
    let rate = f64::from(u32::try_from(accepted).unwrap_or(u32::MAX)) / outbox_took.as_secs_f64();
    let span = mock.state.accepting_span();
    eprintln!(
        "outbox: {accepted} listens in {:.2} s from spawn ({rate:.0}/s), {:.3} s from the first to the last accepted request, {} requests",
        outbox_took.as_secs_f64(),
        span.as_secs_f64(),
        mock.state.requests.load(Ordering::Relaxed) - requests_before
    );
    Ok(Outbox { took: outbox_took, rate })
}

/// `--db`, `--server-key` and the mock's URL for every chorusd command of this mode.
fn base_args(run: &Path, lb: &str) -> Vec<String> {
    vec![
        "--db".into(),
        run.join("chorus.db").display().to_string(),
        "--server-key".into(),
        run.join("chorus.key").display().to_string(),
        "--lb-url".into(),
        lb.to_owned(),
    ]
}

/// The texts of [`PLAYED_TRACKS`] library tracks, spread over the library.
async fn library_texts(db: &Path) -> Result<Vec<Text>> {
    let store = Store::open(db, &StoreOptions::default()).await?;
    let files = store.counts().await?.files;
    let step = (files / PLAYED_TRACKS).max(1);
    let mut out = Vec::new();
    let mut id = 1;
    while id <= files && (out.len() as u64) < PLAYED_TRACKS {
        let track: TrackId = Id::from_raw(i64::try_from(id)?);
        if let Some(f) = store.track_listen_facts(track).await? {
            out.push(Text {
                artist: f.text.artist().to_owned(),
                title: f.text.title().to_owned(),
                release: f.text.release().map(str::to_owned),
            });
        }
        id += step;
    }
    store.close().await;
    ensure!(!out.is_empty(), "the library has no tracks");
    Ok(out)
}

/// A skewed pick in `0..n`: the square of a uniform draw favours low indexes (a few tracks are
/// played very often, most rarely), like a real history.
fn skewed(rng: &mut synth::Rng, n: u64) -> u64 {
    let u = rng.next() % 1_000_000;
    (u * u / 1_000_000) * n / 1_000_000
}

/// ListenBrainz export lines (`listens/*.jsonl` shape), oldest first, 3 minutes apart from 2020.
fn write_export(path: &Path, texts: &[Text], n: u64) -> Result<()> {
    use std::io::Write;
    let mut w = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut rng = synth::Rng::new(0x0115_7e45);
    let start = 1_577_836_800_u64; // 2020-01-01
    for i in 0..n {
        let meta = if rng.next().is_multiple_of(5) {
            let k = skewed(&mut rng, UNKNOWN_TEXTS);
            json!({ "artist_name": format!("Elsewhere Artist {}", k % 700), "track_name": format!("Unowned Song {k}"),
                    "release_name": format!("Not Here {}", k / 12) })
        } else {
            let t = &texts[usize::try_from(skewed(&mut rng, texts.len() as u64))?];
            json!({ "artist_name": t.artist, "track_name": t.title, "release_name": t.release })
        };
        let line =
            json!({ "listened_at": start + i * 180, "inserted_at": start + i * 180 + 5, "track_metadata": meta });
        writeln!(w, "{line}")?;
    }
    w.flush()?;
    Ok(())
}

/// Run `chorusd import listenbrainz perf <export>`; wall time, the child's peak memory, and how
/// many listens it says it stored.
async fn import(args: &Args, run: &Path, export: &Path) -> Result<Imported> {
    let log = run.join("import.log");
    let t = Instant::now();
    let mut child = Command::new(&args.chorusd)
        .args(base_args(run, "http://127.0.0.1:9"))
        .args(["import", "listenbrainz", "perf"])
        .arg(export)
        .stdout(std::fs::File::create(&log)?)
        .stderr(Stdio::null())
        .spawn()?;
    let mem = Memory::sample(child.id().context("chorusd import exited at once")?);
    let status = child.wait().await?;
    let took = t.elapsed();
    let memory = mem.finish().await?;
    let out = std::fs::read_to_string(&log)?;
    ensure!(status.success(), "chorusd import failed: {out}");
    // "perf: N listens imported, M already there …"
    let listens = out
        .lines()
        .find_map(|l| l.strip_prefix("perf: "))
        .and_then(|l| l.split_whitespace().next())
        .and_then(|n| n.parse::<u64>().ok())
        .with_context(|| format!("no summary line in the import output: {out}"))?;
    Ok(Imported { listens, took, memory })
}

type Sample = (&'static str, bool, Duration);

/// `pending` single listens, distinct times in 2025, from `concurrency` clients.
async fn submit_listens(
    http: &reqwest::Client,
    base: &str,
    key: &str,
    texts: &[Text],
    pending: usize,
    concurrency: usize,
) -> Result<Vec<Sample>> {
    let next = Arc::new(AtomicUsize::new(0));
    let bodies: Arc<Vec<String>> = Arc::new(
        (0..pending)
            .map(|i| {
                let t = &texts[(i * 7919) % texts.len()];
                let at = 1_735_689_600 + u64::try_from(i).unwrap_or(0) * 240; // 2025-01-01, 4 min apart
                json!({ "listen_type": "single", "payload": [{ "listened_at": at, "track_metadata":
                    { "artist_name": t.artist, "track_name": t.title, "release_name": t.release,
                      "additional_info": { "submission_client": "chorus-perf" } } }] })
                .to_string()
            })
            .collect(),
    );
    let t0 = Instant::now();
    let mut workers = Vec::new();
    for _ in 0..concurrency.max(1) {
        let (http, url, auth, bodies, next) =
            (http.clone(), format!("{base}/1/submit-listens"), format!("Token {key}"), bodies.clone(), next.clone());
        workers.push(tokio::spawn(async move {
            let mut mine = Vec::new();
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(body) = bodies.get(i) else { break };
                let t = Instant::now();
                let r = http
                    .post(&url)
                    .header("authorization", &auth)
                    .header("content-type", "application/json")
                    .body(body.clone())
                    .send()
                    .await;
                let ok = match r {
                    Ok(r) => r.status().is_success() && r.bytes().await.is_ok(),
                    Err(_) => false,
                };
                mine.push(("submit-listens single", ok, t.elapsed()));
            }
            mine
        }));
    }
    let mut all = Vec::with_capacity(pending);
    for w in workers {
        all.extend(w.await?);
    }
    eprintln!("{pending} submits in {:.1} s", t0.elapsed().as_secs_f64());
    Ok(all)
}

/// Listen pages at random depths, and the unlinked report at random offsets.
async fn paging(http: &reqwest::Client, base: &str, key: &str, concurrency: usize) -> Result<Vec<Sample>> {
    let mut rng = synth::Rng::new(0xbea7);
    let mut reqs: Vec<(&'static str, String)> = Vec::new();
    for _ in 0..PAGE_REQUESTS {
        // Between 2020 (the import) and 2026 (after the submits).
        let before = 1_577_836_800_000 + rng.next() % (6 * 365 * 86_400_000);
        reqs.push(("listens page", format!("{base}/api/listens?limit=50&before={before}")));
        reqs.push(("listens page (newest)", format!("{base}/api/listens?limit=50")));
        let offset = rng.next() % 4_000;
        reqs.push(("unlinked page", format!("{base}/api/listens/unlinked?limit=50&offset={offset}")));
    }
    let reqs = Arc::new(reqs);
    let next = Arc::new(AtomicUsize::new(0));
    let mut workers = Vec::new();
    for _ in 0..concurrency.max(1) {
        let (http, key, reqs, next) = (http.clone(), key.to_owned(), reqs.clone(), next.clone());
        workers.push(tokio::spawn(async move {
            let mut mine = Vec::new();
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((kind, url)) = reqs.get(i) else { break };
                let t = Instant::now();
                let ok = match http.get(url).bearer_auth(&key).send().await {
                    Ok(r) => r.status().is_success() && r.bytes().await.is_ok(),
                    Err(_) => false,
                };
                if !ok {
                    eprintln!("failed: {url}");
                }
                mine.push((*kind, ok, t.elapsed()));
            }
            mine
        }));
    }
    let mut all = Vec::new();
    for w in workers {
        all.extend(w.await?);
    }
    Ok(all)
}

/// What the mock ListenBrainz saw.
#[derive(Default)]
struct MockState {
    up: AtomicBool,
    accepted: AtomicUsize,
    refused: AtomicUsize,
    requests: AtomicUsize,
    /// When the first and the latest accepted request arrived (`Instant`s since `epoch`, µs).
    first_ok_us: AtomicUsize,
    last_ok_us: AtomicUsize,
    epoch: std::sync::OnceLock<Instant>,
}

impl MockState {
    fn stamp(&self) -> usize {
        let e = self.epoch.get_or_init(Instant::now);
        usize::try_from(e.elapsed().as_micros()).unwrap_or(usize::MAX)
    }

    /// From the first to the latest accepted request.
    fn accepting_span(&self) -> Duration {
        let (a, b) = (self.first_ok_us.load(Ordering::Relaxed), self.last_ok_us.load(Ordering::Relaxed));
        Duration::from_micros(u64::try_from(b.saturating_sub(a)).unwrap_or(0))
    }
}

struct MockLb {
    base: String,
    state: Arc<MockState>,
}

impl MockLb {
    /// A loopback ListenBrainz: `validate-token` says valid; `submit-listens` answers 503 while
    /// down, else counts the payload and answers ok.
    async fn start() -> Result<Self> {
        use axum::Json;
        use axum::http::StatusCode;
        use axum::routing::{get, post};
        let state = Arc::new(MockState::default());
        let s = state.clone();
        let app = axum::Router::new()
            .route(
                "/1/validate-token",
                get(|| async {
                    Json(json!({ "code": 200, "message": "Token valid.", "valid": true, "user_name": "perf" }))
                }),
            )
            .route(
                "/1/submit-listens",
                post(move |Json(body): Json<serde_json::Value>| {
                    let s = s.clone();
                    async move {
                        s.requests.fetch_add(1, Ordering::Relaxed);
                        let n = body["payload"].as_array().map_or(0, Vec::len);
                        if s.up.load(Ordering::Relaxed) {
                            let now = s.stamp();
                            let _ = s.first_ok_us.compare_exchange(0, now, Ordering::Relaxed, Ordering::Relaxed);
                            s.last_ok_us.store(now, Ordering::Relaxed);
                            s.accepted.fetch_add(n, Ordering::Relaxed);
                            (StatusCode::OK, Json(json!({ "status": "ok" })))
                        } else {
                            s.refused.fetch_add(n, Ordering::Relaxed);
                            (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "code": 503, "error": "down" })))
                        }
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}", listener.local_addr()?);
        tokio::spawn(async move { axum::serve(listener, app).await });
        Ok(Self { base, state })
    }
}

impl ScrobbleReport {
    fn new(args: &Args, imported: &Imported, outbox: &Outbox, serve_pss: u64, samples: &[Sample]) -> Self {
        let rate = outbox.rate;
        let mut kinds: Vec<&str> = samples.iter().map(|s| s.0).collect();
        kinds.sort_unstable();
        kinds.dedup();
        let endpoints: Vec<Percentiles> = kinds
            .iter()
            .map(|k| Percentiles::of(k, samples.iter().filter(|s| s.0 == *k).map(|s| s.2).collect()))
            .collect();
        let p99 = |k: &str| endpoints.iter().find(|e| e.kind == k).map_or(0.0, |e| e.p99_ms);
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let page_p99 = p99("listens page").max(p99("listens page (newest)")).max(p99("unlinked page"));
        // The import budget scales with the size asked for (100k is the proposal's size).
        let import_budget =
            PROPOSED_IMPORT_100K.as_secs_f64() * f64::from(u32::try_from(args.listens).unwrap_or(0)) / 100_000.0;
        let proposals = vec![
            Proposal {
                name: "submit-listens single p99",
                proposed: format!("{} ms", PROPOSED_SUBMIT_P99.as_millis()),
                measured: format!("{:.1} ms", p99("submit-listens single")),
                within: p99("submit-listens single") <= ms(PROPOSED_SUBMIT_P99),
            },
            Proposal {
                name: "listen pages / unlinked p99",
                proposed: format!("{} ms", PROPOSED_PAGE_P99.as_millis()),
                measured: format!("{page_p99:.1} ms"),
                within: page_p99 <= ms(PROPOSED_PAGE_P99),
            },
            Proposal {
                name: "import wall time",
                proposed: format!("{import_budget:.0} s"),
                measured: format!("{:.1} s", imported.took.as_secs_f64()),
                within: imported.took.as_secs_f64() <= import_budget,
            },
            Proposal {
                name: "import peak PSS",
                proposed: format!("{PROPOSED_IMPORT_PSS_MIB} MiB"),
                measured: format!("{} MiB", imported.memory.pss),
                within: imported.memory.pss <= PROPOSED_IMPORT_PSS_MIB,
            },
            Proposal {
                name: "outbox throughput",
                proposed: format!("≥ {PROPOSED_OUTBOX_PER_S:.0} listens/s"),
                measured: format!("{rate:.0} listens/s"),
                within: rate >= PROPOSED_OUTBOX_PER_S,
            },
        ];
        Self {
            tracks: args.tracks,
            listens_imported: imported.listens,
            import_secs: imported.took.as_secs_f64(),
            import_peak_pss_mib: imported.memory.pss,
            import_peak_rss_mib: imported.memory.rss,
            pending: args.pending,
            outbox_secs: outbox.took.as_secs_f64(),
            outbox_listens_per_s: rate,
            serve_peak_pss_mib: serve_pss,
            endpoints,
            proposals,
        }
    }

    fn print(&self) {
        Percentiles::print(&self.endpoints);
        println!(
            "\nimport: {} listens in {:.1} s, peak PSS {} MiB; outbox: {} in {:.2} s ({:.0}/s); serve peak PSS {} MiB",
            self.listens_imported,
            self.import_secs,
            self.import_peak_pss_mib,
            self.pending,
            self.outbox_secs,
            self.outbox_listens_per_s,
            self.serve_peak_pss_mib
        );
        println!("\n| proposed budget (owner to decide) | proposed | measured | |\n|---|---:|---:|---|");
        for p in &self.proposals {
            println!(
                "| {} | {} | {} | {} |",
                p.name,
                p.proposed,
                p.measured,
                if p.within { "within" } else { "**over**" }
            );
        }
    }
}
