//! Reading the library in lists.

use chorus_domain::time::{DurationMs, UnixMs};

#[test]
fn hydrated_rows_come_back_in_selection_order() {
    let rows = vec![(3, "c"), (1, "a"), (2, "b")];
    assert_eq!(in_order(&[2, 9, 3, 1, 2], rows), vec!["b", "c", "a", "b"]);
}

#[tokio::test]
async fn an_artist_without_a_portrait_has_the_cover_of_an_album() {
    let (store, _dir) = store().await;
    crate::testutil::add_file(&store, &file("Untrue/01.opus", "Archangel", 1, 128)).await;
    let artist = store.artists_page(1, 0).await.unwrap().remove(0);
    let album = store.albums(AlbumOrder::Newest, Editions::Every, 0, 1).await.unwrap().remove(0);
    assert_eq!((artist.image_mark.clone(), artist.cover), (None, Some(album.uid)));
    assert_eq!(store.artist(artist.id).await.unwrap(), Some(artist.clone()));
    let mut tx = store.write().await.unwrap();
    let portrait =
        crate::NewPicture { hash: [1; 32], mime: "image/jpeg", size: None, page: None, credit: None, licence: None };
    let of = crate::PictureOf::Artist(artist.id);
    tx.put_picture(of, chorus_domain::source::Source::Fanart, &portrait).await.unwrap();
    tx.commit().await.unwrap();
    let now = store.artist(artist.id).await.unwrap().unwrap();
    assert!(now.image_mark.is_some() && now.cover.is_none(), "their own picture");
}

/// Each order is its own query now (ids first, then hydration): every one must list every
/// album exactly once, and in its own order.
#[tokio::test]
async fn every_album_order_lists_every_album_once() {
    let (store, _dir) = store().await;
    let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    for (artist, album) in [("zola", "Alpha"), ("Abba", "zeta"), ("Mika", "Mid")] {
        let mut f = file(&format!("Sync/{artist}/{album}/01.opus"), "Song", 1, 128);
        f.tags.album = album.into();
        f.tags.artists = vec![TagArtist { name: artist.into(), join: String::new(), mbid: None }];
        f.tags.album_artists = f.tags.artists.clone();
        tx.upsert_local_file(&f, scan).await.unwrap();
    }
    tx.commit().await.unwrap();
    let names = |rows: Vec<AlbumRow>| rows.into_iter().map(|r| r.name).collect::<Vec<_>>();
    let by_name = names(store.albums(AlbumOrder::AlphabeticalByName, Editions::Every, 0, 10).await.unwrap());
    assert_eq!(by_name, ["Alpha", "Mid", "zeta"], "case-insensitive");
    let by_artist = names(store.albums(AlbumOrder::AlphabeticalByArtist, Editions::Every, 0, 10).await.unwrap());
    assert_eq!(by_artist, ["zeta", "Mid", "Alpha"], "Abba, Mika, zola");
    let newest = names(store.albums(AlbumOrder::Newest, Editions::Every, 0, 10).await.unwrap());
    assert_eq!(newest.len(), 3);
    let mut random = names(store.albums(AlbumOrder::Random, Editions::Every, 0, 10).await.unwrap());
    random.sort();
    assert_eq!(random, ["Alpha", "Mid", "zeta"]);
    assert_eq!(
        names(store.albums(AlbumOrder::AlphabeticalByName, Editions::Every, 1, 1).await.unwrap()),
        ["Mid"],
        "paging"
    );
}

/// Keyset pages walk every row once in id order even when rows before the cursor are
/// deleted between pages, where an offset walk skips one (the reason the native API's full
/// copies page by `after`, CLIENT-CORE.md §Snapshot).
#[tokio::test]
async fn keyset_pages_survive_deletes_between_pages() {
    let (store, _dir) = store().await;
    let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let mut files = Vec::new();
    for n in 1..=5 {
        let mut f = file(&format!("Sync/{n}.opus"), &format!("Song {n}"), n, 128);
        f.tags.album = format!("Album {n}");
        tx.upsert_local_file(&f, scan).await.unwrap();
        files.push(f);
    }
    tx.commit().await.unwrap();
    let ids = |rows: &[TrackRow]| rows.iter().map(|t| t.id.raw()).collect::<Vec<_>>();
    let all = ids(&store.tracks_after(0, 10).await.unwrap().items);
    assert_eq!(all.len(), 5);
    let first = store.tracks_after(0, 2).await.unwrap();
    assert_eq!((ids(&first.items), first.next), (all[..2].to_vec(), Some(all[1])));
    let offset_first = store.tracks_page(2, 0).await.unwrap();
    assert_eq!(ids(&offset_first), all[..2]);
    // The first file disappears between pages (a rescan without it).
    let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    for f in &files[1..] {
        tx.upsert_local_file(f, scan).await.unwrap();
    }
    tx.mark_missing(scan).await.unwrap();
    tx.settle_library().await.unwrap();
    tx.commit().await.unwrap();
    let offset_second = store.tracks_page(2, 2).await.unwrap();
    assert_eq!(ids(&offset_second), all[3..5], "an offset walk skips the third track");
    let mut walked = ids(&first.items);
    let mut after = first.next;
    while let Some(a) = after {
        let page = store.tracks_after(a, 2).await.unwrap();
        walked.extend(ids(&page.items));
        after = page.next;
    }
    assert_eq!(walked, all, "the keyset walk saw every track (the deleted one before it went)");
    // Albums and artists page the same way; the last page says so.
    let albums = store.albums_after(0, 3).await.unwrap();
    assert_eq!((albums.items.len(), albums.next.is_some()), (3, true));
    let rest = store.albums_after(albums.next.unwrap(), 3).await.unwrap();
    assert_eq!((rest.items.len(), rest.next), (1, None));
    let artists = store.artists_after(0, 500).await.unwrap();
    assert_eq!((artists.items.len(), artists.next), (2, None));
}

