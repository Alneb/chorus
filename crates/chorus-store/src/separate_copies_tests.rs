use chorus_domain::audio::Codec;
use chorus_domain::stream::{ProviderId, StreamRef};

use super::*;
use crate::remote::{NewStream, TrackPlace};
use crate::testutil::{DIR, add_file, artist, file, store};
use crate::{NewLocalFile, Store};

/// (title, who, album, the song's id) of what each copy is filed under, by the copy's id.
async fn filed(store: &Store) -> Vec<(String, String, String, i64)> {
    sqlx::query_as(
        "SELECT a.text, p.credited_as, n.text, c.recording_id FROM copy c JOIN track t ON t.id = c.track_id
           JOIN recording_alias a ON a.recording_id = t.recording_id AND a.is_primary = 1
           JOIN artist_credit_part p ON p.credit_id = t.credit_id
           JOIN release_alias n ON n.release_id = t.release_id AND n.is_primary = 1
          WHERE t.recording_id = c.recording_id ORDER BY c.id",
    )
    .fetch_all(store.reader())
    .await
    .unwrap()
}

async fn copies(store: &Store) -> Vec<Id<Copy>> {
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM copy ORDER BY id").fetch_all(store.reader()).await.unwrap();
    ids.into_iter().map(Id::from_raw).collect()
}

async fn split(store: &Store, what: &SeparateCopies) -> Result<(i64, i64)> {
    let mut tx = store.write().await.unwrap();
    let done = tx.separate_copies(what, &Actor::Auto).await?;
    tx.commit().await.unwrap();
    Ok(done)
}

async fn undo(store: &Store, event: i64) -> Result<i64> {
    let mut tx = store.write().await.unwrap();
    let done = tx.undo_event(event, &Actor::Auto).await?;
    tx.commit().await.unwrap();
    Ok(done)
}

async fn rescan(store: &Store, files: &[NewLocalFile]) {
    let scan = store.begin_scan(DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    for f in files {
        tx.upsert_local_file(f, scan).await.unwrap();
    }
    tx.mark_missing(scan).await.unwrap();
    tx.settle_library().await.unwrap();
    tx.commit().await.unwrap();
}

async fn count(store: &Store, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(store.reader()).await.unwrap()
}

/// Two files with the same tags are one song on one track. One of them plays something else.
#[tokio::test]
async fn a_file_leaves_the_track_it_shares_and_a_scan_keeps_it_apart() {
    let (store, _dir) = store().await;
    let files = [file("a/1.flac", "Archangel", 1, Codec::Flac), file("a/1.opus", "Archangel", 1, Codec::Opus)];
    for f in &files {
        add_file(&store, f).await;
    }
    let before = filed(&store).await;
    let (from, all) = (before[0].3, copies(&store).await);
    assert_eq!(before[1].3, from, "one song");
    let what = SeparateCopies {
        from: Id::from_raw(from),
        copies: vec![all[1]],
        title: " Etched Headplate ".into(),
        artists: Vec::new(),
    };
    let (event, own) = split(&store, &what).await.unwrap();
    let apart = [
        ("Archangel".into(), "Burial".into(), "Untrue".into(), from),
        ("Etched Headplate".into(), "Burial".into(), "Untrue".into(), own),
    ];
    assert_eq!(filed(&store).await, apart);
    rescan(&store, &files).await;
    assert_eq!(filed(&store).await, apart, "its tags still say Archangel");
    let mut tx = store.write().await.unwrap();
    tx.identify().await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(filed(&store).await, apart, "nor do the rules join them");
    undo(&store, event).await.unwrap();
    assert_eq!(filed(&store).await, before);
    assert_eq!(count(&store, "SELECT COUNT(*) FROM track").await, 1);
    assert_eq!(count(&store, "SELECT COUNT(*) FROM user_override").await, 0);
}

fn stream(title: &str) -> NewStream {
    NewStream {
        stream: StreamRef::parse(ProviderId::YtMusic, "4IJI6soiQhI").unwrap(),
        title: title.into(),
        artists: vec![artist("Burial")],
        album: None,
        year: None,
        duration: Some(DurationMs(201_000)),
        place: TrackPlace::default(),
        explicit: false,
    }
}

/// A wrong stream on an owned song gets a single of its own, under the artist it is really by, and its plays
/// go with it. Found again, it is the new song.
#[tokio::test]
async fn a_stream_leaves_the_file_it_was_added_to() {
    let (store, _dir) = store().await;
    add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
    let mut tx = store.write().await.unwrap();
    let m = tx.materialise_stream(&stream("Archangel")).await.unwrap();
    tx.commit().await.unwrap();
    let before = filed(&store).await;
    assert_eq!(before[1].3, before[0].3, "taken for the same song");
    let by = |name: &str| vec![NamePart { name: name.into(), join: String::new() }];
    let what =
        SeparateCopies { from: m.recording, copies: vec![m.copy], title: "Dominion".into(), artists: by("Boreal") };
    let (event, own) = split(&store, &what).await.unwrap();
    let apart = filed(&store).await;
    assert_eq!(apart[0], before[0]);
    assert_eq!(apart[1], ("Dominion".into(), "Boreal".into(), "Dominion".into(), own));
    assert_eq!(count(&store, "SELECT recording_id FROM external_id WHERE source = 'provider'").await, own);
    let mut tx = store.write().await.unwrap();
    let again = tx.materialise_stream(&stream("Archangel")).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(again.recording.raw(), own);

    undo(&store, event).await.unwrap();
    assert_eq!(filed(&store).await, before);
    assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 1, "its single is gone");
    assert_eq!(count(&store, "SELECT COUNT(*) FROM recording").await, 1);
}

