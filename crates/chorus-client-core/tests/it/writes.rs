//! The write outbox against a real chorusd: ops queued with the server unreachable show in the
//! mirror at once, survive a sync that brings other changes, flush in order, replay without
//! duplicates, and end with the mirror equal to the server. A refused op is set aside.

use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, OnceLock};
use std::task::Poll;

use crate::support;
use chorus_client_core::api::{Admission, Api};
use chorus_client_core::client::Client;
use chorus_client_core::library::Library;
use chorus_client_core::mirror::{DocKind, Mirror, unsigned};
use chorus_client_core::reads::Reads;
use chorus_client_core::sync::SyncEngine;
use chorus_client_core::writes::{Op, StarTarget, Writes};
use chorus_domain::id::{RecordingUid, Uid};
use chorus_domain::like::Feeling;
use chorus_domain::rating::{ExclusionScope, Stars};
use chorus_wire::catalog::{ArtistProfile, ReleaseGroupPage};
use chorus_wire::per_user::TargetRef;
use chorus_wire::playlists::PlaylistPatch;
use serde::Serialize;
use serde_json::json;
use tokio::sync::OnceCell;

fn j<T: Serialize>(v: &T) -> serde_json::Value {
    unsigned(serde_json::to_value(v).unwrap())
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one story: offline, sync, flush, replay, refuse
async fn offline_writes_show_at_once_and_reach_the_server() {
    let server = support::start().await;
    let api = server.api();
    let (rec_a, rec_b) = (server.tracks[0].1, server.tracks[1].1);
    let pl = api.create_playlist("offline", None).await.unwrap().id;
    let first = api.add_entries(pl, vec![rec_a], None).await.unwrap().entries[0];
    let group = api.release_groups(0, 10).await.unwrap().items[0].clone();
    let artist = group.credit[0].artist;

    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let engine = SyncEngine::new(api.clone(), mirror.clone());
    engine.pass().await.unwrap();
    let writes = Writes::new(mirror.clone());

    // 1. Offline: every kind of op, applied to the mirror at once.
    let add = Op::add_entries(pl, vec![rec_b, rec_a]);
    for op in [
        Op::Like { recording: rec_a, feeling: Some(Feeling::Love) },
        Op::Star { target: StarTarget::ReleaseGroup(group.id), on: true },
        Op::Rate { target: TargetRef::ReleaseGroup(group.id), stars: Some(Stars::new(3).unwrap()) },
        Op::Exclude { target: TargetRef::Artist(artist), scope: ExclusionScope::ShuffleRadio, on: true },
        add.clone(),
        Op::RemoveEntries { playlist: pl, entries: vec![first] },
    ] {
        writes.queue(op).await.unwrap();
    }
    let likes = Reads::likes(&mirror, 10).await.unwrap();
    assert_eq!(likes.iter().map(|l| (l.recording, l.feeling)).collect::<Vec<_>>(), [(Some(rec_a), Feeling::Love)]);
    assert_eq!(likes[0].title.as_deref(), Some("Archangel"), "filled from the mirrored recording");
    assert_eq!(Reads::stars(&mirror).await.unwrap().len(), 1);
    assert_eq!(Reads::ratings(&mirror).await.unwrap()[0].target, TargetRef::ReleaseGroup(group.id));
    assert_eq!(Reads::exclusions(&mirror, None).await.unwrap().len(), 1);
    let p = mirror.playlist(pl).await.unwrap();
    assert_eq!(p.entries.iter().map(|e| e.recording).collect::<Vec<_>>(), [Some(rec_b), Some(rec_a)]);
    assert_eq!(p.playlist.entries, 2);
    assert_eq!(Reads::playlists(&mirror).await.unwrap().playlists[0].entries, 2);
    let library = Library::load(&mirror).await.unwrap();
    let list = library.playlist(pl).unwrap();
    let heard: Vec<_> = list.tracks.iter().map(|t| library.track(*t).unwrap().recording).collect();
    assert_eq!(heard, [rec_b, rec_a], "they play before the server gave them a track");
    assert_eq!(list.places, p.entries.iter().map(|e| e.id).collect::<Vec<_>>());
    assert!(list.mine && list.editable);

    // 2. The server can't be reached: nothing is sent, nothing is lost.
    let dead = Api::new("http://127.0.0.1:1", server.key.clone()).unwrap();
    let r = writes.flush(&dead).await.unwrap();
    assert_eq!((r.sent, r.left, r.stopped), (0, 6, Some(Admission::Retry)));

    // 3. A sync brings another device's like; the unsent ops stay visible on top of it.
    server.call("PUT", &format!("/api/likes/{rec_b}"), Some(json!({"feeling": "hate"}))).await;
    engine.pass().await.unwrap();
    let likes: std::collections::BTreeMap<_, _> =
        Reads::likes(&mirror, 10).await.unwrap().iter().map(|l| (l.recording, l.feeling)).collect();
    assert_eq!(likes, [(Some(rec_a), Feeling::Love), (Some(rec_b), Feeling::Hate)].into_iter().collect());
    assert_eq!(mirror.playlist(pl).await.unwrap().entries.len(), 2, "the playlist edit survives the refetch");

    // 4. Back online: sent in order; a replayed add changes nothing.
    let r = writes.flush(&api).await.unwrap();
    assert_eq!((r.sent, r.refused, r.left, r.stopped), (6, 0, 0, None));
    writes.queue(add).await.unwrap();
    assert_eq!(writes.flush(&api).await.unwrap().sent, 1);
    let on_server = Reads::playlist(&api, pl).await.unwrap();
    assert_eq!(on_server.entries.iter().map(|e| e.recording).collect::<Vec<_>>(), [Some(rec_b), Some(rec_a)]);

    // 5. After a sync the mirror holds the server's truth, equal to its answers.
    engine.pass().await.unwrap();
    assert_eq!(j(&mirror.playlist(pl).await.unwrap()), j(&on_server));
    assert_eq!(j(&Reads::likes(&mirror, 10).await.unwrap()), j(&Reads::likes(&api, 10).await.unwrap()));
    assert_eq!(j(&Reads::stars(&mirror).await.unwrap()), j(&Reads::stars(&api).await.unwrap()));
    assert_eq!(j(&Reads::ratings(&mirror).await.unwrap()), j(&Reads::ratings(&api).await.unwrap()));
    assert_eq!(j(&Reads::exclusions(&mirror, None).await.unwrap()), j(&Reads::exclusions(&api, None).await.unwrap()));
    assert_eq!(j(&Reads::playlists(&mirror).await.unwrap()), j(&Reads::playlists(&api).await.unwrap()));

    // 6. An op the server refuses (no such recording) is set aside with the reason; the ones
    // behind it still go.
    writes.queue(Op::Rate { target: TargetRef::Recording(Uid::from_u128(99)), stars: Stars::new(2) }).await.unwrap();
    writes.queue(Op::Like { recording: rec_a, feeling: None }).await.unwrap();
    let r = writes.flush(&api).await.unwrap();
    assert_eq!((r.sent, r.refused, r.left), (1, 1, 0));
    let refused = writes.refused().await.unwrap();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].reason, "recording not found");
    assert_eq!(writes.pending().await.unwrap(), []);

    // 7. An entry id is the playlist's own: reusing it in another playlist is refused.
    let other = api.create_playlist("other", None).await.unwrap().id;
    let taken = on_server.entries[0].id;
    let e = api.add_entries_as(other, vec![rec_a], None, vec![taken]).await.unwrap_err();
    assert_eq!(e.admission(), Admission::Refused, "{e}");
    assert_eq!(Reads::playlist(&api, other).await.unwrap().entries, []);
}

