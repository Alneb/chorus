//! The sync engine against a real chorusd: first snapshot, incremental pages (a track joins
//! and leaves an album, a new album, a like, a queue edit), and a reset after a foreign cursor.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use chorus_client_core::sync::SyncEngine;
use chorus_domain::audio::Codec;
use chorus_domain::like::Feeling;
use chorus_domain::queue::{QueueOp, QueueVersion};
use chorus_store::testutil::{add_file, file};
use serde_json::json;

#[tokio::test]
async fn the_mirror_follows_the_server() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let engine = SyncEngine::new(server.api(), mirror.clone());

    // 1. First run: a snapshot.
    let r = engine.pass().await.unwrap();
    assert!(r.snapshot, "{r:?}");
    let n = mirror.counts().await.unwrap();
    assert_eq!((n.artists, n.albums, n.tracks, n.likes), (1, 1, 2, 0));
    let albums = mirror.albums().await.unwrap();
    let untrue = albums[0].id;
    let tracks = mirror.album_tracks(untrue).await.unwrap();
    assert_eq!(
        tracks.iter().map(|t| (t.id, t.recording, t.title.as_str())).collect::<Vec<_>>(),
        vec![
            (server.tracks[0].0, server.tracks[0].1, "Archangel"),
            (server.tracks[1].0, server.tracks[1].1, "Near Dark")
        ]
    );
    assert_eq!(tracks[0].codec, Codec::Opus);
    assert_eq!(mirror.queue().await.unwrap().map(|q| q.version), Some(QueueVersion(0)));
    // Nothing changed: a pass pulls one empty page and refetches nothing.
    let r = engine.pass().await.unwrap();
    assert_eq!((r.snapshot, r.refetched, r.changes), (false, 0, 0), "{r:?}");

    // 2. A third track joins the existing album (store fix in M3: the release is logged).
    let (third_rec, third) =
        add_file(&server.store, &file("Sync/Burial/Untrue/03.opus", "Ghost Hardware", 3, Codec::Opus)).await;
    let (third_rec, third) =
        (server.store.uid_of(third_rec).await.unwrap().unwrap(), server.store.uid_of(third).await.unwrap().unwrap());
    let r = engine.pass().await.unwrap();
    assert!(!r.snapshot && r.changes > 0, "{r:?}");
    assert_eq!(mirror.album_tracks(untrue).await.unwrap().len(), 3);
    assert_eq!(mirror.track(third).await.unwrap().map(|t| t.recording), Some(third_rec));

    // 3. A new album by the same artist.
    let mut other = file("Sync/Burial/Rival Dealer/01.opus", "Rival Dealer", 1, Codec::Opus);
    other.tags.album = "Rival Dealer".into();
    add_file(&server.store, &other).await;
    engine.pass().await.unwrap();
    assert_eq!(mirror.counts().await.unwrap().albums, 2);

    // 4. A like and a queue edit made by another client.
    server.call("PUT", &format!("/api/likes/{}", server.tracks[0].1), Some(json!({"feeling": "love"}))).await;
    let api = server.api();
    api.edit_queue(QueueVersion(0), &QueueOp::Append { tracks: vec![server.tracks[1].0] }).await.unwrap();
    let r = engine.pass().await.unwrap();
    assert_eq!(r.refetched, 2, "likes and queue, one request each: {r:?}");
    assert_eq!(mirror.feeling(server.tracks[0].1).await.unwrap(), Some(Feeling::Love));
    let q = mirror.queue().await.unwrap().unwrap();
    assert_eq!((q.version, q.entries.len()), (QueueVersion(1), 1));

    // 5. The third file disappears from disk: its track leaves the album on the next scan.
    let scan = server.store.begin_scan().await.unwrap();
    let mut tx = server.store.write().await.unwrap();
    for (n, title) in [(1, "Archangel"), (2, "Near Dark")] {
        tx.upsert_local_file(&file(&format!("Sync/Burial/Untrue/0{n}.opus"), title, n, Codec::Opus), scan)
            .await
            .unwrap();
    }
    tx.upsert_local_file(&other, scan).await.unwrap();
    tx.mark_missing(scan).await.unwrap();
    tx.settle_library().await.unwrap();
    tx.commit().await.unwrap();
    engine.pass().await.unwrap();
    assert_eq!(mirror.album_tracks(untrue).await.unwrap().len(), 2);
    assert_eq!(mirror.track(third).await.unwrap(), None);

    // 6. A cursor from another database history (a restored backup): the server says reset,
    // the engine takes a new snapshot, and the mirror ends up identical.
    let before = mirror.counts().await.unwrap();
    let mut tx = mirror.write().await.unwrap();
    tx.set_cursor(1_000_000).await.unwrap();
    tx.commit().await.unwrap();
    let r = engine.pass().await.unwrap();
    assert!(r.snapshot, "{r:?}");
    assert_eq!(mirror.counts().await.unwrap(), before);
    assert_eq!(mirror.state().await.unwrap().cursor, Some(r.cursor));
    assert!(r.cursor < 1_000_000);
}

