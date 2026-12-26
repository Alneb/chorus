//! The sync engine against a real chorusd: first snapshot, incremental pages (a track joins
//! and leaves an album, a new album, a like, a queue edit), and a reset after a foreign cursor.
//! The mirror is read through `Reads`, as a UI would.

use crate::support;
use chorus_client_core::api::Api;
use chorus_client_core::mirror::{Doc, DocKey, DocKind, Mirror};
use chorus_client_core::offline::Pin;
use chorus_client_core::reads::{ReadError, Reads};
use chorus_client_core::sync::{QueueNews, SnapshotKind, SnapshotProgress, SyncEngine};
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::{ReleaseUid, TrackUid};
use chorus_domain::like::Feeling;
use chorus_domain::queue::{QueueOp, QueueVersion};
use chorus_store::testutil::{add_file, file};
use chorus_wire::curation::LibraryRef;
use serde_json::json;

/// (track, recording, title) of an edition's tracks, in order, as the mirror shows them.
async fn edition_tracks(m: &Mirror, id: ReleaseUid) -> Vec<(TrackUid, chorus_domain::id::RecordingUid, String)> {
    let p = m.release(id).await.unwrap();
    p.media.iter().flat_map(|m| &m.tracks).map(|t| (t.id, t.recording, t.title.clone())).collect()
}

