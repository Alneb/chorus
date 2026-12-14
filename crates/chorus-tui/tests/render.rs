//! The TUI against a real chorusd in process (the real `chorus_api::router` over a real store,
//! as client-core's `tests/support`): sync into a fresh mirror, browse the library, play an
//! album through the player actor, and render every view on ratatui's `TestBackend`.
//! `cargo test -p chorus-tui --test render -- --nocapture` prints the screens.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chorus_api::ApiState;
use chorus_api::mode::Deployment;
use chorus_api::ports::{BoxFuture, LastFmSession, LinkError, Ports, SinkLinks, Unwired};
use chorus_auth::ServerKey;
use chorus_client_core::credentials::Stored;
use chorus_client_core::discover::HomeRow;
use chorus_client_core::player::Transport;
use chorus_client_core::session::{self, Account, Audio, Options, SyncStatus, SyncView};
use chorus_client_core::sync::{Count, SnapshotKind, SnapshotProgress};
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::lyrics::{LyricsKind, LyricsSource, Version};
use chorus_domain::outbox::{BaseUrl, Sink};
use chorus_domain::path::LibRoot;
use chorus_domain::secret::Secret;
use chorus_services::transcode::Transcoder;
use chorus_store::testutil::{add_file, artist, file};
use chorus_tui::action::Action;
use chorus_tui::app::{App, Setup, View};
use chorus_tui::art::Detection;
use chorus_tui::config::Files;
use chorus_tui::event::Event;
use chorus_tui::hit::Target;
use chorus_tui::services::{Inputs, Services};
use crossterm::event::{Event as TermEvent, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui_image::picker::Picker;

/// Multi-select's step [G-091].
#[path = "render/marks.rs"]
mod marks;

/// Albums and artists in full [G-366].
#[path = "render/full.rs"]
mod full;
/// The Genres popup's step [G-245].
#[path = "render/genres.rs"]
mod genres;
/// The artist and album information's step [G-247].
#[path = "render/info.rs"]
mod info;

/// Playlist editing's steps [G-133].
#[path = "render/playlists.rs"]
mod playlists;

struct Server {
    url: String,
    key: String,
    device: chorus_domain::id::DeviceUid,
    links: Arc<FakeLinks>,
    /// For what only an import makes (an unmatched playlist entry).
    store: chorus_store::Store,
    owner: chorus_domain::id::UserId,
    _dir: tempfile::TempDir,
}

/// ListenBrainz and Last.fm as the accounts popup needs them: token `good` is lb-name's; the
/// Last.fm link is approved once `approved` is set.
#[derive(Debug, Default)]
struct FakeLinks {
    approved: AtomicBool,
}

impl SinkLinks for FakeLinks {
    fn lastfm_available(&self) -> bool {
        true
    }

    fn default_url(&self, protocol: Sink) -> BaseUrl {
        protocol.default_url()
    }

    fn check_lb_token<'a>(
        &'a self,
        _: &'a BaseUrl,
        token: &'a Secret<String>,
    ) -> BoxFuture<'a, Result<String, LinkError>> {
        let ok = token.expose() == "good";
        Box::pin(async move { if ok { Ok("lb-name".to_owned()) } else { Err(LinkError::Refused("not valid".into())) } })
    }

    fn set_lastfm_app(&self, _: Secret<String>, secret: Secret<String>) -> BoxFuture<'_, Result<(), LinkError>> {
        let ok = secret.expose() == "good";
        Box::pin(async move { if ok { Ok(()) } else { Err(LinkError::Refused("Last.fm refused".into())) } })
    }

    fn lastfm_start<'a>(&'a self, _: &'a BaseUrl) -> BoxFuture<'a, Result<(String, String), LinkError>> {
        Box::pin(async { Ok(("tok1".to_owned(), "https://last.fm/api/auth?token=tok1".to_owned())) })
    }

    fn lastfm_session<'a>(
        &'a self,
        _: &'a BaseUrl,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Option<LastFmSession>, LinkError>> {
        let approved = self.approved.load(Ordering::SeqCst);
        Box::pin(async move {
            Ok(approved.then(|| LastFmSession { name: "lfm-name".into(), key: Secret::new("sk".into()) }))
        })
    }
}

