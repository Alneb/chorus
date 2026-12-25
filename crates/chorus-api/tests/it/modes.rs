//! Every deployment mode over HTTP: what `/api/auth/methods` says, which login routes answer,
//! whether `Remote-User` is read, and that device keys work in all of them.

use crate::common;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chorus_api::mode::{AuthMode, Deployment, ProxyTrust};
use chorus_api::router;
use chorus_auth::new_api_key;
use chorus_auth::roles::RoleGroups;
use chorus_domain::device::DeviceKind;
use common::{call, fake_oidc, from_peer, json_of, state, store};
use serde_json::Value;

const PROXY: &str = "10.0.0.2:51000";

async fn deployment(mode: AuthMode) -> Deployment {
    match mode {
        AuthMode::Local => Deployment::local(),
        AuthMode::Oidc => Deployment::Oidc(fake_oidc("http://127.0.0.1:4533").await.into()),
        AuthMode::OidcGated => Deployment::OidcGated(fake_oidc("http://127.0.0.1:4533").await.into()),
        AuthMode::ProxyHeader => Deployment::ProxyHeader(ProxyTrust {
            trusted_proxies: vec!["10.0.0.2".parse().unwrap()],
            roles: RoleGroups::default(),
        }),
    }
}

#[tokio::test]
async fn each_mode_offers_its_logins_and_only_proxy_header_reads_remote_user() {
    for mode in AuthMode::ALL.iter().copied() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path()).await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
        let k = DeviceKind::ChorusApp;
        let tui = tx.create_device(owner, "tui", k, k.default_scopes(), false).await.unwrap();
        let (key, h) = new_api_key().unwrap();
        tx.add_api_key(tui, &h).await.unwrap();
        tx.commit().await.unwrap();
        let app = router(Arc::new(state(store.clone(), dir.path(), deployment(mode).await, false)));

        // What the server offers, unauthenticated.
        let (st, body) = call(&app, Request::get("/api/auth/methods").body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK, "{mode}: {body}");
        let m: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(m["mode"], mode.as_str());
        let methods: Vec<&str> = m["methods"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        let expected: Vec<&str> = mode.login_methods().iter().map(|l| l.as_str()).collect();
        assert_eq!(methods, expected, "{mode}");
        assert_eq!(m["redirect_to_idp"], mode.redirects_to_idp(), "{mode}");

        // The OIDC login exists only in the OIDC modes; elsewhere 404 names the mode.
        let (st, body) = call(&app, Request::get("/auth/oidc/login").body(Body::empty()).unwrap()).await;
        if mode.needs_oidc() {
            assert_eq!(st, StatusCode::SEE_OTHER, "{mode}: {body}");
        } else {
            assert_eq!(st, StatusCode::NOT_FOUND, "{mode}");
            assert!(body.contains(mode.as_str()), "{mode}: the reason names the mode: {body}");
        }

        // `Remote-User` from the would-be proxy: believed only in proxy-header.
        let me = Request::get("/api/me").header("remote-user", "owner").body(Body::empty()).unwrap();
        let (st, body) = call(&app, from_peer(me, PROXY)).await;
        let want = if mode.needs_trusted_proxy() { StatusCode::OK } else { StatusCode::UNAUTHORIZED };
        assert_eq!(st, want, "{mode}: {body}");

        // Device API keys work in every mode.
        let me = Request::get("/api/me").header(header::AUTHORIZATION, format!("Bearer {}", key.expose()));
        let (st, body) = call(&app, me.body(Body::empty()).unwrap()).await;
        assert_eq!(st, StatusCode::OK, "{mode}: {body}");

        // A disabled user is refused even when the proxy vouches for them (a server with no
        // admin at all can still disable a non-admin).
        let mut tx = store.write().await.unwrap();
        assert!(tx.set_disabled(owner, true).await.unwrap().is_some());
        tx.commit().await.unwrap();
        let me = Request::get("/api/me").header("remote-user", "owner").body(Body::empty()).unwrap();
        let (st, body) = call(&app, from_peer(me, PROXY)).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "{mode}: {body}");
    }
}