#[tokio::test]
async fn an_interrupted_first_snapshot_resumes() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    // A snapshot that began (from the current end of the log) but never finished.
    let latest = server.api().sync(i64::MAX, 1).await.unwrap().cursor;
    let mut tx = mirror.write().await.unwrap();
    tx.begin_snapshot(latest).await.unwrap();
    tx.commit().await.unwrap();
    // The server learns a new album meanwhile: the resumed snapshot lists everything again (an
    // interruption mid-list must not leave the mirror short forever), and the log from `latest`
    // replays the new album's changes on top (idempotent).
    let mut other = file("Sync/Burial/Kindred/01.opus", "Kindred", 1, Codec::Opus);
    other.tags.album = "Kindred".into();
    add_file(&server.store, &other).await;
    let r = SyncEngine::new(server.api(), mirror.clone()).pass().await.unwrap();
    assert!(r.snapshot);
    let n = mirror.counts().await.unwrap();
    assert_eq!((n.albums, n.tracks), (2, 3));
    assert_eq!(mirror.state().await.unwrap().snapshot_from, None);
}

#[tokio::test]
async fn an_unreachable_or_revoked_server_is_classified() {
    use chorus_client_core::api::{Admission, Api};
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let dead = Api::new("http://127.0.0.1:1", server.key.clone()).unwrap();
    let e = SyncEngine::new(dead, mirror.clone()).pass().await.unwrap_err();
    assert_eq!(e.admission(), Admission::Retry, "{e}");
    let bogus = Api::new(&server.url, "chk_0000".into()).unwrap();
    let e = SyncEngine::new(bogus, mirror.clone()).pass().await.unwrap_err();
    assert_eq!(e.admission(), Admission::HoldForCredentials, "{e}");
    assert_eq!(mirror.state().await.unwrap().cursor, None, "nothing was applied");
}

/// A full copy pages by id (`after`), so a row deleted on the server between two pages can't
/// make the next page skip one. Here track 1 disappears right after the first tracks page: an
/// offset walk would then skip track 3, whose album no change names, and never learn of it.
#[tokio::test]
async fn a_full_copy_misses_nothing_when_rows_are_deleted_mid_copy() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let mut files = vec![
        file("Sync/Burial/Untrue/01.opus", "Archangel", 1, Codec::Opus),
        file("Sync/Burial/Untrue/02.opus", "Near Dark", 2, Codec::Opus),
    ];
    for n in 3..=5 {
        let mut f = file(&format!("Sync/Burial/Single {n}/01.opus"), &format!("Single {n}"), 1, Codec::Opus);
        f.tags.album = format!("Single {n}");
        files.push(f);
    }
    let survivors = files[1..].to_vec();
    let fired = Arc::new(AtomicBool::new(false));
    let once = fired.clone();
    let hook: support::Hook = Arc::new(move |store, path: String| {
        let (once, survivors) = (once.clone(), survivors.clone());
        Box::pin(async move {
            if path.starts_with("/api/library/tracks?") && !once.swap(true, Ordering::SeqCst) {
                let scan = store.begin_scan().await.unwrap();
                let mut tx = store.write().await.unwrap();
                for f in &survivors {
                    tx.upsert_local_file(f, scan).await.unwrap();
                }
                tx.mark_missing(scan).await.unwrap();
                tx.settle_library().await.unwrap();
                tx.commit().await.unwrap();
            }
        })
    });
    let server = support::start_hooked(Some(hook)).await;
    for f in &files[2..] {
        add_file(&server.store, f).await;
    }
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let r = SyncEngine::new(server.api(), mirror.clone()).with_list_page(2).pass().await.unwrap();
    assert!(r.snapshot && fired.load(Ordering::SeqCst), "{r:?}");

    let on_server = server.api().tracks_after(0, 500).await.unwrap().items;
    assert_eq!(on_server.len(), 4);
    let mut mirrored = Vec::new();
    for t in &on_server {
        mirrored.push(mirror.track(t.id).await.unwrap().map(|m| m.title));
    }
    assert_eq!(mirrored, on_server.iter().map(|t| Some(t.title.clone())).collect::<Vec<_>>());
    assert_eq!(mirror.counts().await.unwrap().tracks, 4, "the deleted track is gone too");
}
