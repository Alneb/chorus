//! Lyrics against a real chorusd: the parsed versions, best first, kept on disk so a song heard
//! online shows its words with the server gone; the line a player highlights.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;
use chorus_client_core::api::Api;
use chorus_client_core::lyrics::{LyricsError, LyricsStore, best, current_line};
use chorus_domain::lyrics::{LyricsKind, LyricsSource, Version};
use chorus_domain::time::Position;
use chorus_wire::lyrics::LyricsContent;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lyrics_load_online_then_from_the_cache_offline() {
    let server = support::start().await;
    let rows = server.store.tracks_page(10, 0).await.unwrap();
    let (rec, rec_uid) = (rows[0].recording, rows[0].recording_uid);
    let mut tx = server.store.write().await.unwrap();
    let v = Version::from_text("[00:01.00] Tell me\n[00:03.00] something", LyricsKind::Original, None).unwrap();
    tx.replace_fetched_lyrics(rec, LyricsSource::Lrclib, &[v]).await.unwrap();
    tx.commit().await.unwrap();

    let cache = tempfile::tempdir().unwrap();
    let online = LyricsStore::new(server.api(), cache.path().to_owned());
    let list = online.load(rec_uid).await.unwrap();
    assert_eq!(list.recording, rec_uid);
    assert_eq!(list.versions.len(), 1);
    assert_eq!(list.versions[0].source, LyricsSource::Lrclib);
    assert!(matches!(&list.versions[0].content, LyricsContent::Synced { lines } if lines.len() == 2));
    let (lyrics, offset) = best(&list).unwrap();
    assert_eq!(current_line(&lyrics, offset, Position(3_500)), Some(1));

    // The other song has none: an empty list, not an error.
    assert_eq!(online.load(rows[1].recording_uid).await.unwrap().versions, Vec::new());

    // The server gone: the cached answer; a song never fetched is the caller's error to retry.
    let gone = Api::new("http://127.0.0.1:9", server.key.clone()).unwrap();
    let offline = LyricsStore::new(gone, cache.path().to_owned());
    assert_eq!(offline.load(rec_uid).await.unwrap(), list);
    let never = chorus_domain::id::Uid::from_u128(42);
    assert!(matches!(offline.load(never).await, Err(LyricsError::Api(_))));
}