/// Two artists, an album each, two tracks per album.
/// Two scrobbled listens for the Listens popup [G-086]: one the resolver links to Archangel,
/// one ("Arch-Angel (live)") it can't, so it waits among the unlinked texts.
async fn seed_listens(store: &chorus_store::Store, user: chorus_domain::id::UserId) {
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
    let client = store.devices().await.unwrap().into_iter().find(|d| d.name == "test TUI").unwrap().id;
    let mut tx = store.write().await.unwrap();
    for (i, title) in ["Archangel", "Arch-Angel (live)"].iter().enumerate() {
        let l = NewListen {
            user,
            at: chorus_domain::time::UnixMs(1_765_000_000_000 + i64::try_from(i).unwrap() * 600_000),
            text: ListenText::new("Burial", title, None).unwrap(),
            origin: ListenOrigin::External { client },
            recording: None,
        };
        let found = chorus_services::scrobble::resolve::find(store, &l.text).await.unwrap();
        tx.insert_listen(&l, None, found.as_ref()).await.unwrap();
    }
    tx.commit().await.unwrap();
}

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
        let (recording, _) = add_file(&store, &f).await;
        if title == "Near Dark" {
            // Synced lyrics, as LRCLIB would store them: the whole chain to the Now playing view.
            let lrc = "[00:00.00]The first line of Near Dark\n[09:00.00]A line far later";
            let v = Version::from_text(lrc, LyricsKind::Original, None).unwrap();
            let mut tx = store.write().await.unwrap();
            tx.replace_fetched_lyrics(recording, LyricsSource::Lrclib, &[v]).await.unwrap();
            tx.commit().await.unwrap();
        }
    }
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    // Someone to share a playlist with [G-133].
    tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let device = chorus_auth::register_device(&store, user, "test TUI", DeviceKind::ChorusApp).await.unwrap();
    seed_listens(&store, user).await;
    let links = Arc::new(FakeLinks::default());
    let state = ApiState {
        // A real index: online, search is the server's ranked search (client-core's choice).
        search: chorus_services::search::Search::once(store.clone()).await.unwrap(),
        scrobbles: chorus_services::scrobble::Scrobbles::new(store.clone()),
        scans: chorus_services::scans::Scans::new(store.clone()),
        store: store.clone(),
        root: LibRoot::new(dir.path().join("lib")).unwrap(),
        transcoder: Transcoder::new("ffmpeg", dir.path().join("cache"), 1 << 20).unwrap(),
        art: chorus_services::art::ArtCache::new(dir.path().join("art-cache"), 1 << 20).unwrap(),
        key: ServerKey::load_or_create(&dir.path().join("server.key")).unwrap(),
        deployment: Deployment::local(),
        connect: chorus_services::connect::Hub::new(),
        secure_cookies: false,
        public_origin: "http://127.0.0.1".into(),
        logouts: tokio::sync::watch::Sender::new(0),
        device_login: chorus_api::pairing::DeviceLogin::new(None, None),
        forwarded_for: chorus_api::client_addr::ForwardedFor::none(),
        // MusicBrainz as one fixed release: Rounds by Four Tet, for the Sources popup [G-304].
        ports: Ports::new(links.clone(), Arc::new(Unwired)).with_metadata(chorus_services::metadata::Metadata::new(
            store.clone(),
            vec![Arc::new(
                chorus_services::metadata::fixed::FixedSource::release(
                    MBID,
                    "Rounds",
                    "Four Tet",
                    &[("Hands", 200_000), ("She Moves She", 200_000)],
                )
                .unwrap(),
            )],
        )),
        server_settings: tokio::sync::watch::Sender::new(chorus_domain::settings::ServerSettings::default()),
        // A canned stream provider: the Discover view's search, end to end through the server.
        discover: chorus_services::discover::Discover::new(
            vec![std::sync::Arc::new(chorus_services::discover::Canned::ytmusic(&[(
                "4IJI6soiQhI",
                "Morning Side (Live)",
                "Four Tet",
                1234,
            )]))],
            None,
        ),
    };
    let app = chorus_api::router(Arc::new(state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
    });
    Server {
        url,
        key: device.api_key.expose().clone(),
        device: device.device.uid,
        links,
        store,
        owner: user,
        _dir: dir,
    }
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
    screen_w(app, 110)
}

/// The screen at a given width.
fn screen_w(app: &mut App, width: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(width, 30)).unwrap();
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
async fn every_view_renders_and_taps_work_against_a_real_server() {
    let srv = server().await;
    let data = tempfile::tempdir().unwrap();
    let account = Account {
        server: srv.url.clone(),
        stored: Stored {
            user: "owner".into(),
            device_name: "test TUI".into(),
            device_id: srv.device,
            api_key: srv.key.clone(),
            gate: None,
        },
    };
    let opts = Options { audio: Audio::None, connect: false, data_dir: data.path().to_owned() };
    let (session, streams) = session::start(&account, &opts).await.unwrap();
    let (services, mut inputs) = Services::new(session, streams, Files::default());
    let setup = Setup { art: Detection::fixed(Picker::halfblocks()), ..Setup::default() };
    let mut app = App::new(services.clone(), inputs.streams.snapshots.borrow().clone(), setup);
    while_the_first_sync_copies(&mut app);
    // The library reloads as each kind lands: wait for the whole first sync, not the first albums.
    pump(&mut app, &mut inputs, "the first sync and catalogue", |a| {
        a.sync.synced() && a.library.albums.len() == 2 && !a.library.tracks.is_empty()
    })
    .await;
    browse_and_play(&mut app, &mut inputs).await;
    taps(&mut app, &mut inputs).await;
    explore(&mut app, &mut inputs).await;
    cover_column_follows_width_and_c(&mut app);
    the_other_views(&mut app, &mut inputs, &srv.url).await;
    library_control(&mut app);
    mix_and_imports(&mut app, &mut inputs).await;
    scrobble_accounts(&mut app, &mut inputs, &srv.links).await;
    lyrics_and_sleep(&mut app, &mut inputs).await;
    journal(&mut app, &mut inputs).await;
    listens(&mut app, &mut inputs).await;
    metadata_sources(&mut app, &mut inputs).await;
    copy_preference(&mut app, &mut inputs).await;
    marks::marks(&mut app, &mut inputs).await;
    genres::browses(&mut app);
    info::reads(&mut app);
    playlists::edits(&mut app, &mut inputs).await;
    playlists::seed_unmatched(&srv).await;
    services.session.client.sync().await.unwrap();
    playlists::matching(&mut app, &mut inputs).await;
    // Last: the fixture's tracks have no files, so a real scan of the empty root removes them.
    upkeep(&mut app, &mut inputs).await;
    services.session.shutdown().await;
}

/// Before the mirror holds anything, the Library says how far the first sync has got instead of
/// looking empty (owner, session 012: "it takes a while before the library is visible").
fn while_the_first_sync_copies(app: &mut App) {
    let mut p = SnapshotProgress::default();
    p.set(SnapshotKind::Albums, Count { done: 812, total: Some(812) });
    p.set(SnapshotKind::Editions, Count { done: 120, total: Some(823) });
    p.finished = 1;
    app.on_sync(SyncView { status: SyncStatus::Running, generation: 0, progress: Some(p), ..SyncView::default() });
    app.run(Action::ShowLibrary);
    let lib = show("library while the first sync copies", &screen(app));
    assert!(lib.contains("syncing library… albums 812 · editions 120/823"), "{lib}");
    assert!(lib.contains("albums appear here as they arrive"), "never a blank screen: {lib}");
}