#[tokio::test]
async fn a_playlist_made_named_and_ordered_offline_reaches_the_server_as_it_was_left() {
    let server = support::start().await;
    let api = server.api();
    let (a, b) = (server.tracks[0].1, server.tracks[1].1);
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let engine = SyncEngine::new(api.clone(), mirror.clone());
    engine.pass().await.unwrap();
    let writes = Writes::new(mirror.clone());

    let (pl, make) = Op::create_playlist("Nigth".to_owned());
    let add = Op::add_entries(pl, vec![a, b, a]);
    let Op::AddEntries { ids, .. } = add.clone() else { unreachable!() };
    for op in [
        make.clone(),
        add,
        Op::RenamePlaylist { playlist: pl, name: "Night".to_owned() },
        Op::MoveEntries { playlist: pl, entries: vec![ids[2], ids[1]], before: Some(ids[0]) },
        Op::MoveEntries { playlist: pl, entries: vec![ids[2]], before: None },
    ] {
        writes.queue(op).await.unwrap();
    }
    let order = [ids[1], ids[0], ids[2]];
    let entries = |p: &chorus_wire::playlists::PlaylistDetail| p.entries.iter().map(|e| e.id).collect::<Vec<_>>();
    let here = mirror.playlist(pl).await.unwrap();
    assert_eq!((here.playlist.name.as_str(), here.playlist.entries), ("Night", 3));
    assert_eq!(entries(&here), order);
    let library = Library::load(&mirror).await.unwrap();
    let list = library.playlist(pl).expect("listed before the server knows it");
    assert!(list.mine && list.editable);

    // A sync that knows nothing of it leaves it where it is.
    server.call("PUT", &format!("/api/likes/{b}"), Some(json!({"feeling": "love"}))).await;
    api.create_playlist("another", None).await.unwrap();
    engine.pass().await.unwrap();
    assert_eq!(entries(&mirror.playlist(pl).await.unwrap()), order);
    assert_eq!(Reads::playlists(&mirror).await.unwrap().playlists.len(), 2);

    let r = writes.flush(&api).await.unwrap();
    assert_eq!((r.sent, r.refused, r.left), (5, 0, 0));
    // Its answer lost, it is sent again.
    writes.queue(make).await.unwrap();
    assert_eq!(writes.flush(&api).await.unwrap().sent, 1);
    let there = api.playlist(pl).await.unwrap();
    assert_eq!((there.playlist.name.as_str(), entries(&there)), ("Night", order.to_vec()));
    assert_eq!(api.playlists().await.unwrap().playlists.len(), 2);
    engine.pass().await.unwrap();
    assert_eq!(j(&mirror.playlist(pl).await.unwrap()), j(&there));
}

