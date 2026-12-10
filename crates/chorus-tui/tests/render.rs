//! The TUI against a real chorusd in process (the real `chorus_api::router` over a real store,
//! as client-core's `tests/support`): sync into a fresh mirror, browse the library, play an
//! album through the player actor, and render every view on ratatui's `TestBackend`.
//! `cargo test -p chorus-tui --test render -- --nocapture` prints the screens.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use chorus_api::ApiState;
use chorus_api::mode::Deployment;
use chorus_auth::ServerKey;
use chorus_client_core::credentials::Stored;
use chorus_client_core::player::Transport;
use chorus_client_core::session::{self, Account, Audio, Options};
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::path::LibRoot;
use chorus_services::transcode::Transcoder;
use chorus_store::testutil::{add_file, artist, file};
use chorus_tui::action::Action;
use chorus_tui::app::App;
use chorus_tui::services::{Inputs, Services};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

struct Server {
    url: String,
    key: String,
    device: chorus_domain::id::DeviceUid,
    _dir: tempfile::TempDir,
}

/// Two artists, an album each, two tracks per album.
async fn server() -> Server {
    let (store, dir) = chorus_store::testutil::store_with_lib().await;
    for (n, (who, album, title)) in [
        ("Burial", "Untrue", "Archangel"),
        ("Burial", "Untrue", "Near Dark"),
        ("Four Tet", "Rounds", "Hands"),
        ("Four Tet", "Rounds", "She Moves She"),
    ]
    .into_iter()
    .enumerate()
    {
        let track = u32::try_from(n % 2 + 1).unwrap();
        let mut f = file(&format!("{who}/{album}/0{track}.opus"), title, track, Codec::Opus);
        f.tags.artists = vec![artist(who)];
        f.tags.album_artists = vec![artist(who)];
        f.tags.album = album.into();
        add_file(&store, &f).await;
    }
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let device = chorus_auth::register_device(&store, user, "test TUI", DeviceKind::ChorusApp).await.unwrap();
    let state = ApiState {
        search: chorus_services::search::Search::empty(store.clone()),
        scrobbles: chorus_services::scrobble::Scrobbles::new(store.clone()),
        scans: chorus_services::scans::Scans::new(store.clone()),
        store: store.clone(),
        root: LibRoot::new(dir.path().join("lib")).unwrap(),
        transcoder: Transcoder::new("ffmpeg", dir.path().join("cache"), 1 << 20).unwrap(),
        key: ServerKey::load_or_create(&dir.path().join("server.key")).unwrap(),
        deployment: Deployment::local(),
        connect: chorus_services::connect::Hub::new(),
        secure_cookies: false,
        public_origin: "http://127.0.0.1".into(),
        logouts: tokio::sync::watch::Sender::new(0),
        device_login: chorus_api::pairing::DeviceLogin::new(None, None),
        forwarded_for: chorus_api::client_addr::ForwardedFor::none(),
        ports: chorus_api::ports::Ports::none(),
        server_settings: tokio::sync::watch::Sender::new(chorus_domain::settings::ServerSettings::default()),
    };
    let app = chorus_api::router(Arc::new(state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });
    Server { url, key: device.api_key.expose().clone(), device: device.device.uid, _dir: dir }
}

/// Feed the app what the event loop would until `done` holds (or fail after 10 s).
async fn pump(app: &mut App, inputs: &mut Inputs, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !done(app) {
        tokio::select! {
            Some(ev) = inputs.events.recv() => app.on_event(ev),
            Ok(()) = inputs.streams.snapshots.changed() => {
                app.on_snapshot(inputs.streams.snapshots.borrow_and_update().clone());
            }
            Ok(()) = inputs.streams.sync.changed() => app.on_sync(*inputs.streams.sync.borrow_and_update()),
            () = tokio::time::sleep_until(deadline) => panic!("timed out waiting for {what}"),
        }
    }
}

fn key(app: &mut App, code: KeyCode) {
    app.on_key(&KeyEvent::new(code, KeyModifiers::NONE));
}