/// A person hides a song.
async fn hide(store: &chorus_store::Store, id: chorus_domain::id::RecordingId) {
    let mut tx = store.write().await.unwrap();
    tx.edit(&chorus_store::Edit::HideRecording(id, true), &chorus_store::Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
}

async fn n(m: &Mirror, kind: DocKind) -> u64 {
    m.count(kind).await.unwrap()
}

/// Every progress state a snapshot publishes, as a UI's watcher sees them.
fn watch_progress(engine: &SyncEngine) -> std::sync::Arc<std::sync::Mutex<Vec<Option<SnapshotProgress>>>> {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (mut rx, out) = (engine.progress(), seen.clone());
    tokio::spawn(async move {
        while rx.changed().await.is_ok() {
            let now = *rx.borrow_and_update();
            out.lock().unwrap().push(now);
        }
    });
    seen
}

/// The progress moved forward only, never counted past a total, and ended (`None`).
fn check_progress(seen: &[Option<SnapshotProgress>]) {
    assert!(seen.iter().any(Option::is_some), "no progress was published: {seen:?}");
    assert_eq!(seen.last(), Some(&None), "the snapshot's progress ends: {seen:?}");
    let states: Vec<SnapshotProgress> = seen.iter().flatten().copied().collect();
    for w in states.windows(2) {
        assert!(w[1].finished >= w[0].finished, "kinds finish in order: {seen:?}");
    }
    for p in &states {
        for kind in SnapshotKind::ALL {
            let c = p.count(kind);
            assert!(c.total.is_none_or(|t| c.done <= t), "{kind:?} counted past its total: {p:?}");
        }
    }
}

#[tokio::test]
#[expect(clippy::too_many_lines, reason = "one mirror's life, step by step")]
async fn the_mirror_follows_the_server() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let engine = SyncEngine::new(server.api(), mirror.clone());

    // 1. First run: a snapshot, its progress published page by page (what a UI shows).
    let seen = watch_progress(&engine);
    let r = engine.pass().await.unwrap();
    assert!(r.snapshot, "{r:?}");
    tokio::task::yield_now().await; // let the watcher see the last state
    check_progress(&seen.lock().unwrap());
    let counts: Vec<u64> = futures_util::future::join_all(
        [DocKind::Artist, DocKind::Group, DocKind::Edition, DocKind::Recording, DocKind::Copies].map(|k| n(&mirror, k)),
    )
    .await;
    assert_eq!(counts, [1, 1, 1, 2, 2]);
    assert_eq!(mirror.likes(10).await.unwrap(), []);
    let albums = mirror.release_groups(0, None).await.unwrap();
    let untrue = mirror.release_group(albums.items[0].id).await.unwrap().default.rule_pick;
    assert_eq!(
        edition_tracks(&mirror, untrue).await,
        vec![
            (server.tracks[0].0, server.tracks[0].1, "Archangel".to_owned()),
            (server.tracks[1].0, server.tracks[1].1, "Near Dark".to_owned())
        ]
    );
    let copies = mirror.recording_copies(server.tracks[0].1).await.unwrap();
    assert_eq!(copies.copies[0].codec, Codec::Opus);
    assert_eq!(Reads::queue(&mirror).await.unwrap().version, QueueVersion(0));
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
    let tracks = edition_tracks(&mirror, untrue).await;
    assert_eq!(tracks.len(), 3);
    assert!(tracks.iter().any(|t| (t.0, t.1) == (third, third_rec)), "{tracks:?}");
    assert_eq!(mirror.recording(third_rec).await.unwrap().title, "Ghost Hardware");

    // 3. A new album by the same artist.
    let mut other = file("Sync/Burial/Rival Dealer/01.opus", "Rival Dealer", 1, Codec::Opus);
    other.tags.album = "Rival Dealer".into();
    add_file(&server.store, &other).await;
    engine.pass().await.unwrap();
    assert_eq!(n(&mirror, DocKind::Group).await, 2);
    assert_eq!(mirror.release_groups(0, None).await.unwrap().items.len(), 2);

    // 4. A like and a queue edit made by another client.
    server.call("PUT", &format!("/api/likes/{}", server.tracks[0].1), Some(json!({"feeling": "love"}))).await;
    let api = server.api();
    api.edit_queue(QueueVersion(0), &QueueOp::Append { tracks: vec![server.tracks[1].0] }).await.unwrap();
    let r = engine.pass().await.unwrap();
    assert_eq!((r.refetched, r.library), (2, true), "likes and queue, one request each: {r:?}");
    let likes = mirror.likes(10).await.unwrap();
    assert_eq!(
        likes.iter().map(|l| (l.recording, l.feeling)).collect::<Vec<_>>(),
        [(Some(server.tracks[0].1), Feeling::Love)]
    );
    let q = Reads::queue(&mirror).await.unwrap();
    assert_eq!((q.version, q.entries.len()), (QueueVersion(1), 1));
    // The queue alone moves with every song: no reason to read the library again.
    api.edit_queue(QueueVersion(1), &QueueOp::Append { tracks: vec![server.tracks[0].0] }).await.unwrap();
    let r = engine.pass().await.unwrap();
    assert_eq!((r.refetched, r.library, r.queue), (1, false, QueueNews::Changed), "{r:?}");

    // 5. The third file disappears from disk: its track stays on the album, not owned. Hidden by a
    // person, it leaves.
    let scan = server.store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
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
    assert_eq!(edition_tracks(&mirror, untrue).await.len(), 3);
    assert!(!mirror.recording(third_rec).await.unwrap().owned);
    let id = server.store.resolve_uid(third_rec).await.unwrap().id().unwrap();
    hide(&server.store, id).await;
    engine.pass().await.unwrap();
    assert_eq!(edition_tracks(&mirror, untrue).await.len(), 2);
    assert!(matches!(mirror.recording(third_rec).await, Err(ReadError::NotFound)));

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

    // 7. The restored log has grown past our cursor: its number is known, but names another change.
    assert!(mirror.state().await.unwrap().mark.is_some(), "the server said when that change was");
    assert!(!engine.pass().await.unwrap().snapshot, "the same history goes on");
    let mut tx = mirror.write().await.unwrap();
    tx.set_mark(Some(12_345)).await.unwrap();
    tx.commit().await.unwrap();
    assert!(engine.pass().await.unwrap().snapshot);
    assert_eq!(mirror.counts().await.unwrap(), before);

    // 8. Copied before anybody kept count: pages nobody edits get the new fields too, by one fresh copy.
    let state = mirror.state().await.unwrap();
    let shaped = async |shape, shapes| {
        let mut tx = mirror.write().await.unwrap();
        tx.set_shape(shape, shapes).await.unwrap();
        tx.commit().await.unwrap();
        let first = engine.pass().await.unwrap();
        assert_eq!(engine.pass().await.unwrap().refetched, 0, "once");
        assert_eq!(mirror.state().await.unwrap().shapes, state.shapes);
        (first.snapshot, first.refetched)
    };
    assert!(shaped(None, None).await.0);

    // 9. Copied by 0.0.14, which kept one number for all kinds: every kind got a field since. They are compared,
    // and nothing here lacks one.
    assert_eq!(shaped(state.shape, None).await, (false, 0));

    // 10. An upgrade gave the editions and the person's own lists a field: of those two, what differs is read.
    let mut old = state.shapes.unwrap();
    (old[2], old[6]) = (0, 0);
    let mut tx = mirror.write().await.unwrap();
    tx.delete(DocKey::Edition(untrue)).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(shaped(state.shape, Some(old)).await, (false, 1));
    assert_eq!(edition_tracks(&mirror, untrue).await.len(), 2);
    assert_eq!(mirror.counts().await.unwrap(), before);

    // 11. The account sees more or less than before, which no change says: everything, afresh.
    old = state.shapes.unwrap();
    old[0] += 1;
    assert!(shaped(state.shape, Some(old)).await.0);
}