/// The cover column hides below 90 columns by itself; `c` shows it there and hides it when wide.
fn cover_column_follows_width_and_c(app: &mut App) {
    const CAPTION: &str = "artist · 1 album";
    app.run(Action::ShowLibrary);
    app.run(Action::Top);
    assert!(screen_w(app, 110).contains(CAPTION), "wide: shown");
    let narrow = show("library at 80 columns", &screen_w(app, 80));
    assert!(!narrow.contains(CAPTION), "narrow: hidden by itself: {narrow}");
    app.run(Action::ToggleCover);
    assert!(screen_w(app, 80).contains(CAPTION), "narrow + c: shown");
    app.run(Action::ToggleCover);
    assert!(!screen_w(app, 80).contains(CAPTION), "c again: hidden");
    app.run(Action::ToggleCover);
    assert!(screen_w(app, 110).contains(CAPTION), "wide + c: shown");
    app.run(Action::ToggleCover);
    assert!(!screen_w(app, 110).contains(CAPTION), "wide + c again: hidden at any width");
    app.run(Action::ToggleCover);
}

/// Library tree, play an album, transport keys, now playing and queue.
async fn browse_and_play(app: &mut App, inputs: &mut Inputs) {
    // Library: artists by name, closed; Enter opens, Enter again on a track plays its album.
    app.run(Action::ShowLibrary);
    let lib = show("library", &screen(app));
    assert!(lib.contains("▸ Burial") && lib.contains("▸ Four Tet"), "{lib}");
    assert!(lib.contains("artist · 1 album"), "the cover column describes the selection: {lib}");
    assert!(lib.contains("Enter open · play") && lib.contains("? keys"), "contextual hints: {lib}");
    key(app, KeyCode::Enter); // open Burial
    key(app, KeyCode::Char('j')); // its album
    key(app, KeyCode::Enter); // open Untrue
    key(app, KeyCode::Char('j'));
    key(app, KeyCode::Char('j')); // Near Dark
    let lib = show("library, opened", &screen(app));
    assert!(lib.contains("▾ Untrue") && lib.contains("Near Dark"), "{lib}");
    key(app, KeyCode::Enter);
    pump(app, inputs, "Near Dark playing", |a| {
        a.snapshot.transport == Transport::Playing
            && a.current_track().and_then(|t| a.track(t)).is_some_and(|t| t.title == "Near Dark")
    })
    .await;
    assert_eq!(app.snapshot.queue.entries().len(), 2, "the whole album is queued, starting at the track");

    // Transport: pause, volume (rendered from the snapshot, never from local guesses).
    key(app, KeyCode::Char(' '));
    key(app, KeyCode::Char('-'));
    pump(app, inputs, "paused at 95 %", |a| {
        a.snapshot.transport == Transport::Paused && a.snapshot.volume.percent() == 95
    })
    .await;
    assert_eq!(app.config.volume, Some(95), "the volume is kept for the next start");

    app.run(Action::ShowNow);
    pump(app, inputs, "Near Dark's lyrics", |a| a.lyrics.shown.is_some()).await;
    let now = show("now playing", &screen(app));
    assert!(now.contains("The first line of Near Dark") && now.contains("A line far later"), "{now}");
    assert!(now.contains("Near Dark") && !now.contains("lyrics · soon") && now.contains("visualiser · soon"), "{now}");
    assert!(now.contains("vol 95%") && now.contains("repeat off"), "{now}");
    // The track is named once, by the view: no cover caption, and the bar says the queue place
    // and the format (G-321)
    // (owner, 2026-12-11: the title was shown three times).
    assert!(!now.contains("now playing") && now.contains("of 2") && now.contains("OPUS 160 kbps"), "{now}");
    assert_eq!(now.matches("Untrue").count(), 1, "the album line once: {now}");
    assert_eq!(now.matches("0:00").count(), 1, "the progress shows once (the player bar): {now}");
    assert!(!now.contains('┌') && !now.contains('╭'), "no boxes for unbuilt features: {now}");

    app.run(Action::ShowQueue);
    let queue = show("queue", &screen(app));
    assert!(queue.contains("2 tracks · 0 next in queue · repeat off") && queue.contains("▶   2  Near Dark"), "{queue}");
    assert!(queue.contains("r shuffle"), "{queue}");
    // Sections (G-154): what played, then now playing; the selection skips the headings.
    assert!(queue.contains("Played (1)") && queue.contains("Now playing"), "{queue}");
    app.run(Action::Top);
    app.run(Action::Down);
    let rows = &app.queue_rows;
    let on = app.queue_list.selected().and_then(|i| rows.get(i).copied());
    assert!(on.is_some_and(|r| r.entry().is_some()), "a heading is never selected: {on:?}");
}

/// Everything by tapping: tabs, rows, wheel, player-bar buttons, seek, popups.
async fn taps(app: &mut App, inputs: &mut Inputs) {
    // ---- touch: everything by tapping (the hit map of the frame just drawn) ----
    let _ = screen(app);
    // Tap the Library tab.
    tap(app, Target::Tab(View::Library));
    assert_eq!(app.view, View::Library);
    let _ = screen(app);
    // Tap a row: it is selected; tap it again: it opens (Four Tet, closed).
    let four_tet = app.tree.rows.len() - 1;
    tap(app, Target::Row(four_tet));
    assert_eq!(app.tree.list.selected(), Some(four_tet));
    let _ = screen(app);
    let rows = app.tree.rows.len();
    tap(app, Target::Row(four_tet));
    assert!(app.tree.rows.len() > rows, "the second tap opened the artist");
    // The wheel moves the selection.
    let _ = screen(app);
    let at = app.tree.list.selected();
    let (x, y) = centre(app.hits.find(Target::Row(0)).unwrap());
    app.on_mouse(mouse(MouseEventKind::ScrollUp, x, y));
    assert_ne!(app.tree.list.selected(), at);
    // Repeat by tapping it; volume by tapping +.
    tap(app, Target::Button(Action::Repeat));
    tap(app, Target::Button(Action::VolumeUp));
    pump(app, inputs, "repeat all, volume 100", |a| {
        a.snapshot.queue.repeat() == chorus_domain::queue::Repeat::All && a.snapshot.volume.percent() == 100
    })
    .await;
    // Seek: tap three quarters along the progress bar (tap = press + release).
    let _ = screen(app);
    let bar = app.hits.find(Target::Seek).expect("the progress bar is a target while something plays");
    let x = bar.x + bar.width * 3 / 4;
    app.on_mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, bar.y));
    app.on_mouse(mouse(MouseEventKind::Up(MouseButton::Left), x, bar.y));
    pump(app, inputs, "the seek", |a| a.position_ms() > 0).await;
    // A popup: dims the screen; a tap outside closes it.
    app.run(Action::Devices);
    let devices = show("devices (Connect off)", &screen(app));
    assert!(devices.contains("Play on") && devices.contains('╭'), "{devices}");
    app.on_mouse(mouse(MouseEventKind::Down(MouseButton::Left), 0, 0));
    assert!(app.overlay.is_none(), "a tap outside closed the popup");
}

