//! The sidecar supervisor against a fake extractor (`tests/data/extract/fake`): typed answers,
//! warnings as health, deadlines, hangs, crashes and restarts, a protocol mismatch, and the
//! adapters' breaker isolating a broken provider. No yt-dlp, no network: the fake answers from
//! recorded answers of the real sidecar.

use std::path::PathBuf;
use std::time::Duration;

use chorus_domain::stream::{ExtractorHealth, ProviderId, RemoteKind, StreamRef, VideoId};
use chorus_providers::extract::launch::{Launch, Sandbox, which};
use chorus_providers::extract::protocol::{Search, SearchScope, SidecarProvider};
use chorus_providers::extract::{self, ExtractError, Extractor};
use chorus_providers::stream::guard::{BreakerPolicy, Guarded};
use chorus_providers::stream::youtube;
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
    let script = format!("#!/bin/sh\n{exports}\nexec '{}' \"$@\"\n", l.python.display());
    // Written by another process: a program that a test beside this one starts just then would inherit the file open
    // for writing, and it could not be run ("Text file busy").
    let write = r#"printf %s "$1" > "$0" && chmod 755 "$0""#;
    let written = std::process::Command::new("sh").args(["-c", write]).arg(&wrapper).arg(script).status().unwrap();
    assert!(written.success());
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
async fn slow_requests_alone_never_restart_a_process_that_answers_a_ping() {
    let dir = tempfile::tempdir().unwrap();
    let starts = dir.path().join("starts");
    let x = Extractor::new(launch_with(dir.path(), &[("FAKE_STARTS", starts.to_str().unwrap())]));
    x.start().await.unwrap();
    // Two searches past their 5 s deadline: the process is pinged, answers, and stays.
    for _ in 0..2 {
        assert!(matches!(x.ask(&search("hang")).await, Err(ExtractError::Timeout(_))));
    }
    assert_eq!(x.status().counters.restarts, 0);
    assert!(x.ask(&search("ok")).await.is_ok(), "the same process answers");
    assert_eq!(std::fs::read_to_string(&starts).unwrap().lines().count(), 1);
    x.shutdown().await;
}

#[tokio::test]
async fn a_process_that_answers_nothing_is_restarted() {
    let dir = tempfile::tempdir().unwrap();
    let starts = dir.path().join("starts");
    let x = Extractor::new(launch_with(dir.path(), &[("FAKE_STARTS", starts.to_str().unwrap())]));
    x.start().await.unwrap();
    // The frozen request was started; the next one never left the queue.
    assert!(matches!(x.ask(&search("freeze")).await, Err(ExtractError::Timeout(_))));
    assert!(matches!(x.ask(&search("ok")).await, Err(ExtractError::Queued(_))));
    assert_eq!(x.status().counters.restarts, 1, "the ping went unanswered");
    // While it backs off, requests are told it is busy (no provider's breaker counts that).
    let mut ok = false;
    for _ in 0..30 {
        match x.ask(&search("ok")).await {
            Ok(_) => {
                ok = true;
                break;
            }
            Err(e) => assert!(matches!(e, ExtractError::Busy(_)), "{e:?}"),
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(ok, "the extractor came back");
    assert_eq!(std::fs::read_to_string(&starts).unwrap().lines().count(), 2);
    x.shutdown().await;
}

/// An update must not leave the apps without a way to YouTube until somebody asks the new environment something.
#[tokio::test]
async fn what_apps_look_up_with_outlasts_a_change_of_environment() {
    let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let x = Extractor::new(launch_with(old.path(), &[("FAKE_CLIENT", "101")]));
    let ids = || x.look_up_clients().iter().map(|c| c.name_id).collect::<Vec<_>>();
    assert_eq!(ids(), [0; 0], "nothing ran yet");
    x.start().await.unwrap();
    assert_eq!(ids(), [101]);
    x.relaunch(launch_with(new.path(), &[("FAKE_CLIENT", "28")])).await;
    assert_eq!(x.status().versions, None, "the new one hasn't started");
    assert_eq!(ids(), [101]);
    x.start().await.unwrap();
    assert_eq!(ids(), [28]);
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

/// Requests in flight when the process dies all fail, but the death is booked once: one restart, one
/// backoff step (six in flight had counted six and pushed the next start to the backoff's cap).
#[tokio::test]
async fn a_crash_with_requests_in_flight_is_one_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut l = launch(dir.path());
    l.workers = 4;
    let x = Extractor::new(l);
    x.start().await.unwrap();
    let (stall, crash) = (search("hang"), search("crash"));
    let (both, killed) = tokio::join!(
        async {
            let (a, b) = tokio::join!(x.ask(&stall), x.ask(&stall));
            [a.unwrap_err(), b.unwrap_err()]
        },
        async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            x.ask(&crash).await.unwrap_err()
        },
    );
    assert_eq!(both, [ExtractError::Crashed, ExtractError::Crashed]);
    assert_eq!(killed, ExtractError::Crashed);
    assert_eq!(x.status().counters.restarts, 1);
    assert!(!matches!(x.status().health, ExtractorHealth::Broken { .. }), "one death is no broken extractor");
    x.shutdown().await;
}

#[tokio::test]
async fn a_protocol_mismatch_or_a_missing_interpreter_is_broken_health_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let x = Extractor::new(launch_with(dir.path(), &[("FAKE_PROTOCOL", "99")]));
    assert!(matches!(x.start().await, Err(ExtractError::NotStarted(m)) if m.contains("protocol 99")));
    assert!(matches!(x.status().health, ExtractorHealth::Broken { .. }));
    // During the backoff, requests fail fast as Busy: the sidecar's trouble, not a provider's.
    assert!(matches!(x.ask(&search("ok")).await, Err(ExtractError::Busy(_))));

    let mut l = launch(dir.path());
    l.python = dir.path().join("no-such-python");
    let x = Extractor::new(l);
    assert!(matches!(x.start().await, Err(ExtractError::NotStarted(_))));
}

