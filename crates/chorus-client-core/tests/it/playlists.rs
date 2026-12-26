//! The client core's playlist calls against a real chorusd: every method once, so a route or
//! wire change that breaks a client fails here.

use crate::support;
use chorus_domain::playlist::FolderContents;
use chorus_wire::playlists::{FolderPatch, PlaylistPatch, Within};

#[tokio::test]
async fn every_playlist_call_round_trips() {
    let server = support::start().await;
    let api = server.api();
    let recs: Vec<_> = server.tracks.iter().map(|t| t.1).collect();

    let folder = api.create_folder("Moods", None).await.unwrap();
    let sub = api.create_folder("Late", Some(folder.id)).await.unwrap();
    let moved =
        api.patch_folder(sub.id, &FolderPatch { name: Some("Later".into()), parent: Some(Within::Top) }).await.unwrap();
    assert_eq!((moved.name.as_str(), moved.parent), ("Later", None));

    let made = api.create_playlist("Night", Some(folder.id)).await.unwrap();
    let added = api.add_entries(made.id, vec![recs[0]], None).await.unwrap();
    let first = api.add_entries(made.id, vec![recs[1]], Some(added.entries[0])).await.unwrap();
    assert_eq!(first.playlist.entries, 2);
    api.move_entry(made.id, first.entries[0], None).await.unwrap();
    let detail = api.playlist(made.id).await.unwrap();
    let order: Vec<_> = detail.entries.iter().map(|e| e.recording).collect();
    assert_eq!(order, [Some(recs[0]), Some(recs[1])]);
    assert!(detail.entries[0].track.is_some(), "a playable track comes with each entry");
    let after = api.match_entry(made.id, detail.entries[0].id, recs[1]).await.unwrap();
    assert_eq!(after.unresolved, 0);
    assert_eq!(api.remove_entries(made.id, vec![detail.entries[1].id]).await.unwrap().entries, 1);

    let renamed = api
        .patch_playlist(
            made.id,
            &PlaylistPatch { name: Some("Nights".into()), folder: Some(Within::Top), ..Default::default() },
        )
        .await
        .unwrap();
    assert_eq!((renamed.name.as_str(), renamed.folder), ("Nights", None));
    let refused = api.set_member(made.id, "nobody", None).await.unwrap_err();
    assert!(refused.is_not_found(), "{refused}");
    let refused = api.transfer_playlist(made.id, "nobody").await.unwrap_err();
    assert!(refused.is_not_found(), "no such user: {refused}");

    let list = api.playlists().await.unwrap();
    assert_eq!((list.playlists.len(), list.folders.len()), (1, 2));
    api.delete_folder(folder.id, FolderContents::Keep).await.unwrap();
    api.delete_folder(sub.id, FolderContents::Delete).await.unwrap();
    api.delete_playlist(made.id).await.unwrap();
    assert!(api.playlist(made.id).await.unwrap_err().is_not_found());
    assert_eq!(api.playlists().await.unwrap().playlists.len(), 0);
    assert_eq!(api.deleted_imports().await.unwrap().len(), 0);
    assert!(!api.restore_import("x.m3u8").await.unwrap());
}
