//! End-to-end over HTTP (in process): the requests Pano Scrobbler, Web Scrobbler and
//! multi-scrobbler send, against a real temporary store.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_auth::register_device;
use chorus_domain::device::DeviceKind;
use chorus_domain::outbox::Sink;
use chorus_lb::{LbState, router};
use chorus_services::scrobble::Scrobbles;
use chorus_store::ListenRange;
use chorus_store::testutil::store;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

pub(crate) struct Fixture {
    pub(crate) app: axum::Router,
    pub(crate) scrobbles: Scrobbles,
    pub(crate) key: String,
    capture_key: String,
    pub(crate) user: chorus_domain::id::UserId,
    _dir: tempfile::TempDir,
}

/// The fixture user's ListenBrainz account.
async fn lb_account(f: &Fixture) -> chorus_domain::id::ScrobbleAccountId {
    chorus_store::sink_test_support::account_of(f.scrobbles.store(), f.user, Sink::ListenBrainz).await
}

pub(crate) async fn fixture() -> Fixture {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    chorus_store::sink_test_support::add_account(&mut tx, user, Sink::ListenBrainz).await;
    tx.commit().await.unwrap();
    let pano = register_device(&store, user, "Pano", DeviceKind::Scrobbler).await.unwrap();
    let atlas = register_device(&store, user, "Atlas", DeviceKind::Capture).await.unwrap();
    let scrobbles = Scrobbles::new(store);
    let app = router(Arc::new(LbState { scrobbles: scrobbles.clone() }));
    Fixture {
        app,
        scrobbles,
        key: pano.api_key.expose().to_owned(),
        capture_key: atlas.api_key.expose().to_owned(),
        user,
        _dir: dir,
    }
}

pub(crate) async fn send(app: &axum::Router, req: Request<Body>) -> (StatusCode, String) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let body = resp.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

pub(crate) fn submit(path: &str, key: Option<&str>, body: &Value) -> Request<Body> {
    let mut r = Request::post(path).header(header::CONTENT_TYPE, "application/json; charset=UTF-8");
    if let Some(k) = key {
        r = r.header(header::AUTHORIZATION, format!("Token {k}"));
    }
    r.body(Body::from(body.to_string())).unwrap()
}

pub(crate) fn get(path: &str, key: Option<&str>) -> Request<Body> {
    let mut r = Request::get(path);
    if let Some(k) = key {
        r = r.header(header::AUTHORIZATION, format!("Token {k}"));
    }
    r.body(Body::empty()).unwrap()
}

