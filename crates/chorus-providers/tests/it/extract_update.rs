//! The extractor updater (DISCOVERY.md §5, G-161) against a fake PyPI, a fake installer and the
//! fake sidecar: verified downloads, the canary before the swap, the atomic swap, the watch's
//! rollback, the failed-set memory and the hold. No network, no uv.

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use chorus_domain::stream::ExtractorHealth;
use chorus_providers::extract::Extractor;
use chorus_providers::extract::launch::{Launch, Sandbox, which};
use chorus_providers::extract::protocol::{Search, SearchScope, SidecarProvider};
use chorus_providers::extract::update::canary::Probes;
use chorus_providers::extract::update::install::Installer;
use chorus_providers::extract::update::layout::{EnvName, Layout};
use chorus_providers::extract::update::pypi::{Channel, Package, Pypi, Sha256Hex};
use chorus_providers::extract::update::state::{EnvState, MemoryState, Stage};
use chorus_providers::extract::update::{Config, HoldChange, Outcome, UpdateAlert, UpdateError, Updater, set_hold};
use chorus_providers::stream::BoxFuture;
use serde_json::json;

/// The fake PyPI's catalogue: package → (version, wheel bytes, the digest it publishes).
type Catalogue = Arc<Mutex<HashMap<&'static str, (String, Vec<u8>, Option<String>)>>>;

#[derive(Clone)]
struct Fake {
    catalogue: Catalogue,
    /// yt-dlp's newest nightly, beside its stable release.
    nightly: Arc<Mutex<Option<String>>>,
    base: String,
}

async fn project(State(f): State<Fake>, UrlPath(name): UrlPath<String>) -> axum::response::Response {
    let cat = f.catalogue.lock().unwrap();
    let Some((version, _, digest)) = cat.get(name.as_str()) else { return StatusCode::NOT_FOUND.into_response() };
    let file = format!("{}-{version}-py3-none-any.whl", name.replace('-', "_"));
    let night = f.nightly.lock().unwrap().clone().filter(|_| name == "yt-dlp");
    let nightly: serde_json::Map<String, serde_json::Value> = night
        .map(|v| {
            let wheel = json!([{
                "filename": format!("yt_dlp-{v}-py3-none-any.whl"), "url": format!("{}/files/{name}", f.base),
                "packagetype": "bdist_wheel", "digests": {"sha256": digest.clone().unwrap_or_default()},
            }]);
            (v, wheel)
        })
        .into_iter()
        .collect();
    axum::Json(json!({
        "info": {"version": version},
        "releases": nightly,
        "urls": [
            {"filename": format!("{name}-{version}.tar.gz"), "url": "x", "packagetype": "sdist", "digests": {}},
            {"filename": file, "url": format!("{}/files/{name}", f.base), "packagetype": "bdist_wheel",
             "digests": digest.as_ref().map_or_else(|| json!({}), |d| json!({"sha256": d}))},
        ],
    }))
    .into_response()
}

async fn file(State(f): State<Fake>, UrlPath(name): UrlPath<String>) -> axum::response::Response {
    f.catalogue.lock().unwrap().get(name.as_str()).map(|(_, b, _)| b.clone()).unwrap_or_default().into_response()
}

/// The fake PyPI (also the canary's stream URL, `/stream`, which answers 206).
async fn fake_pypi() -> Fake {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let f = Fake { catalogue: Arc::default(), nightly: Arc::default(), base };
    let app = axum::Router::new()
        .route("/pypi/{name}/json", axum::routing::get(project))
        .route("/files/{name}", axum::routing::get(file))
        .route("/stream", axum::routing::get(|| async { (StatusCode::PARTIAL_CONTENT, vec![0_u8; 16]) }))
        .with_state(f.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    f
}

impl Fake {
    /// Publish `yt-dlp` at `version` (the other two stay put), with an honest digest.
    fn publish(&self, version: &str) {
        let mut cat = self.catalogue.lock().unwrap();
        for (name, v) in [("yt-dlp", version), ("ytmusicapi", "1.12.4"), ("yt-dlp-ejs", "0.9.0")] {
            let body = format!("wheel of {name} {v}").into_bytes();
            let digest = Sha256Hex::of(&body).to_string();
            cat.insert(name, (v.to_owned(), body, Some(digest)));
        }
    }
}

/// Makes an "environment" that runs the fake sidecar with the system Python; its behaviour is
/// the file `mode` inside it, which starts as `next_mode`.
#[derive(Debug, Default)]
struct FakeInstaller {
    next_mode: Mutex<String>,
    stream_url: String,
}

fn write_env(env: &Path, mode: &str, stream_url: &str) {
    std::fs::create_dir_all(env.join("bin")).unwrap();
    let python = which("python3").expect("python3 on PATH");
    // The launch points at the env's final name; the mode file is found relative to the script.
    let script = format!(
        "#!/bin/sh\nhere=$(dirname \"$0\")\nexport FAKE_MODE_FILE=\"$here/../mode\"\nexport FAKE_STREAM_URL='{stream_url}'\nexec '{}' \"$@\"\n",
        python.display()
    );
    let py = env.join("bin/python");
    std::fs::write(&py, script).unwrap();
    std::fs::set_permissions(&py, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(env.join("pyvenv.cfg"), "home = /usr/bin\n").unwrap();
    std::fs::write(env.join("mode"), mode).unwrap();
}

impl Installer for FakeInstaller {
    fn install<'a>(&'a self, env: &'a Path, wheels: &'a [PathBuf]) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            assert_eq!(wheels.len(), 3, "three verified wheels");
            assert!(wheels.iter().all(|w| w.is_file()));
            write_env(env, &self.next_mode.lock().unwrap(), &self.stream_url);
            Ok(())
        })
    }
}