/// Review B1: every worker stuck in a call that never returns, while the reader thread still
/// answers. The old ping (a `version` on the reader thread) was answered, so the process was
/// kept and every request after timed out forever; the load in the ping answer gets it killed.
#[tokio::test]
async fn stuck_workers_are_restarted_though_the_process_answers_pings() {
    let dir = tempfile::tempdir().unwrap();
    let starts = dir.path().join("starts");
    let x = Extractor::new(launch_with(dir.path(), &[("FAKE_STARTS", starts.to_str().unwrap())]));
    x.start().await.unwrap();
    let wedge = search("wedge");
    let (a, b) = tokio::join!(x.ask(&wedge), x.ask(&wedge));
    assert!(matches!(a, Err(ExtractError::Timeout(_))), "{a:?}");
    assert!(matches!(b, Err(ExtractError::Timeout(_))), "{b:?}");
    assert_eq!(x.status().counters.restarts, 1, "the ping showed every worker stuck");
    let mut back = false;
    for _ in 0..30 {
        if x.ask(&search("ok")).await.is_ok() {
            back = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(back, "a fresh process answers");
    assert_eq!(std::fs::read_to_string(&starts).unwrap().lines().count(), 2);
    x.shutdown().await;
}

/// Review R6: a request that waited out its deadline behind busy workers is the sidecar's
/// trouble: `Queued`, which no provider's breaker counts, not the provider's `Timeout`. Workers
/// busy for seconds are loaded, not stuck: the process is kept.
#[tokio::test]
async fn a_request_queued_behind_busy_workers_is_busy_not_a_provider_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let x = Extractor::new(launch(dir.path()));
    x.start().await.unwrap();
    let stall = search("stall");
    let both = tokio::join!(x.ask(&stall), x.ask(&stall));
    assert!(matches!(both, (Err(ExtractError::Timeout(_)), Err(ExtractError::Timeout(_)))), "{both:?}");
    assert_eq!(x.status().counters.restarts, 0, "busy for seconds is not stuck");
    let ytm = YtMusic::new(x.clone());
    let query = SearchQuery::new("karma police", 5).unwrap();
    let refused = ytm.search(&query, Kinds::TRACKS).await.unwrap_err();
    assert!(matches!(refused, StreamError::Busy(..)), "{refused:?}");
    assert!(!refused.trips_breaker());
    x.shutdown().await;
}

/// Review B2: work that can wait takes a worker only while another stays free, and fails at
/// once instead of queueing in front of a person's search.
#[tokio::test]
async fn background_requests_never_take_the_last_free_worker() {
    let dir = tempfile::tempdir().unwrap();
    let x = Extractor::new(launch(dir.path()));
    x.start().await.unwrap();
    assert!(extract::background(x.ask(&search("ok"))).await.is_ok(), "both workers free");
    let busy = {
        let x = x.clone();
        tokio::spawn(async move { x.ask(&search("hang")).await })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    let t = std::time::Instant::now();
    let e = extract::background(x.ask(&search("ok"))).await.unwrap_err();
    assert!(matches!(e, ExtractError::Busy(_)), "{e:?}");
    assert!(t.elapsed() < Duration::from_secs(1), "refused at once, not queued");
    assert!(x.ask(&search("ok")).await.is_ok(), "a person still gets the free worker");
    let _ = busy.await;
    x.shutdown().await;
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
    let yt = youtube::new(x.clone());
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
    // Two supervisors: one whose provider answers only breakage, one healthy. (A sidecar that
    // can't start is no provider's failure: it backs off by itself, as `Busy`.)
    let mode = dir.path().join("mode");
    std::fs::write(&mode, "broken").unwrap();
    std::fs::create_dir_all(dir.path().join("dead")).unwrap();
    let dead = launch_with(&dir.path().join("dead"), &[("FAKE_MODE_FILE", mode.to_str().unwrap())]);
    let policy = BreakerPolicy { failures: 2, window: Duration::from_secs(60), open_for: Duration::from_secs(300) };
    let broken = Guarded::with_policy(youtube::new(Extractor::new(dead)), policy, 100);
    let healthy = Guarded::with_policy(YtMusic::new(Extractor::new(launch(dir.path()))), policy, 100);
    let q = SearchQuery::new("karma police", 5).unwrap();
    for _ in 0..2 {
        assert!(matches!(broken.search(&q, Kinds::TRACKS).await, Err(StreamError::Broken(..))));
    }
    assert!(matches!(broken.search(&q, Kinds::TRACKS).await, Err(StreamError::CircuitOpen(ProviderId::YouTube, ..))));
    assert!(matches!(broken.health().await.state, ProviderState::Paused { .. }));
    assert_ne!(healthy.search(&q, Kinds::TRACKS).await.unwrap().len(), 0);
}