pub(crate) fn json_of(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

pub(crate) const TS: i64 = 1_700_000_000;

fn single(ts: i64, title: &str) -> Value {
    json!({ "listen_type": "single", "payload": [{
        "listened_at": ts,
        "track_metadata": { "artist_name": "Burial", "track_name": title, "release_name": "Untrue",
            "additional_info": { "submission_client": "Web Scrobbler", "submission_client_version": "3.9", "duration": 238 } }
    }]})
}

#[tokio::test]
async fn validate_token_answers_like_listenbrainz() {
    let f = fixture().await;
    let (s, b) = send(&f.app, get("/1/validate-token", Some(&f.key))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(json_of(&b), json!({ "code": 200, "message": "Token valid.", "valid": true, "user_name": "owner" }));
    // The legacy query parameter works too; a bad or scope-less token is 200 with valid=false.
    let (_, b) = send(&f.app, get(&format!("/1/validate-token?token={}", f.key), None)).await;
    assert_eq!(json_of(&b)["valid"], json!(true));
    let (s, b) = send(&f.app, get("/1/validate-token", Some("chk_nope"))).await;
    assert_eq!((s, json_of(&b)["valid"].clone()), (StatusCode::OK, json!(false)));
    let (_, b) = send(&f.app, get("/1/validate-token", Some(&f.capture_key))).await;
    assert_eq!(json_of(&b)["valid"], json!(false));
    let (s, b) = send(&f.app, get("/1/validate-token", None)).await;
    assert_eq!((s, json_of(&b)["code"].clone()), (StatusCode::BAD_REQUEST, json!(400)));
}

#[tokio::test]
async fn single_listens_are_stored_once_and_queued_for_the_sinks() {
    let f = fixture().await;
    let (s, b) = send(&f.app, submit("/1/submit-listens", Some(&f.key), &single(TS, "Archangel"))).await;
    assert_eq!((s, json_of(&b)), (StatusCode::OK, json!({ "status": "ok" })));
    // Pano retrying the same listen (trailing-slash URL) is a duplicate, still "ok".
    let (s, _) = send(&f.app, submit("/1/submit-listens/", Some(&f.key), &single(TS + 5, "Archangel"))).await;
    assert_eq!(s, StatusCode::OK);
    let listens = f.scrobbles.store().recent_listens(f.user, ListenRange::Latest, 10).await.unwrap();
    assert_eq!(listens.len(), 1);
    let l = &listens[0];
    assert_eq!(l.at.0, TS * 1000);
    assert_eq!(l.text.client.as_deref(), Some("Web Scrobbler 3.9"));
    assert_eq!(l.text.duration.map(|d| d.0), Some(238_000));
    assert!(f.scrobbles.store().delivery(l.id, lb_account(&f).await).await.unwrap().is_some());
}

#[tokio::test]
async fn bad_requests_get_listenbrainz_errors_and_store_nothing() {
    let f = fixture().await;
    let cases = [
        (json!({ "payload": [] }), "listen_type"),
        (json!({ "listen_type": "single", "payload": [] }), "any listens"),
        (
            json!({ "listen_type": "single", "payload": [single(TS, "a")["payload"][0], single(TS, "b")["payload"][0]] }),
            "only one",
        ),
        (
            json!({ "listen_type": "single", "payload": [{ "track_metadata": { "artist_name": "a", "track_name": "b" } }] }),
            "listened_at",
        ),
        (
            json!({ "listen_type": "single", "payload": [{ "listened_at": 1000, "track_metadata": { "artist_name": "a", "track_name": "b" } }] }),
            "too low",
        ),
        (
            json!({ "listen_type": "import", "payload": [{ "listened_at": TS, "track_metadata": { "artist_name": " ", "track_name": "b" } }] }),
            "artist",
        ),
    ];
    for (body, needle) in cases {
        let (s, b) = send(&f.app, submit("/1/submit-listens", Some(&f.key), &body)).await;
        let v = json_of(&b);
        assert_eq!((s, v["code"].clone()), (StatusCode::BAD_REQUEST, json!(400)), "{body}");
        assert!(v["error"].as_str().unwrap().contains(needle), "{v} should mention {needle}");
    }
    let (s, b) = send(&f.app, submit("/1/submit-listens", None, &single(TS, "x"))).await;
    assert_eq!((s, json_of(&b)["code"].clone()), (StatusCode::UNAUTHORIZED, json!(401)));
    let (s, _) = send(&f.app, submit("/1/submit-listens", Some(&f.capture_key), &single(TS, "x"))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // A too-large listen.
    let big = single(TS, &"x".repeat(900)).to_string().replace("Untrue", &"y".repeat(10_000));
    let req = Request::post("/1/submit-listens")
        .header(header::AUTHORIZATION, format!("Token {}", f.key))
        .body(Body::from(big))
        .unwrap();
    assert_eq!(send(&f.app, req).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(f.scrobbles.store().recent_listens(f.user, ListenRange::Latest, 10).await.unwrap().len(), 0);
}

#[tokio::test]
async fn imports_playing_now_and_reading_back() {
    let f = fixture().await;
    // multi-scrobbler style: numbers as strings, no Content-Type, an import of three.
    let payload: Vec<Value> = (0..3)
        .map(|i| {
            json!({ "listened_at": (TS + i * 600).to_string(),
            "track_metadata": { "artist_name": "Caribou", "track_name": format!("Song {i}") } })
        })
        .collect();
    let req = Request::post("/1/submit-listens")
        .header(header::AUTHORIZATION, format!("token {}", f.key))
        .body(Body::from(json!({ "listen_type": "import", "payload": payload }).to_string()))
        .unwrap();
    assert_eq!(send(&f.app, req).await.0, StatusCode::OK);

    let np = json!({ "listen_type": "playing_now", "payload": [{ "track_metadata": { "artist_name": "Caribou", "track_name": "Odessa" } }] });
    let (s, b) = send(&f.app, submit("/1/submit-listens?return_msid=true", Some(&f.key), &np)).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(json_of(&b)["recording_msid"].as_str().map(str::len), Some(36));
    let (s, b) = send(&f.app, get("/1/user/owner/playing-now", Some(&f.key))).await;
    let v = json_of(&b);
    assert_eq!(
        (s, v["payload"]["count"].clone(), v["payload"]["playing_now"].clone()),
        (StatusCode::OK, json!(1), json!(true))
    );
    assert_eq!(v["payload"]["listens"][0]["track_metadata"]["track_name"], json!("Odessa"));

    let (_, b) = send(&f.app, get("/1/user/owner/listens?count=2", Some(&f.key))).await;
    let v = json_of(&b);
    assert_eq!(v["payload"]["count"], json!(2));
    let first = &v["payload"]["listens"][0];
    assert_eq!((first["listened_at"].clone(), first["user_name"].clone()), (json!(TS + 1200), json!("owner")));
    assert_eq!(first["track_metadata"]["track_name"], json!("Song 2"));
    let (_, b) = send(&f.app, get(&format!("/1/user/owner/listens?min_ts={}", TS + 600), Some(&f.key))).await;
    assert_eq!(json_of(&b)["payload"]["count"], json!(1), "min_ts is exclusive");
    let (_, b) = send(&f.app, get(&format!("/1/user/owner/listens?max_ts={}", TS + 600), Some(&f.key))).await;
    assert_eq!(json_of(&b)["payload"]["count"], json!(1), "max_ts is exclusive");
    let (s, _) = send(&f.app, get("/1/user/owner/listens?min_ts=1&max_ts=2", Some(&f.key))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, b) = send(&f.app, get("/1/user/owner/listen-count", Some(&f.key))).await;
    assert_eq!(json_of(&b), json!({ "payload": { "count": 3 } }), "all of them, and not what plays now");
    // Someone else's history: as if they didn't exist. No key: 401.
    assert_eq!(send(&f.app, get("/1/user/other/listen-count", Some(&f.key))).await.0, StatusCode::NOT_FOUND);
    assert_eq!(send(&f.app, get("/1/user/other/listens", Some(&f.key))).await.0, StatusCode::NOT_FOUND);
    assert_eq!(send(&f.app, get("/1/user/owner/listens", None)).await.0, StatusCode::UNAUTHORIZED);
}

fn form(body: &str) -> Request<Body> {
    Request::post("/2.0/")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

#[tokio::test]
async fn audioscrobbler_session_scrobble_and_now_playing() {
    let f = fixture().await;
    let (s, b) = send(
        &f.app,
        form(&format!(
            "method=auth.getMobileSession&username=owner&password={}&api_key=x&api_sig=y&format=json",
            f.key
        )),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let sk = json_of(&b)["session"]["key"].as_str().unwrap().to_owned();
    assert_eq!(sk, f.key);
    let (s, b) = send(&f.app, form("method=auth.getMobileSession&username=owner&password=wrong&format=json")).await;
    assert_eq!((s, json_of(&b)["error"].clone()), (StatusCode::FORBIDDEN, json!(4)));

    let body = format!(
        "method=track.scrobble&sk={sk}&format=json&artist%5B0%5D=Burial&track%5B0%5D=Archangel&timestamp%5B0%5D={TS}\
         &album%5B0%5D=Untrue&duration%5B0%5D=238&artist%5B1%5D=&track%5B1%5D=Nothing&timestamp%5B1%5D={TS}"
    );
    let (s, b) = send(&f.app, form(&body)).await;
    let v = json_of(&b);
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["scrobbles"]["@attr"], json!({ "accepted": 1, "ignored": 1 }));
    assert_eq!(v["scrobbles"]["scrobble"][1]["ignoredMessage"]["code"], json!("1"));
    assert_eq!(f.scrobbles.store().recent_listens(f.user, ListenRange::Latest, 10).await.unwrap().len(), 1);

    // Review (session 004, night): a pre-2002 timestamp is ignored with code 3 (it was
    // stored, and then failed at both services), and a huge duration doesn't overflow.
    let body = format!(
        "method=track.scrobble&sk={sk}&format=json&artist%5B0%5D=Burial&track%5B0%5D=Etched&timestamp%5B0%5D=1000\
         &artist%5B1%5D=Burial&track%5B1%5D=Ghost&timestamp%5B1%5D={TS}&duration%5B1%5D=18446744073709551615"
    );
    let (s, b) = send(&f.app, form(&body)).await;
    let v = json_of(&b);
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(v["scrobbles"]["@attr"], json!({ "accepted": 1, "ignored": 1 }));
    assert_eq!(v["scrobbles"]["scrobble"][0]["ignoredMessage"]["code"], json!("3"));
    assert_eq!(f.scrobbles.store().recent_listens(f.user, ListenRange::Latest, 10).await.unwrap().len(), 2);

    // A blank item in the middle is ignored alone: those after it used to be dropped with it,
    // unanswered, and the client took them as sent.
    let (t1, t2) = (TS + 10_000, TS + 20_000);
    let body = format!(
        "method=track.scrobble&sk={sk}&format=json&artist%5B0%5D=Burial&track%5B0%5D=Dog+Shelter&timestamp%5B0%5D={t1}\
         &artist%5B1%5D=&track%5B1%5D=&timestamp%5B1%5D=&artist%5B2%5D=Burial&track%5B2%5D=Homeless&timestamp%5B2%5D={t2}"
    );
    let (s, b) = send(&f.app, form(&body)).await;
    let v = json_of(&b);
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(v["scrobbles"]["@attr"], json!({ "accepted": 2, "ignored": 1 }));
    assert_eq!(v["scrobbles"]["scrobble"][2]["track"]["#text"], json!("Homeless"));
    assert_eq!(f.scrobbles.store().recent_listens(f.user, ListenRange::Latest, 10).await.unwrap().len(), 4);

    // XML by default, and a bad session key is error 9.
    let (s, b) = send(&f.app, form("method=track.updateNowPlaying&sk=nope&artist=a&track=b")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert!(b.contains(r#"<error code="9">"#), "{b}");
    let (s, b) =
        send(&f.app, form(&format!("method=track.updateNowPlaying&sk={sk}&artist=Caribou&track=Odessa"))).await;
    assert_eq!(s, StatusCode::OK);
    assert!(b.contains(r#"<lfm status="ok"><nowplaying><track corrected="0">Odessa</track>"#), "{b}");
    let (s, b) = send(&f.app, form("method=user.getInfo&format=json")).await;
    assert_eq!((s, json_of(&b)["error"].clone()), (StatusCode::BAD_REQUEST, json!(3)));
}

#[tokio::test]
async fn feedback_by_msid_and_mbid_is_a_like_and_reads_back() {
    let f = fixture().await;
    // Pano: playing_now with return_msid, then love by that MSID.
    let np = json!({ "listen_type": "playing_now", "payload": [{ "track_metadata": { "artist_name": "Burial", "track_name": "Archangel" } }] });
    let (_, b) = send(&f.app, submit("/1/submit-listens?return_msid=true", Some(&f.key), &np)).await;
    let msid = json_of(&b)["recording_msid"].as_str().unwrap().to_owned();
    let love = json!({ "recording_msid": msid, "score": 1 });
    let (s, b) = send(&f.app, submit("/1/feedback/recording-feedback", Some(&f.key), &love)).await;
    assert_eq!((s, json_of(&b)), (StatusCode::OK, json!({ "status": "ok" })));
    let likes = f.scrobbles.store().likes(f.user, 10).await.unwrap();
    assert_eq!((likes.len(), likes[0].title.as_deref()), (1, Some("Archangel")));
    // Queued for ListenBrainz (the user's only enabled sink).
    assert_eq!(f.scrobbles.store().jobs(lb_account(&f).await).await.unwrap().len(), 1);
    // By MBID (not in the library): kept too; a hate as a string score (clients differ).
    let hate = json!({ "recording_mbid": "9f24c0f7-a644-4074-8fbd-a1dba03de129", "score": "-1" });
    assert_eq!(send(&f.app, submit("/1/feedback/recording-feedback", Some(&f.key), &hate)).await.0, StatusCode::OK);
    let (s, b) = send(&f.app, get("/1/feedback/user/owner/get-feedback?score=-1", Some(&f.key))).await;
    let v = json_of(&b);
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!((v["total_count"].clone(), v["feedback"][0]["score"].clone()), (json!(1), json!(-1)));
    assert_eq!(v["feedback"][0]["recording_mbid"], "9f24c0f7-a644-4074-8fbd-a1dba03de129");
    let (_, b) = send(&f.app, get("/1/feedback/user/owner/get-feedback", Some(&f.key))).await;
    let v = json_of(&b);
    assert_eq!(v["total_count"], 2);
    assert!(v["feedback"].as_array().unwrap().iter().any(|x| x["recording_msid"] == json!(msid)), "{v}");
    // Remove by score 0.
    let clear = json!({ "recording_msid": msid, "score": 0 });
    assert_eq!(send(&f.app, submit("/1/feedback/recording-feedback", Some(&f.key), &clear)).await.0, StatusCode::OK);
    assert_eq!(f.scrobbles.store().likes(f.user, 10).await.unwrap().len(), 1);
    // Refusals: bad score, unknown MSID, neither id, no token, someone else's feedback.
    for body in [
        json!({ "recording_msid": msid, "score": 2 }),
        json!({ "recording_msid": "00000000-0000-0000-0000-000000000000", "score": 1 }),
        json!({ "score": 1 }),
    ] {
        let (s, b) = send(&f.app, submit("/1/feedback/recording-feedback", Some(&f.key), &body)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{body} → {b}");
    }
    assert_eq!(send(&f.app, submit("/1/feedback/recording-feedback", None, &love)).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(send(&f.app, get("/1/feedback/user/other/get-feedback", Some(&f.key))).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_listen_removes_it_by_time_and_msid() {
    let f = fixture().await;
    assert_eq!(
        send(&f.app, submit("/1/submit-listens", Some(&f.key), &single(TS, "Archangel"))).await.0,
        StatusCode::OK
    );
    let (_, b) = send(&f.app, get("/1/user/owner/listens", Some(&f.key))).await;
    let listen = json_of(&b)["payload"]["listens"][0].clone();
    let del = json!({ "listened_at": listen["listened_at"], "recording_msid": listen["recording_msid"] });
    let (s, b) = send(&f.app, submit("/1/delete-listen", Some(&f.key), &del)).await;
    assert_eq!((s, json_of(&b)), (StatusCode::OK, json!({ "status": "ok" })));
    assert_eq!(f.scrobbles.store().recent_listens(f.user, ListenRange::Latest, 10).await.unwrap().len(), 0);
    // Again: ok (nothing to do), like ListenBrainz. It was never sent to LB, so no job.
    assert_eq!(send(&f.app, submit("/1/delete-listen", Some(&f.key), &del)).await.0, StatusCode::OK);
    assert_eq!(f.scrobbles.store().jobs(lb_account(&f).await).await.unwrap().len(), 0);
    let bad = json!({ "listened_at": TS });
    assert_eq!(send(&f.app, submit("/1/delete-listen", Some(&f.key), &bad)).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn audioscrobbler_love_and_unlove() {
    let f = fixture().await;
    let sk = f.key.clone();
    let (s, b) = send(&f.app, form(&format!("method=track.love&sk={sk}&artist=Burial&track=Archangel"))).await;
    assert_eq!(s, StatusCode::OK);
    assert!(b.contains(r#"<lfm status="ok"></lfm>"#), "{b}");
    assert_eq!(f.scrobbles.store().likes(f.user, 10).await.unwrap().len(), 1);
    let (s, b) =
        send(&f.app, form(&format!("method=track.unlove&sk={sk}&artist=Burial&track=Archangel&format=json"))).await;
    assert_eq!((s, json_of(&b)), (StatusCode::OK, json!({})));
    assert_eq!(f.scrobbles.store().likes(f.user, 10).await.unwrap().len(), 0);
    let (s, _) = send(&f.app, form(&format!("method=track.love&sk={sk}&artist=Burial"))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "a track is required");
    let (s, _) = send(&f.app, form("method=track.love&sk=nope&artist=a&track=b")).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}