fn fake_source() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/extract/fake")
}

struct Rig {
    pypi: Fake,
    installer: Arc<FakeInstaller>,
    updater: Arc<Updater>,
    extractor: Extractor,
    layout: Layout,
    state: MemoryState,
    _dir: tempfile::TempDir,
}

/// A server started on a baseline environment outside the updater's folder (the image's).
async fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let pypi = fake_pypi().await;
    let stream_url = format!("{}/stream", pypi.base);
    let baseline = dir.path().join("baseline");
    write_env(&baseline, "", &stream_url);
    let mut launch = Launch::for_env(&baseline, &fake_source(), &dir.path().join("cache"), Sandbox::None);
    launch.workers = 2;
    let extractor = Extractor::new(launch);
    let layout = Layout::new(&dir.path().join("extract"));
    let installer = Arc::new(FakeInstaller { next_mode: Mutex::new(String::new()), stream_url });
    let state = MemoryState::default();
    let mut cfg = Config::new(
        layout.clone(),
        Arc::new(state.clone()),
        Pypi::new(reqwest::Client::new(), &pypi.base),
        installer.clone(),
        reqwest::Client::new(),
    );
    cfg.watch_for = Duration::from_millis(200);
    let updater = Arc::new(Updater::new(cfg, extractor.clone()));
    Rig { pypi, installer, updater, extractor, layout, state, _dir: dir }
}

fn name(s: &str) -> EnvName {
    EnvName::parse(s).unwrap()
}

async fn search(x: &Extractor) {
    let q = Search { provider: SidecarProvider::YtMusic, query: "x".into(), scope: SearchScope::Songs, limit: 3 };
    let _ = x.ask(&q).await;
}

#[tokio::test]
async fn a_new_set_is_verified_canaried_swapped_watched_and_rolled_back_when_it_breaks() {
    let r = rig().await;
    r.pypi.publish("2026.12.6");

    // First run: a set of our own replaces the baseline.
    let first = r.updater.update_now().await.unwrap();
    let v1 = name("2026.12.6-1.12.4-0.9.0");
    assert_eq!(first, Outcome::Swapped { from: None, to: v1.clone() });
    assert_eq!(r.layout.current(), Some(v1.clone()));
    assert!(r.extractor.launch().env_dir.ends_with("envs/2026.12.6-1.12.4-0.9.0"), "the live sidecar moved");
    assert_eq!(r.updater.update_now().await.unwrap(), Outcome::UpToDate(v1.clone()));
    r.updater.watch_tick().await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    r.updater.watch_tick().await;
    assert_eq!(r.updater.status().await.watching, None, "the watch ended well");

    // A newer yt-dlp: swapped in, then it breaks in service → rolled back to v1, marked failed.
    r.pypi.publish("2026.12.20");
    let v2 = name("2026.12.20-1.12.4-0.9.0");
    assert_eq!(r.updater.update_now().await.unwrap(), Outcome::Swapped { from: Some(v1.clone()), to: v2.clone() });
    assert_eq!(r.layout.previous(), Some(v1.clone()));
    std::fs::write(r.layout.env(&v2).join("mode"), "broken").unwrap();
    for _ in 0..3 {
        search(&r.extractor).await;
    }
    assert!(matches!(r.extractor.status().health, ExtractorHealth::Broken { .. }));
    r.updater.watch_tick().await;
    assert_eq!(r.layout.current(), Some(v1.clone()), "rolled back");
    assert!(r.extractor.launch().env_dir.ends_with("envs/2026.12.6-1.12.4-0.9.0"));
    let status = r.updater.status().await;
    assert_eq!(status.failed, vec![v2.clone()]);
    assert!(
        matches!(&status.alerts[..], [UpdateAlert::RolledBack { from, to: Some(to), .. }] if *from == v2 && *to == v1),
        "{:?}",
        status.alerts
    );
    // The database mirror of the links: v2 went active, then failed; v1 active again.
    let moves: Vec<(String, EnvState)> = r.state.changes().into_iter().map(|c| (c.name.to_string(), c.state)).collect();
    assert!(moves.contains(&(v2.to_string(), EnvState::Active)), "{moves:?}");
    assert_eq!(moves.last(), Some(&(v2.to_string(), EnvState::Failed)), "{moves:?}");
    let stages: Vec<Stage> = status.history.iter().rev().map(|s| s.stage).collect();
    for want in [Stage::Check, Stage::Verify, Stage::Install, Stage::Canary, Stage::Swap, Stage::Watch, Stage::Rollback]
    {
        assert!(stages.contains(&want), "{want:?} logged: {stages:?}");
    }
    // The failed set isn't retried while it is the newest.
    assert_eq!(r.updater.update_now().await.unwrap(), Outcome::KnownBad(v2));
}