/// A page that changed without a change naming it stayed as it was until the next full copy [G-478]. Compared
/// with the server, a wrong page, a missing one and one that is gone there are found, and only those.
#[tokio::test]
async fn a_mirror_that_strayed_is_found_out_and_put_right() {
    let server = support::start().await;
    let api = server.api();
    let list = api.create_playlist("night bus", None).await.unwrap().id;
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let engine = SyncEngine::new(server.api(), mirror.clone());
    assert!(!engine.look_over_due().await.unwrap(), "nothing copied yet, nothing to compare");
    engine.pass().await.unwrap();
    assert!(!engine.look_over_due().await.unwrap(), "just copied whole");
    assert!(engine.look_over().await.unwrap().is_empty(), "both sides sum alike");

    let (first, second) = (server.tracks[0].1, server.tracks[1].1);
    let right = mirror.recording(first).await.unwrap();
    let (mut wrong, mut foreign) = (right.clone(), right.clone());
    wrong.title = "Archangle".into();
    foreign.id = chorus_domain::id::Uid::from_u128(77);
    let mut renamed = mirror.playlist(list).await.unwrap();
    renamed.playlist.name = "day bus".into();
    let before = mirror.counts().await.unwrap();
    let mut tx = mirror.write().await.unwrap();
    tx.put_many(&[Doc::Recording(wrong), Doc::Recording(foreign), Doc::Playlist(renamed)]).await.unwrap();
    tx.delete(DocKey::Copies(second)).await.unwrap();
    tx.set_checked_at(1).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(engine.pass().await.unwrap().refetched, 0, "no change says so");
    assert!(engine.look_over_due().await.unwrap());

    let found = engine.look_over().await.unwrap();
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(engine.mend(found).await.unwrap(), 4, "and the playlist, which comes with every look");
    assert_eq!(mirror.recording(first).await.unwrap(), right);
    assert_eq!(mirror.playlist(list).await.unwrap().playlist.name, "night bus");
    assert_eq!(mirror.counts().await.unwrap(), before);
    assert!(engine.look_over().await.unwrap().is_empty());
    assert!(!engine.look_over_due().await.unwrap());

    // What wasn't sent yet stays: a playlist made here is no playlist the server deleted.
    let (made, op) = chorus_client_core::writes::Op::create_playlist("offline".to_owned());
    chorus_client_core::writes::Writes::new(mirror.clone()).queue(op).await.unwrap();
    engine.mend(engine.look_over().await.unwrap()).await.unwrap();
    assert_eq!(mirror.playlist(made).await.unwrap().playlist.name, "offline");

    // Copied in another form than the server's of now, the sums would all differ and say nothing.
    let state = mirror.state().await.unwrap();
    let mut old = state.shapes.unwrap();
    old[4] += 1;
    let mut tx = mirror.write().await.unwrap();
    tx.set_shape(state.shape, Some(old)).await.unwrap();
    tx.delete(DocKey::Recording(first)).await.unwrap();
    tx.commit().await.unwrap();
    assert!(engine.look_over().await.unwrap().is_empty());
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
    assert_eq!((n(&mirror, DocKind::Group).await, n(&mirror, DocKind::Recording).await), (2, 3));
    assert_eq!(mirror.state().await.unwrap().snapshot_from, None);
}