/// The cover column opens the selected artist's page; Enter walks into an album; `I` opens the
/// selected track's song page; Esc back.
const MBID: &str = "5b11f4ce-a62d-471e-81fc-a69a8278c7da";

/// `M` on an album page: where the edition's values came from; `m` asks MusicBrainz, Enter links
/// the candidate, `x` on the link refuses it for good [G-304].
async fn sources_popup(app: &mut App, inputs: &mut Inputs) {
    key(app, KeyCode::Char('M'));
    pump(app, inputs, "the edition's sources", |a| a.sources.explored.is_some()).await;
    let s = show("sources", &screen(app));
    assert!(s.contains("Sources · Rounds") && s.contains("from file_tag"), "{s}");
    // Enter on the date's claim: use that value (a manual edit; the field is then the owner's).
    let date = app.sources.lines().iter().position(|l| {
        matches!(l, chorus_tui::sources::Line::Claim(f, _) if app.sources.explored.as_ref().is_some_and(|e| e.as_ref().is_ok_and(|e| e.fields[*f].field == "date")))
    });
    app.sources.rows.select(date);
    key(app, KeyCode::Enter);
    pump(app, inputs, "the value used", |a| said(a, "date is now file_tag's value")).await;
    let owned = |a: &App| {
        a.sources.explored.as_ref().is_some_and(|e| {
            e.as_ref().is_ok_and(|e| {
                e.fields.iter().any(|f| f.field == "date" && f.shown_from == Some(chorus_domain::source::Source::User))
            })
        })
    };
    pump(app, inputs, "the date shown from the owner", owned).await;
    assert!(screen(app).contains("date  from user"));
    key(app, KeyCode::Char('m'));
    pump(app, inputs, "MusicBrainz's candidates", |a| a.sources.lookup.is_some()).await;
    let s = show("sources, a candidate", &screen(app));
    assert!(s.contains("? Rounds · Four Tet") && s.contains("2/2 tracks"), "{s}");
    key(app, KeyCode::Char('G')); // the last line: the candidate
    // `o`: the candidate's record, read-only; Esc comes back here [G-304].
    key(app, KeyCode::Char('o'));
    let s = show("sources: a candidate's record", &screen(app));
    assert!(s.contains("musicbrainz record (a candidate)") && s.contains("Tracks (2)") && s.contains("Hands"), "{s}");
    key(app, KeyCode::Esc);
    assert_eq!(app.overlay, Some(chorus_tui::app::Overlay::Sources), "Esc goes back to Sources");
    key(app, KeyCode::Enter);
    let linked = |a: &App| a.sources.explored.as_ref().is_some_and(|e| e.as_ref().is_ok_and(|e| !e.links.is_empty()));
    pump(app, inputs, "the link", |a| said(a, "linked") && linked(a)).await;
    let s = show("sources, linked", &screen(app));
    assert!(s.contains(&format!("↗ musicbrainz release {MBID}")) && s.contains("linked · user"), "{s}");
    let link = app.sources.lines().iter().position(|l| matches!(l, chorus_tui::sources::Line::Link(_))).unwrap();
    app.sources.rows.select(Some(link));
    key(app, KeyCode::Char('o')); // the linked record, as MusicBrainz's copy says it
    pump(app, inputs, "the linked record", |a| a.reading.lines.is_some()).await;
    let s = show("sources: the linked record", &screen(app));
    assert!(s.contains("musicbrainz release record") && s.contains("Rounds") && s.contains("Hands"), "{s}");
    key(app, KeyCode::Esc);
    key(app, KeyCode::Char('x'));
    let refused = |a: &App| {
        a.sources.explored.as_ref().is_some_and(|e| e.as_ref().is_ok_and(|e| e.links.iter().all(|l| l.blocked)))
    };
    pump(app, inputs, "the unlink", |a| said(a, "unlinked from musicbrainz") && refused(a)).await;
    assert!(screen(app).contains("refused · user"));
    key(app, KeyCode::Esc);
    assert!(app.overlay.is_none());
}