/// The search index over what the store holds (the store supplies the documents, chorus-search
/// ranks them), and the number of hits for a query (`None`: no words, so not a search).
async fn index(store: &Store) -> chorus_search::SearchIndex {
    let library = store.search_library().await.unwrap();
    chorus_search::SearchIndex::build(&library, chorus_search::Weights::default(), chorus_readings::romanise)
}
fn hits(idx: &chorus_search::Index, q: &str) -> Option<usize> {
    idx.search(q, 0, 10).map(|p| p.total)
}

#[tokio::test]
async fn accents_are_ignored_both_ways() {
    let (store, _dir) = store().await;
    let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    let mut f = file("Sync/x.opus", "Lágrima", 1, 128);
    f.tags.artists = vec![TagArtist { name: "Ángel Stanich".into(), join: String::new(), mbid: None }];
    f.tags.album_artists = f.tags.artists.clone();
    tx.upsert_local_file(&f, scan).await.unwrap();
    tx.commit().await.unwrap();
    let idx = index(&store).await;
    assert_eq!(hits(&idx.tracks, "lagrima angel"), Some(1));
    assert_eq!(hits(&idx.artists, "ángel"), Some(1));
    assert_eq!(hits(&idx.artists, "angel"), Some(1));
}

use super::*;
use crate::library::{EditionFacts, NewLocalFile, TagArtist, TagFacts};
use crate::testutil::store;
use crate::{AlbumOrder, Editions};
use chorus_domain::path::LibPath;

fn file(path: &str, title: &str, track: u32, bitrate: u32) -> NewLocalFile {
    let a = vec![
        TagArtist { name: "Metric".into(), join: " feat. ".into(), mbid: None },
        TagArtist { name: "Brie Larson".into(), join: String::new(), mbid: None },
    ];
    NewLocalFile {
        path: LibPath::existing(path).unwrap(),
        codec: Codec::Opus,
        size: 10,
        mtime: UnixMs(1),
        duration: Some(DurationMs(180_000)),
        bitrate_kbps: Some(bitrate),
        sample_rate: None,
        channels: None,
        has_lrc: false,
        raw_tags: None,
        tags: TagFacts {
            title: title.into(),
            artists: a.clone(),
            album: "Scott Pilgrim".into(),
            album_artists: a,
            disc: None,
            track: Some(track),
            edition: EditionFacts::dated(2010),
            recording_mbid: None,
            release_mbid: None,
            isrcs: Vec::new(),
            people: Vec::new(),
            genres: Vec::new(),
        },
        explicit: false,
    }
}

#[tokio::test]
async fn browse_album_tracks_search_and_best_source() {
    let (store, _dir) = store().await;
    let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    tx.upsert_local_file(&file("Sync/b.opus", "Black Sheep", 2, 128), scan).await.unwrap();
    tx.upsert_local_file(&file("Sync/a.opus", "Intro", 1, 128), scan).await.unwrap();
    tx.upsert_local_file(&file("Sync/b-hq.opus", "Black Sheep", 2, 256), scan).await.unwrap();
    tx.commit().await.unwrap();

    let albums = store.albums(AlbumOrder::AlphabeticalByName, Editions::Every, 0, 10).await.unwrap();
    assert_eq!(albums.len(), 1);
    let album = &albums[0];
    assert_eq!(album.artist, "Metric feat. Brie Larson"); // derived from ordered parts
    assert_eq!((album.song_count, album.duration_ms), (2, 360_000));

    let tracks = store.album_tracks(album.id).await.unwrap();
    let titles: Vec<_> = tracks.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["Intro", "Black Sheep"]); // track order, not insertion order
    assert_eq!(tracks[1].source, RowSource::File { path: "Sync/b-hq.opus".into(), size: 10, part: false, also: None }); // the better copy is the one listed

    let best = store.best_source(tracks[1].id, None, Network::Any).await.unwrap().unwrap();
    let PlaySource::File(best) = best else { panic!("a file") };
    assert_eq!(best.at.path().as_path(), std::path::Path::new("Sync/b-hq.opus"));

    let idx = index(&store).await;
    assert_eq!(hits(&idx.tracks, "sheep"), Some(1));
    assert_eq!(hits(&idx.tracks, "brie"), Some(2));
    assert_eq!(hits(&idx.tracks, "100%"), Some(0));
    // Words may come from different fields (artist + title), as prefixes, in any order.
    assert_eq!(hits(&idx.tracks, "sheep metr"), Some(1));
    // Query syntax is plain text: "and"/"not" are words that must match.
    assert_eq!(hits(&idx.tracks, "\"black\" AND NOT* ("), Some(0));
    assert_eq!(hits(&idx.tracks, "!!!"), None); // nothing searchable: callers list instead
    assert_eq!(hits(&idx.albums, "scott"), Some(1));
    assert_eq!(hits(&idx.albums, "larson"), Some(1)); // via the credited artist
    assert_eq!(hits(&idx.artists, "BRI"), Some(1));
    let page = idx.tracks.search("sheep", 0, 10).unwrap();
    assert_eq!(store.track_rows(&page.ids).await.unwrap()[0].title, "Black Sheep");
    assert_eq!(store.tracks_page(10, 0).await.unwrap().len(), 2);
    assert_eq!(store.artists_page(1, 1).await.unwrap()[0].name, "Metric", "paging by name");
    let artists = store.artists().await.unwrap();
    assert_eq!(artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Brie Larson", "Metric"]);
}