#[tokio::test]
async fn an_oidc_login_is_bound_to_the_browser_that_started_it() {
    use chorus_auth::oidc::OidcError;
    let dir = tempfile::tempdir().unwrap();
    let app = router(Arc::new(state(store(dir.path()).await, dir.path(), deployment(AuthMode::Oidc).await, false)));
    let resp = tower::ServiceExt::oneshot(app.clone(), Request::get("/auth/oidc/login").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let location = resp.headers()[header::LOCATION].to_str().unwrap().to_owned();
    let state_param = location.split(['?', '&']).find_map(|kv| kv.strip_prefix("state=")).unwrap().to_owned();
    let cookie = resp.headers()[header::SET_COOKIE].to_str().unwrap().to_owned();
    assert!(cookie.starts_with(&format!("chorus_oidc={state_param};")), "{cookie}");
    assert!(cookie.contains("HttpOnly") && cookie.contains("Max-Age=600"), "{cookie}");

    // The callback without the cookie (another browser) is refused, with a generic body.
    let cb = format!("/auth/oidc/callback?code=c&state={state_param}");
    let (st, body) = call(&app, Request::get(&cb).body(Body::empty()).unwrap()).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert!(body.contains("details in the server log"), "{body}");
    // The IdP's error text is never reflected.
    let marker = "%3Cscript%3Ealert(1)%3C%2Fscript%3E";
    let (st, body) = call(
        &app,
        Request::get(format!("/auth/oidc/callback?error=x&error_description={marker}")).body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert!(!body.contains("alert"), "{body}");

    // At the library level: the binding is checked before anything else.
    let oidc = fake_oidc("http://127.0.0.1:4533").await;
    let (_, st) = oidc.begin(None);
    assert!(matches!(oidc.finish("c", &st, None).await, Err(OidcError::StateMismatch)));
    assert!(matches!(oidc.finish("c", &st, Some("other")).await, Err(OidcError::StateMismatch)));
    // With the right cookie it gets as far as the (fake, absent) token endpoint.
    assert!(matches!(oidc.finish("c", &st, Some(&st)).await, Err(OidcError::Exchange(_))));
}

/// One OIDC browser login against the fake IdP, started with `return_to` (raw, URL-encoded by
/// the caller); the callback's `Location`.
async fn login_returning_to(return_to: Option<&str>) -> String {
    login_as(return_to, "owner", chorus_auth::oidc::OidcPolicy::default()).await.0
}

/// One OIDC browser login whose ID token names `name` (empty: no profile claims at all) under
/// `policy`; the callback's `Location` and the store it signed in to.
async fn login_as(
    return_to: Option<&str>,
    name: &str,
    policy: chorus_auth::oidc::OidcPolicy,
) -> (String, chorus_store::Store, tempfile::TempDir) {
    let idp = common::fake_idp_with_tokens().await;
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path()).await;
    let app = oidc_app(&idp, &db, dir.path(), policy).await;
    (log_in(&app, &idp, return_to, name).await, db, dir)
}

/// chorus in OIDC mode against `idp`.
async fn oidc_app(
    idp: &common::FakeIdp,
    db: &chorus_store::Store,
    dir: &std::path::Path,
    policy: chorus_auth::oidc::OidcPolicy,
) -> axum::Router {
    let redirect = "http://127.0.0.1:4533/auth/oidc/callback";
    let oidc = chorus_auth::oidc::Oidc::discover(&idp.issuer, "chorus", None, redirect, policy).await.unwrap();
    router(Arc::new(state(db.clone(), dir, Deployment::Oidc(oidc.into()), false)))
}

/// One browser login on `app` whose ID token names `name` and no groups; the callback's `Location`.
async fn log_in(app: &axum::Router, idp: &common::FakeIdp, return_to: Option<&str>, name: &str) -> String {
    let start = return_to.map_or_else(|| "/auth/oidc/login".to_owned(), |r| format!("/auth/oidc/login?return_to={r}"));
    let resp = tower::ServiceExt::oneshot(app.clone(), Request::get(start).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER);
    let location = resp.headers()[header::LOCATION].to_str().unwrap().to_owned();
    let param =
        |name: &str| location.split(['?', '&']).find_map(|kv| kv.strip_prefix(&format!("{name}="))).unwrap().to_owned();
    let (st, nonce) = (param("state"), param("nonce"));
    let cookie = resp.headers()[header::SET_COOKIE].to_str().unwrap().split(';').next().unwrap().to_owned();
    let jwt = chorus_auth::device_flow::test_idp::mint_for(
        &idp.issuer,
        "chorus",
        Some(&nonce),
        "sub-1",
        name,
        &[],
        chrono::Utc::now(),
    );
    *idp.id_token.lock().unwrap() = Some(jwt);
    let cb = Request::get(format!("/auth/oidc/callback?code=c&state={st}")).header(header::COOKIE, cookie);
    let resp = tower::ServiceExt::oneshot(app.clone(), cb.body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(resp.status(), StatusCode::SEE_OTHER, "the login itself succeeds");
    resp.headers()[header::LOCATION].to_str().unwrap().to_owned()
}

/// emserv's setup (2026-12-14): `CHORUS_OIDC_ADMIN_GROUP=chorus-admin`, Authelia 4.39 (groups only
/// from userinfo), and an owner made admin by the CLI before. Each login sets the role from the
/// groups userinfo names; a login whose groups nobody names leaves it alone.
#[tokio::test]
async fn the_admin_group_from_userinfo_sets_the_role_at_every_login() {
    let policy = chorus_auth::oidc::OidcPolicy {
        allowed_group: None,
        roles: RoleGroups { admin: Some("chorus-admin".into()), ..RoleGroups::default() },
        link_existing: true,
        sign_in_again: None,
    };
    let idp = common::fake_idp_with_tokens().await;
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path()).await;
    let mut tx = db.write().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let app = oidc_app(&idp, &db, dir.path(), policy).await;
    let is_admin =
        || async { db.users().await.unwrap().into_iter().find(|u| u.user.id == owner).unwrap().user.is_admin };
    let says =
        |groups: &[&str]| Some(serde_json::json!({"sub": "sub-1", "preferred_username": "owner", "groups": groups}));

    // A member: the CLI's admin stays admin (the ID token names the user but no groups).
    *idp.userinfo.lock().unwrap() = says(&["users", "chorus-admin"]);
    log_in(&app, &idp, None, "owner").await;
    assert!(is_admin().await, "a member of the admin group is admin");
    // Out of the group at the IdP: no longer admin at the next login (the IdP owns roles).
    *idp.userinfo.lock().unwrap() = says(&["users"]);
    log_in(&app, &idp, None, "owner").await;
    assert!(!is_admin().await, "a non-member is not");
    // Back in: admin again.
    *idp.userinfo.lock().unwrap() = says(&["chorus-admin"]);
    log_in(&app, &idp, None, "owner").await;
    assert!(is_admin().await);
    // Userinfo down, or silent about groups: nothing says who is in which group, so nothing changes.
    for silent in [None, Some(serde_json::json!({"sub": "sub-1", "preferred_username": "owner"}))] {
        *idp.userinfo.lock().unwrap() = silent;
        log_in(&app, &idp, None, "owner").await;
        assert!(is_admin().await, "an IdP hiccup never demotes an admin");
    }
}

/// Everybody's rights as the admin's list shows them.
async fn row(db: &chorus_store::Store, name: &str) -> chorus_store::UserSummary {
    db.users().await.unwrap().into_iter().find(|u| u.user.name == name).unwrap()
}

/// A guest group in a browser login: a new person starts as a guest, joins the library when their group says so,
/// and loses it with their queue the same way. Their apps follow at once, whoever signed them in.
#[tokio::test]
async fn the_guest_group_decides_at_every_login() {
    let policy = chorus_auth::oidc::OidcPolicy {
        roles: RoleGroups {
            admin: Some("chorus-admin".into()),
            member: Some("chorus-member".into()),
            guest: Some("chorus-guest".into()),
        },
        sign_in_again: Some(std::time::Duration::from_secs(7 * 86_400)),
        ..chorus_auth::oidc::OidcPolicy::default()
    };
    let idp = common::fake_idp_with_tokens().await;
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path()).await;
    let app = oidc_app(&idp, &db, dir.path(), policy).await;
    let says =
        |groups: &[&str]| Some(serde_json::json!({"sub": "sub-1", "preferred_username": "friend", "groups": groups}));

    *idp.userinfo.lock().unwrap() = says(&["others"]);
    log_in(&app, &idp, None, "friend").await;
    let new = row(&db, "friend").await;
    assert!(new.user.standing.is_guest() && new.says.guest.is_none(), "in neither group: the safe side");

    // An app of theirs, and a song waiting in their player.
    let mut tx = db.write().await.unwrap();
    let k = DeviceKind::ChorusApp;
    let phone = tx.create_device(new.user.id, "phone", k, k.default_scopes(), false).await.unwrap();
    let (key, h) = new_api_key().unwrap();
    tx.add_api_key(phone, &h).await.unwrap();
    tx.commit().await.unwrap();
    let app_says = async || {
        let r = Request::get("/api/me").header(header::AUTHORIZATION, format!("Bearer {}", key.expose()));
        let (status, me) = call(&app, r.body(Body::empty()).unwrap()).await;
        (status, status.is_success().then(|| common::json_of(&me)["standing"] == "guest"))
    };
    let (guest_now, member_now) = ((StatusCode::OK, Some(true)), (StatusCode::OK, Some(false)));
    assert_eq!(app_says().await, guest_now);

    *idp.userinfo.lock().unwrap() = says(&["chorus-member"]);
    log_in(&app, &idp, None, "friend").await;
    let member = row(&db, "friend").await;
    assert!(!member.user.standing.is_guest() && member.says.guest == Some(false));
    assert_eq!(app_says().await, member_now, "the same app, without signing in again");
    // Nobody names the groups: nothing changes.
    *idp.userinfo.lock().unwrap() = None;
    log_in(&app, &idp, None, "friend").await;
    assert!(!row(&db, "friend").await.user.standing.is_guest());

    *idp.userinfo.lock().unwrap() = says(&["chorus-guest", "chorus-member"]);
    log_in(&app, &idp, None, "friend").await;
    let guest = row(&db, "friend").await;
    assert!(guest.user.standing.is_guest() && guest.says.guest == Some(true), "guest counts more than member");
    assert_eq!(app_says().await, guest_now, "the app follows at once");

    // Not seen for too long: the app waits, and goes on after the next login.
    let mut tx = db.write().await.unwrap();
    assert_eq!(tx.pause_unseen(chorus_domain::time::UnixMs(i64::MAX)).await.unwrap(), [guest.user.id]);
    tx.commit().await.unwrap();
    assert_eq!(app_says().await, (StatusCode::UNAUTHORIZED, None));
    *idp.userinfo.lock().unwrap() = says(&["chorus-admin", "chorus-guest"]);
    log_in(&app, &idp, None, "friend").await;
    let admin = row(&db, "friend").await;
    assert!(admin.user.is_admin && !admin.user.standing.is_guest() && !admin.paused, "admin wins");
    assert_eq!(app_says().await, member_now);
}

