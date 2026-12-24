use chorus_domain::audio::Codec;
use chorus_domain::catalog::HiddenRows;
use chorus_domain::copy_rule::Network;
use chorus_domain::id::{Id, RecordingId};
use chorus_domain::time::DurationMs;

use super::FilePart;
use crate::testutil::{DIR, add_file, file, store};
use crate::{FileScope, NewLocalFile, PlaySource, PlayedPart, RowSource, Store, StoreError};

/// The whole album, as its own tags say it: one long song.
fn image() -> NewLocalFile {
    let mut f = file("CDs/Untrue.flac", "Untrue", 1, Codec::Flac);
    f.duration = Some(DurationMs(600_000));
    f.tags.track = None;
    f
}

/// A song called `title` from `start` to `end` (seconds).
fn part(title: &str, n: u32, start: u64, end: Option<u64>) -> FilePart {
    FilePart {
        start: DurationMs(start * 1000),
        end: end.map(|e| DurationMs(e * 1000)),
        duration: Some(DurationMs((end.unwrap_or(600) - start) * 1000)),
        tags: file("x.flac", title, n, Codec::Flac).tags,
    }
}

fn two() -> Vec<FilePart> {
    vec![part("Archangel", 1, 0, Some(240)), part("Near Dark", 2, 240, None)]
}