/// Vinyl numbers have no position: a side's tracks still come in its order, and are shown as
/// printed, also when only a later read of the file has the number.
#[tokio::test]
async fn vinyl_tracks_come_in_the_order_of_their_sides() {
    let (store, _dir) = store().await;
    let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    for (title, number) in [("Zebra", None), ("Yak", Some("A2")), ("Ant", Some("B1")), ("Bee", Some("A10"))] {
        let mut f = file(&format!("Sync/{title}.opus"), title, 1, 128);
        f.tags.track = None;
        f.tags.edition.number = number.map(str::to_owned);
        tx.upsert_local_file(&f, scan).await.unwrap();
    }
    let mut again = file("Sync/Zebra.opus", "Zebra", 1, 128);
    again.tags.track = None;
    again.tags.edition.number = Some("A1".into());
    tx.upsert_local_file(&again, scan).await.unwrap();
    tx.commit().await.unwrap();
    let album = store.albums(AlbumOrder::AlphabeticalByName, Editions::Every, 0, 10).await.unwrap()[0].id;
    let titles: Vec<_> = store.album_tracks(album).await.unwrap().into_iter().map(|t| t.title).collect();
    assert_eq!(titles, ["Zebra", "Yak", "Bee", "Ant"]);
    let discs = store.edition_media(album, chorus_domain::catalog::HiddenRows::Exclude).await.unwrap();
    let numbers: Vec<_> = discs.iter().flat_map(|m| &m.tracks).map(|t| t.number.as_deref()).collect();
    assert_eq!(numbers, [Some("A1"), Some("A2"), Some("A10"), Some("B1")]);
}

#[tokio::test]
async fn a_file_says_who_streams_the_song_too() {
    let (store, _dir) = store().await;
    let (song, track) = crate::testutil::add_file(&store, &file("Untrue/01.opus", "Archangel", 1, 128)).await;
    let told = async || {
        let row = store.track_rows(&[track.raw()]).await.unwrap().remove(0);
        let RowSource::File { also, .. } = row.source else { panic!("its file plays") };
        let hidden = chorus_domain::catalog::HiddenRows::Exclude;
        let printed = store.edition_media(row.album_id, hidden).await.unwrap().remove(0).tracks.remove(0);
        assert_eq!(printed.streamed, None);
        (also, printed.also_streams)
    };
    assert_eq!(told().await, (None, None));
    let mut tx = store.write().await.unwrap();
    sqlx::query(
        "INSERT INTO copy (uuid, recording_id, kind, provider, provider_ref, provenance, codec, added_at)
         VALUES ('00000000-0000-4000-8000-000000000001', ?, 'remote', 'ytmusic', '4IJI6soiQhI', 'stream', 'opus', 0)",
    )
    .bind(song.raw())
    .execute(tx.conn())
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(told().await, (Some(ProviderId::YtMusic), Some(ProviderId::YtMusic)));
}

/// What takes a second connection while it holds one stands still, and everybody else with it, once the rest are taken.
#[tokio::test]
async fn one_free_connection_is_enough_to_find_what_plays() {
    let (store, _dir) = store().await;
    let (recording, track) = crate::testutil::add_file(&store, &file("Sync/a.opus", "Intro", 1, 128)).await;
    let uuid: String = sqlx::query_scalar("SELECT uuid FROM recording WHERE id = ?")
        .bind(recording.raw())
        .fetch_one(store.reader())
        .await
        .unwrap();
    let mut taken = Vec::new();
    for _ in 1..crate::StoreOptions::default().readers {
        taken.push(store.reader().acquire().await.unwrap());
    }
    let soon = std::time::Duration::from_secs(5);
    let plays = tokio::time::timeout(soon, store.best_source(track, None, Network::Any)).await;
    assert!(plays.expect("it waits for a second connection").unwrap().is_some());
    let side = store.review_side(chorus_domain::curation::LibraryEntity::Recording, &uuid);
    let side = tokio::time::timeout(soon, side).await;
    assert!(side.expect("it waits for a second connection").unwrap().is_some());
}