/// The owner, 2026-12-13: "chorus should open even if authelia is down". Who is due signs in again only while the
/// sign-in service answers this server; a client's word about it counts for nothing.
#[tokio::test]
async fn nobody_must_sign_in_again_while_the_identity_provider_is_down() {
    let idp = common::fake_idp_with_tokens().await;
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path()).await;
    let state = Arc::new(state(db.clone(), dir.path(), Deployment::local(), false));
    let app = router(state.clone());
    let mut tx = db.write().await.unwrap();
    let friend = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
    tx.link_identity(&idp.issuer, "sub-1", friend).await.unwrap();
    tx.follow_groups(friend, None, true).await.unwrap();
    tx.commit().await.unwrap();
    let cookie = common::session(&db, friend).await;
    let me = async || {
        let r = Request::get("/api/me").header(header::COOKIE, &cookie).header("x-idp-down", "1");
        call(&app, r.body(Body::empty()).unwrap()).await.0
    };
    let (later, down) = (chorus_domain::time::UnixMs(i64::MAX), "http://127.0.0.1:1");
    let ask = async |issuer: &str| state.svc().accounts().ask_to_sign_in_again(issuer, later).await.unwrap();

    assert!(!ask(down).await, "due, but nobody could sign in");
    assert_eq!(me().await, StatusCode::OK);
    assert!(ask(&idp.issuer).await, "it answers: now they are asked");
    assert_eq!(me().await, StatusCode::UNAUTHORIZED);
    assert!(!ask(&idp.issuer).await);
    // It goes down while they wait: the same session goes on, and is asked once it answers again.
    assert!(ask(down).await);
    assert_eq!(me().await, StatusCode::OK);
    assert!(ask(&idp.issuer).await);
    assert_eq!(me().await, StatusCode::UNAUTHORIZED);
    // Locked out by hand: down or not, they stay out.
    let mut tx = db.write().await.unwrap();
    tx.set_disabled(friend, true).await.unwrap();
    tx.commit().await.unwrap();
    ask(down).await;
    assert_eq!(me().await, StatusCode::UNAUTHORIZED);
}

