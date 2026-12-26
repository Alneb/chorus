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
            // Last.fm's and Maloja's two are here from ListenBrainz: one song at one moment, whoever each of them credits.
            let there = matches!(source, ImportFormat::LastFm | ImportFormat::Maloja);
            assert_eq!((first.inserted > 0, first.duplicates == 2), (!there, there), "{source:?}: {first:?}");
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

/// A moment of 2023-11-14 or the night after it, as Spotify writes it.
fn at_utc(secs: i64) -> String {
    let (day, rest) = ((secs - 1_699_920_000) / 86_400, (secs - 1_699_920_000) % 86_400);
    format!("2023-11-{}T{:02}:{:02}:{:02}Z", 14 + day, rest / 3600, rest / 60 % 60, rest % 60)
}

/// Spotify's quick file tells the last year to the minute, the extended history all years to the second. Whoever brings
/// both, in either order, has every listen once.
#[tokio::test]
async fn both_of_spotifys_histories_together_add_nothing_twice() {
    let (dir, mut quick, mut full) = (tempfile::tempdir().unwrap(), Vec::new(), Vec::new());
    for (i, at) in ["18:05:00", "18:09:59", "18:14:30", "18:20:01"].iter().enumerate() {
        let title = format!("Song {i}");
        quick.push(serde_json::json!({"endTime": format!("2026-01-31 {}", &at[..5]), "artistName": "A Band",
            "trackName": title, "msPlayed": 200_000}));
        full.push(serde_json::json!({"ts": format!("2026-01-31T{at}Z"), "ms_played": 200_000,
            "master_metadata_track_name": title, "master_metadata_album_artist_name": "A Band",
            "master_metadata_album_album_name": "An Album"}));
    }
    // From before the quick file begins.
    full.push(serde_json::json!({"ts": "2019-05-01T10:00:00Z", "ms_played": 200_000,
        "master_metadata_track_name": "Song 0", "master_metadata_album_artist_name": "A Band"}));
    let write = |name: &str, rows: &Vec<serde_json::Value>| {
        let path = dir.path().join(name);
        std::fs::write(&path, serde_json::to_vec(rows).unwrap()).unwrap();
        path
    };
    let quick = write("StreamingHistory_music_0.json", &quick);
    let full = write("Streaming_History_Audio_2019-2026_0.json", &full);
    for (paths, new) in [([&quick, &full], [4, 1]), ([&full, &quick], [5, 0])] {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        let s = Scrobbles::new(store.clone());
        for (path, new) in paths.into_iter().zip(new) {
            let r = import_file(&s, user, ImportFormat::Spotify, path, false).await.unwrap();
            assert_eq!((r.inserted, r.not_listens), (new, 0), "{}: {r:?}", path.display());
        }
        assert_eq!(store.recent_listens(user, ListenRange::Latest, 100).await.unwrap().len(), 5);
    }
}

/// ListenBrainz keeps a listen it had from Spotify at the time it ended, and no length. Spotify's own history brought
/// afterwards, or before, adds only what was missing.
#[tokio::test]
async fn a_history_from_two_places_counts_once() {
    let dir = tempfile::tempdir().unwrap();
    // Three songs one after the other, heard to their ends; ListenBrainz missed the last.
    let (began, long) = (1_700_000_000_i64, [210_i64, 420, 180]);
    let (mut at, mut spotify, mut brainz) = (began, Vec::new(), String::new());
    for (i, secs) in long.into_iter().enumerate() {
        at += secs;
        spotify.push(serde_json::json!({"ts": at_utc(at), "ms_played": secs * 1000,
            "master_metadata_track_name": format!("Song {i}"), "master_metadata_album_artist_name": "A Band"}));
        if i < 2 {
            let row = serde_json::json!({"listened_at": at + 4,
                "track_metadata": {"artist_name": "A Band", "track_name": format!("Song {i}")}});
            brainz.push_str(&row.to_string());
            brainz.push('\n');
        }
    }
    let theirs = dir.path().join("11.jsonl");
    std::fs::write(&theirs, brainz).unwrap();
    let own = dir.path().join("Streaming_History_Audio_2023_0.json");
    std::fs::write(&own, serde_json::to_vec(&spotify).unwrap()).unwrap();

    let (store, _dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let s = Scrobbles::new(store.clone());
    for (format, path, new, there) in [
        (ImportFormat::ListenBrainz, &theirs, 2, 0),
        (ImportFormat::Spotify, &own, 1, 2),
        (ImportFormat::Spotify, &own, 0, 3),
    ] {
        let r = import_file(&s, user, format, path, false).await.unwrap();
        assert_eq!((r.inserted, r.duplicates), (new, there), "{format:?}: {r:?}");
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