/// The screen as text, one line per row (trailing spaces trimmed).
fn screen(app: &mut App) -> String {
    let mut term = Terminal::new(TestBackend::new(100, 24)).unwrap();
    term.draw(|f| chorus_tui::ui::draw(f, app)).unwrap();
    let buf = term.backend().buffer();
    let mut out = String::new();
    for y in 0..buf.area.height {
        let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
        out.push_str(row.trim_end());
        out.push('\n');
    }
    out
}

fn show(name: &str, text: &str) -> String {
    println!("==== {name} ====\n{text}");
    text.to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_view_renders_against_a_real_server() {
    let srv = server().await;
    let data = tempfile::tempdir().unwrap();
    let account = Account {
        server: srv.url.clone(),
        stored: Stored {
            user: "owner".into(),
            device_name: "test TUI".into(),
            device_id: srv.device,
            api_key: srv.key,
        },
    };
    let opts = Options { audio: Audio::None, connect: false, data_dir: data.path().to_owned() };
    let (session, streams) = session::start(&account, &opts).await.unwrap();
    let (services, mut inputs) = Services::new(session, streams);
    let mut app = App::new(services.clone(), inputs.streams.snapshots.borrow().clone());
    pump(&mut app, &mut inputs, "the first sync and catalogue", |a| a.library.albums.len() == 2).await;

    // Library: artists by name, closed; Enter opens, Enter again on a track plays its album.
    app.run(Action::ShowLibrary);
    let lib = show("library", &screen(&mut app));
    assert!(lib.contains("▸ Burial") && lib.contains("▸ Four Tet"), "{lib}");
    key(&mut app, KeyCode::Enter); // open Burial
    key(&mut app, KeyCode::Char('j')); // its album
    key(&mut app, KeyCode::Enter); // open Untrue
    key(&mut app, KeyCode::Char('j'));
    key(&mut app, KeyCode::Char('j')); // Near Dark
    let lib = show("library, opened", &screen(&mut app));
    assert!(lib.contains("▾ Untrue") && lib.contains("Near Dark"), "{lib}");
    key(&mut app, KeyCode::Enter);
    pump(&mut app, &mut inputs, "Near Dark playing", |a| {
        a.snapshot.transport == Transport::Playing
            && a.current_track().and_then(|t| a.track(t)).is_some_and(|t| t.title == "Near Dark")
    })
    .await;
    assert_eq!(app.snapshot.queue.entries().len(), 2, "the whole album is queued, starting at the track");

    // Transport: pause, volume (rendered from the snapshot, never from local guesses).
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Char('-'));
    pump(&mut app, &mut inputs, "paused at 95 %", |a| {
        a.snapshot.transport == Transport::Paused && a.snapshot.volume.percent() == 95
    })
    .await;

    app.run(Action::ShowNow);
    let now = show("now playing", &screen(&mut app));
    assert!(now.contains("Near Dark") && now.contains("Synced lyrics") && now.contains("cover art · later"), "{now}");
    assert!(now.contains("vol 95%"), "{now}");

    app.run(Action::ShowQueue);
    let queue = show("queue", &screen(&mut app));
    assert!(queue.contains("Queue — 2 tracks") && queue.contains("▶   2  Near Dark"), "{queue}");

    // Search (the mirror's full-text index): typing runs it, Enter leaves the box.
    app.run(Action::Search);
    for c in "four".chars() {
        key(&mut app, KeyCode::Char(c));
    }
    pump(&mut app, &mut inputs, "search hits", |a| !a.search.busy && !a.search.hits.is_empty()).await;
    let search = show("search", &screen(&mut app));
    assert!(search.contains("artist  Four Tet"), "{search}");

    app.run(Action::ShowDiscover);
    assert!(show("discover", &screen(&mut app)).contains("later (phase B, M8)"));
    app.run(Action::ShowPlaylists);
    assert!(show("playlists", &screen(&mut app)).contains("No playlists yet."));
    app.run(Action::Settings);
    let settings = show("settings", &screen(&mut app));
    assert!(settings.contains(&srv.url) && settings.contains("Audio       none"), "{settings}");
    app.run(Action::Help);
    let help = show("help", &screen(&mut app));
    assert!(help.contains("play / pause") && help.contains("gg Home"), "{help}");
    key(&mut app, KeyCode::Esc);
    assert!(app.overlay.is_none());
    key(&mut app, KeyCode::Char('q'));
    assert!(app.quit);
    services.session.shutdown().await;
}
