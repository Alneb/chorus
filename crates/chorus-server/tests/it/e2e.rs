//! End to end: the real `chorusd` binary against mock ListenBrainz and Last.fm servers on
//! loopback (never the real services, never real credentials).
//!
//! One scenario, in order, as a person would live it:
//! 1. `user add`, `device add` (a scrobbler key), `sink lb set` (validated against the mock),
//!    `sink lastfm link` (web auth: the mock approves on the second poll);
//! 2. `serve`; a listen via `/1/submit-listens` reaches both services exactly once, and
//!    "playing now" reaches both;
//! 3. ListenBrainz down → the listen waits; back up + `sink retry` → delivered once;
//! 4. ListenBrainz revokes the token → the account needs new credentials and later listens
//!    are held without any request (Last.fm keeps getting them);
//! 5. `import` of a history file twice → the same count both times, nothing forwarded;
//! 6. SIGTERM → the server and its delivery task stop cleanly.
//!
//! A second scenario covers likes and deletes against a scanned library (one tagged WAV): a
//! Subsonic star reaches ListenBrainz feedback and Last.fm love exactly once, unstar removes
//! both, and a deleted listen becomes one LB `delete-listen` while Last.fm is left untouched.
//!
//! A third covers linking (never the real MusicBrainz: a mock): with `--musicbrainz`, "resolve"
//! wakes the sweep, which links a text the library couldn't through MusicBrainz's MBID; a text
//! MusicBrainz doesn't know stays unlinked until `chorusd listens link` links it by hand.

use crate::mock;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use mock::{Mock, Seen, ok};
use serde_json::json;

const LB_TOKEN: &str = "test-lb-token-not-real";

struct Env {
    dir: tempfile::TempDir,
    lb: Mock,
    lfm: Mock,
}

impl Env {
    fn db(&self) -> PathBuf {
        self.dir.path().join("chorus.db")
    }

    /// `chorusd` with the database and the mock services' flags, and no environment leaking in.
    fn chorusd(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_chorusd"));
        for (k, _) in std::env::vars() {
            if k.starts_with("CHORUS_") {
                c.env_remove(k);
            }
        }
        // Lookups are on by default: never musicbrainz.org, lrclib.net, listenbrainz.org or wikidata.org
        // from a test (the linking test turns MusicBrainz on against its mock with `--musicbrainz`).
        c.env("RUST_LOG", "info")
            .env("CHORUS_MUSICBRAINZ", "false")
            .env("CHORUS_LRCLIB", "false")
            .env("CHORUS_GENIUS", "false")
            .env("CHORUS_SIMILAR_ARTISTS", "false")
            .env("CHORUS_WIKIDATA", "false")
            .arg("--db")
            .arg(self.db())
            .args(["--lb-url", &self.lb.base])
            .args(["--lastfm-url", &format!("{}/2.0/", self.lfm.base)])
            .args(["--lastfm-auth-url", "https://auth.example.invalid/api/auth/"])
            .args(["--lastfm-api-key", "test-api-key"])
            .arg("--lastfm-secret-file")
            .arg(self.dir.path().join("lastfm.secret"));
        c
    }

    fn run(&self, args: &[&str]) -> String {
        let out = self.chorusd().args(args).output().unwrap();
        ok_output(args, &out)
    }

    fn run_stdin(&self, args: &[&str], stdin: &str) -> String {
        let mut child = self
            .chorusd()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        ok_output(args, &child.wait_with_output().unwrap())
    }

    /// Start `chorusd serve` on a free loopback port (outbox pass every second) and wait until
    /// it answers. Its log (tracing writes to stdout) goes to `serve.log`: a pipe nobody reads
    /// would block the server once full.
    async fn serve(&self, library: &Path) -> (Serving, String) {
        self.serve_with(library, &[]).await
    }