/// The proxy's groups are read at each request; who is a guest is stored, so that their apps follow.
#[tokio::test]
async fn the_proxys_groups_make_guests_too() {
    let dir = tempfile::tempdir().unwrap();
    let db = store(dir.path()).await;
    let mut tx = db.write().await.unwrap();
    for name in ["friend", "keeper"] {
        tx.create_user(&chorus_domain::user::UserName::parse(name).unwrap(), name == "keeper").await.unwrap();
    }
    tx.commit().await.unwrap();
    let roles = RoleGroups {
        admin: Some("chorus-admin".into()),
        member: Some("chorus-member".into()),
        guest: Some("chorus-guest".into()),
    };
    let trust = ProxyTrust { trusted_proxies: vec!["10.0.0.2".parse().unwrap()], roles };
    let app = router(Arc::new(state(db.clone(), dir.path(), Deployment::ProxyHeader(trust), false)));
    let standing = async |user: &str, groups: &str| {
        let r = Request::get("/api/me").header("remote-user", user).header("remote-groups", groups);
        let (status, me) = call(&app, from_peer(r.body(Body::empty()).unwrap(), PROXY)).await;
        assert_eq!(status, StatusCode::OK);
        json_of(&me)["standing"].as_str().unwrap().to_owned()
    };
    assert_eq!(standing("friend", "others").await, "member", "here before, in no group: as they were");
    assert_eq!(standing("friend", "others,chorus-guest").await, "guest");
    assert!(row(&db, "friend").await.user.standing.is_guest(), "stored");
    assert_eq!(standing("friend", "others").await, "guest", "stays so while no group says more");
    assert_eq!(standing("friend", "chorus-member").await, "member");
    assert_eq!(standing("keeper", "chorus-admin,chorus-guest").await, "member", "admin wins");
    assert_eq!(standing("keeper", "chorus-guest").await, "guest");
    let keeper = row(&db, "keeper").await;
    assert!(!keeper.user.is_admin && keeper.user.standing.is_guest());
}

