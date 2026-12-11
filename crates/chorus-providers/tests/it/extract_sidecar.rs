//! The sidecar supervisor against a fake extractor (`tests/data/extract/fake`): typed answers,
//! warnings as health, deadlines, hangs, crashes and restarts, a protocol mismatch, and the
//! adapters' breaker isolating a broken provider. No yt-dlp, no network: the fake answers from
//! recorded answers of the real sidecar.

use std::path::PathBuf;
use std::time::Duration;

use chorus_domain::stream::{ExtractorHealth, ProviderId, RemoteKind, StreamRef, VideoId};
use chorus_providers::extract::launch::{Launch, Sandbox, which};
use chorus_providers::extract::protocol::{Search, SearchScope, SidecarProvider};
use chorus_providers::extract::{ExtractError, Extractor};
use chorus_providers::stream::guard::{BreakerPolicy, Guarded};
use chorus_providers::stream::youtube::YouTube;
use chorus_providers::stream::ytmusic::YtMusic;
use chorus_providers::stream::{Kinds, ProviderState, SearchQuery, StreamError, StreamProvider};

fn fake_source() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/extract/fake")
}

/// A launch of the fake with the system Python, no sandbox, and `env` set for the fake.
fn launch(dir: &std::path::Path) -> Launch {
    let python = which("python3").expect("python3 on PATH (the fake extractor is a Python script)");
    Launch {
        python,
        env_dir: dir.to_owned(),
        python_home: None,
        source: fake_source(),
        cache_dir: dir.join("cache"),
        js: "deno".into(),
        sandbox: Sandbox::None,
        memory_cap: 512 * 1024 * 1024,
        workers: 2,
    }
}

fn search(q: &str) -> Search {
    Search { provider: SidecarProvider::YtMusic, query: q.into(), scope: SearchScope::Songs, limit: 5 }
}

