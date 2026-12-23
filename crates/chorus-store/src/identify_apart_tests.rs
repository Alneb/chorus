//! What was kept apart stays apart, also by way of a third one that is like both.

use super::tests::{count, identify, kate};
use super::*;
use crate::testutil::{add_file, store};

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
