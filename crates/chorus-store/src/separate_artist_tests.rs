use chorus_domain::audio::Codec;
use chorus_domain::entity::ReleaseGroup;
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_domain::time::DurationMs;

use super::*;
use crate::identify::tests::{count, identify};
use crate::merge::tests::dump;
use crate::merge::{Actor, Separate};
use crate::testutil::{add_file, artist, file, store};
use crate::{NewLocalFile, NewStream, Store};

fn song(album: &str, n: u32, title: &str) -> NewLocalFile {
    let mut f = file(&format!("{album}/{n}.flac"), title, n, Codec::Flac);
    f.tags.album = album.into();
    f.tags.artists = vec![artist("The Faroles")];
    f.tags.album_artists = f.tags.artists.clone();
    f
}

fn stream(album: Option<&str>, n: u32, title: &str) -> NewStream {
    NewStream {
        stream: StreamRef::parse(ProviderId::YtMusic, &format!("aaaaaaaaa{n:02}")).unwrap(),
        title: title.into(),
        artists: vec![artist("The Faroles")],
        album: album.map(Into::into),
        year: None,
        duration: Some(DurationMs(250_000)),
        place: crate::TrackPlace { disc: Some(1), number: Some(n) },
        explicit: false,
    }
}

/// Two bands called The Faroles, taken for one: Harbour is by the first, Marshland by the second.
async fn two_bands() -> (Store, tempfile::TempDir) {
    let (store, dir) = store().await;
    for (album, n, title) in
        [("Harbour", 1, "Lantern"), ("Harbour", 2, "Tide"), ("Marshland", 1, "Reeds"), ("Marshland", 2, "Heron")]
    {
        add_file(&store, &song(album, n, title)).await;
    }
    (store, dir)
}

async fn album(store: &Store, title: &str) -> Id<ReleaseGroup> {
    let id = sqlx::query_scalar(
        "SELECT r.release_group_id FROM release r JOIN release_alias n ON n.release_id = r.id WHERE n.text = ?",
    )
    .bind(title)
    .fetch_one(store.reader())
    .await
    .unwrap();
    Id::from_raw(id)
}

/// Who the song is by, on its album and by itself.
async fn by(store: &Store, title: &str) -> (i64, i64) {
    sqlx::query_as(
        "SELECT tp.artist_id, rp.artist_id FROM track t JOIN recording r ON r.id = t.recording_id
           JOIN artist_credit_part tp ON tp.credit_id = t.credit_id JOIN artist_credit_part rp ON rp.credit_id = r.credit_id
          WHERE t.title = ?",
    )
    .bind(title)
    .fetch_one(store.reader())
    .await
    .unwrap()
}