/// The song was a merge of two: the stream still stands on the single it was found as, which goes with it and
/// takes the new name.
#[tokio::test]
async fn a_track_whose_every_copy_leaves_goes_along() {
    let (store, _dir) = store().await;
    let (song, _) = add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
    let mut tx = store.write().await.unwrap();
    let m = tx.materialise_stream(&stream("Raver")).await.unwrap();
    assert_ne!(m.recording, song);
    let kind = crate::MergeKind::Recording;
    tx.merge(kind, m.recording.raw(), song.raw(), &Decision::by_hand(&Actor::Auto)).await.unwrap();
    tx.settle_library().await.unwrap();
    tx.commit().await.unwrap();
    let before = filed(&store).await;
    let tracks = count(&store, "SELECT COUNT(*) FROM track").await;
    let what = SeparateCopies { from: song, copies: vec![m.copy], title: "Shell of Light".into(), artists: Vec::new() };
    let (event, own) = split(&store, &what).await.unwrap();
    assert_eq!(filed(&store).await[1], ("Shell of Light".into(), "Burial".into(), "Shell of Light".into(), own));
    assert_eq!(count(&store, "SELECT COUNT(*) FROM track").await, tracks, "no track more");
    undo(&store, event).await.unwrap();
    assert_eq!(filed(&store).await, before);
}

#[tokio::test]
async fn what_makes_no_two_songs_is_refused_and_changes_nothing() {
    let (store, _dir) = store().await;
    for (path, title, n) in [("a/1.flac", "Archangel", 1), ("a/1.opus", "Archangel", 1), ("a/2.opus", "Near Dark", 2)] {
        add_file(&store, &file(path, title, n, Codec::Opus)).await;
    }
    let before = filed(&store).await;
    let (from, all) = (Id::from_raw(before[0].3), copies(&store).await);
    let ask = |copies: &[Id<Copy>], title: &str| SeparateCopies {
        from,
        copies: copies.to_vec(),
        title: title.into(),
        artists: Vec::new(),
    };
    let nameless = SeparateCopies {
        artists: vec![NamePart { name: " ".into(), join: String::new() }],
        ..ask(&all[..1], "Another")
    };
    for bad in
        [ask(&[], "Another"), ask(&all[..2], "Another"), ask(&all[2..], "Another"), ask(&all[..1], " "), nameless]
    {
        assert!(matches!(split(&store, &bad).await, Err(StoreError::Refused(_))), "{bad:?}");
    }
    assert_eq!(filed(&store).await, before);
    assert_eq!(count(&store, "SELECT COUNT(*) FROM event WHERE kind = 'separate'").await, 0);
}