async fn explore(app: &mut App, inputs: &mut Inputs) {
    // The cover column opens the page of what it shows: select Four Tet (one tap), tap the cover.
    let _ = screen(app);
    let four_tet = app.tree.rows.iter().rposition(|r| matches!(r, chorus_tui::tree::Row::Artist(_))).unwrap();
    tap(app, Target::Row(four_tet));
    assert_eq!(app.tree.list.selected(), Some(four_tet));
    let _ = screen(app);
    tap(app, Target::Cover);
    pump(app, inputs, "the artist page", |a| a.view == View::Page).await;
    let page = show("artist page", &screen(app));
    assert!(page.contains("Albums") && page.contains("Rounds"), "{page}");
    key(app, KeyCode::Enter); // the album
    pump(app, inputs, "the album page", |a| a.pages.len() == 2).await;
    let album = show("album page", &screen(app));
    assert!(album.contains("Tracks") && album.contains("Hands") && album.contains("She Moves She"), "{album}");
    // The shown edition's facts close the page (client-core `details::edition_facts`).
    assert!(album.contains("About") && album.contains("In the library"), "{album}");
    pump(app, inputs, "the copies line", |a| a.copies.values().all(|c| !c.is_empty())).await;
    let album = show("album page, copies", &screen(app));
    assert!(album.contains("copies: OPUS"), "{album}");
    sources_popup(app, inputs).await;
    // `I`: the selected track's song page (TUI.md §Details), read from the mirror.
    key(app, KeyCode::Char('I'));
    pump(app, inputs, "the song page", |a| a.pages.len() == 3).await;
    let song = show("song page", &screen(app));
    assert!(song.contains("song · Four Tet") && song.contains("About"), "{song}");
    assert!(song.contains("On") && song.contains("Rounds"), "the editions it is on: {song}");
    assert!(song.contains("1 copy") && song.contains("OPUS"), "its copy and the copy's facts: {song}");
    // Enter on the copy pins it; again: back to the automatic pick [G-212].
    key(app, KeyCode::Char('G'));
    assert!(app.page().unwrap().selected_copy().is_some(), "the last row is one of the copy's facts");
    assert!(screen(app).contains("Enter: always play this copy"));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the pin", |a| said(a, "this copy plays from now on")).await;
    let pinned = show("song page, pinned", &screen(app));
    assert!(pinned.contains("pinned by you"), "{pinned}");
    key(app, KeyCode::Enter);
    pump(app, inputs, "the unpin", |a| said(a, "picked automatically again")).await;
    assert!(!screen(app).contains("pinned by you"));
    // `V`: the copy plays on the edition its tags named; again: automatic there [G-212].
    key(app, KeyCode::Char('V'));
    pump(app, inputs, "the edition pin", |a| said(a, "on its edition, this copy plays: OPUS")).await;
    let pinned = show("song page, pinned on its edition", &screen(app));
    assert!(pinned.contains("pinned on 1 edition"), "{pinned}");
    key(app, KeyCode::Char('V'));
    pump(app, inputs, "the edition unpin", |a| said(a, "picked automatically again")).await;
    assert!(!screen(app).contains("pinned on 1 edition"));
    // `P` on the copy: that copy plays now, this once [G-213].
    key(app, KeyCode::Char('P'));
    assert!(said(app, "playing this copy now: OPUS"), "{:?}", app.notice);
    let song = match &app.page().unwrap().kind {
        chorus_tui::page::Kind::Song(s) => s.id,
        _ => unreachable!("on the song page"),
    };
    pump(app, inputs, "the copy playing", |a| {
        a.snapshot.queue.current_track().is_some_and(|t| a.track(t).is_some_and(|t| t.recording == song))
    })
    .await;
    key(app, KeyCode::Esc);
    key(app, KeyCode::Esc);
    key(app, KeyCode::Esc);
    assert_eq!(app.view, View::Library, "Esc walks back through the pages");
}

/// Search, the unbuilt views, playlists, settings, help, quit.
async fn the_other_views(app: &mut App, inputs: &mut Inputs, url: &str) {
    // Search: online, the server ranks (client-core's choice).
    app.run(Action::Search);
    for c in "four".chars() {
        key(app, KeyCode::Char(c));
    }
    pump(app, inputs, "search hits", |a| !a.search.busy && !a.search.hits.is_empty()).await;
    let search = show("search", &screen(app));
    assert!(search.contains("artist   Four Tet") && search.contains("ranked by the server"), "{search}");

    // Discover: opens with the keys still navigating [G-316]; `/` types, Enter asks the server, which asks the (canned) provider.
    app.run(Action::ShowDiscover);
    pump(app, inputs, "the providers' health", |a| a.discover.providers.is_some()).await;
    assert!(show("discover", &screen(app)).contains("YouTube Music ok"));
    assert!(!app.discover.typing, "opening Discover doesn't take the keyboard");
    // Before a search it is the home: the shelves with why, the cursor on a thing, "hate" takes it away.
    app.on_event(Event::DiscoverHome(Ok(vec![
        HomeRow::Shelf("Artists for you"),
        HomeRow::Artist {
            name: "Kode9".into(),
            mbid: chorus_domain::id::Mbid::parse("9ddce51c-2b75-4b3e-ac8c-1db09e7c89c6").unwrap(),
            id: None,
            why: "because you listen to Burial".into(),
        },
    ])));
    let home = show("discover home", &screen(app));
    assert!(home.contains("Artists for you") && home.contains("Kode9   because you listen to Burial"), "{home}");
    assert_eq!(app.discover.list.selected(), Some(1));
    app.run(Action::Hate);
    let after = screen(app);
    assert!(!after.contains("because you listen to Burial"), "{after}");
    key(app, KeyCode::Char('/'));
    for c in "four".chars() {
        key(app, KeyCode::Char(c));
    }
    key(app, KeyCode::Enter);
    pump(app, inputs, "discover rows", |a| !a.discover.busy && a.discover.answer.is_some()).await;
    let discover = show("discover", &screen(app));
    assert!(
        discover.contains("YTM")
            && discover.contains("Morning Side (Live) [live]   Four Tet")
            && discover.contains("20:34")
            && discover.contains("YouTube Music 1"),
        "{discover}"
    );
    // A row can be queued like any song: the server gives it a track, the queue shows its name
    // though the library doesn't have it.
    app.discover.list.select(Some(0));
    app.run(Action::Enqueue);
    pump(app, inputs, "the stream queued", |a| {
        a.snapshot.queue.entries().last().is_some_and(|e| a.track(e.track).is_some_and(|t| t.title.contains("(Live)")))
    })
    .await;
    full::opens_and_closes(app);
    app.run(Action::ShowPlaylists);
    assert!(show("playlists", &screen(app)).contains("No playlists on the server yet."));
    app.run(Action::Settings);
    pump(app, inputs, "the settings", |a| a.settings.user.is_some()).await;
    let settings = show("settings", &screen(app));
    assert!(settings.contains(url) && settings.contains("Quality on mobile data  Normal"), "{settings}");
    // Change the mobile preset (row 2) by tapping it twice.
    let _ = screen(app);
    tap(app, Target::Row(1));
    tap(app, Target::Row(1));
    pump(app, inputs, "the new mobile preset", |a| {
        a.settings.user.is_some_and(|u| u.stream_quality.mobile != chorus_domain::quality::Quality::Normal)
    })
    .await;
    app.run(Action::Help);
    let help = show("help", &screen(app));
    assert!(help.contains("play / pause") && help.contains("gg Home") && help.contains("Keys"), "{help}");
    key(app, KeyCode::Esc);
    assert!(app.overlay.is_none());
}