/// Marshland goes to a band of its own; the event, the first band and the second.
async fn part(store: &Store) -> (i64, i64, i64) {
    let first = count(store, "SELECT MIN(id) FROM artist").await;
    let what = Separate::Artist {
        from: Id::from_raw(first),
        albums: vec![album(store, "Marshland").await],
        about: " fen folk ".into(),
    };
    let mut tx = store.write().await.unwrap();
    let (event, second) = tx.separate(&what, &Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
    (event, first, second)
}

#[tokio::test]
async fn one_name_becomes_two_bands_and_stays_so() {
    let (store, _dir) = two_bands().await;
    let (_, first, second) = part(&store).await;
    let told: (String, Option<String>) = sqlx::query_as(
        "SELECT n.text, a.disambiguation FROM artist a JOIN artist_alias n ON n.artist_id = a.id WHERE a.id = ?",
    )
    .bind(second)
    .fetch_one(store.reader())
    .await
    .unwrap();
    assert_eq!(told, ("The Faroles".into(), Some("fen folk".into())));
    assert_eq!((by(&store, "Tide").await, by(&store, "Reeds").await), ((first, first), (second, second)));

    // The same files read again, and the rules that join what is there twice.
    for f in [song("Harbour", 2, "Tide"), song("Marshland", 1, "Reeds")] {
        add_file(&store, &f).await;
    }
    assert_eq!(identify(&store).await.artists_merged, 0);
    assert_eq!(count(&store, "SELECT COUNT(*) FROM artist").await, 2);
    assert_eq!(count(&store, "SELECT COUNT(*) FROM recording").await, 4);
    assert_eq!((by(&store, "Tide").await, by(&store, "Reeds").await), ((first, first), (second, second)));
}

#[tokio::test]
async fn what_comes_later_goes_to_the_band_of_its_album() {
    let (store, _dir) = two_bands().await;
    let (_, first, second) = part(&store).await;
    add_file(&store, &song("Marshland", 3, "Sedge")).await;
    add_file(&store, &song("Harbour", 3, "Mooring")).await;
    // Of the name alone nobody can tell: it is the first one's.
    add_file(&store, &song("Quay", 1, "Rope")).await;
    let mut tx = store.write().await.unwrap();
    tx.materialise_stream(&stream(Some("Marshland"), 4, "Curlew")).await.unwrap();
    tx.materialise_stream(&stream(Some("Harbour"), 5, "Buoy")).await.unwrap();
    tx.commit().await.unwrap();
    for (title, band) in [("Sedge", second), ("Curlew", second), ("Mooring", first), ("Buoy", first), ("Rope", first)] {
        assert_eq!(by(&store, title).await, (band, band), "{title}");
    }
}

#[tokio::test]
async fn a_song_on_albums_of_both_stays_with_the_first() {
    let (store, _dir) = two_bands().await;
    // One recording, on an album of each.
    let mut tx = store.write().await.unwrap();
    sqlx::query(
        "UPDATE track SET recording_id = (SELECT recording_id FROM track WHERE title = 'Lantern') WHERE title = 'Heron'",
    )
    .execute(tx.conn())
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let (_, first, second) = part(&store).await;
    assert_eq!(by(&store, "Heron").await, (second, first), "printed there by the second band");
}

#[tokio::test]
async fn an_undo_makes_them_one_again_unless_the_second_was_used() {
    let (store, _dir) = two_bands().await;
    // An undo settles the library, and that picks an album's default edition: picked here before.
    let mut tx = store.write().await.unwrap();
    sqlx::query("UPDATE release_group SET default_release_id = (SELECT r.id FROM release r WHERE r.release_group_id = release_group.id)")
        .execute(tx.conn())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let before = dump(&store).await;
    let (event, _, second) = part(&store).await;
    let mut tx = store.write().await.unwrap();
    tx.undo_event(event, &Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(dump(&store).await, before);
    assert_eq!(count(&store, &format!("SELECT COUNT(*) FROM artist WHERE id = {second}")).await, 0);

    let (event, ..) = part(&store).await;
    add_file(&store, &song("Marshland", 3, "Sedge")).await;
    let mut tx = store.write().await.unwrap();
    let refused = tx.undo_event(event, &Actor::Auto).await;
    assert!(matches!(refused, Err(StoreError::Refused(_))), "{refused:?}");
}

#[tokio::test]
async fn a_split_names_some_albums_of_the_artist_and_what_tells_it_apart() {
    let (store, _dir) = two_bands().await;
    let mut other = song("Elsewhere", 1, "Far");
    other.tags.artists = vec![artist("Someone")];
    other.tags.album_artists = other.tags.artists.clone();
    add_file(&store, &other).await;
    let first = Id::from_raw(count(&store, "SELECT MIN(id) FROM artist").await);
    let (harbour, marshland) = (album(&store, "Harbour").await, album(&store, "Marshland").await);
    let elsewhere = album(&store, "Elsewhere").await;
    for (albums, about) in [
        (vec![], "fen folk"),
        (vec![harbour, marshland], "fen folk"),
        (vec![elsewhere], "fen folk"),
        (vec![marshland], " "),
    ] {
        let mut tx = store.write().await.unwrap();
        let what = Separate::Artist { from: first, albums, about: about.into() };
        let refused = tx.separate(&what, &Actor::Auto).await;
        assert!(matches!(refused, Err(StoreError::Refused(_))), "{what:?}: {refused:?}");
    }
}
