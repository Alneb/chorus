//! Read-only library mode (design/SETTINGS.md §Read-only library): with `library_read_only` on, a scan
//! (which imports the library's playlist files), a playlist edit, mirror passes, a forced sync
//! and a playlist folder change leave the library tree byte-identical, yet the playlists exist.
//! The same passes with writes allowed do write, so the comparison can fail.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chorus_domain::playlist::{EntryHints, EntryMatch};
use chorus_domain::settings::{ServerSettingKey, SettingValue};
use chorus_domain::user::UserName;
use chorus_server::playlists::mirroring;
use chorus_services::playlist_files::sync::{SyncError, sync_configured};
use chorus_services::testutil::wav;
use chorus_store::{Actor, NewEntry, Place, Store, StoreOptions};

/// Every path under `root` with its bytes (`None` for a folder): what "byte-identical" compares.
fn tree(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_owned()];
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            let rel = p.strip_prefix(root).unwrap().to_owned();
            if p.is_dir() {
                out.insert(rel, None);
                todo.push(p);
            } else {
                out.insert(rel, Some(std::fs::read(&p).unwrap()));
            }
        }
    }
    out
}

async fn set(store: &Store, key: ServerSettingKey, value: SettingValue) {
    let mut tx = store.write().await.unwrap();
    tx.set_server_setting(key, value, &Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
}

/// One pass of the playlist file mirror, as `chorusd serve` runs it.
async fn mirror_pass(store: &Store) {
    let settings = store.server_settings().await.unwrap();
    let (_tx, rx) = tokio::sync::watch::channel(settings);
    let background = chorus_services::background::Background::new(store.clone());
    background.start(mirroring(store.clone(), rx));
    // To its end: one that is told to stop leaves the other playlists out.
    let ended = async {
        while background.list().iter().any(|j| j.ended_at.is_none()) {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), ended).await.expect("the mirror's pass never ended");
    background.stop().await;
}

#[tokio::test]
async fn a_read_only_library_is_byte_identical_after_scan_import_and_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("lib");
    wav(&lib.join("Burial/Untrue/01 Archangel.wav"));
    wav(&lib.join("Burial/Untrue/02 Near Dark.wav"));
    std::fs::create_dir_all(lib.join("Lists")).unwrap();
    std::fs::write(
        lib.join("Lists/Night.m3u8"),
        "#EXTM3U\n#EXTINF:1,Burial - Archangel\n../Burial/Untrue/01 Archangel.wav\n",
    )
    .unwrap();
    // The database lives beside the library, never in it.
    let store = Store::open(&tmp.path().join("c.db"), &StoreOptions::default()).await.unwrap();
    store.seed_library_dir(&lib.to_string_lossy()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let admin = tx.create_user(&UserName::parse("admin").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    set(&store, ServerSettingKey::LibraryReadOnly, SettingValue::Flag(true)).await;
    let before = tree(&lib);

    // A scan imports the playlist file for the admin, reading only.
    chorus_server::scan_dirs_and_relink(&store, &chorus_services::hearing::Ears::default()).await.unwrap();
    let lists = store.playlists(admin).await.unwrap();
    let night = lists.iter().find(|p| p.name == "Night").expect("the .m3u8 was imported at scan time");
    let entries = store.playlist_entries(admin, night.id).await.unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].matched.recording().is_some(), "the entry found its song: {:?}", entries[0].matched);

    // A playlist edit, mirror passes, a forced sync and a playlist folder change.
    let mut tx = store.write().await.unwrap();
    let hints = EntryHints { title: Some("Near Dark".into()), ..EntryHints::default() };
    tx.add_playlist_entries(admin, night.id, Place::End, &[NewEntry { matched: EntryMatch::Unresolved, hints }])
        .await
        .unwrap();
    tx.commit().await.unwrap();
    mirror_pass(&store).await;
    assert!(matches!(sync_configured(&store).await, Err(SyncError::ReadOnlyLibrary)));
    let elsewhere = lib.join("Elsewhere");
    set(&store, ServerSettingKey::PlaylistDir, SettingValue::Text(Some(elsewhere.to_string_lossy().into_owned())))
        .await;
    mirror_pass(&store).await;
    // A second scan: the import finds the same file unchanged.
    chorus_server::scan_dirs_and_relink(&store, &chorus_services::hearing::Ears::default()).await.unwrap();
    assert_eq!(store.playlists(admin).await.unwrap().iter().filter(|p| p.name == "Night").count(), 1);

    let after = tree(&lib);
    assert_eq!(
        after.keys().collect::<Vec<_>>(),
        before.keys().collect::<Vec<_>>(),
        "no file or folder appeared or went"
    );
    assert!(after == before, "every file kept its bytes");

    // Writes allowed again: the same pass writes the mirror (so the comparison above can fail).
    set(&store, ServerSettingKey::LibraryReadOnly, SettingValue::Flag(false)).await;
    mirror_pass(&store).await;
    assert!(
        // The imported playlist keeps its library folder (`Lists`) in the mirror.
        elsewhere.join("admin/Lists/Night.m3u8").is_file(),
        "the mirror wrote: {:?}",
        tree(&lib).keys().collect::<Vec<_>>()
    );
    assert_ne!(tree(&lib), before);
}

