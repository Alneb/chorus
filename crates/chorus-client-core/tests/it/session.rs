//! A whole `session` against a real chorusd: the first sync fills a fresh mirror (the generation
//! moves), the `Library` built from it browses, searches and plays, a like toggles, and a
//! command through the ordered port plays on the (fake) output.

use crate::support;
use std::time::Duration;

use chorus_client_core::credentials::Stored;
use chorus_client_core::library::{self, Hit, Library};
use chorus_client_core::offline::Pin;
use chorus_client_core::player::{Command, Transport};
use chorus_client_core::session::{self, Account, Audio, Options, SyncStatus, SyncView};
use chorus_client_core::writes::Op;
use chorus_domain::like::Feeling;
use chorus_domain::queue::QueueOp;
use tokio::sync::watch;

async fn until<T: Clone + std::fmt::Debug>(rx: &watch::Receiver<T>, what: &str, f: impl Fn(&T) -> bool) -> T {
    let mut rx = rx.clone();
    let got = match tokio::time::timeout(Duration::from_secs(10), rx.wait_for(|v| f(v))).await {
        Ok(Ok(v)) => Some(v.clone()),
        _ => None,
    };
    got.unwrap_or_else(|| panic!("timed out waiting for {what}: {:?}", *rx.borrow()))
}

fn setting(server: &support::Server, data: &std::path::Path) -> (Account, Options) {
    let account = Account {
        server: server.url.clone(),
        stored: Stored {
            user: "owner".into(),
            device_name: "laptop TUI".into(),
            device_id: chorus_domain::id::Uid::from_u128(7),
            api_key: server.key.clone(),
            gate: None,
        },
    };
    (account, Options { audio: Audio::None, connect: false, data_dir: data.to_owned(), music_dir: None })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_kept_plays_with_no_network() {
    let server = support::start().await;
    crate::audio::write_tracks(&server, 48_000, 96_000);
    let data = tempfile::tempdir().unwrap();
    let (account, opts) = setting(&server, data.path());
    let (session, streams) = session::start(&account, &opts).await.unwrap();
    until(&streams.sync, "the first sync", SyncView::synced).await;
    let song = server.tracks[1].0;
    session.offline.pin(Pin::Track(song), true).await.unwrap();
    let kept = until(&session.offline.view(), "the song here", |v| v.here.contains(&song)).await;
    assert_eq!((kept.waiting, kept.problem), (0, None));
    let file = session.mirror_path.parent().unwrap().join("files").join(format!("{song}.audio"));
    assert!(std::fs::read(file).unwrap().starts_with(b"OggS"));

    session.network(false);
    session.player(Command::Edit(QueueOp::Replace { tracks: vec![song], start: 0 }));
    until(&streams.snapshots, "it plays offline", |s| s.transport == Transport::Playing).await;
    session.rest(true).unwrap();
    session.shutdown().await;
    drop((session, streams));

    // Offline mode outlives the app, and ends when the person says so.
    let (session, streams) = session::start(&account, &opts).await.unwrap();
    assert_eq!(session.client.api().line().away(), Some(chorus_client_core::line::Why::Chosen));
    session.player(Command::Edit(QueueOp::Replace { tracks: vec![song], start: 0 }));
    until(&streams.snapshots, "it plays in offline mode", |s| s.transport == Transport::Playing).await;
    until(&streams.sync, "no sync meanwhile", |v| matches!(v.status, SyncStatus::Offline)).await;
    session.rest(false).unwrap();
    // Nothing changed at the server, so only the pass itself tells.
    until(&streams.sync, "a sync once it is over", |v| matches!(v.status, SyncStatus::Done { .. })).await;
    session.shutdown().await;
}

/// A song of one's own folder that no library has: the server names it, and it plays here, also without a network.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_of_ones_own_folder_plays_without_the_library() {
    let server = support::start().await;
    let (data, music) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    crate::audio::write_tracks(&server, 48_000, 96_000);
    let sound = server.dir.path().join("lib/Sync/Burial/Untrue/01.opus");
    std::fs::copy(sound, music.path().join("Ana - Harbour.opus")).unwrap();
    let (account, opts) = setting(&server, data.path());
    let (session, streams) = session::start(&account, &opts).await.unwrap();
    until(&streams.sync, "the first sync", SyncView::synced).await;
    session.own_files.pick(Some(music.path().to_owned())).unwrap();
    until(&session.own_files.view(), "its name", |v| v.others == 1).await;
    let song = session.own_files.others().remove(0);
    assert_eq!((song.title.as_str(), song.artist.as_str()), ("Harbour", "Ana"));
    until(&session.offline.view(), "it is on this device", |v| v.here.contains(&song.id)).await;
    let lib = Library::load(session.client.reads()).await.unwrap();
    assert!(lib.track(song.id).is_none(), "no list of the library has it");

    session.network(false);
    session.player(Command::Edit(QueueOp::Replace { tracks: vec![song.id], start: 0 }));
    until(&streams.snapshots, "it plays", |s| s.transport == Transport::Playing).await;
    session.shutdown().await;
}