/// The phone was catching up when a playlist was made: the list it had read just before was written over it, and the
/// new one was gone from "Add to a playlist" for minutes (2026-12-25).
#[tokio::test]
async fn a_playlist_made_while_changes_are_read_stays_and_so_do_its_songs() {
    let app: Arc<OnceLock<(Writes, Api, [Op; 3])>> = Arc::default();
    let (fired, held) = (Arc::new(AtomicBool::new(false)), app.clone());
    let once = fired.clone();
    // The server answered with its playlists; before that answer is here, the app makes another one.
    let hook: support::Hook = Arc::new(move |_, path: String| {
        let (once, held) = (once.clone(), held.clone());
        Box::pin(async move {
            let Some((writes, api, ops)) = held.get() else { return };
            if (path.starts_with("/api/batch") || path.starts_with("/api/playlists")) && !once.swap(true, Relaxed) {
                for op in ops {
                    writes.queue(op.clone()).await.unwrap();
                }
                assert_eq!(writes.flush(api).await.unwrap().sent, 3);
            }
        })
    });
    let server = support::start_hooked(Some(hook)).await;
    let (api, song) = (server.api(), server.tracks[0].1);
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let engine = SyncEngine::new(api.clone(), mirror.clone());
    engine.pass().await.unwrap();

    api.create_playlist("another", None).await.unwrap();
    let (pl, make) = Op::create_playlist("Later".to_owned());
    let like = Op::Like { recording: song, feeling: Some(Feeling::Love) };
    app.set((Writes::new(mirror.clone()), api.clone(), [make, Op::add_entries(pl, vec![song]), like])).unwrap();
    engine.pass().await.unwrap();
    assert!(fired.load(Relaxed));
    let names = |l: chorus_wire::playlists::PlaylistList| l.playlists.into_iter().map(|p| p.name).collect::<Vec<_>>();
    let mut here = names(Reads::playlists(&mirror).await.unwrap());
    here.sort();
    assert_eq!(here, ["Later", "another"]);
    assert_eq!(mirror.playlist(pl).await.unwrap().entries.len(), 1);
    assert_eq!(Reads::likes(&mirror, 10).await.unwrap().len(), 1);

    engine.pass().await.unwrap();
    assert_eq!(j(&mirror.playlist(pl).await.unwrap()), j(&api.playlist(pl).await.unwrap()));
}

