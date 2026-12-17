//! The write outbox against a real chorusd: ops queued with the server unreachable show in the
//! mirror at once, survive a sync that brings other changes, flush in order, replay without
//! duplicates, and end with the mirror equal to the server. A refused op is set aside.

use crate::support;
use chorus_client_core::api::{Admission, Api};
use chorus_client_core::library::Library;
use chorus_client_core::mirror::unsigned;
use chorus_client_core::reads::Reads;
use chorus_client_core::sync::SyncEngine;
use chorus_client_core::writes::{Op, StarTarget, Writes};
use chorus_domain::id::Uid;
use chorus_domain::like::Feeling;
use chorus_domain::rating::{ExclusionScope, Stars};
use chorus_wire::per_user::TargetRef;
use serde::Serialize;
use serde_json::json;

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
        Op::Rate { target: TargetRef::Recording(rec_b), stars: Some(Stars::new(3).unwrap()) },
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
    assert_eq!(Reads::ratings(&mirror).await.unwrap()[0].target, TargetRef::Recording(rec_b));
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
    assert!(refused[0].reason.contains("404"), "{}", refused[0].reason);
    assert_eq!(writes.pending().await.unwrap(), []);

    // 7. An entry id is the playlist's own: reusing it in another playlist is refused.
    let other = api.create_playlist("other", None).await.unwrap().id;
    let taken = on_server.entries[0].id;
    let e = api.add_entries_as(other, vec![rec_a], None, vec![taken]).await.unwrap_err();
    assert_eq!(e.admission(), Admission::Refused, "{e}");
    assert_eq!(Reads::playlist(&api, other).await.unwrap().entries, []);
}