#[tokio::test]
async fn scan_time_import_can_be_turned_off() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("lib");
    wav(&lib.join("A/B/01 Song.wav"));
    std::fs::write(lib.join("Mix.m3u8"), "#EXTM3U\nA/B/01 Song.wav\n").unwrap();
    let store = Store::open(&tmp.path().join("c.db"), &StoreOptions::default()).await.unwrap();
    store.seed_library_dir(&lib.to_string_lossy()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let admin = tx.create_user(&UserName::parse("admin").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    set(&store, ServerSettingKey::PlaylistImportAtScan, SettingValue::Flag(false)).await;
    chorus_server::scan_dirs_and_relink(&store, &chorus_services::hearing::Ears::default()).await.unwrap();
    assert_eq!(store.playlists(admin).await.unwrap().len(), 0, "nothing imported");
}

#[tokio::test]
async fn a_changed_playlist_is_written_at_once_and_no_file_is_when_they_are_off() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    let store = Store::open(&tmp.path().join("c.db"), &StoreOptions::default()).await.unwrap();
    store.seed_library_dir(&lib.to_string_lossy()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let owner = tx.create_user(&UserName::parse("admin").unwrap(), true).await.unwrap();
    let night = tx.create_playlist(owner, None, "Night").await.unwrap();
    tx.commit().await.unwrap();

    // An hour between the whole passes: what is written sooner is written for the change.
    set(&store, ServerSettingKey::PlaylistSyncSecs, SettingValue::Number(3600)).await;
    let (live, settings) = tokio::sync::watch::channel(store.server_settings().await.unwrap());
    let background = chorus_services::background::Background::new(store.clone());
    background.start(mirroring(store.clone(), settings));
    let file = lib.join("Playlists/admin/Night.m3u8");
    until(|| file.is_file()).await;

    let add = async |title: &str| {
        let mut tx = store.write().await.unwrap();
        let hints = EntryHints { title: Some(title.into()), ..EntryHints::default() };
        let entry = NewEntry { matched: EntryMatch::Unresolved, hints };
        tx.add_playlist_entries(owner, night, Place::End, &[entry]).await.unwrap();
        tx.commit().await.unwrap();
    };
    let says = |title: &str| std::fs::read_to_string(&file).unwrap().contains(title);
    add("Near Dark").await;
    until(|| says("Near Dark")).await;

    live.send_modify(|s| s.playlist_files = false);
    add("Endorphin").await;
    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
    assert!(!says("Endorphin"), "off: nothing is written");
    live.send_modify(|s| s.playlist_files = true);
    until(|| says("Endorphin")).await;
    background.stop().await;
}

async fn until(what: impl Fn() -> bool) {
    for _ in 0..200 {
        if what() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("it never came");
}
