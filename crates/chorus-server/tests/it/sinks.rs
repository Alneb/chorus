//! The account adapter (`AccountSink`) between the core's outbox and the per-account clients,
//! against local mock services (never the real ListenBrainz or Last.fm, never real credentials).

use crate::mock;

use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

use axum::http::StatusCode;
use chorus_auth::ServerKey;
use chorus_auth::seal::Sealer;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::{DeviceId, ListenId, ScrobbleAccountId, UserId};
use chorus_domain::like::{Feeling, LikeTarget};
use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
use chorus_domain::outbox::{AccountState, BaseUrl, Delivery, FailureClass, Sink};
use chorus_domain::retry::RetryClass;
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_server::lastfm_app::LastFmSlot;
use chorus_server::sinks::{AccountSink, SinkArgs, SinkConfig};
use chorus_services::scrobble::outbox::{ScrobbleSink, deliver_due};
use chorus_services::scrobble::{Scrobbles, now};
use chorus_store::{NewAccount, SinkAccount, Store};
use mock::{Mock, Seen, ok};

struct World {
    scrobbles: Scrobbles,
    user: UserId,
    pano: DeviceId,
    key: ServerKey,
    dir: tempfile::TempDir,
}

impl World {
    fn store(&self) -> &Store {
        self.scrobbles.store()
    }

    /// Connect (or replace) the account speaking `sink` at `url` (a mock's address).
    async fn set_account(&self, sink: Sink, url: &str, token: &str) -> ScrobbleAccountId {
        let url = BaseUrl::parse(url).unwrap();
        let sealed =
            Sealer::for_sinks(&self.key).seal_sink(self.user, sink, &url, &Secret::new(token.to_owned())).unwrap();
        let mut tx = self.store().write().await.unwrap();
        let new = NewAccount {
            user: self.user,
            protocol: sink,
            base_url: &url,
            account_name: "synthetic-user",
            sealed: &sealed,
            backfill_since: None,
        };
        let (id, _) = tx.put_sink_account(&new).await.unwrap();
        tx.commit().await.unwrap();
        id
    }

    async fn account(&self, id: ScrobbleAccountId) -> SinkAccount {
        self.store().sink_account(id).await.unwrap().unwrap()
    }

    /// A live listen (forwarded), `ago_s` seconds ago.
    async fn listen(&self, title: &str, ago_s: i64) -> ListenId {
        let l = NewListen {
            user: self.user,
            at: UnixMs(now().0 - ago_s * 1000),
            text: ListenText::new("Burial", title, Some("Untrue")).unwrap(),
            origin: ListenOrigin::External { client: self.pano },
            recording: None,
        };
        self.scrobbles.submit(&[l]).await.unwrap()[0].id().unwrap()
    }

    fn sink(&self, sink: Sink, config: SinkConfig) -> AccountSink {
        AccountSink::new(sink, self.store().clone(), Arc::new(Sealer::for_sinks(&self.key)), Arc::new(config))
    }

    /// A server with an API account at the mock Last.fm `m`.
    fn lastfm_config(&self, m: &Mock) -> SinkConfig {
        let secret = self.dir.path().join("lastfm.secret");
        std::fs::write(&secret, "test-shared-secret\n").unwrap();
        let args = SinkArgs {
            lb_url: "http://127.0.0.1:9".into(),
            lastfm_url: format!("{}/2.0/", m.base),
            lastfm_auth_url: "https://auth.example.invalid/api/auth/".into(),
            lastfm_api_key: Some("test-api-key".into()),
            lastfm_api_key_file: None,
            lastfm_secret_file: Some(secret),
        };
        args.resolve().unwrap()
    }

    async fn delivery(&self, l: ListenId, account: ScrobbleAccountId) -> Delivery {
        self.store().delivery(l, account).await.unwrap().unwrap()
    }
}

async fn world() -> World {
    let (store, dir) = chorus_store::testutil::store().await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let k = DeviceKind::Scrobbler;
    let pano = tx.create_device(user, "pano", k, k.default_scopes(), false).await.unwrap();
    tx.commit().await.unwrap();
    let key = ServerKey::load_or_create(&dir.path().join("server.key")).unwrap();
    World { scrobbles: Scrobbles::new(store), user, pano, key, dir }
}

fn lb_config(m: &Mock) -> SinkConfig {
    SinkConfig { lb_url: m.base.clone(), lastfm: LastFmSlot::new(m.base.clone(), m.base.clone(), None) }
}