/// The supervisor clears the environment, so the fake's knobs are exported by a wrapper script
/// that then runs the real interpreter.
fn launch_with(dir: &std::path::Path, vars: &[(&str, &str)]) -> Launch {
    let mut l = launch(dir);
    let wrapper = dir.join("python-wrapper");
    let exports: String = vars.iter().map(|(k, v)| format!("export {k}='{v}'")).collect::<Vec<_>>().join("\n");
    std::fs::write(&wrapper, format!("#!/bin/sh\n{exports}\nexec '{}' \"$@\"\n", l.python.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    l.python = wrapper;
    l
}

#[tokio::test]
async fn answers_are_typed_and_warnings_become_health() {
    let dir = tempfile::tempdir().unwrap();
    let x = Extractor::new(launch(dir.path()));
    let v = x.start().await.unwrap();
    assert_eq!(v.yt_dlp.as_deref(), Some("2026.12.06"));
    let a = x.ask(&search("karma police")).await.unwrap();
    assert_eq!(a.value.items[0].kind, RemoteKind::Song);
    assert_eq!(a.warnings, Vec::<String>::new());
    assert_eq!(x.status().health, ExtractorHealth::Ok);

    let a = x.ask(&search("warn")).await.unwrap();
    assert_eq!(a.warnings.len(), 1);
    assert!(matches!(x.status().health, ExtractorHealth::Degraded { .. }));
    assert_eq!(x.status().counters.degraded, 1);

    // A garbage line is logged and skipped; the answer after it still arrives.
    assert!(x.ask(&search("garbage")).await.is_ok());

    // Three extractor-class failures in a row: Broken.
    for _ in 0..3 {
        assert!(matches!(x.ask(&search("broken")).await, Err(ExtractError::Extractor(_))));
    }
    assert!(matches!(x.status().health, ExtractorHealth::Broken { .. }));
    // One good answer clears it (back to Degraded: the warning is still recent).
    x.ask(&search("ok")).await.unwrap();
    assert!(matches!(x.status().health, ExtractorHealth::Degraded { .. }));
    x.shutdown().await;
}

#[tokio::test]
async fn a_hang_times_out_and_two_restart_the_process() {
    let dir = tempfile::tempdir().unwrap();
    let starts = dir.path().join("starts");
    let x = Extractor::new(launch_with(dir.path(), &[("FAKE_STARTS", starts.to_str().unwrap())]));
    x.start().await.unwrap();
    // The search deadline is 5 s: two hangs in a row, then the process is killed.
    for _ in 0..2 {
        assert!(matches!(x.ask(&search("hang")).await, Err(ExtractError::Timeout(_))));
    }
    assert_eq!(x.status().counters.restarts, 1);
    // The next request waits out the 1 s backoff, then starts a new process.
    let mut ok = false;
    for _ in 0..30 {
        if x.ask(&search("ok")).await.is_ok() {
            ok = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(ok, "the extractor came back");
    assert_eq!(std::fs::read_to_string(&starts).unwrap().lines().count(), 2);
    x.shutdown().await;
}

#[tokio::test]
async fn a_crash_fails_the_request_in_flight_and_the_next_one_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let x = Extractor::new(launch(dir.path()));
    x.start().await.unwrap();
    assert_eq!(x.ask(&search("crash")).await.unwrap_err(), ExtractError::Crashed);
    let mut back = false;
    for _ in 0..30 {
        if x.ask(&search("ok")).await.is_ok() {
            back = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(back);
    assert_eq!(x.status().counters.restarts, 1);
    x.shutdown().await;
}

#[tokio::test]
async fn a_protocol_mismatch_or_a_missing_interpreter_is_broken_health_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let x = Extractor::new(launch_with(dir.path(), &[("FAKE_PROTOCOL", "99")]));
    assert!(matches!(x.start().await, Err(ExtractError::Unavailable(m)) if m.contains("protocol 99")));
    assert!(matches!(x.status().health, ExtractorHealth::Broken { .. }));
    // During the backoff, requests fail fast as Unavailable.
    assert!(matches!(x.ask(&search("ok")).await, Err(ExtractError::Unavailable(_))));

    let mut l = launch(dir.path());
    l.python = dir.path().join("no-such-python");
    let x = Extractor::new(l);
    assert!(matches!(x.start().await, Err(ExtractError::Unavailable(_))));
}

#[tokio::test]
async fn the_adapters_turn_answers_into_typed_hits() {
    let dir = tempfile::tempdir().unwrap();
    let x = Extractor::new(launch(dir.path()));
    let ytm = YtMusic::new(x.clone());
    let q = SearchQuery::new("karma police", 5).unwrap();
    let hits = ytm.search(&q, Kinds::TRACKS).await.unwrap();
    assert_eq!(hits[0].title, "Karma Police");
    assert_eq!(hits[0].album.as_deref(), Some("OK Computer"));
    assert_eq!(hits[0].provider(), ProviderId::YtMusic);
    let yt = YouTube::new(x.clone());
    let hits = yt.search(&q, Kinds::ALL).await.unwrap();
    assert!(hits.iter().all(|h| h.provider() == ProviderId::YouTube));
    let r = ytm.resolve(&StreamRef::YtMusic(VideoId::parse("4IJI6soiQhI").unwrap())).await.unwrap();
    assert_eq!((r.codec.as_deref(), r.bitrate_kbps), (Some("opus"), Some(135)));
    assert!(r.expires_at.is_some());
    assert_eq!(ytm.health().await.state, ProviderState::Ok);
    x.shutdown().await;
}

#[tokio::test]
async fn a_dead_provider_opens_its_breaker_without_touching_the_other() {
    let dir = tempfile::tempdir().unwrap();
    // Two supervisors: one whose interpreter doesn't exist (a dead provider), one healthy.
    let mut dead = launch(dir.path());
    dead.python = dir.path().join("no-such-python");
    let policy = BreakerPolicy { failures: 2, window: Duration::from_secs(60), open_for: Duration::from_secs(300) };
    let broken = Guarded::with_policy(YouTube::new(Extractor::new(dead)), policy, 100);
    let healthy = Guarded::with_policy(YtMusic::new(Extractor::new(launch(dir.path()))), policy, 100);
    let q = SearchQuery::new("karma police", 5).unwrap();
    for _ in 0..2 {
        assert!(matches!(broken.search(&q, Kinds::TRACKS).await, Err(StreamError::Unavailable(..))));
    }
    assert!(matches!(broken.search(&q, Kinds::TRACKS).await, Err(StreamError::CircuitOpen(ProviderId::YouTube, _))));
    assert!(matches!(broken.health().await.state, ProviderState::Paused { .. }));
    assert_ne!(healthy.search(&q, Kinds::TRACKS).await.unwrap().len(), 0);
}