/// A server at work logs tens of thousands of changes in a night, and the phone copied the whole library again every
/// morning for it (2026-12-25). Now it is compared, and only what differs is read.
#[tokio::test]
async fn far_behind_only_what_differs_is_read() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    SyncEngine::new(server.api(), mirror.clone()).pass().await.unwrap();
    let gone = server.api().create_playlist("gone", None).await.unwrap().id;
    SyncEngine::new(server.api(), mirror.clone()).pass().await.unwrap();

    // A night: much that is none of a mirror's, a new album, a song hidden, a love, a playlist less and one more.
    server.many_changes(2_100).await;
    let mut other = file("Sync/Burial/Kindred/01.opus", "Kindred", 1, Codec::Opus);
    other.tags.album = "Kindred".into();
    add_file(&server.store, &other).await;
    hide(&server.store, server.store.resolve_uid(server.tracks[1].1).await.unwrap().id().unwrap()).await;
    server.api().set_like(server.tracks[0].1, Some(Feeling::Love)).await.unwrap();
    server.api().delete_playlist(gone).await.unwrap();
    server.api().create_playlist("new", None).await.unwrap();
    // And what was made here without the server.
    let (made, op) = chorus_client_core::writes::Op::create_playlist("offline".to_owned());
    chorus_client_core::writes::Writes::new(mirror.clone()).queue(op).await.unwrap();

    let engine = SyncEngine::new(server.api(), mirror.clone());
    let progress = watch_progress(&engine);
    server.hits.lock().unwrap().clear();
    let r = engine.pass().await.unwrap();
    let hits: Vec<String> = server.hits.lock().unwrap().iter().map(|(_, path)| path.clone()).collect();
    assert!(!r.snapshot && r.library && r.changes == 0, "{r:?}");
    assert_eq!(r.cursor, *server.store.subscribe().borrow());
    assert!(!hits.iter().any(|p| p.contains("/snapshot/")), "nothing is copied whole: {hits:?}");
    assert!(hits.len() < 20, "{hits:?}");
    assert!(progress.lock().unwrap().is_empty(), "the library is there meanwhile, so no progress covers it");

    let fresh = tempfile::tempdir().unwrap();
    let whole = server.mirror(fresh.path()).await;
    SyncEngine::new(server.api(), whole.clone()).pass().await.unwrap();
    for kind in [DocKind::Artist, DocKind::Group, DocKind::Edition, DocKind::Recording, DocKind::Copies] {
        assert_eq!(n(&mirror, kind).await, n(&whole, kind).await, "{kind:?}");
    }
    assert!(engine.look_over().await.unwrap().is_empty());
    assert_eq!(Reads::likes(&mirror, 10).await.unwrap(), Reads::likes(&whole, 10).await.unwrap());
    let mut names: Vec<_> = Reads::playlists(&mirror).await.unwrap().playlists.into_iter().map(|p| p.name).collect();
    names.sort();
    assert_eq!(names, ["new", "offline"]);
    assert_eq!(mirror.playlist(made).await.unwrap().playlist.name, "offline");
    assert_eq!(engine.pass().await.unwrap().refetched, 0, "once");
}