/// YouTube changed and no stable release mends it yet: last night's build does, until a newer stable one.
#[tokio::test]
async fn a_broken_extractor_takes_the_nightly_until_the_next_stable_release() {
    let r = rig().await;
    r.pypi.publish("2026.12.6");
    *r.pypi.nightly.lock().unwrap() = Some("2026.12.14.235905.dev0".into());
    let stable = name("2026.12.6-1.12.4-0.9.0");
    let swapped = r.updater.update_now().await.unwrap();
    assert_eq!(swapped, Outcome::Swapped { from: None, to: stable.clone() }, "a working one takes stable releases");
    assert_eq!(r.updater.update_now().await.unwrap(), Outcome::UpToDate(stable.clone()));

    std::fs::write(r.layout.env(&stable).join("mode"), "broken").unwrap();
    r.extractor.relaunch(r.extractor.launch()).await;
    for _ in 0..3 {
        search(&r.extractor).await;
    }
    let nightly = name("2026.12.14.235905.dev0-1.12.4-0.9.0");
    let mended = r.updater.update_now().await.unwrap();
    assert_eq!(mended, Outcome::Swapped { from: Some(stable), to: nightly.clone() });
    assert_eq!(r.updater.update_now().await.unwrap(), Outcome::UpToDate(nightly), "not back to the broken one");
    r.pypi.publish("2026.12.16");
    assert!(
        matches!(r.updater.update_now().await.unwrap(), Outcome::Swapped { to, .. } if to.as_str().starts_with("2026.12.16-"))
    );
}

#[tokio::test]
async fn a_failed_canary_keeps_the_running_set_and_alerts() {
    let r = rig().await;
    r.pypi.publish("2026.12.6");
    *r.installer.next_mode.lock().unwrap() = "noopus".into();
    let Outcome::CanaryFailed { env, report } = r.updater.update_now().await.unwrap() else { panic!("canary") };
    assert_eq!(env, name("2026.12.6-1.12.4-0.9.0"));
    assert_eq!(report.failures().iter().map(|p| p.probe.as_str()).collect::<Vec<_>>(), vec!["youtube resolve"]);
    assert_eq!(r.layout.current(), None, "nothing swapped");
    assert!(r.extractor.launch().env_dir.ends_with("baseline"));
    assert!(matches!(&r.updater.alerts().await[..], [UpdateAlert::CanaryFailed { .. }]));
}

#[tokio::test]
async fn a_probe_failing_on_the_old_set_too_is_the_targets_fault() {
    let r = rig().await;
    r.pypi.publish("2026.12.6");
    // The baseline can't resolve to Opus either: the target changed, not the extractor.
    std::fs::write(r.extractor.launch().env_dir.join("mode"), "noopus").unwrap();
    *r.installer.next_mode.lock().unwrap() = "noopus".into();
    assert!(matches!(r.updater.update_now().await.unwrap(), Outcome::Swapped { .. }));
    let canary = r.updater.status().await.history.into_iter().find(|s| s.stage == Stage::Canary).unwrap();
    assert!(canary.ok && canary.detail.contains("youtube resolve excused"), "{}", canary.detail);
}