/// The Journal (`U`) [G-132]: a love shows up among my changes and Enter undoes it; Tab walks
/// to the library's history and the review inbox.
async fn journal(app: &mut App, inputs: &mut Inputs) {
    app.run(Action::ShowNow);
    app.run(Action::Love); // the playing song
    let loved = |a: &App| a.journal.entries().iter().any(|e| e.text.starts_with("loved \u{201c}"));
    // The love reaches the server through the outbox: read the book again until it is there.
    for _ in 0..50 {
        key(app, KeyCode::Char('U'));
        pump(app, inputs, "my changes", |a| a.journal.list.is_some()).await;
        if loved(app) {
            break;
        }
        key(app, KeyCode::Esc);
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let s = show("journal: my changes", &screen(app));
    assert!(s.contains("[My changes]") && loved(app), "{s}");
    app.journal.rows.select(Some(0));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the love undone", |a| {
        said(a, "undone") && a.journal.entries().first().is_some_and(|e| e.text.starts_with("undid: "))
    })
    .await;
    key(app, KeyCode::Tab);
    pump(app, inputs, "the library's history", |a| a.journal.list.is_some()).await;
    let s = show("journal: library", &screen(app));
    // The Sources step changed the edition's date and linked it; the link was then undone.
    assert!(s.contains("[Library history]") && s.contains("changed a field of \u{201c}Rounds\u{201d}"), "{s}");
    assert!(s.contains("undid: linked or unlinked a source of \u{201c}Rounds\u{201d}"), "{s}");
    key(app, KeyCode::Tab);
    pump(app, inputs, "the review inbox", |a| a.journal.list.is_some()).await;
    let s = show("journal: inbox", &screen(app));
    assert!(s.contains("[Review inbox]"), "{s}");
    key(app, KeyCode::Esc);
    assert!(app.overlay.is_none());
}

/// The Listens popup (`L`) [G-086]: the history, an unlinked text linked through the library's
/// candidates, the doubtful links, a listen deleted with two presses.
async fn listens(app: &mut App, inputs: &mut Inputs) {
    use chorus_tui::listens::Item;
    key(app, KeyCode::Char('L'));
    pump(app, inputs, "the listen history", |a| a.listens.list.is_some()).await;
    let s = show("listens: history", &screen(app));
    assert!(s.contains("[History]") && s.contains("Burial \u{2014} Arch-Angel (live) · external · not linked"), "{s}");
    assert!(
        s.contains("Burial \u{2014} Archangel · external") && !s.contains("Archangel · external · not linked"),
        "{s}"
    );

    key(app, KeyCode::Tab);
    pump(app, inputs, "the unlinked texts", |a| a.listens.list.is_some()).await;
    let s = show("listens: unlinked", &screen(app));
    assert!(
        s.contains("[Unlinked]") && s.contains("Arch-Angel (live) · 1 listen") && s.contains("1 unlinked in all"),
        "{s}"
    );
    app.listens.rows.select(Some(0));
    key(app, KeyCode::Enter); // "Burial Arch-Angel (live)" finds nothing; Burial's songs are offered
    pump(app, inputs, "the candidates", |a| a.listens.lines().iter().any(|l| matches!(l.item, Item::Candidate { .. })))
        .await;
    let s = show("listens: candidates", &screen(app));
    assert!(s.contains("\u{2192} link to Burial \u{2014} Archangel"), "{s}");
    let archangel =
        app.listens.lines().iter().position(|l| l.text.contains("link to Burial \u{2014} Archangel")).unwrap();
    app.listens.rows.select(Some(archangel));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the link", |a| {
        said(a, "linked 1 listen") && a.listens.list.as_ref().is_some_and(|l| l.as_ref().is_ok_and(Vec::is_empty))
    })
    .await;
    assert!(screen(app).contains("Every listen is linked to a song."));

    key(app, KeyCode::Tab);
    pump(app, inputs, "the doubtful links", |a| a.listens.list.is_some()).await;
    assert!(show("listens: suspicious", &screen(app)).contains("[Suspicious]"));
    key(app, KeyCode::Char('r'));
    pump(app, inputs, "the resolver", |a| said(a, "the resolver linked")).await;

    key(app, KeyCode::Tab); // back to History: delete the newest listen with two presses
    pump(app, inputs, "the listen history again", |a| a.listens.list.is_some()).await;
    let before = app.listens.lines().len();
    app.listens.rows.select(Some(0));
    key(app, KeyCode::Char('x'));
    assert!(said(app, "again deletes this listen"), "{:?}", app.notice);
    key(app, KeyCode::Char('x'));
    pump(app, inputs, "the deletion", |a| said(a, "listen deleted") && a.listens.lines().len() == before - 1).await;
    key(app, KeyCode::Esc);
    assert!(app.overlay.is_none());
}

fn said(app: &App, what: &str) -> bool {
    app.notice.as_ref().is_some_and(|(n, _)| n.contains(what))
}