    /// [`Self::serve`] with extra flags.
    async fn serve_with(&self, library: &Path, extra: &[&str]) -> (Serving, String) {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let log = std::fs::File::create(self.dir.path().join("serve.log")).unwrap();
        let child = self
            .chorusd()
            .args(["serve", "--root"])
            .arg(library)
            .args(["--listen", &format!("127.0.0.1:{port}"), "--outbox-interval-secs", "1"])
            .args(extra)
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let server = Serving(child);
        let base = format!("http://127.0.0.1:{port}");
        let deadline = Instant::now() + Duration::from_secs(30);
        while reqwest::get(format!("{base}/1/validate-token")).await.is_err() {
            assert!(Instant::now() < deadline, "chorusd did not start");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        (server, base)
    }

    fn sink_list(&self) -> String {
        self.run(&["sink", "list"])
    }
}

/// A running `chorusd serve`, stopped whatever happens: std leaves a child running when its handle is
/// dropped, so a failed assertion used to leave a server behind (and with it the build lock's inherited
/// descriptor, 2026-12-13).
struct Serving(std::process::Child);

impl Drop for Serving {
    fn drop(&mut self) {
        // Both do nothing after a test's own `wait`.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_dropped_server_is_stopped() {
    let mut running = Command::new("sleep").arg("60").stdout(Stdio::piped()).spawn().unwrap();
    let mut out = running.stdout.take().unwrap();
    let started = Instant::now();
    drop(Serving(running));
    // Its end of the pipe closes only with the process.
    std::io::Read::read_to_end(&mut out, &mut Vec::new()).unwrap();
    assert!(started.elapsed() < Duration::from_secs(30));
}

fn ok_output(args: &[&str], out: &Output) -> String {
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "chorusd {args:?} failed:\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    stdout
}

/// Wait until `cond` holds (checked every 100 ms), or fail after `secs`.
async fn until(what: &str, secs: u64, mut cond: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while !cond() {
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn lb_listens(m: &Mock, kind: &str, title: &str) -> usize {
    m.seen()
        .iter()
        .filter(|s| s.path == "/1/submit-listens" && s.body.contains(title))
        .filter(|s| s.json()["listen_type"] == kind || (kind == "listens" && s.json()["listen_type"] != "playing_now"))
        .count()
}

fn lfm_calls(m: &Mock, method: &str, title: &str) -> usize {
    m.seen()
        .iter()
        .filter(|s| s.param("method").as_deref() == Some(method))
        .filter(|s| s.form().iter().any(|(k, v)| k.starts_with("track") && v == title))
        .count()
}

fn lb_answer(status: &AtomicU16, s: &Seen) -> mock::Reply {
    if s.path == "/1/validate-token" {
        return ok(r#"{"code":200,"message":"Token valid.","valid":true,"user_name":"synthetic-lb-user"}"#);
    }
    match status.load(Ordering::SeqCst) {
        200 => ok(r#"{"status":"ok"}"#),
        code => (StatusCode::from_u16(code).unwrap(), Vec::new(), r#"{"code":0,"error":"mock says no"}"#.to_owned()),
    }
}

fn lfm_answer(polls: &AtomicUsize, s: &Seen) -> mock::Reply {
    match s.param("method").as_deref() {
        Some("auth.getToken") => ok(r#"{"token":"test-request-token"}"#),
        // Not approved on the first poll, approved on the second.
        Some("auth.getSession") if polls.fetch_add(1, Ordering::SeqCst) == 0 => {
            ok(r#"{"error":14,"message":"This token has not been authorized"}"#)
        }
        Some("auth.getSession") => {
            ok(r#"{"session":{"name":"synthetic-lfm-user","key":"test-session-key","subscriber":0}}"#)
        }
        Some("track.scrobble") => {
            let n = s.form().iter().filter(|(k, _)| k.starts_with("track[")).count();
            let items: Vec<_> = (0..n).map(|_| json!({"ignoredMessage": {"code": "0", "#text": ""}})).collect();
            ok(&json!({"scrobbles": {"@attr": {"accepted": n, "ignored": 0}, "scrobble": items}}).to_string())
        }
        _ => ok(r#"{"nowplaying":{}}"#),
    }
}

async fn submit(http: &reqwest::Client, base: &str, key: &str, kind: &str, title: &str, ago_s: u64) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let mut listen =
        json!({"track_metadata": {"artist_name": "Burial", "track_name": title, "release_name": "Untrue"}});
    if kind != "playing_now" {
        listen["listened_at"] = json!(now - ago_s);
    }
    let resp = http
        .post(format!("{base}/1/submit-listens"))
        .header("Authorization", format!("Token {key}"))
        .json(&json!({"listen_type": kind, "payload": [listen]}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200, "{:?}", resp.text().await);
}

fn import_counts(out: &str) -> (u64, u64) {
    // "owner: N listens imported, M already there (…)"
    let last = out.lines().last().unwrap();
    let nums: Vec<u64> = last.split(|c: char| !c.is_ascii_digit()).filter_map(|w| w.parse().ok()).collect();
    (nums[0], nums[1])
}

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../chorus-providers/tests/data").join(rel)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn listens_flow_out_to_both_services_and_survive_outages_and_revocation() {
    let lb_status = Arc::new(AtomicU16::new(200));
    let status = lb_status.clone();
    let lb = Mock::start(move |s| lb_answer(&status, s)).await;
    let polls = Arc::new(AtomicUsize::new(0));
    let lfm = Mock::start(move |s| lfm_answer(&polls, s)).await;
    let env = Env { dir: tempfile::tempdir().unwrap(), lb, lfm };
    std::fs::write(env.dir.path().join("lastfm.secret"), "test-shared-secret\n").unwrap();
    let library = env.dir.path().join("library");
    std::fs::create_dir(&library).unwrap();

    // 1. Accounts and credentials.
    env.run(&["user", "add", "owner", "--admin"]);
    let added = env.run(&["device", "add", "--user", "owner", "--name", "pano", "--kind", "scrobbler"]);
    let key = added.split_whitespace().find(|w| w.starts_with("chk_")).expect("an API key").to_owned();
    let out = env.run_stdin(&["sink", "lb", "set", "owner", "--token-stdin"], &format!("{LB_TOKEN}\n"));
    assert!(out.contains("synthetic-lb-user"), "{out}");
    assert!(env.lb.seen()[0].header("authorization").unwrap().ends_with(LB_TOKEN), "validated before saving");
    let out = env.run(&["sink", "lastfm", "link", "owner", "--poll-secs", "1", "--timeout-secs", "30"]);
    assert!(
        out.contains("https://auth.example.invalid/api/auth/?api_key=test-api-key&token=test-request-token"),
        "{out}"
    );
    assert!(out.contains("synthetic-lfm-user"), "{out}");
    let db_bytes = std::fs::read(env.db()).unwrap();
    for secret in [LB_TOKEN, "test-session-key"] {
        let found = db_bytes.windows(secret.len()).any(|w| w == secret.as_bytes());
        assert!(!found, "{secret} is stored in plain text");
    }

    // 2. Serve; a listen reaches both, once; now playing reaches both.
    let (mut server, base) = env.serve(&library).await;
    let http = reqwest::Client::new();
    submit(&http, &base, &key, "single", "Archangel", 300).await;
    until("Archangel at both services", 20, || {
        lb_listens(&env.lb, "listens", "Archangel") == 1 && lfm_calls(&env.lfm, "track.scrobble", "Archangel") == 1
    })
    .await;
    submit(&http, &base, &key, "playing_now", "Near Dark", 0).await;
    until("now playing at both", 20, || {
        lb_listens(&env.lb, "playing_now", "Near Dark") == 1
            && lfm_calls(&env.lfm, "track.updateNowPlaying", "Near Dark") == 1
    })
    .await;
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(lb_listens(&env.lb, "listens", "Archangel"), 1, "never twice");
    assert_eq!(lfm_calls(&env.lfm, "track.scrobble", "Archangel"), 1, "never twice");

    // 3. ListenBrainz down: the listen waits; back up and retried now: delivered once.
    lb_status.store(503, Ordering::SeqCst);
    submit(&http, &base, &key, "single", "Ghost Hardware", 240).await;
    until("a failed attempt", 20, || lb_listens(&env.lb, "listens", "Ghost Hardware") == 1).await;
    until("Last.fm unaffected", 20, || lfm_calls(&env.lfm, "track.scrobble", "Ghost Hardware") == 1).await;
    let list = env.sink_list();
    assert!(
        list.lines().any(|l| l.contains("listenbrainz") && l.contains("pending 1") && l.contains("transient")),
        "{list}"
    );
    lb_status.store(200, Ordering::SeqCst);
    env.run(&["sink", "retry", "owner", "lb"]);
    until("the retry", 20, || lb_listens(&env.lb, "listens", "Ghost Hardware") == 2).await;
    until("sent", 10, || env.sink_list().lines().any(|l| l.contains("listenbrainz") && l.contains("sent 2 pending 0")))
        .await;

    // 4. The token is revoked at ListenBrainz: held, and no more requests with it.
    lb_status.store(401, Ordering::SeqCst);
    submit(&http, &base, &key, "single", "Etched Headplate", 180).await;
    until("the refused attempt", 20, || lb_listens(&env.lb, "listens", "Etched Headplate") == 1).await;
    until("needs new credentials", 10, || env.sink_list().contains("NEEDS NEW CREDENTIALS")).await;
    let lb_requests = env.lb.seen().len();
    submit(&http, &base, &key, "single", "Shell of Light", 120).await;
    until("Last.fm still gets listens", 20, || lfm_calls(&env.lfm, "track.scrobble", "Shell of Light") == 1).await;
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(env.lb.seen().len(), lb_requests, "nothing is sent with a revoked token");
    let list = env.sink_list();
    assert!(list.lines().any(|l| l.contains("listenbrainz") && l.contains("held 2")), "{list}");

    // 5. Importing a history twice: the same listens, never forwarded.
    let (lb_before, lfm_before) = (env.lb.seen().len(), env.lfm.seen().len());
    let history = fixture("listenbrainz/listens/2023/11.jsonl");
    let history = history.to_str().unwrap();
    let (stored, known) = import_counts(&env.run(&["import", "listenbrainz", "owner", history]));
    assert!(stored > 0 && known == 0, "first import: {stored} stored, {known} known");
    let again = import_counts(&env.run(&["import", "listenbrainz", "owner", history]));
    assert_eq!(again, (0, stored), "a second import stores nothing new");
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!((env.lb.seen().len(), env.lfm.seen().len()), (lb_before, lfm_before), "imports are never forwarded");

    // 6. A clean stop.
    let pid = server.0.id().to_string();
    assert!(Command::new("kill").args(["-TERM", &pid]).status().unwrap().success());
    let status = server.0.wait().unwrap();
    let log = std::fs::read_to_string(env.dir.path().join("serve.log")).unwrap();
    assert!(status.success(), "{log}");
    assert!(log.contains("outbox delivery stopped"), "{log}");
    for secret in [LB_TOKEN, "test-session-key", "test-shared-secret"] {
        assert!(!log.contains(secret), "{secret} in the log");
    }
}

/// A one-second silent WAV with ID3 tags (title, artist, album, recording MBID): a real file the
/// scanner indexes, written without ffmpeg.
fn tagged_wav(path: &Path, title: &str, mbid: &str) {
    use lofty::config::WriteOptions;
    use lofty::file::TaggedFileExt;
    use lofty::tag::{Accessor, ItemKey, Tag, TagExt, TagType};
    let (rate, samples) = (8_000_u32, 8_000_u32);
    let data = samples * 2;
    let mut wav = Vec::with_capacity(44 + data as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1_u16.to_le_bytes()); // mono
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * 2).to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    wav.resize(44 + data as usize, 0);
    std::fs::write(path, wav).unwrap();
    let mut tag = Tag::new(TagType::Id3v2);
    tag.set_title(title.to_owned());
    tag.set_artist("Caribou".to_owned());
    tag.set_album("Swim".to_owned());
    assert!(tag.insert_text(ItemKey::MusicBrainzRecordingId, mbid.to_owned()));
    tag.save_to_path(path, WriteOptions::default()).unwrap();
    let back = lofty::read_from_path(path).unwrap();
    assert_eq!(back.primary_tag().or(back.first_tag()).and_then(Accessor::title).as_deref(), Some(title));
}

fn lb_feedback(m: &Mock, score: i64) -> Vec<serde_json::Value> {
    m.seen()
        .iter()
        .filter(|s| s.path == "/1/feedback/recording-feedback")
        .map(Seen::json)
        .filter(|v| v["score"] == score)
        .collect()
}

fn lb_likes_answer(s: &Seen, listened_at: &AtomicU64) -> mock::Reply {
    match s.path.as_str() {
        "/1/validate-token" => {
            ok(r#"{"code":200,"message":"Token valid.","valid":true,"user_name":"synthetic-lb-user"}"#)
        }
        // The read-back a delete starts with: the listen as LB would list it, with its MSID.
        "/1/user/synthetic-lb-user/listens" => ok(&json!({"payload": {"count": 1, "user_id": "synthetic-lb-user", "listens": [
            {"listened_at": listened_at.load(Ordering::SeqCst), "recording_msid": "11111111-2222-3333-4444-555555555555",
             "track_metadata": {"artist_name": "Burial", "track_name": "Archangel"}}]}})
        .to_string()),
        _ => ok(r#"{"status":"ok"}"#),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn likes_and_deletes_reach_the_services_once() {
    const MBID: &str = "4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e";
    let listened_at = Arc::new(AtomicU64::new(0));
    let at = listened_at.clone();
    let lb = Mock::start(move |s| lb_likes_answer(s, &at)).await;
    let polls = Arc::new(AtomicUsize::new(0));
    let lfm = Mock::start(move |s| lfm_answer(&polls, s)).await;
    let env = Env { dir: tempfile::tempdir().unwrap(), lb, lfm };
    std::fs::write(env.dir.path().join("lastfm.secret"), "test-shared-secret\n").unwrap();
    let library = env.dir.path().join("library");
    std::fs::create_dir_all(library.join("Caribou/Swim")).unwrap();
    tagged_wav(&library.join("Caribou/Swim/01 Odessa.wav"), "Odessa", MBID);

    env.run(&["user", "add", "owner", "--admin"]);
    let key_of = |out: &str| out.split_whitespace().find(|w| w.starts_with("chk_")).expect("an API key").to_owned();
    let pano = key_of(&env.run(&["device", "add", "--user", "owner", "--name", "pano", "--kind", "scrobbler"]));
    let app = key_of(&env.run(&["device", "add", "--user", "owner", "--name", "symfonium", "--kind", "subsonic_app"]));
    env.run_stdin(&["sink", "lb", "set", "owner", "--token-stdin"], &format!("{LB_TOKEN}\n"));
    env.run(&["sink", "lastfm", "link", "owner", "--poll-secs", "1", "--timeout-secs", "30"]);
    let scanned = env.run(&["scan", "--root", library.to_str().unwrap()]);
    assert!(scanned.contains('1'), "{scanned}");

    let (mut server, base) = env.serve(&library).await;
    let http = reqwest::Client::new();
    let rest = |method: &str, q: &str| format!("{base}/rest/{method}?apiKey={app}&f=json&v=1.16.1&c=e2e{q}");
    let songs: serde_json::Value = http.get(rest("search3", "&query=")).send().await.unwrap().json().await.unwrap();
    let song = songs["subsonic-response"]["searchResult3"]["song"][0].clone();
    assert_eq!(song["title"], "Odessa", "{songs}");
    let id = song["id"].as_str().unwrap().to_owned();

    // 1. Star in a Subsonic app: one LB feedback (by MBID, score 1) and one Last.fm love.
    let r: serde_json::Value = http.get(rest("star", &format!("&id={id}"))).send().await.unwrap().json().await.unwrap();
    assert_eq!(r["subsonic-response"]["status"], "ok", "{r}");
    until("love at both", 20, || {
        lb_feedback(&env.lb, 1).len() == 1 && lfm_calls(&env.lfm, "track.love", "Odessa") == 1
    })
    .await;
    assert_eq!(lb_feedback(&env.lb, 1)[0]["recording_mbid"], MBID);
    let r: serde_json::Value = http.get(rest("getStarred2", "")).send().await.unwrap().json().await.unwrap();
    assert_eq!(r["subsonic-response"]["starred2"]["song"][0]["id"], json!(id), "{r}");
    // Starring again changes nothing and sends nothing.
    http.get(rest("star", &format!("&id={id}"))).send().await.unwrap();
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(lb_feedback(&env.lb, 1).len(), 1, "never twice");
    assert_eq!(lfm_calls(&env.lfm, "track.love", "Odessa"), 1, "never twice");

    // 2. Unstar: the feedback is removed (score 0) and the love undone, once each.
    http.get(rest("unstar", &format!("&id={id}"))).send().await.unwrap();
    until("unlove at both", 20, || {
        lb_feedback(&env.lb, 0).len() == 1 && lfm_calls(&env.lfm, "track.unlove", "Odessa") == 1
    })
    .await;

    // 3. A listen both services acknowledged, then deleted: LB delete-listen once, Last.fm untouched.
    let now_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    listened_at.store(now_s - 300, Ordering::SeqCst);
    submit(&http, &base, &pano, "single", "Archangel", 300).await;
    until("acknowledged by both", 20, || {
        let list = env.sink_list();
        list.lines().filter(|l| l.contains("sent 1 pending 0")).count() == 2
    })
    .await;
    let listens: serde_json::Value =
        http.get(format!("{base}/api/listens")).bearer_auth(&pano).send().await.unwrap().json().await.unwrap();
    let listen = listens.as_array().unwrap().iter().find(|l| l["title"] == "Archangel").unwrap().clone();
    let lfm_before = env.lfm.seen().len();
    let answer = http
        .delete(format!("{base}/api/listens/{}", listen["id"].as_str().unwrap()))
        .bearer_auth(&pano)
        .send()
        .await
        .unwrap();
    assert_eq!(answer.status(), 200);
    let body: serde_json::Value = answer.json().await.unwrap();
    let protocols = |k: &str| body[k].as_array().unwrap().iter().map(|a| a["protocol"].clone()).collect::<Vec<_>>();
    assert_eq!((protocols("deleting_at"), protocols("kept_at")), (vec![json!("listenbrainz")], vec![json!("lastfm")]));
    let deletes = || env.lb.seen().into_iter().filter(|s| s.path == "/1/delete-listen").collect::<Vec<_>>();
    until("delete-listen at LB", 20, || deletes().len() == 1).await;
    let d = deletes()[0].json();
    assert_eq!(d, json!({"listened_at": now_s - 300, "recording_msid": "11111111-2222-3333-4444-555555555555"}));
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    assert_eq!(deletes().len(), 1, "never twice");
    assert_eq!(env.lfm.seen().len(), lfm_before, "Last.fm has no delete: untouched");

    let pid = server.0.id().to_string();
    assert!(Command::new("kill").args(["-TERM", &pid]).status().unwrap().success());
    assert!(server.0.wait().unwrap().success());
}

/// MusicBrainz as the mock knows it: "Odessa (Radio Edit)" is the library's Odessa (same MBID);
/// anything else is unknown.
fn mb_answer(s: &Seen, mbid: &str) -> mock::Reply {
    let query = s.param("query").unwrap_or_default();
    if s.path == "/ws/2/recording" && query.contains("Odessa") {
        ok(&json!({"count": 1, "offset": 0, "recordings": [{"id": mbid, "score": 100, "title": "Odessa (Radio Edit)",
            "length": 1000, "artist-credit": [{"name": "Caribou", "joinphrase": ""}], "releases": [{"title": "Odessa"}]}]})
        .to_string())
    } else {
        ok(r#"{"count": 0, "offset": 0, "recordings": []}"#)
    }
}

async fn listens_of(http: &reqwest::Client, base: &str, key: &str) -> Vec<serde_json::Value> {
    let v: serde_json::Value =
        http.get(format!("{base}/api/listens")).bearer_auth(key).send().await.unwrap().json().await.unwrap();
    v.as_array().unwrap().clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unlinked_listens_are_linked_by_musicbrainz_and_by_hand() {
    const MBID: &str = "4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e";
    let lb = Mock::start(|_| ok(r#"{"status":"ok"}"#)).await;
    let lfm = Mock::start(|_| ok("{}")).await;
    let mb = Mock::start(|s| mb_answer(s, MBID)).await;
    let env = Env { dir: tempfile::tempdir().unwrap(), lb, lfm };
    std::fs::write(env.dir.path().join("lastfm.secret"), "test-shared-secret\n").unwrap();
    let library = env.dir.path().join("library");
    std::fs::create_dir_all(library.join("Caribou/Swim")).unwrap();
    tagged_wav(&library.join("Caribou/Swim/01 Odessa.wav"), "Odessa", MBID);
    env.run(&["user", "add", "owner", "--admin"]);
    let pano = env.run(&["device", "add", "--user", "owner", "--name", "pano", "--kind", "scrobbler"]);
    let pano = pano.split_whitespace().find(|w| w.starts_with("chk_")).unwrap().to_owned();
    env.run(&["scan", "--root", library.to_str().unwrap()]);

    let mb_flags = ["--musicbrainz", "--musicbrainz-url", &mb.base, "--musicbrainz-interval-ms", "0"];
    let (mut server, base) = env.serve_with(&library, &mb_flags).await;
    let http = reqwest::Client::new();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    for (i, title) in ["Odessa (Radio Edit)", "Odesa"].iter().enumerate() {
        let listen = json!({"listened_at": now - 600 * (u64::try_from(i).unwrap() + 1),
            "track_metadata": {"artist_name": "Caribou", "track_name": title}});
        let r = http
            .post(format!("{base}/1/submit-listens"))
            .header("Authorization", format!("Token {pano}"))
            .json(&json!({"listen_type": "single", "payload": [listen]}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
    }
    // 1. Resolve: the library can't, MusicBrainz can (its recording has the library's MBID).
    let r: serde_json::Value =
        http.post(format!("{base}/api/listens/resolve")).bearer_auth(&pano).send().await.unwrap().json().await.unwrap();
    assert_eq!(r["musicbrainz"], json!(true), "{r}");
    let radio_edit_linked = || async {
        listens_of(&http, &base, &pano)
            .await
            .iter()
            .any(|l| l["title"] == "Odessa (Radio Edit)" && l["recording"].is_string())
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while !radio_edit_linked().await {
        assert!(Instant::now() < deadline, "MusicBrainz never linked the radio edit");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let searches: Vec<_> = mb.seen().into_iter().filter(|s| s.path == "/ws/2/recording").collect();
    let ua = searches[0].header("user-agent").unwrap();
    assert!(ua.starts_with("chorus/") && ua.ends_with("( https://github.com/Alneb/chorus )"), "{ua}");
    // 2. "Odesa" is unknown to MusicBrainz: unlinked, listed, then linked by hand.
    let unlinked = env.run(&["listens", "unlinked"]);
    assert!(unlinked.contains("Caribou – Odesa") && unlinked.contains("1 of 1 unlinked"), "{unlinked}");
    let key = unlinked.split_whitespace().skip_while(|w| *w != "key").nth(1).unwrap().to_owned();
    let linked = env.run(&["listens", "link", &key, &format!("mbid:{MBID}")]);
    assert!(linked.contains("1 listens"), "{linked}");
    let listens = listens_of(&http, &base, &pano).await;
    let recordings: Vec<_> = listens.iter().map(|l| l["recording"].clone()).collect();
    assert_eq!(recordings.len(), 2);
    assert!(recordings.iter().all(|r| *r == recordings[0] && r.is_string()), "{listens:?}");
    // The resolver never asked MusicBrainz about a text it has an answer for.
    let asked_again = mb.seen().into_iter().filter(|s| s.param("query").unwrap_or_default().contains("Odessa")).count();
    assert_eq!(asked_again, 1);

    let pid = server.0.id().to_string();
    assert!(Command::new("kill").args(["-TERM", &pid]).status().unwrap().success());
    assert!(server.0.wait().unwrap().success());
}

#[tokio::test]
async fn a_player_in_a_web_page_may_ask_the_players_doors_and_no_other() {
    let (lb, lfm) = (Mock::start(|_| ok("{}")).await, Mock::start(|_| ok("{}")).await);
    let env = Env { dir: tempfile::tempdir().unwrap(), lb, lfm };
    std::fs::write(env.dir.path().join("lastfm.secret"), "test-shared-secret\n").unwrap();
    let library = env.dir.path().join("library");
    std::fs::create_dir(&library).unwrap();
    let (_server, base) = env.serve(&library).await;
    let http = reqwest::Client::new();
    let page = "https://player.example.invalid";
    let allowed = |r: &reqwest::Response| r.headers().get("access-control-allow-origin").is_some();
    for door in ["rest/ping.view", "jellyfin/System/Info/Public"] {
        let r = http.get(format!("{base}/{door}")).header("Origin", page).send().await.unwrap();
        assert!(allowed(&r), "{door}");
        assert!(r.headers().get("access-control-allow-credentials").is_none(), "{door}: never with cookies");
        let asked = http
            .request(reqwest::Method::OPTIONS, format!("{base}/{door}"))
            .header("Origin", page)
            .header("Access-Control-Request-Method", "POST")
            .header("Access-Control-Request-Headers", "authorization,x-emby-authorization")
            .send()
            .await
            .unwrap();
        assert!(asked.status().is_success() && allowed(&asked), "{door}: {asked:?}");
        assert_eq!(asked.headers()["access-control-allow-headers"], "authorization,x-emby-authorization");
    }
    for door in ["api/me", "auth/login", "1/validate-token"] {
        let r = http.get(format!("{base}/{door}")).header("Origin", page).send().await.unwrap();
        assert!(!allowed(&r), "{door} takes the browser's session");
        assert_eq!(r.headers()["x-content-type-options"], "nosniff", "{door}");
    }
}

/// The first scan is waited for: a server without a song is no use. After it the known songs are served at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_scan_of_an_empty_library_is_waited_for() {
    let lb = Mock::start(|_| ok(r#"{"status":"ok"}"#)).await;
    let lfm = Mock::start(|_| ok("{}")).await;
    let env = Env { dir: tempfile::tempdir().unwrap(), lb, lfm };
    std::fs::write(env.dir.path().join("lastfm.secret"), "test-shared-secret\n").unwrap();
    let library = env.dir.path().join("library");
    std::fs::create_dir_all(&library).unwrap();
    tagged_wav(&library.join("01 Odessa.wav"), "Odessa", "4c6a6a3e-61c9-4f7a-8dd4-07c7f0bd2c4e");
    let log = || std::fs::read_to_string(env.dir.path().join("serve.log")).unwrap();

    let first = env.serve_with(&library, &["--scan", "--watch", "false"]).await;
    let (scanned, warm) = (log().find("scan finished"), log().find("store warmed up"));
    assert!(scanned.is_some() && scanned < warm, "{}", log());
    drop(first);

    let _second = env.serve_with(&library, &["--scan", "--watch", "false"]).await;
    until("the scan in the background", 20, || log().contains("scan finished")).await;
}