/// Songs were merged while the phone was away for longer than the log goes back: it copies everything anew, and what
/// it knew by the old id still leads to the song (a storm found it, 2026-12-26).
#[tokio::test]
async fn a_song_merged_before_a_new_copy_is_found_by_its_old_id() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let engine = SyncEngine::new(server.api(), mirror.clone());
    engine.pass().await.unwrap();
    let (old, new) = (server.tracks[1].1, server.tracks[0].1);
    server.api().merge(LibraryRef::Recording(old), LibraryRef::Recording(new)).await.unwrap();
    server.many_changes(20).await;
    server.store.compact_changes(std::time::Duration::ZERO, 1).await.unwrap();
    assert!(engine.pass().await.unwrap().snapshot);
    assert_eq!(mirror.recording(old).await.unwrap().id, new);
    assert_eq!(mirror.recording_copies(old).await.unwrap().recording, new);
}

/// "Show hidden" brings rows that no change names; far behind, the comparison sees them too.
#[tokio::test]
async fn far_behind_a_switched_show_hidden_is_followed() {
    let server = support::start().await;
    hide(&server.store, server.store.resolve_uid(server.tracks[1].1).await.unwrap().id().unwrap()).await;
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let engine = SyncEngine::new(server.api(), mirror.clone());
    engine.pass().await.unwrap();
    assert_eq!(n(&mirror, DocKind::Recording).await, 1);
    let shown = chorus_wire::settings::UserSettingsPatch { show_hidden: Some(true), ..Default::default() };
    server.api().set_my_settings(&shown).await.unwrap();
    server.many_changes(2_100).await;
    assert!(!engine.pass().await.unwrap().snapshot);
    assert_eq!(n(&mirror, DocKind::Recording).await, 2);
    assert!(Reads::my_settings(&mirror).await.unwrap().show_hidden);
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
/// make the next page skip one. Here recording 1 disappears right after the first recordings
/// page: an offset walk would then skip recording 3, which no change names, and never learn of it.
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
            if path.starts_with("/api/sync/snapshot/recordings?") && !once.swap(true, Ordering::SeqCst) {
                let scan = store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
                let mut tx = store.write().await.unwrap();
                for f in &survivors {
                    tx.upsert_local_file(f, scan).await.unwrap();
                }
                tx.mark_missing(scan).await.unwrap();
                tx.settle_library().await.unwrap();
                tx.commit().await.unwrap();
                // The first song indexed: its file is gone, and now it is out of sight too.
                hide(&store, chorus_domain::id::Id::from_raw(1)).await;
            }
        })
    });
    let server = support::start_hooked(Some(hook)).await;
    for f in &files[2..] {
        add_file(&server.store, f).await;
    }
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let r = SyncEngine::new(server.api(), mirror.clone()).with_pages(2, u32::MAX).pass().await.unwrap();
    assert!(r.snapshot && fired.load(Ordering::SeqCst), "{r:?}");

    let on_server = server.api().snapshot_recordings(0, 200).await.unwrap().items;
    assert_eq!(on_server.len(), 4);
    let mut mirrored = Vec::new();
    for r in &on_server {
        mirrored.push(mirror.recording(r.id).await.unwrap());
    }
    assert_eq!(mirrored, on_server);
    assert_eq!(n(&mirror, DocKind::Recording).await, 4, "the deleted recording is gone too");
}