/// The Library's filter (`v`) and sort (`O`) [G-226]: the fixture is two lossy (Opus) albums.
fn library_control(app: &mut App) {
    app.run(Action::ShowLibrary);
    key(app, KeyCode::Char('v'));
    let s = show("library: loved", &screen(app));
    assert!(s.contains("No album matches this filter") && said(app, "none match"), "{s}");
    for _ in 0..5 {
        key(app, KeyCode::Char('v')); // saved, rated, starred, lossless, lossy only
    }
    let s = show("library: lossy", &screen(app));
    assert!(s.contains("· lossy only") && s.contains("Burial") && s.contains("Four Tet"), "{s}");
    for _ in 0..2 {
        key(app, KeyCode::Char('v')); // added lately (both, just scanned), then all
    }
    assert_eq!(app.tree.arrangement.filter, chorus_client_core::arrange::Filter::All);
    // The sort menu [G-320]: the next order, then the same one again turns round, then back.
    key(app, KeyCode::Char('O'));
    let s = show("library: sort menu", &screen(app));
    assert!(s.contains("Sort the library") && s.contains("● artist") && s.contains("newest first"), "{s}");
    key(app, KeyCode::Down);
    key(app, KeyCode::Enter);
    let s = show("library: by added", &screen(app));
    assert!(app.overlay.is_none() && s.contains("Burial") && said(app, "newest first"), "{s}");
    for _ in 0..2 {
        key(app, KeyCode::Char('O'));
        key(app, KeyCode::Enter);
        key(app, KeyCode::Esc);
    }
    assert!(!app.tree.arrangement.reversed, "turned round twice");
    key(app, KeyCode::Char('O'));
    key(app, KeyCode::Up);
    key(app, KeyCode::Enter);
    assert_eq!(app.tree.arrangement.label(), None, "back to the default");
}

/// `g m` plays the server's mix [G-259]; Settings → Listen imports uploads a file and shows the
/// import's report [G-158] (this server's import port is unwired, so it fails, and says why).
async fn mix_and_imports(app: &mut App, inputs: &mut Inputs) {
    key(app, KeyCode::Char('g'));
    key(app, KeyCode::Char('m'));
    pump(app, inputs, "a mix playing", |a| {
        a.snapshot.queue.entries().len() == 4 && said(a, "playing a mix of 4 songs")
    })
    .await;
    assert_eq!(app.snapshot.queue.shuffle(), None, "the mix plays in its own order");

    app.run(Action::Settings);
    let row = chorus_tui::app::SettingRow::ALL.iter().position(|r| *r == chorus_tui::app::SettingRow::Imports);
    app.settings.list.select(row);
    key(app, KeyCode::Enter);
    pump(app, inputs, "the imports", |a| a.imports.list.is_some()).await;
    let s = show("imports", &screen(app));
    assert!(s.contains("Listen imports") && s.contains("‹ ListenBrainz export (zip or JSONL) ›"), "{s}");
    key(app, KeyCode::Right);
    assert!(screen(app).contains("‹ Last.fm export ›"));
    key(app, KeyCode::Left);
    assert!(!said(app, "seek"), "← → pick the format here");

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("listens.jsonl"), b"{}\n").unwrap();
    key(app, KeyCode::Enter);
    app.on_terminal(&TermEvent::Paste(dir.path().display().to_string()));
    let typing = show("import path", &screen(app));
    assert!(typing.contains(&format!("› {}_", dir.path().display())), "{typing}");
    key(app, KeyCode::Enter);
    pump(app, inputs, "the import's end", |a| {
        a.imports.imports().first().is_some_and(|i| i.state != chorus_wire::imports::ImportState::Running)
    })
    .await;
    key(app, KeyCode::Up);
    let s = show("import done", &screen(app));
    assert!(s.contains("listenbrainz · failed · 1 file") && s.contains("not available on this server"), "{s}");
    key(app, KeyCode::Esc);
    assert!(app.overlay.is_none());
}

/// Settings → Metadata sources: each source's status, read-only [G-304].
async fn metadata_sources(app: &mut App, inputs: &mut Inputs) {
    select_setting(app, chorus_tui::app::SettingRow::MetadataSources);
    assert!(show("settings: metadata sources", &screen(app)).contains("Enter shows what each source has said"));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the sources' status", |a| a.reading.lines.is_some()).await;
    let s = show("metadata sources", &screen(app));
    assert!(s.contains("Metadata sources") && s.contains("musicbrainz · on") && s.contains("file_tag · on"), "{s}");
    key(app, KeyCode::Esc);
    assert!(app.overlay.is_none());
}

/// Settings → Prefer copies: the general copy rule, stepped with Enter [G-212].
async fn copy_preference(app: &mut App, inputs: &mut Inputs) {
    select_setting(app, chorus_tui::app::SettingRow::CopyPreference);
    pump(app, inputs, "the copy rules", |a| a.settings.copy_rules.is_some()).await;
    assert!(show("settings: copy preference", &screen(app)).contains("automatic (lossless first)"));
    key(app, KeyCode::Enter);
    pump(app, inputs, "the rule set", |a| {
        a.settings.copy_rules.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|r| r.len() == 1))
    })
    .await;
    assert!(screen(app).contains("lossless first"));
    key(app, KeyCode::Left);
    pump(app, inputs, "the rule removed", |a| {
        a.settings.copy_rules.as_ref().is_some_and(|r| r.as_ref().is_ok_and(Vec::is_empty))
    })
    .await;
    assert!(screen(app).contains("automatic (lossless first)"));
}

fn select_setting(app: &mut App, row: chorus_tui::app::SettingRow) {
    app.run(Action::Settings);
    app.settings.list.select(chorus_tui::app::SettingRow::ALL.iter().position(|r| *r == row));
}

/// Library upkeep from Settings: a scan and its report [G-216], the deleted imports [G-217].
async fn upkeep(app: &mut App, inputs: &mut Inputs) {
    use chorus_tui::app::SettingRow;
    select_setting(app, SettingRow::Scan);
    pump(app, inputs, "the last scan", |a| a.settings.scan.is_some()).await;
    key(app, KeyCode::Enter);
    pump(app, inputs, "a scan started", |a| said(a, "library scan started")).await;
    pump(app, inputs, "its report", |a| {
        a.settings.scan.as_ref().is_some_and(|s| s.as_ref().is_ok_and(|s| s.running.is_none() && s.last.is_some()))
    })
    .await;
    let s = show("settings, scanned", &screen(app));
    assert!(s.contains("Library scan") && s.contains("last scan 20") && s.contains("Enter scans now"), "{s}");

    select_setting(app, SettingRow::DeletedImports);
    key(app, KeyCode::Enter);
    pump(app, inputs, "the deleted imports", |a| a.deleted.list.is_some()).await;
    assert!(show("no deleted imports", &screen(app)).contains("You deleted no imported playlist."));
    app.deleted.arrived(Ok(vec![chorus_wire::playlists::DeletedImportDto {
        source: "Playlists/road.m3u8".into(),
        name: "Road trip".into(),
        deleted_at: chorus_domain::time::UnixMs(0),
    }]));
    let s = show("deleted imports", &screen(app));
    assert!(s.contains("Road trip · deleted 1970-01-01 · Playlists/road.m3u8"), "{s}");
    key(app, KeyCode::Enter);
    pump(app, inputs, "the answer and the list again", |a| {
        said(a, "Road trip was already restored") && a.deleted.imports().is_empty()
    })
    .await;
    key(app, KeyCode::Esc);
}