/// The same for each other thing a person does, and also while a phone far behind compares itself with the server.
#[tokio::test]
async fn what_is_done_while_changes_are_read_stays() {
    for behind in [0, 2_100] {
        let app: Arc<OnceLock<(Writes, Api, Vec<Op>)>> = Arc::default();
        let (fired, held) = (Arc::new(OnceCell::new()), app.clone());
        let once = fired.clone();
        let hook: support::Hook = Arc::new(move |_, path: String| {
            let (once, held) = (once.clone(), held.clone());
            Box::pin(async move {
                let Some((writes, api, ops)) = held.get() else { return };
                if !path.starts_with("/api/batch") {
                    return;
                }
                // A slow answer is asked for twice: neither comes before all this is done.
                once.get_or_init(|| async {
                    for op in ops {
                        writes.queue(op.clone()).await.unwrap();
                    }
                    let done = writes.flush(api).await.unwrap();
                    assert_eq!((done.refused, done.left), (0, 0), "{done:?}");
                })
                .await;
            })
        });
        let server = support::start_hooked(Some(hook)).await;
        let (api, song, other) = (server.api(), server.tracks[0].1, server.tracks[1].1);
        let (dir, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mirror = server.mirror(dir.path()).await;
        let list = api.create_playlist("Old", None).await.unwrap().id;
        let entry = api.add_entries(list, vec![song, other], None).await.unwrap().entries[0];
        let engine = SyncEngine::new(api.clone(), mirror.clone());
        engine.pass().await.unwrap();

        let artist = mirror.list_all::<ArtistProfile>(DocKind::Artist).await.unwrap()[0].id;
        let album = mirror.list_all::<ReleaseGroupPage>(DocKind::Group).await.unwrap()[0].group.id;
        // Another device's marks: every list is read again for them.
        let theirs = Writes::new(server.mirror(elsewhere.path()).await);
        for op in marks(other, StarTarget::ReleaseGroup(album)) {
            theirs.queue(op).await.unwrap();
        }
        assert_eq!(theirs.flush(&api).await.unwrap().left, 0);
        api.patch_playlist(list, &PlaylistPatch { name: Some("Theirs".into()), ..Default::default() }).await.unwrap();
        server.many_changes(behind).await;

        let mut ops = marks(song, StarTarget::Artist(artist));
        ops.push(Op::RenamePlaylist { playlist: list, name: "Mine".into() });
        ops.push(Op::RemoveEntries { playlist: list, entries: vec![entry] });
        app.set((Writes::new(mirror.clone()), api.clone(), ops)).unwrap();
        assert!(!engine.pass().await.unwrap().snapshot);
        assert!(fired.initialized());
        let sizes = async || {
            (
                Reads::likes(&mirror, 10).await.unwrap().len(),
                Reads::ratings(&mirror).await.unwrap().len(),
                Reads::exclusions(&mirror, None).await.unwrap().len(),
                Reads::stars(&mirror).await.unwrap().len(),
            )
        };
        assert_eq!(sizes().await, (2, 2, 2, 2), "behind by {behind}");
        let page = mirror.playlist(list).await.unwrap();
        assert_eq!((page.playlist.name.as_str(), page.entries.len()), ("Mine", 1));
        engine.pass().await.unwrap();
        assert_eq!(sizes().await, (2, 2, 2, 2));
        assert_eq!(j(&mirror.playlist(list).await.unwrap()), j(&api.playlist(list).await.unwrap()));
    }
}

/// Whoever sends a like may leave before it is through, as a closed page does: wherever that is, an answer from before
/// the like doesn't take it off.
#[tokio::test]
async fn a_like_whose_sending_is_cut_short_stays() {
    type Cut = (Writes, Api, Op, usize);
    let (next, whole): (Arc<Mutex<Option<Cut>>>, _) = (Arc::default(), Arc::new(AtomicBool::new(false)));
    let (held, through) = (next.clone(), whole.clone());
    let hook: support::Hook = Arc::new(move |_, path: String| {
        let (held, through) = (held.clone(), through.clone());
        Box::pin(async move {
            // One document alone is asked for by itself.
            let read = path.starts_with("/api/batch") || path.starts_with("/api/likes?");
            let cut = if read { held.lock().unwrap().take() } else { None };
            let Some((writes, api, op, polls)) = cut else { return };
            writes.queue(op).await.unwrap();
            through.store(cut_after(polls, writes.flush(&api)).await, Relaxed);
        })
    });
    let server = support::start_hooked(Some(hook)).await;
    let (api, song, other) = (server.api(), server.tracks[0].1, server.tracks[1].1);
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let (engine, writes) = (SyncEngine::new(api.clone(), mirror.clone()), Writes::new(mirror.clone()));
    let like = |recording, on: bool| Op::Like { recording, feeling: on.then_some(Feeling::Love) };
    engine.pass().await.unwrap();
    for polls in 0..500 {
        // Another device's like has the list read again.
        api.set_like(other, (polls % 2 == 0).then_some(Feeling::Love)).await.unwrap();
        *next.lock().unwrap() = Some((writes.clone(), api.clone(), like(song, true), polls));
        engine.pass().await.unwrap();
        assert!(next.lock().unwrap().is_none(), "nothing was read");
        let likes = Reads::likes(&mirror, 10).await.unwrap();
        assert!(likes.iter().any(|l| l.recording == Some(song)), "cut after {polls} polls: {likes:?}");
        if whole.load(Relaxed) {
            return;
        }
        writes.queue(like(song, false)).await.unwrap();
        assert_eq!(writes.flush(&api).await.unwrap().left, 0);
        engine.pass().await.unwrap();
        assert!(Reads::likes(&mirror, 10).await.unwrap().iter().all(|l| l.recording != Some(song)));
    }
    panic!("the sending never came to its end");
}

/// `work`, dropped where it would go on for the `polls`th time. Whether it came to its end.
async fn cut_after<T>(polls: usize, work: impl Future<Output = T>) -> bool {
    let (mut work, mut left) = (std::pin::pin!(work), polls);
    std::future::poll_fn(|cx| {
        if left == 0 {
            return Poll::Ready(false);
        }
        left -= 1;
        work.as_mut().poll(cx).map(|_| true)
    })
    .await
}

/// A song's rating also says whether it is loved: shown at once, not only when the server has said it.
#[tokio::test]
async fn fewer_stars_take_a_like_off_at_once() {
    let server = support::start().await;
    let (api, song, dir) = (server.api(), server.tracks[0].1, tempfile::tempdir().unwrap());
    let mirror = server.mirror(dir.path()).await;
    let (engine, writes) = (SyncEngine::new(api.clone(), mirror.clone()), Writes::new(mirror.clone()));
    engine.pass().await.unwrap();
    let feelings =
        async || -> Vec<Feeling> { Reads::likes(&mirror, 10).await.unwrap().iter().map(|l| l.feeling).collect() };
    for (stars, then) in [(5, vec![Feeling::Love]), (4, vec![]), (1, vec![Feeling::Hate])] {
        writes.queue(Op::Rate { target: TargetRef::Recording(song), stars: Stars::new(stars) }).await.unwrap();
        assert_eq!(feelings().await, then, "{stars} stars, here");
        assert_eq!(writes.flush(&api).await.unwrap().left, 0);
        engine.pass().await.unwrap();
        assert_eq!(feelings().await, then, "{stars} stars, on the server");
    }
}

fn marks(recording: RecordingUid, starred: StarTarget) -> Vec<Op> {
    let target = TargetRef::Recording(recording);
    vec![
        Op::Like { recording, feeling: Some(Feeling::Love) },
        // Five: any fewer takes the like off again, on the server too.
        Op::Rate { target, stars: Stars::new(5) },
        Op::Exclude { target, scope: ExclusionScope::ShuffleRadio, on: true },
        Op::Star { target: starred, on: true },
    ]
}

/// Deleting one isn't kept to be sent later, as other writes are: the list read just before must not bring it back.
#[tokio::test]
async fn a_playlist_deleted_while_changes_are_read_stays_away() {
    let app: Arc<OnceLock<(Client, chorus_domain::id::PlaylistUid)>> = Arc::default();
    let (fired, held) = (Arc::new(AtomicBool::new(false)), app.clone());
    let once = fired.clone();
    let hook: support::Hook = Arc::new(move |_, path: String| {
        let (once, held) = (once.clone(), held.clone());
        Box::pin(async move {
            let Some((client, id)) = held.get() else { return };
            if (path.starts_with("/api/batch") || path.starts_with("/api/playlists")) && !once.swap(true, Relaxed) {
                client.delete_playlist(*id).await.unwrap();
            }
        })
    });
    let server = support::start_hooked(Some(hook)).await;
    let api = server.api();
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let engine = SyncEngine::new(api.clone(), mirror.clone());
    let old = api.create_playlist("Old", None).await.unwrap().id;
    engine.pass().await.unwrap();
    assert_eq!(Reads::playlists(&mirror).await.unwrap().playlists.len(), 1);

    let new = api.create_playlist("New", None).await.unwrap().id;
    assert!(app.set((Client::new(api.clone(), mirror.clone()), old)).is_ok());
    engine.pass().await.unwrap();
    assert!(fired.load(Relaxed));
    let here: Vec<_> = Reads::playlists(&mirror).await.unwrap().playlists.into_iter().map(|p| p.id).collect();
    assert_eq!(here, [new]);
    assert!(mirror.playlist(new).await.is_ok(), "what the list names is here too");
}

/// With its name and what plays it, though the log of changes was not read yet.
#[tokio::test]
async fn a_song_added_to_a_playlist_is_whole_at_once() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let client = Client::new(server.api(), mirror.clone());
    client.sync().await.unwrap();
    let mut library = Library::load(&mirror).await.unwrap();
    let (pl, make) = Op::create_playlist("Later".to_owned());
    client.write_and_see(make).await.unwrap();
    client.write_and_see(Op::add_entries(pl, vec![server.tracks[0].1])).await.unwrap();
    assert!(mirror.playlist(pl).await.unwrap().entries[0].track.is_some());
    assert!(library.playlist(pl).is_none());
    library.read_playlists(&mirror).await.unwrap();
    assert_eq!(library.playlist(pl).unwrap().tracks, [server.tracks[0].0]);
}