/// What the running set can't do either, or while YouTube plays for nobody, isn't worth staying behind for.
#[tokio::test]
async fn a_set_that_loses_bandcamp_is_kept_out() {
    let r = rig().await;
    r.pypi.publish("2026.12.6");
    *r.installer.next_mode.lock().unwrap() = "nobandcamp".into();
    let Outcome::CanaryFailed { report, .. } = r.updater.update_now().await.unwrap() else { panic!("canary") };
    assert_eq!(report.failures().iter().map(|p| p.probe.as_str()).collect::<Vec<_>>(), ["bandcamp resolve"]);

    r.pypi.publish("2026.12.7");
    std::fs::write(r.extractor.launch().env_dir.join("mode"), "broken").unwrap();
    for _ in 0..3 {
        search(&r.extractor).await;
    }
    assert!(matches!(r.extractor.status().health, ExtractorHealth::Broken { .. }));
    assert!(matches!(r.updater.update_now().await.unwrap(), Outcome::Swapped { .. }));
}

#[tokio::test]
async fn a_much_slower_set_is_kept_out_unless_the_service_is_slow() {
    let r = rig().await;
    r.pypi.publish("2026.12.6");
    let probes = Probes { slow_ms: 1500, ..Probes::default() };
    std::fs::create_dir_all(&r.layout.root).unwrap();
    std::fs::write(r.layout.root.join("canary.json"), serde_json::to_vec(&probes).unwrap()).unwrap();
    *r.installer.next_mode.lock().unwrap() = "slow".into();
    let Outcome::CanaryFailed { report, .. } = r.updater.update_now().await.unwrap() else { panic!("canary") };
    let slow: Vec<&str> = report.failures().iter().map(|p| p.probe.as_str()).collect();
    assert_eq!(slow, ["youtube resolve", "soundcloud resolve", "bandcamp resolve"], "{}", report.summary());

    r.pypi.publish("2026.12.7");
    std::fs::write(r.extractor.launch().env_dir.join("mode"), "slow").unwrap();
    assert!(matches!(r.updater.update_now().await.unwrap(), Outcome::Swapped { .. }), "it is as slow today");
}

#[tokio::test]
async fn a_wrong_or_missing_digest_installs_nothing() {
    let r = rig().await;
    r.pypi.publish("2026.12.6");
    r.pypi.catalogue.lock().unwrap().get_mut("ytmusicapi").unwrap().2 = Some(Sha256Hex::of(b"other").to_string());
    assert!(matches!(r.updater.update_now().await, Err(UpdateError::Verify(_))));
    r.pypi.catalogue.lock().unwrap().get_mut("ytmusicapi").unwrap().2 = None;
    assert!(matches!(r.updater.update_now().await, Err(UpdateError::Verify(_))));
    assert!(!r.layout.envs().exists() || std::fs::read_dir(r.layout.envs()).unwrap().next().is_none());
    let latest = Pypi::new(reqwest::Client::new(), &r.pypi.base).latest(Package::YtDlp, Channel::Stable).await.unwrap();
    assert_eq!(latest.version.as_str(), "2026.12.6");
    assert!(latest.filename.ends_with("-py3-none-any.whl"), "the wheel, not the sdist");
}

#[tokio::test]
async fn a_hold_stops_automatic_updates_until_released() {
    let r = rig().await;
    r.pypi.publish("2026.12.6");
    set_hold(&r.layout, &r.state, "admin", HoldChange::Hold { reason: Some("testing".into()) }).await.unwrap();
    assert!(matches!(r.updater.update_now().await.unwrap(), Outcome::Held(h) if h.by == "admin"));
    assert!(r.updater.alerts().await.iter().any(|a| matches!(a, UpdateAlert::Held { .. })));
    set_hold(&r.layout, &r.state, "admin", HoldChange::Release).await.unwrap();
    assert!(matches!(r.updater.update_now().await.unwrap(), Outcome::Swapped { .. }));
}

/// YouTube refuses the address, not the new set: it stays (2026-12-25: one was taken back for it, for good).
#[tokio::test]
async fn a_set_is_not_blamed_for_youtubes_refusals() {
    let r = rig().await;
    r.pypi.publish("2026.12.6");
    let Outcome::Swapped { to, .. } = r.updater.update_now().await.unwrap() else { panic!() };
    std::fs::write(r.layout.env(&to).join("mode"), "refused").unwrap();
    for _ in 0..12 {
        search(&r.extractor).await;
    }
    let counted = r.extractor.status().counters;
    assert_eq!((counted.answers >= 12, counted.failures), (true, 0), "{counted:?}");
    r.updater.watch_tick().await;
    assert_eq!(r.layout.current(), Some(to));
    assert_eq!(r.updater.status().await.failed, Vec::<EnvName>::new());
}