/// Lyrics lines by key and tap [G-221], and the sleep timer in the player bar [G-115].
async fn lyrics_and_sleep(app: &mut App, inputs: &mut Inputs) {
    let near_dark = app.library.tracks.values().find(|t| t.title == "Near Dark").unwrap().id;
    let play = chorus_domain::queue::QueueOp::PlayNext { tracks: vec![near_dark] };
    app.services().player(chorus_client_core::player::Command::Edit(play));
    app.run(Action::Next);
    pump(app, inputs, "Near Dark and its lyrics", |a| a.current_track() == Some(near_dark) && !a.lyrics.is_empty())
        .await;
    app.run(Action::ShowNow);
    let _ = screen(app);
    key(app, KeyCode::Char('j'));
    assert_eq!(app.lyrics.list.selected(), Some(1), "one line down from the sung one");
    app.notice = None; // an earlier step's notice would cover the hints
    assert!(show("a picked lyrics line", &screen(app)).contains("play from this line"));
    key(app, KeyCode::Esc);
    assert_eq!((app.lyrics.list.selected(), app.view), (None, View::Now), "Esc follows the song again");
    let _ = screen(app);
    tap(app, Target::Lyric(0));
    assert_eq!(app.lyrics.list.selected(), None);

    key(app, KeyCode::Char('Z'));
    assert!(said(app, "pausing in 15 minutes"));
    assert!(show("sleep timer", &screen(app)).contains("sleep 15 min · "));
    while !said(app, "sleep timer off") {
        key(app, KeyCode::Char('Z'));
    }
    assert_eq!(app.sleep_label(), None);
}

/// Scrobble accounts [G-215], from Settings: connect ListenBrainz with a pasted token, switch it
/// off, retry, remove it (two presses), link Last.fm (asked before and after approving).
async fn scrobble_accounts(app: &mut App, inputs: &mut Inputs, links: &FakeLinks) {
    let row = chorus_tui::app::SettingRow::ALL.iter().position(|r| *r == chorus_tui::app::SettingRow::Scrobbling);
    app.settings.list.select(row);
    key(app, KeyCode::Enter);
    pump(app, inputs, "the accounts", |a| a.accounts.list.is_some()).await;
    let s = show("accounts", &screen(app));
    assert!(
        s.contains("Scrobble accounts") && s.contains("Connect a ListenBrainz") && s.contains("Link a Last.fm"),
        "{s}"
    );

    key(app, KeyCode::Enter);
    app.on_terminal(&TermEvent::Paste(" good\n".into()));
    let typing = show("token", &screen(app));
    assert!(typing.contains("•••• (4 characters)") && !typing.contains("good"), "masked: {typing}");
    key(app, KeyCode::Enter);
    pump(app, inputs, "ListenBrainz connected", |a| a.accounts.accounts().len() == 1).await;
    let s = show("connected", &screen(app));
    assert!(s.contains("listenbrainz · lb-name at") && s.contains("nothing waiting"), "{s}");

    key(app, KeyCode::Enter);
    pump(app, inputs, "switched off", |a| a.accounts.accounts().first().is_some_and(|s| !s.enabled)).await;
    key(app, KeyCode::Char('r'));
    pump(app, inputs, "retried", |a| said(a, "waiting deliveries")).await;
    assert!(app.overlay.is_some() && !said(app, "shuffle"), "r is retry here, not shuffle");

    key(app, KeyCode::Char('x'));
    assert!(show("remove?", &screen(app)).contains("x again removes lb-name"));
    key(app, KeyCode::Char('x'));
    pump(app, inputs, "removed", |a| a.accounts.accounts().is_empty()).await;

    key(app, KeyCode::Down);
    key(app, KeyCode::Enter);
    pump(app, inputs, "a Last.fm link", |a| a.accounts.lastfm.is_some()).await;
    let s = show("last.fm", &screen(app));
    assert!(s.contains("https://last.fm/api/auth?token=tok1") && s.contains("Finish linking"), "{s}");
    key(app, KeyCode::Enter);
    pump(app, inputs, "not approved yet", |a| said(a, "not approved yet")).await;
    links.approved.store(true, Ordering::SeqCst);
    key(app, KeyCode::Enter);
    pump(app, inputs, "Last.fm linked", |a| a.accounts.accounts().len() == 1 && a.accounts.lastfm.is_none()).await;
    assert!(show("linked", &screen(app)).contains("lastfm · lfm-name at"));

    key(app, KeyCode::Esc);
    assert!(app.overlay.is_none());
    key(app, KeyCode::Char('q'));
    assert!(app.quit);
}

fn mouse(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }
}

fn centre(r: ratatui::layout::Rect) -> (u16, u16) {
    (r.x + r.width / 2, r.y + r.height / 2)
}

/// Tap the middle of where `target` was drawn in the last frame.
fn tap(app: &mut App, target: Target) {
    let (x, y) = centre(app.hits.find(target).unwrap_or_else(|| panic!("{target:?} wasn't drawn")));
    app.on_mouse(mouse(MouseEventKind::Down(MouseButton::Left), x, y));
    app.on_mouse(mouse(MouseEventKind::Up(MouseButton::Left), x, y));
}