/// The first real login (2026-12-13) was refused: Authelia 4.39 keeps the username and groups
/// out of the ID token. The userinfo endpoint fills them in.
#[tokio::test]
async fn an_id_token_without_a_profile_is_completed_from_userinfo() {
    let policy = chorus_auth::oidc::OidcPolicy {
        allowed_group: Some("admin".into()),
        roles: RoleGroups { admin: Some("admin".into()), ..RoleGroups::default() },
        link_existing: false,
        sign_in_again: None,
    };
    let (to, db, _dir) = login_as(None, "", policy).await;
    assert_eq!(to, "/");
    let users = db.users().await.unwrap();
    let owner = users.iter().map(|s| &s.user).find(|u| u.name == "owner").expect("the account is named from userinfo");
    assert!(owner.is_admin, "and its groups came from userinfo too");
}

#[tokio::test]
async fn an_oidc_login_returns_to_a_same_origin_path_only() {
    assert_eq!(login_returning_to(None).await, "/");
    assert_eq!(login_returning_to(Some("%2Fpair%3Fcode%3DBCDF-GHJK")).await, "/pair?code=BCDF-GHJK");
    // Open-redirect attempts: the login still works and ends on `/`.
    for evil in [
        "%2F%2Fevil.example",         // //evil.example
        "https%3A%2F%2Fevil.example", // absolute
        "%2F%5Cevil.example",         // /\evil.example
        "%5C%5Cevil.example",         // \\evil.example
        "%2F%09%2Fevil.example",      // /<tab>/evil.example
        "javascript%3Aalert(1)",
        "%2Fauth%2Foidc%2Flogin", // a loop
    ] {
        assert_eq!(login_returning_to(Some(evil)).await, "/", "{evil}");
    }
}