async fn divide(store: &Store, parts: &[FilePart]) -> Result<(), StoreError> {
    let scan = store.begin_scan(DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.upsert_file_parts(&image(), parts, scan).await?;
    tx.commit().await.map(drop)
}

/// Copy uuid, title, start, end, length, in the order they are in.
async fn copies(store: &Store) -> Vec<(String, String, Option<i64>, Option<i64>, Option<i64>)> {
    sqlx::query_as(
        "SELECT c.uuid, t.title, c.segment_start_ms, c.segment_end_ms, c.duration_ms
         FROM copy c JOIN track t ON t.id = c.track_id ORDER BY c.segment_start_ms",
    )
    .fetch_all(store.reader())
    .await
    .unwrap()
}

async fn recording(store: &Store, title: &str) -> RecordingId {
    let tracks = store.tracks_page(100, 0).await.unwrap();
    tracks.into_iter().find(|t| t.title == title).unwrap().recording
}

#[tokio::test]
async fn a_divided_file_is_a_song_for_each_part_and_one_file() {
    let (store, _dir) = store().await;
    add_file(&store, &image()).await;
    divide(&store, &two()).await.unwrap();
    let now = copies(&store).await;
    let said: Vec<_> = now.iter().map(|c| (c.1.as_str(), c.2, c.3, c.4)).collect();
    let wanted =
        [("Archangel", Some(0), Some(240_000), Some(240_000)), ("Near Dark", Some(240_000), None, Some(360_000))];
    assert_eq!(said, wanted, "and no copy of the whole");

    let tracks = store.tracks_page(100, 0).await.unwrap();
    assert_eq!(tracks.len(), 2, "the long song is listed no more");
    assert!(tracks.iter().all(|t| matches!(t.source, RowSource::File { part: true, .. })));
    assert_eq!(tracks[0].sent_as().0, Codec::Flac);

    let files = store.files_in(FileScope::Everything).await.unwrap();
    let [one] = files.as_slice() else { panic!("{files:?}") };
    assert!(one.divided && store.is_divided(one.file).await.unwrap());
    assert_eq!(store.divided_files(DIR).await.unwrap(), ["CDs/Untrue.flac"]);
    let near = recording(&store, "Near Dark").await;
    let sound = store.sound_of(near).await.unwrap().unwrap();
    assert_eq!(sound.part, Some(PlayedPart { start: DurationMs(240_000), end: None }));
    assert_eq!(sound.duration, Some(DurationMs(360_000)));
    let named = store.songs_in_files(DIR).await.unwrap();
    assert_eq!(
        named.iter().map(|s| (s.start, s.title.as_str())).collect::<Vec<_>>(),
        [(0, "Archangel"), (240_000, "Near Dark")]
    );
    assert_eq!(store.recording_at_path(DIR, "CDs/Untrue.flac").await.unwrap(), None, "nor does its path name one");
}

#[tokio::test]
async fn a_part_plays_from_its_place_in_the_file() {
    let (store, _dir) = store().await;
    divide(&store, &two()).await.unwrap();
    let tracks = store.tracks_page(100, 0).await.unwrap();
    let near = tracks.into_iter().find(|t| t.title == "Near Dark").unwrap();
    let Some(PlaySource::File(by_track)) = store.best_source(near.id, None, Network::Any).await.unwrap() else {
        panic!("no file")
    };
    let played = by_track.part.unwrap();
    assert_eq!((played.start, played.end), (DurationMs(240_000), None));

    let rows = store.recording_copies(near.recording, HiddenRows::Include, None).await.unwrap();
    assert_eq!(rows.iter().map(|c| (c.segment, c.streamable)).collect::<Vec<_>>(), [(Some((240_000, None)), true)]);
    let id: i64 = sqlx::query_scalar("SELECT id FROM copy WHERE recording_id = ?")
        .bind(near.recording.raw())
        .fetch_one(store.reader())
        .await
        .unwrap();
    let Some(PlaySource::File(by_copy)) = store.copy_source(Id::from_raw(id)).await.unwrap() else { panic!("no file") };
    assert_eq!(by_copy.part, by_track.part);
}

#[tokio::test]
async fn an_edited_division_keeps_the_copies_it_can() {
    let (store, _dir) = store().await;
    divide(&store, &two()).await.unwrap();
    let before = copies(&store).await;
    divide(&store, &two()).await.unwrap();
    assert_eq!(copies(&store).await, before, "the same again changes nothing");

    // A corrected name and a corrected beginning.
    let edited = [part("Archangel", 1, 0, Some(238)), part("Near Dark (Live)", 2, 238, None)];
    divide(&store, &edited).await.unwrap();
    let after = copies(&store).await;
    assert_eq!((&after[0].0, &after[1].0), (&before[0].0, &before[1].0));
    assert_eq!((after[1].1.as_str(), after[1].2), ("Near Dark (Live)", Some(238_000)));

    // A song more, in the middle: the ones that begin where they did stay the copies they were.
    let more =
        [part("Archangel", 1, 0, Some(100)), part("Loner", 2, 100, Some(238)), part("Near Dark (Live)", 3, 238, None)];
    divide(&store, &more).await.unwrap();
    let after = copies(&store).await;
    assert_eq!((after.len(), &after[0].0, &after[2].0), (3, &before[0].0, &before[1].0));
}

#[tokio::test]
async fn a_file_that_is_one_song_again_is_one() {
    let (store, _dir) = store().await;
    divide(&store, &two()).await.unwrap();
    let since: i64 = sqlx::query_scalar("SELECT min(added_at) FROM copy").fetch_one(store.reader()).await.unwrap();
    add_file(&store, &image()).await;
    let now = copies(&store).await;
    assert_eq!(now.iter().map(|c| (c.1.as_str(), c.2, c.4)).collect::<Vec<_>>(), [("Untrue", None, Some(600_000))]);
    let still: i64 = sqlx::query_scalar("SELECT added_at FROM copy").fetch_one(store.reader()).await.unwrap();
    assert_eq!(still, since, "here since it came");
    assert_eq!(store.divided_files(DIR).await.unwrap(), [""; 0]);
}

#[tokio::test]
async fn a_part_without_an_artist_is_refused() {
    let (store, _dir) = store().await;
    let mut parts = two();
    parts[1].tags.artists.clear();
    assert!(matches!(divide(&store, &parts).await, Err(StoreError::Uncredited(_))));
    assert_eq!(copies(&store).await, []);
}