#[tokio::test]
async fn a_refused_change_is_taken_back_and_holds_nothing_up() {
    let server = support::start().await;
    let api = server.api();
    let dir = tempfile::tempdir().unwrap();
    let client = chorus_client_core::client::Client::new(api.clone(), server.mirror(dir.path()).await);
    let smart = api
        .create_smart_playlist(
            "Loved",
            serde_json::from_value(json!({"rules": [{"about": "loved", "yes": true}]})).unwrap(),
        )
        .await
        .unwrap()
        .id;
    client.sync().await.unwrap();

    // The server answers 403: the person's own list, but its rules fill it.
    let rec = server.tracks[0].1;
    client.writes().queue(Op::add_entries(smart, vec![rec])).await.unwrap();
    client.writes().queue(Op::Like { recording: rec, feeling: Some(Feeling::Love) }).await.unwrap();
    let r = client.sync().await.unwrap();
    assert_eq!((r.flush.sent, r.flush.refused, r.flush.left), (1, 1, 0));
    let told = client.writes().untold().await.unwrap().unwrap();
    assert!(told.contains("a change of a playlist") && told.contains("its rules fill this playlist"), "{told}");
    assert_eq!(client.writes().untold().await.unwrap(), None, "told once");
    assert!(r.pass.is_some(), "the changes of others still come");
    let real = api.playlist(smart).await.unwrap();
    assert_eq!(j(&client.reads().playlist(smart).await.unwrap()), j(&real));

    // A playlist that was deleted meanwhile leaves the list, and the person hears why.
    let gone = api.create_playlist("gone", None).await.unwrap().id;
    client.sync().await.unwrap();
    api.delete_playlist(gone).await.unwrap();
    let why = client.write_or_why(Op::RenamePlaylist { playlist: gone, name: "x".to_owned() }).await.unwrap_err();
    assert!(why.contains("playlist not found"), "{why}");
    assert_eq!(client.writes().untold().await.unwrap(), None, "that one was told with the press");
    assert!(client.reads().playlist(gone).await.is_err());
}