/// A ListenBrainz mock answering with the status in `status` (200 = ok).
async fn lb_mock(status: Arc<AtomicU16>) -> Mock {
    Mock::start(move |_| {
        let s = status.load(Ordering::SeqCst);
        if s == 200 {
            ok(r#"{"status":"ok"}"#)
        } else {
            (StatusCode::from_u16(s).unwrap(), Vec::new(), r#"{"code":0,"error":"mock"}"#.to_owned())
        }
    })
    .await
}

fn submits(m: &Mock) -> Vec<Seen> {
    m.seen().into_iter().filter(|s| s.path == "/1/submit-listens").collect()
}

fn later(s: i64) -> UnixMs {
    UnixMs(now().0 + s * 1000)
}

#[tokio::test]
async fn listens_reach_the_users_account_once_and_outages_are_retried() {
    let w = world().await;
    let status = Arc::new(AtomicU16::new(503));
    let m = lb_mock(status.clone()).await;
    let acc = w.set_account(Sink::ListenBrainz, &m.base, "test-token-not-real").await;
    let sink = w.sink(Sink::ListenBrainz, lb_config(&m));
    let listen = w.listen("Archangel", 600).await;

    // Down: retried later, the account records why, nothing is lost.
    let pass = deliver_due(w.store(), &sink, later(1)).await.unwrap();
    assert_eq!((pass.claimed, pass.retrying), (1, 1));
    assert!(matches!(w.delivery(listen, acc).await, Delivery::Pending { attempts: 1, .. }));
    let account = w.account(acc).await;
    assert_eq!(
        (account.state, account.last_error.map(|e| e.class)),
        (AccountState::Active, Some(FailureClass::Transient))
    );
    assert_eq!(deliver_due(w.store(), &sink, later(2)).await.unwrap().claimed, 0, "not before the backoff");

    // Back: sent once, with the user's token.
    status.store(200, Ordering::SeqCst);
    let pass = deliver_due(w.store(), &sink, later(120)).await.unwrap();
    assert_eq!(pass.sent, 1);
    assert_eq!(deliver_due(w.store(), &sink, later(100_000)).await.unwrap().claimed, 0);
    let seen = submits(&m);
    assert_eq!(seen.len(), 2, "one failed attempt, one success");
    assert_eq!(seen[1].header("authorization").as_deref(), Some("Token test-token-not-real"));
    assert_eq!(seen[1].json()["payload"][0]["track_metadata"]["track_name"], "Archangel");
    let account = w.account(acc).await;
    assert!(account.last_ok_at.is_some());
}

#[tokio::test]
async fn a_revoked_token_holds_deliveries_without_asking_again_until_a_new_one_is_set() {
    let w = world().await;
    let status = Arc::new(AtomicU16::new(401));
    let m = lb_mock(status.clone()).await;
    let acc = w.set_account(Sink::ListenBrainz, &m.base, "revoked-token").await;
    let sink = w.sink(Sink::ListenBrainz, lb_config(&m));
    let first = w.listen("Archangel", 900).await;
    assert_eq!(deliver_due(w.store(), &sink, later(1)).await.unwrap().held, 1);
    let a = w.account(acc).await;
    assert_eq!(a.state, AccountState::NeedsAuth);

    // More listens: held at once, no request (no spinning on a dead token).
    let second = w.listen("Near Dark", 300).await;
    assert_eq!(deliver_due(w.store(), &sink, later(2)).await.unwrap().held, 1);
    assert_eq!(submits(&m).len(), 1, "only the first attempt reached the service");
    assert_eq!(
        sink.now_playing(w.user, &ListenText::new("Burial", "Untrue", None).unwrap()).await,
        Err(RetryClass::Auth)
    );
    assert_eq!(m.seen().len(), 1, "now playing isn't sent with a dead token either");

    // The user sets a new token: everything held goes, once.
    status.store(200, Ordering::SeqCst);
    w.set_account(Sink::ListenBrainz, &m.base, "new-token").await;
    let r = deliver_due(w.store(), &sink, later(3)).await.unwrap();
    assert_eq!(r.sent, 2);
    assert!(matches!(w.delivery(first, acc).await, Delivery::Sent { .. }));
    assert!(matches!(w.delivery(second, acc).await, Delivery::Sent { .. }));
    let last = submits(&m).pop().unwrap();
    assert_eq!(last.header("authorization").as_deref(), Some("Token new-token"), "the new client is used");
}

#[tokio::test]
async fn a_credential_that_cannot_be_opened_is_treated_as_revoked() {
    let w = world().await;
    let m = lb_mock(Arc::new(AtomicU16::new(200))).await;
    let acc = w.set_account(Sink::ListenBrainz, &m.base, "test-token-not-real").await;
    // The server key was replaced (restored without its key file).
    let other = ServerKey::load_or_create(&w.dir.path().join("other.key")).unwrap();
    let sink = AccountSink::new(
        Sink::ListenBrainz,
        w.store().clone(),
        Arc::new(Sealer::for_sinks(&other)),
        Arc::new(lb_config(&m)),
    );
    w.listen("Archangel", 600).await;
    assert_eq!(deliver_due(w.store(), &sink, later(1)).await.unwrap().held, 1);
    assert!(m.seen().is_empty());
    let a = w.account(acc).await;
    assert_eq!(a.state, AccountState::NeedsAuth);
    assert!(a.last_error.unwrap().text.contains("server.key"));
}

#[tokio::test]
async fn last_fm_scrobbles_are_signed_with_the_users_session() {
    let w = world().await;
    let m = Mock::start(|s| match s.param("method").as_deref() {
        Some("track.scrobble") => ok(
            r##"{"scrobbles":{"@attr":{"accepted":1,"ignored":0},"scrobble":{"ignoredMessage":{"code":"0","#text":""}}}}"##,
        ),
        _ => ok(r#"{"nowplaying":{}}"#),
    })
    .await;
    let acc = w.set_account(Sink::LastFm, &format!("{}/2.0", m.base), "test-session-key").await;
    let sink = w.sink(Sink::LastFm, w.lastfm_config(&m));
    let l = w.listen("Archangel", 600).await;
    assert_eq!(deliver_due(w.store(), &sink, later(1)).await.unwrap().sent, 1);
    assert!(matches!(w.delivery(l, acc).await, Delivery::Sent { .. }));
    sink.now_playing(w.user, &ListenText::new("Burial", "Untrue", None).unwrap()).await.unwrap();
    let seen = m.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].param("sk").as_deref(), Some("test-session-key"));
    assert_eq!(seen[0].param("track[0]").as_deref(), Some("Archangel"));
    assert!(seen[0].param("api_sig").is_some());
    assert_eq!(seen[1].param("method").as_deref(), Some("track.updateNowPlaying"));
}

/// Last.fm said to wait: a song played meanwhile isn't sent to ask again [G-457].
#[tokio::test]
async fn a_new_listen_does_not_cut_the_wait_last_fm_asked_for() {
    let w = world().await;
    let m = Mock::start(|_| ok(r#"{"error":29,"message":"Rate limit exceeded"}"#)).await;
    let acc = w.set_account(Sink::LastFm, &format!("{}/2.0", m.base), "test-session-key").await;
    let sink = w.sink(Sink::LastFm, w.lastfm_config(&m));
    w.listen("Archangel", 600).await;
    assert_eq!(deliver_due(w.store(), &sink, later(1)).await.unwrap().retrying, 1);
    let new = w.listen("Near Dark", 300).await;
    assert_eq!(deliver_due(w.store(), &sink, later(2)).await.unwrap().retrying, 1);
    assert_eq!(m.seen().len(), 1, "only the first asked");
    let waits = w.delivery(new, acc).await;
    assert!(
        matches!(&waits, Delivery::Pending { next_at, last_error: Some(FailureClass::RateLimited), .. } if *next_at > later(30)),
        "{waits:?}"
    );
}

/// The installation's API key is suspended [G-055]: nobody's account is marked, the listens wait, and
/// after the first answer nothing more is sent.
#[tokio::test]
async fn a_refused_api_key_pauses_last_fm_and_marks_no_account() {
    let w = world().await;
    let m = Mock::start(|_| {
        (StatusCode::FORBIDDEN, Vec::new(), r#"{"error":26,"message":"Suspended API key"}"#.to_owned())
    })
    .await;
    let acc = w.set_account(Sink::LastFm, &format!("{}/2.0", m.base), "test-session-key").await;
    let config = w.lastfm_config(&m);
    let app = config.lastfm.get().unwrap();
    let sink = w.sink(Sink::LastFm, config);
    let l = w.listen("Archangel", 600).await;
    let pass = deliver_due(w.store(), &sink, later(1)).await.unwrap();
    assert_eq!((pass.retrying, pass.held, pass.failed), (1, 0, 0));
    assert!(matches!(w.delivery(l, acc).await, Delivery::Pending { attempts: 1, .. }));
    assert_eq!(w.account(acc).await.state, AccountState::Active);
    assert!(app.refusal().unwrap().reason.contains("error 26"));
    assert!(app.paused(now()) && !app.paused(later(3_601)), "one tries again after an hour");
    // Paused: another delivery makes no request.
    let r = sink.now_playing(w.user, &ListenText::new("Burial", "Untrue", None).unwrap()).await;
    assert_eq!(r, Err(RetryClass::Transient));
    assert_eq!(m.seen().len(), 1);
}

/// The API key's owner has no Pro [G-234]: one love finds out, the waiting ones go with it, and none
/// is queued afterwards; scrobbles still go.
#[tokio::test]
async fn loves_without_pro_are_refused_once() {
    let w = world().await;
    let m = Mock::start(|s| match s.param("method").as_deref() {
        Some("track.scrobble") => ok(
            r##"{"scrobbles":{"@attr":{"accepted":1,"ignored":0},"scrobble":{"ignoredMessage":{"code":"0","#text":""}}}}"##,
        ),
        _ => ok(r#"{"error":33,"message":"Pro Required"}"#),
    })
    .await;
    let acc = w.set_account(Sink::LastFm, &format!("{}/2.0", m.base), "test-session-key").await;
    let sink = w.sink(Sink::LastFm, w.lastfm_config(&m));
    let love = async |title: &str| {
        let text = ListenText::new("Burial", title, None).unwrap();
        w.scrobbles.set_like(w.user, LikeTarget::Text(Box::new(text)), Some(Feeling::Love)).await.unwrap();
    };
    love("Archangel").await;
    love("Untrue").await;
    let pass = deliver_due(w.store(), &sink, later(1)).await.unwrap();
    assert_eq!((pass.jobs, pass.failed, pass.stale), (2, 0, 2));
    assert_eq!(m.seen().len(), 1, "the second needn't ask");
    love("Near Dark").await;
    assert!(w.store().jobs(acc).await.unwrap().is_empty(), "nothing failed, nothing queued");
    let summary = &w.store().user_sink_summaries(w.user).await.unwrap()[0];
    assert!(summary.loves_refused_at.is_some());
    w.listen("Archangel", 600).await;
    assert_eq!(deliver_due(w.store(), &sink, later(1)).await.unwrap().sent, 1);
    // Another API account may have Pro: loves are tried again.
    let mut tx = w.store().write().await.unwrap();
    tx.lastfm_app_changed().await.unwrap();
    tx.commit().await.unwrap();
    love("Homeless").await;
    assert_eq!(w.store().jobs(acc).await.unwrap().len(), 1);
}

/// Two ListenBrainz-protocol servers (listenbrainz.org and a self-hosted one): each gets the
/// listen once, with its own token, and one being down doesn't hold the other.
#[tokio::test]
async fn two_servers_of_one_protocol_each_get_the_listen_with_their_own_token() {
    let w = world().await;
    let (up, down) = (Arc::new(AtomicU16::new(200)), Arc::new(AtomicU16::new(503)));
    let (a, b) = (lb_mock(up).await, lb_mock(down.clone()).await);
    let at_a = w.set_account(Sink::ListenBrainz, &a.base, "token-a").await;
    let at_b = w.set_account(Sink::ListenBrainz, &b.base, "token-b").await;
    let sink = w.sink(Sink::ListenBrainz, lb_config(&a));
    let l = w.listen("Archangel", 600).await;
    let pass = deliver_due(w.store(), &sink, later(1)).await.unwrap();
    assert_eq!((pass.sent, pass.retrying), (1, 1));
    assert!(matches!(w.delivery(l, at_a).await, Delivery::Sent { .. }));
    assert!(matches!(w.delivery(l, at_b).await, Delivery::Pending { attempts: 1, .. }));
    down.store(200, Ordering::SeqCst);
    assert_eq!(deliver_due(w.store(), &sink, later(600)).await.unwrap().sent, 1);
    assert_eq!(submits(&a).len(), 1, "a got it once");
    let to_b = submits(&b);
    assert_eq!(to_b.len(), 2);
    assert_eq!(to_b[1].header("authorization").as_deref(), Some("Token token-b"));
    assert_eq!(submits(&a)[0].header("authorization").as_deref(), Some("Token token-a"));
}

#[tokio::test]
async fn half_a_last_fm_configuration_is_refused() {
    let args = SinkArgs {
        lb_url: String::new(),
        lastfm_url: String::new(),
        lastfm_auth_url: String::new(),
        lastfm_api_key: Some("k".into()),
        lastfm_api_key_file: None,
        lastfm_secret_file: None,
    };
    assert!(args.resolve().is_err());
}