/// The first time with no server: it plays by its own tags at once, and what was heard is counted when the server is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_of_ones_own_folder_needs_no_server_even_the_first_time() {
    let server = support::start().await;
    let (data, music) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    crate::audio::write_tracks(&server, 48_000, 96_000);
    let sound = server.dir.path().join("lib/Sync/Burial/Untrue/01.opus");
    std::fs::copy(sound, music.path().join("Ana - Harbour.opus")).unwrap();
    let (account, opts) = setting(&server, data.path());
    let (session, streams) = session::start(&account, &opts).await.unwrap();
    until(&streams.sync, "the first sync", SyncView::synced).await;
    session.rest(true).unwrap();
    session.own_files.pick(Some(music.path().to_owned())).unwrap();
    until(&session.own_files.view(), "its name", |v| v.others == 1).await;
    let song = session.own_files.others().remove(0);
    assert_eq!((song.title.as_str(), song.artist.as_str()), ("Harbour", "Ana"));
    assert_eq!(server.store.resolve_uid(song.id).await.unwrap().id(), None, "the server never heard of it");
    until(&session.offline.view(), "it is on this device", |v| v.here.contains(&song.id)).await;
    session.player(Command::Edit(QueueOp::Replace { tracks: vec![song.id], start: 0 }));
    until(&streams.snapshots, "it plays", |s| s.transport == Transport::Playing).await;
    let love = Op::Like { recording: song.recording, feeling: Some(Feeling::Love) };
    session.client.write(love).await.unwrap();

    session.rest(false).unwrap();
    let mut told = false;
    for _ in 0..100 {
        let track = server.store.resolve_uid(song.id).await.unwrap().id();
        let queued = session.client.api().queue().await.is_ok_and(|q| q.entries.iter().any(|e| e.track == song.id));
        let counts = session.client.writes().counts().await.unwrap();
        if track.is_some() && queued && counts == (0, 0) {
            told = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(told, "the queue and the love reached the server: {:?}", session.client.writes().counts().await);
    let outbox = chorus_client_core::outbox::Outbox::new(session.client.reads().clone());
    assert_eq!(outbox.refused().await.unwrap(), []);
    // Loved, it stands in the library: one line there, and the queue still knows its name.
    until(&session.own_files.view(), "the library has it", |v| (v.known, v.others) == (1, 0)).await;
    assert_eq!(session.own_files.others(), []);
    until(&session.offline.view(), "one line", |v| v.here.len() == 1 && !v.here.contains(&song.id)).await;
    assert!(session.own_files.names().iter().any(|t| t.id == song.id && t.title == "Harbour"));
    until(&streams.snapshots, "it still stands in the queue", |s| s.queue.current_track() == Some(song.id)).await;
    session.shutdown().await;
}

/// Two songs whose files the server can't read: asked for again and again, they kept every song after them away.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_song_the_server_cannot_send_holds_up_no_other() {
    use chorus_domain::audio::Codec;
    use chorus_store::testutil::{add_file, file};
    let server = support::start().await;
    crate::audio::write_tracks(&server, 48_000, 96_000);
    let mut wanted = Vec::new();
    for n in 3..=4 {
        let at = format!("Sync/Burial/Untrue/0{n}.flac");
        std::fs::write(server.dir.path().join("lib").join(&at), b"not music").unwrap();
        let (_, track) = add_file(&server.store, &file(&at, &format!("Broken {n}"), n, Codec::Flac)).await;
        wanted.push(server.store.uid_of(track).await.unwrap().unwrap());
    }
    let good = server.tracks[1].0;
    wanted.push(good);
    let data = tempfile::tempdir().unwrap();
    let (account, opts) = setting(&server, data.path());
    let (session, streams) = session::start(&account, &opts).await.unwrap();
    until(&streams.sync, "the first sync", SyncView::synced).await;
    let mirror = session.client.reads();
    for song in wanted {
        mirror.set_pin(Pin::Track(song), true).await.unwrap();
    }
    session.offline.retry();
    until(&session.offline.view(), "the song that can be had", |v| v.here.contains(&good)).await;
    session.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_syncs_browses_searches_and_plays() {
    let server = support::start().await;
    let data = tempfile::tempdir().unwrap();
    let (account, opts) = setting(&server, data.path());
    let (session, streams) = session::start(&account, &opts).await.unwrap();
    assert!(session.mirror_path.starts_with(data.path()) && session.mirror_path.exists());
    until(&streams.sync, "the first sync", SyncView::synced).await;

    let lib = Library::load(session.client.reads()).await.unwrap();
    assert_eq!(lib.artists.len(), 1);
    assert_eq!(lib.artists[0].name, "Burial");
    let album = lib.album(lib.artists[0].albums[0]).unwrap();
    assert_eq!((album.title.as_str(), album.credit.as_str(), album.year), ("Untrue", "Burial", Some(2007)));
    let (first, second) = (server.tracks[0].0, server.tracks[1].0);
    assert_eq!(album.tracks, vec![first, second]);
    assert_eq!(lib.track(second).unwrap().title, "Near Dark");
    assert_eq!(lib.album_from(second), Some((vec![first, second], 1)));
    assert_eq!(lib.hit_tracks(Hit::Artist(lib.artists[0].id)), vec![first, second]);

    // Search: the mirror's FTS, grouped (artist, album, songs) and limited to what lib holds.
    assert_eq!(lib.search(session.client.reads(), "near").await.unwrap(), vec![Hit::Track(second)]);
    let hits = lib.search(session.client.reads(), "burial").await.unwrap();
    assert_eq!(hits[0], Hit::Artist(lib.artists[0].id), "{hits:?}");
    assert!(hits.contains(&Hit::Album(album.id)), "{hits:?}");

    // Love toggles: set, then (once the mirror shows it) clear.
    let love = lib.toggle_feeling(second, Feeling::Love).unwrap();
    assert_eq!(love, Op::Like { recording: server.tracks[1].1, feeling: Some(Feeling::Love) });
    session.client.write(love).await.unwrap();
    let mut lib = lib;
    lib.likes = library::likes(session.client.reads()).await.unwrap();
    assert_eq!(lib.feeling(second), Some(Feeling::Love));
    assert_eq!(
        lib.toggle_feeling(second, Feeling::Love),
        Some(Op::Like { recording: server.tracks[1].1, feeling: None })
    );

    // Rate, star and hide (G-157, G-210, G-211): each write lands in the mirror, and the marks
    // read back from it show it; the toggles then offer the opposite.
    let rate = lib.rate(second, chorus_domain::rating::Stars::new(4)).unwrap();
    session.client.write(rate).await.unwrap();
    let (star, on) = lib.toggle_album_star(second).unwrap();
    assert!(on, "not starred yet");
    session.client.write(star).await.unwrap();
    let (hide, on) = lib.toggle_hidden(second).unwrap();
    assert!(on, "not hidden yet");
    session.client.write(hide).await.unwrap();
    lib.marks = library::marks(session.client.reads()).await.unwrap();
    assert_eq!(lib.rating(second).map(chorus_domain::rating::Stars::get), Some(4));
    assert!(!lib.toggle_album_star(second).unwrap().1, "starred now: the toggle unstars");
    assert!(!lib.toggle_hidden(second).unwrap().1, "hidden now: the toggle shows it again");

    // The ordered command port: replace and play from the second track.
    let (tracks, start) = lib.album_from(second).unwrap();
    session.player(Command::Edit(QueueOp::Replace { tracks, start }));
    let s = until(&streams.snapshots, "playing the second track", |s| {
        s.transport == Transport::Playing && s.queue.current_track() == Some(second)
    })
    .await;
    assert_eq!(s.current_index(), Some(1));
    assert_eq!(s.up_next(3), Vec::new());
    session.shutdown().await;
}

/// Until nobody has the database open: only then does it leave its write-ahead log. (That the log's file is gone
/// says less: two connections closed at once can both leave it there.)
async fn closed(at: &std::path::Path) {
    use sqlx::{ConnectOptions, Connection};
    loop {
        let mut db = sqlx::sqlite::SqliteConnectOptions::new().filename(at).connect().await.unwrap();
        let mode: Result<String, _> = sqlx::query_scalar("PRAGMA journal_mode = DELETE").fetch_one(&mut db).await;
        db.close().await.unwrap();
        if mode.is_ok_and(|m| m == "delete") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The server moved from an address in the house to one on the web: what waited for it was left behind, unsent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_at_a_new_address_keeps_its_mirror() {
    use chorus_client_core::client::Client;
    use chorus_client_core::mirror::Mirror;
    use chorus_client_core::session::mirror_path;
    let server = support::start().await;
    let data = tempfile::tempdir().unwrap();
    let (mut account, opts) = setting(&server, data.path());
    let old = mirror_path(data.path(), &server.url, "owner");
    let mirror = Mirror::open(&old, &server.url, "owner").await.unwrap();
    let client = Client::new(server.api(), mirror);
    client.sync().await.unwrap();
    let (night, make) = Op::create_playlist("Night".to_owned());
    client.writes().queue(make).await.unwrap();
    std::fs::create_dir(old.with_file_name("files")).unwrap();
    std::fs::write(old.with_file_name("files").join("song.audio"), "kept").unwrap();

    // Still open somewhere: it stays there.
    account.server = server.url.replace("127.0.0.1", "localhost");
    let (first, _streams) = session::start(&account, &opts).await.unwrap();
    assert!(old.exists() && first.mirror_path != old);
    first.shutdown().await;

    drop(client);
    tokio::time::timeout(Duration::from_secs(20), closed(&old)).await.expect("the old mirror is let go of");
    account.server = server.url.replace("127.0.0.1", "[::ffff:127.0.0.1]");
    let (session, streams) = session::start(&account, &opts).await.unwrap();
    until(&streams.sync, "the sync there", SyncView::synced).await;
    assert!(!old.exists());
    assert_eq!(std::fs::read(session.mirror_path.with_file_name("files").join("song.audio")).unwrap(), b"kept");
    let lists = server.api().playlists().await.unwrap().playlists;
    assert_eq!(lists.iter().map(|p| p.id).collect::<Vec<_>>(), [night]);
    session.shutdown().await;
}