/// GUESTS.md: a guest's app holds what is theirs, and is told of nothing the library has.
#[tokio::test]
async fn a_guests_app_mirrors_their_own_things_and_no_library() {
    let server = support::start().await;
    let mut tx = server.store.write().await.unwrap();
    let friend = tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
    assert!(tx.set_guest(friend, true).await.unwrap());
    tx.commit().await.unwrap();
    let phone = chorus_auth::register_device(&server.store, friend, "phone", DeviceKind::ChorusApp).await.unwrap();
    let api = Api::new(&server.url, phone.api_key.expose().clone()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mirror = Mirror::open(&dir.path().join("mirror.db"), &server.url, "friend").await.unwrap();
    let engine = SyncEngine::new(api.clone(), mirror.clone());

    assert!(engine.pass().await.unwrap().snapshot);
    for kind in [DocKind::Artist, DocKind::Group, DocKind::Edition, DocKind::Recording, DocKind::Copies] {
        assert_eq!(n(&mirror, kind).await, 0, "{kind:?}");
    }

    let made: serde_json::Value = reqwest::Client::new()
        .post(format!("{}/api/playlists", server.url))
        .bearer_auth(phone.api_key.expose())
        .json(&json!({ "name": "Mine" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(made["name"], "Mine");
    let next = engine.pass().await.unwrap();
    assert!(!next.snapshot, "{next:?}");
    assert_eq!(n(&mirror, DocKind::Playlist).await, 1);
}

/// The server deletes streamed songs nobody has, so it is told what is kept here: when that changes, not at every
/// pass.
#[tokio::test]
async fn the_server_is_told_what_is_kept_here() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let engine = SyncEngine::new(server.api(), mirror.clone());
    let told = async || {
        engine.pass().await.unwrap();
        let answers = server.answers.lock().unwrap();
        answers.iter().filter(|(_, path, status)| path == "/api/sync/kept" && *status == 204).count()
    };
    assert_eq!(told().await, 1, "that nothing is kept is news too");
    assert_eq!(told().await, 1);
    mirror.set_pin(Pin::Track(server.tracks[0].0), true).await.unwrap();
    assert_eq!(told().await, 2);
    assert_eq!(told().await, 2);
}

/// A best guess goes the whole way to an app's playlist: 622 of them were left out without a word (2026-12-23).
#[tokio::test]
async fn a_playlists_best_guess_reaches_the_library_of_an_app() {
    use chorus_domain::playlist::{EntryHints, EntryMatch};
    use chorus_store::{KeptGuess, NewEntry, Place};
    let server = support::start().await;
    let guess = server.store.resolve_uid(server.tracks[0].1).await.unwrap().id().unwrap();
    let named = |title: &str| NewEntry {
        matched: EntryMatch::Unresolved,
        hints: EntryHints { title: Some(title.into()), artist: Some("Burial".into()), ..EntryHints::default() },
    };
    let mut tx = server.store.write().await.unwrap();
    let list = tx.create_playlist(server.user, None, "From elsewhere").await.unwrap();
    let songs = [named("Archangel (Live)"), named("Nobody has it")];
    let entries = tx.add_playlist_entries(server.user, list, Place::End, &songs).await.unwrap();
    tx.keep_entry_guess(entries[0], &KeptGuess { recording: guess, others: "[]".into() }).await.unwrap();
    tx.commit().await.unwrap();

    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    SyncEngine::new(server.api(), mirror.clone()).pass().await.unwrap();
    let library = chorus_client_core::library::Library::load(&mirror).await.unwrap();
    let shown = &library.playlists[0];
    assert_eq!(shown.tracks, [server.tracks[0].0], "it plays");
    assert!(shown.guesses.contains(&shown.places[0]), "and is said to be a guess");
    assert_eq!(shown.gaps.iter().map(|g| (g.title.as_str(), g.after)).collect::<Vec<_>>(), [("Nobody has it", 1)]);
}

/// The log is cut before the phone read that a song was merged into another: it copies everything again, and still
/// finds the song by the id it knew. What was kept for playing without the server stands under that id.
#[tokio::test]
async fn a_song_merged_in_a_part_of_the_log_nobody_reads_any_more_is_found_by_its_old_id() {
    let server = support::start().await;
    let (old, kept) = (server.tracks[1].1, server.tracks[0].1);
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let engine = SyncEngine::new(server.api(), mirror.clone());
    engine.pass().await.unwrap();
    let body = json!({"from": {"kind": "recording", "id": old}, "into": {"kind": "recording", "id": kept}});
    let sent = serde_json::to_vec(&body).unwrap();
    let merges = "/api/merges";
    let done = server.admin_api().raw(reqwest::Method::POST, merges, Some("application/json"), sent).await.unwrap();
    assert!(done.status.is_success(), "{}", done.status);
    server.store.compact_changes(std::time::Duration::ZERO, 0).await.unwrap();
    assert!(engine.pass().await.unwrap().snapshot);
    assert_eq!(mirror.recording(old).await.unwrap().id, kept);
}
