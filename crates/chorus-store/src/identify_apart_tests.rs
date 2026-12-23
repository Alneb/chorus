//! What was kept apart stays apart, also by way of a third one that is like both.

use super::tests::{count, identify, kate};
use super::*;
use crate::testutil::{add_file, artist, store};

/// Nor by way of a third one that is like both, now or after one of the two went into it.
#[tokio::test]
async fn an_undone_merge_is_not_redone_through_a_third() {
    let (store, _dir) = store().await;
    add_file(&store, &kate("Sync/KB/A/03.opus", "Hounds of Love", "Cloudbusting", 309_000)).await;
    add_file(&store, &kate("Sync/KB/B/03.opus", "The Whole Story", "Cloudbusting", 309_500)).await;
    assert_eq!(identify(&store).await.recordings_merged, 1);
    let event: i64 =
        sqlx::query_scalar("SELECT id FROM event WHERE kind = 'merge'").fetch_one(store.reader()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.undo_event(event, &Actor::Scan).await.unwrap();
    tx.commit().await.unwrap();
    add_file(&store, &kate("Sync/KB/C/03.opus", "Best of Eighties", "Cloudbusting", 309_200)).await;
    assert_eq!(identify(&store).await.recordings_merged, 1, "the third is one of the two");
    assert_eq!(count(&store, "SELECT COUNT(*) FROM recording").await, 2);
    assert_eq!(identify(&store).await.recordings_merged, 0);

    // The one the third went into goes into a fourth: that one holds the refused song now.
    let ids: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM recording ORDER BY id").fetch_all(store.reader()).await.unwrap();
    add_file(&store, &kate("Sync/KB/D/03.opus", "Another Best", "Another Song", 100_000)).await;
    let fourth: i64 = sqlx::query_scalar("SELECT max(id) FROM recording").fetch_one(store.reader()).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let why = Decision::by_rule(Vec::new(), 1.0);
    tx.merge(MergeKind::Recording, ids[0], fourth, &why).await.unwrap();
    // It took over the refused song's name; that one stands first now.
    for sql in [
        "DELETE FROM recording_alias WHERE text = 'Another Song' AND recording_id = ?",
        "UPDATE recording_alias SET is_primary = 1 WHERE text = 'Cloudbusting' AND recording_id = ?",
        "UPDATE recording SET duration_ms = 309000 WHERE id = ?",
    ] {
        assert_eq!(sqlx::query(sql).bind(fourth).execute(tx.conn()).await.unwrap().rows_affected(), 1, "{sql}");
    }
    tx.commit().await.unwrap();
    assert_eq!(identify(&store).await.recordings_merged, 0, "it is the same song under another id");
}

/// Nor when a song of another album is like both.
#[tokio::test]
async fn two_tracks_of_one_album_never_merge_through_another_album() {
    let (store, _dir) = store().await;
    for (path, album, track, ms) in [
        ("Sync/KB/A/01.opus", "Album", 1, 60_000),
        ("Sync/KB/A/02.opus", "Album", 2, 60_100),
        ("Sync/KB/B/05.opus", "The Best", 5, 60_050),
    ] {
        let mut f = kate(path, album, "Untitled", ms);
        f.tags.track = Some(track);
        add_file(&store, &f).await;
    }
    let r = identify(&store).await;
    assert_eq!(r.recordings_merged, 1, "{r:?}");
    let on_album =
        "SELECT COUNT(DISTINCT t.recording_id) FROM track t JOIN release_alias a ON a.release_id = t.release_id
                    WHERE a.is_primary = 1 AND a.text = 'Album'";
    assert_eq!(count(&store, on_album).await, 2);
    assert_eq!(identify(&store).await.recordings_merged, 0);
}

/// A shop's files carry the album's name behind each song and count on over the discs.
#[tokio::test]
async fn a_shops_file_with_the_albums_name_behind_it_joins_the_albums_song() {
    let (store, _dir) = store().await;
    for (path, title, disc, track, ms) in [
        ("Sync/KB/2-07.opus", "Harbour", 2, 7, 214_563),
        ("Shop/KB/2-24.opus", "Harbour - Tide Hall Sessions Volume 2", 2, 24, 214_564),
        ("Shop/KB/1-03.opus", "Harbour - Tide Hall Sessions Volume 1", 1, 3, 231_000),
    ] {
        let mut f = kate(path, "The Tide Hall Sessions: Volumes 1 and 2", title, ms);
        (f.tags.disc, f.tags.track) = (Some(disc), Some(track));
        add_file(&store, &f).await;
    }
    assert_eq!(identify(&store).await.recordings_merged, 1);
    assert_eq!(count(&store, "SELECT COUNT(*) FROM track").await, 2, "the other evening stays");
    assert_eq!(count(&store, "SELECT COUNT(*) FROM track WHERE position = 7").await, 1, "the album's own number");
    assert_eq!(identify(&store).await.recordings_merged, 0);
}

/// Kate with these guests in the credit.
fn beside(path: &str, album: &str, title: &str, guests: &[&str]) -> crate::NewLocalFile {
    let mut f = kate(path, album, title, 200_000);
    f.tags.artists.extend(guests.iter().map(|g| artist(g)));
    f
}

/// One source credits the guest, the other writes them in the title: one song, credited to both, whichever
/// was here first; and undone it is two again.
#[tokio::test]
async fn a_guest_written_in_the_title_is_the_credited_one() {
    let (store, _dir) = store().await;
    add_file(&store, &beside("Sync/KB/A/03.opus", "Lanterns", "Paper Moon (feat. Ana Ríos)", &[])).await;
    add_file(&store, &beside("Sync/KB/B/03.opus", "Lanterns (Deluxe Edition)", "Paper Moon", &["Ana Rios"])).await;
    let r = identify(&store).await;
    assert_eq!((r.recordings_merged, r.reviews_opened), (1, 0), "{r:?}");
    let credited = "SELECT COUNT(*) FROM recording r JOIN artist_credit_part p ON p.credit_id = r.credit_id";
    assert_eq!(count(&store, credited).await, 2, "the guest is not lost");
    let event: i64 =
        sqlx::query_scalar("SELECT max(id) FROM event WHERE json_extract(payload, '$.entity') = 'recording'")
            .fetch_one(store.reader())
            .await
            .unwrap();
    let mut tx = store.write().await.unwrap();
    tx.undo_event(event, &Actor::Scan).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(identify(&store).await.recordings_merged, 0, "never again");
    assert_eq!(count(&store, "SELECT COUNT(*) FROM recording").await, 2);
}

/// Two guests' songs don't become one through an upload that names neither.
#[tokio::test]
async fn songs_with_other_guests_never_merge_through_one_that_names_none() {
    let (store, _dir) = store().await;
    add_file(&store, &beside("Sync/KB/A/03.opus", "Lanterns", "Paper Moon", &["Ana Ríos"])).await;
    add_file(&store, &beside("Sync/KB/B/03.opus", "Harbour", "Paper Moon", &["Leo"])).await;
    add_file(&store, &beside("Sync/KB/C/03.opus", "Paper Moon", "Paper Moon", &[])).await;
    assert_eq!(identify(&store).await.recordings_merged, 1);
    assert_eq!(count(&store, "SELECT COUNT(*) FROM recording").await, 2);
    assert_eq!(identify(&store).await.recordings_merged, 0);
}
