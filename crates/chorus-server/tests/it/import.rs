//! `chorusd import`'s core: every format's fixture (chorus-providers' synthetic test data, no
//! real history) imported twice gives the same listens, and nothing is ever queued for the
//! services. The API's import report counts the listens deleted before.

use std::path::PathBuf;

use chorus_api::ports::ListenImports;
use chorus_domain::audio::Codec;
use chorus_domain::listen::ImportFormat;
use chorus_domain::outbox::Sink;
use chorus_server::api_ports::Imports;
use chorus_server::import::{files_for, import_file};
use chorus_services::scrobble::Scrobbles;
use chorus_store::ListenRange;
use chorus_store::testutil::{add_file, artist, file, store};

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../chorus-providers/tests/data").join(rel)
}

#[tokio::test]
async fn every_format_imports_once_and_nothing_is_forwarded() {
    let (store, _dir) = store().await;
    // The library knows one Spotify track (200 s), so a 180 s play of it can be judged.
    let mut f = file("Sync/next.opus", "Next After Three Minutes", 3, Codec::Opus);
    f.tags.artists = vec![artist("Other Synthetic Band")];
    f.tags.album_artists = vec![artist("Other Synthetic Band")];
    f.tags.album = "Test Album".into();
    add_file(&store, &f).await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    // Forwarding is on: imports must still never reach the outbox.
    chorus_store::sink_test_support::add_account(&mut tx, user, Sink::ListenBrainz).await;
    chorus_store::sink_test_support::add_account(&mut tx, user, Sink::LastFm).await;
    tx.commit().await.unwrap();
    let s = Scrobbles::new(store.clone());

    let cases = [
        (ImportFormat::ListenBrainz, "listenbrainz/listens/2023/11.jsonl"),
        (ImportFormat::LastFm, "lastfm/recenttracks-page.json"),
        (ImportFormat::Maloja, "maloja/maloja_export_2023_11_14.json"),
        (ImportFormat::Spotify, "spotify"),
        (ImportFormat::YouTubeMusic, "youtube_music/watch-history.json"),
    ];
    let mut total = 0;
    for (source, rel) in cases {
        for path in files_for(source, &fixture(rel)).unwrap() {
            let first = import_file(&s, user, source, &path, false).await.unwrap();
            assert!(first.inserted > 0, "{source:?}: {first:?}");
            assert_eq!(first.parsed.listens, first.inserted + first.duplicates + first.refused + first.not_listens);
            let again = import_file(&s, user, source, &path, false).await.unwrap();
            assert_eq!(again.inserted, 0, "{source:?}: a second import stores nothing new");
            assert_eq!(again.duplicates, first.inserted + first.duplicates, "{source:?}");
            assert_eq!(again.parsed, first.parsed);
            if source == ImportFormat::Spotify {
                // "Next After Three Minutes": 180 s of the library's 200 s counts by the rule;
                // "First Song": 215 s of a track chorus doesn't know, over Spotify's 30 s:
                // counted, and already here from the other services' files.
                assert_eq!((first.inserted, first.duplicates, first.not_listens), (1, 1, 0), "{first:?}");
            }
            total += first.inserted;
        }
    }
    let stored = store.recent_listens(user, ListenRange::Latest, 1_000).await.unwrap();
    assert_eq!(stored.len() as u64, total);
    assert!(stored.iter().any(|l| l.text.title() == "Next After Three Minutes"), "judged against the library's length");
    for sink in Sink::ALL {
        assert_eq!(store.outbox_counts(*sink).await.unwrap(), Vec::new(), "imports are never forwarded");
    }
}

/// The API's import report (what `/api/imports/{id}` shows per file) counts the listens the user
/// had deleted: they stay deleted (SCROBBLES.md Q15, the tombstone) and are said so, not
/// lumped in with "already there".
#[tokio::test]
async fn the_api_report_counts_listens_deleted_before() {
    let (store, _dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let s = Scrobbles::new(store.clone());
    let imports = Imports(s.clone());
    let path = fixture("listenbrainz/listens/2023/11.jsonl");
    let format = ImportFormat::ListenBrainz;

    let first = imports.import_file(user, format, "11.jsonl", &path, false).await.unwrap();
    assert!(first.stored > 1, "{first:?}");
    assert_eq!(first.deleted_before, 0);
    let stored = store.recent_listens(user, ListenRange::Latest, 1_000).await.unwrap();
    assert!(s.delete_listen(user, stored[0].id).await.unwrap().is_some());

    let again = imports.import_file(user, format, "11.jsonl", &path, false).await.unwrap();
    assert_eq!((again.stored, again.deleted_before), (0, 1), "{again:?}");
    assert_eq!(again.already_there, first.stored + first.already_there - 1, "{again:?}");
    let wire = serde_json::to_value(&again).unwrap();
    assert_eq!(wire["deleted_before"], 1, "on the wire: {wire}");
}

#[test]
fn folders_are_for_spotify_downloads_only() {
    assert!(files_for(ImportFormat::ListenBrainz, &fixture("spotify")).is_err());
    let files = files_for(ImportFormat::Spotify, &fixture("spotify")).unwrap();
    assert_eq!(files.len(), 1);
}