/// The owner, 2026-12-13: "chorus should open even if authelia is down". With the IdP down the
/// server answers, device keys work and the login says so (503); once the IdP is up, the next
/// login finds it.
#[tokio::test]
async fn chorus_serves_while_the_identity_provider_is_down_and_finds_it_later() {
    use std::sync::atomic::{AtomicBool, Ordering};

    use chorus_auth::at_idp::AtIdp;
    use chorus_auth::oidc::{Oidc, OidcError, OidcPolicy};

    let issuer = common::fake_idp().await;
    let up = Arc::new(AtomicBool::new(false));
    let oidc = {
        let up = Arc::clone(&up);
        Arc::new(AtIdp::new("the OIDC login", move || {
            let (issuer, up) = (issuer.clone(), up.load(Ordering::SeqCst));
            async move {
                if !up {
                    return Err(OidcError::Discovery { issuer, reason: "connection refused".into() });
                }
                Oidc::discover(
                    &issuer,
                    "chorus",
                    None,
                    "http://127.0.0.1:4533/auth/oidc/callback",
                    OidcPolicy::default(),
                )
                .await
            }
        }))
    };
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path()).await;
    let (key, hash) = new_api_key().unwrap();
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    let device = tx
        .create_device(user, "phone", DeviceKind::ChorusApp, DeviceKind::ChorusApp.default_scopes(), false)
        .await
        .unwrap();
    tx.add_api_key(device, &hash).await.unwrap();
    tx.commit().await.unwrap();
    let app = router(Arc::new(state(store, dir.path(), Deployment::OidcGated(oidc), false)));
    let get = |path: &str, key: Option<&str>| {
        let mut r = Request::get(path);
        if let Some(k) = key {
            r = r.header(header::AUTHORIZATION, format!("Bearer {k}"));
        }
        tower::ServiceExt::oneshot(app.clone(), r.body(Body::empty()).unwrap())
    };

    assert_eq!(get("/api/auth/methods", None).await.unwrap().status(), StatusCode::OK);
    assert_eq!(get("/api/me", Some(key.expose())).await.unwrap().status(), StatusCode::OK, "device keys work");
    assert_eq!(get("/auth/oidc/login", None).await.unwrap().status(), StatusCode::SERVICE_UNAVAILABLE);

    up.store(true, Ordering::SeqCst);
    assert_eq!(get("/auth/oidc/login", None).await.unwrap().status(), StatusCode::SEE_OTHER, "found at the next login");
}
