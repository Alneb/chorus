use chorus_domain::audio::Codec;
use chorus_domain::id::UserId;
use chorus_domain::link::{Link, LinkMethod};
use chorus_domain::listen::{ImportSource, ListenOrigin, ListenText, NewListen};
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_domain::time::{DurationMs, UnixMs};

use super::*;
use crate::identify::tests::count;
use crate::testutil::{add_file, artist, file, store};
use crate::{Materialised, NewStream, TrackPlace};

struct World {
    store: Store,
    user: UserId,
    _dir: tempfile::TempDir,
}

async fn world() -> World {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("u").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    World { store, user, _dir: dir }
}

/// A stream whose provider names no album.
fn lone(id: &str, who: &str, title: &str) -> NewStream {
    NewStream {
        stream: StreamRef::parse(ProviderId::YouTube, id).unwrap(),
        title: title.into(),
        artists: vec![artist(who)],
        album: None,
        year: None,
        duration: Some(DurationMs(201_000)),
        place: TrackPlace::default(),
        explicit: false,
    }
}

impl World {
    async fn take(&self, s: &NewStream) -> Materialised {
        let mut tx = self.store.write().await.unwrap();
        let m = tx.materialise_stream(s).await.unwrap();
        tx.commit().await.unwrap();
        m
    }

    /// `times` listens of a text that `how` linked to the song.
    async fn hear(&self, m: Materialised, text: ListenText, times: i64, how: LinkMethod) {
        let mut tx = self.store.write().await.unwrap();
        let first: i64 =
            sqlx::query_scalar("SELECT ifnull(MAX(listened_at), 0) FROM listen").fetch_one(tx.conn()).await.unwrap();
        let link = Link::new(m.recording, how, "a test").unwrap();
        for n in 1..=times {
            let origin = ListenOrigin::Imported { source: ImportSource::ListenBrainz };
            let at = UnixMs(first + n * 3_600_000);
            let l = NewListen { user: self.user, at, text: text.clone(), origin, recording: None };
            tx.insert_listen(&l, None, Some(&link)).await.unwrap();
        }
        tx.commit().await.unwrap();
    }

    /// Burial's Archangel, heard from this album.
    async fn hear_on(&self, m: Materialised, album: &str, times: i64) {
        let text = ListenText::new("Burial", "Archangel", Some(album)).unwrap();
        self.hear(m, text, times, LinkMethod::Provider).await;
    }

    /// A playlist's entry of Burial's Archangel that names this album.
    async fn list_on(&self, m: Materialised, album: &str) {
        self.list(m, "Archangel", album).await;
    }

    async fn list(&self, m: Materialised, title: &str, album: &str) {
        let mut tx = self.store.write().await.unwrap();
        let playlist: i64 = sqlx::query_scalar(
            "INSERT INTO playlist (uuid, owner_id, name, created_at, updated_at) VALUES (?, ?, 'p', 1, 1) RETURNING id",
        )
        .bind(crate::library::public_id())
        .bind(self.user.raw())
        .fetch_one(tx.conn())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO playlist_entry (uuid, playlist_id, sort_key, recording_id, hints, resolution, added_at)
             VALUES (?, ?, 'a', ?, ?, 'resolved', 1)",
        )
        .bind(crate::library::public_id())
        .bind(playlist)
        .bind(m.recording.raw())
        .bind(json!({"title": title, "artist": "Burial", "album": album}).to_string())
        .execute(tx.conn())
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }

    async fn place(&self) -> usize {
        self.store.place_heard_albums().await.unwrap()
    }

    async fn album(&self, m: Materialised) -> String {
        self.store.track(m.track).await.unwrap().unwrap().album
    }
}

const ID: &str = "4IJI6soiQhI";

/// Archangel as a lone stream, in a library that has another song of Untrue.
async fn untrue() -> (World, Materialised) {
    let w = world().await;
    add_file(&w.store, &file("a/2.mp3", "Near Dark", 2, Codec::Mp3)).await;
    let m = w.take(&lone(ID, "Burial", "Archangel")).await;
    (w, m)
}

#[tokio::test]
async fn a_lone_stream_goes_onto_the_album_its_listens_name() {
    let (w, m) = untrue().await;
    assert_eq!(w.album(m).await, "Archangel");
    assert_eq!(w.place().await, 0, "nobody said");
    w.hear_on(m, "Untrue (Remastered)", 2).await;
    assert_eq!(w.place().await, 1);
    assert_eq!(w.album(m).await, "Untrue", "the album that is here, and no second one");
    assert_eq!(count(&w.store, "SELECT COUNT(*) FROM release WHERE hidden = 0").await, 1);
    assert_eq!(w.place().await, 0, "once");
    // Heard alone again, it stays.
    assert_eq!(w.take(&lone(ID, "Burial", "Archangel")).await.track, m.track);
    assert_eq!(w.album(m).await, "Untrue");
}

#[tokio::test]
async fn songs_said_to_be_on_one_new_album_share_it() {
    let w = world().await;
    let one = w.take(&lone(ID, "Burial", "Archangel")).await;
    let two = w.take(&lone("S6xFAJoDCns", "Burial", "Near Dark")).await;
    w.hear_on(one, "Untrue", 2).await;
    let text = ListenText::new("Burial", "Near Dark", Some("UNTRUE")).unwrap();
    w.hear(two, text, 3, LinkMethod::Mbid).await;
    assert_eq!(w.place().await, 2);
    let album = async |m: Materialised| w.store.track(m.track).await.unwrap().unwrap().album_id;
    assert_eq!(album(one).await, album(two).await);
    assert_eq!(count(&w.store, "SELECT COUNT(*) FROM release WHERE hidden = 0").await, 1);
}

#[tokio::test]
async fn only_sure_listens_of_the_song_count() {
    let (w, m) = untrue().await;
    let named = |artist: &str, title: &str| ListenText::new(artist, title, Some("Untrue")).unwrap();
    // Linked by its text alone, or by a score.
    w.hear(m, named("Burial", "Archangel"), 5, LinkMethod::LibraryText).await;
    // Another take, and somebody else's.
    w.hear(m, named("Burial", "Archangel (Live)"), 5, LinkMethod::Provider).await;
    w.hear(m, named("Boy Kill Boy", "Archangel"), 5, LinkMethod::Provider).await;
    assert_eq!(w.place().await, 0);
}

#[tokio::test]
async fn most_listens_must_agree_and_one_is_not_enough() {
    let (w, m) = untrue().await;
    w.hear_on(m, "Untrue", 1).await;
    assert_eq!(w.place().await, 0, "one");
    w.hear_on(m, "Street Halo", 1).await;
    w.hear_on(m, "Kindred", 1).await;
    w.hear_on(m, "Untrue", 1).await;
    assert_eq!(w.place().await, 0, "half of them, though more than for any other");
    w.hear_on(m, "Untrue", 1).await;
    assert_eq!(w.place().await, 1);
}

#[tokio::test]
async fn a_playlists_entry_stands_for_a_listen() {
    let (w, m) = untrue().await;
    w.hear_on(m, "Untrue", 1).await;
    w.list_on(m, "Untrue").await;
    assert_eq!(w.place().await, 1);
    let (w, m) = untrue().await;
    w.list_on(m, "Untrue").await;
    assert_eq!(w.place().await, 1, "without a listen the list says it alone");
    let (w, m) = untrue().await;
    w.list_on(m, "Untrue").await;
    w.list_on(m, "Kindred").await;
    assert_eq!(w.place().await, 0, "two lists that differ");
}

#[tokio::test]
async fn a_new_album_needs_two_witnesses() {
    let w = world().await;
    let one = w.take(&lone(ID, "Burial", "Archangel")).await;
    w.list_on(one, "Untrue").await;
    assert_eq!(w.place().await, 0, "one entry makes no album");
    let two = w.take(&lone("S6xFAJoDCns", "Burial", "Near Dark")).await;
    w.list(two, "Near Dark", "Untrue").await;
    assert_eq!(w.place().await, 2, "one entry for each of two songs");
    assert_eq!((w.album(one).await, w.album(two).await), ("Untrue".into(), "Untrue".into()));

    let w = world().await;
    let m = w.take(&lone(ID, "Burial", "Archangel")).await;
    w.list_on(m, "Untrue").await;
    w.list_on(m, "Untrue").await;
    assert_eq!(w.place().await, 1, "two entries for one song");
}

#[tokio::test]
async fn a_collection_a_concert_and_a_single_are_not_its_album() {
    for album in ["The Best of Burial", "Untrue (Live)", "Archangel", "Archangel - Single", "Untrue - Single"] {
        let (w, m) = untrue().await;
        w.hear_on(m, album, 4).await;
        assert_eq!(w.place().await, 0, "{album}");
    }
    let (w, m) = untrue().await;
    let mut tx = w.store.write().await.unwrap();
    sqlx::query("UPDATE release_group SET secondary_types = '[\"compilation\"]'").execute(tx.conn()).await.unwrap();
    tx.commit().await.unwrap();
    w.hear_on(m, "Untrue", 4).await;
    assert_eq!(w.place().await, 0, "a source says it is one");
}

#[tokio::test]
async fn it_never_goes_onto_another_artists_album() {
    let (w, _) = untrue().await;
    let other = w.take(&lone("S6xFAJoDCns", "Los Faroles", "Marea")).await;
    let on = |album| ListenText::new("Los Faroles", "Marea", Some(album)).unwrap();
    w.hear(other, on("Untrue"), 4, LinkMethod::Provider).await;
    assert_eq!(w.place().await, 0, "an album here");
    let w = world().await;
    let one = w.take(&lone(ID, "Burial", "Archangel")).await;
    let other = w.take(&lone("S6xFAJoDCns", "Los Faroles", "Marea")).await;
    w.hear_on(one, "Night Drive", 4).await;
    w.hear(other, on("Night Drive"), 4, LinkMethod::Provider).await;
    assert_eq!(w.place().await, 0, "a name two artists' songs are said to be on");
}

#[tokio::test]
async fn an_album_that_has_the_song_or_whose_list_lacks_it_is_left() {
    let (w, m) = untrue().await;
    w.hear_on(m, "Untrue", 2).await;
    let release = Id::<Release>::from_raw(count(&w.store, "SELECT id FROM release WHERE owned = 1").await);
    let list = async |songs: &[(&str, u64)]| {
        let songs: Vec<ListedSong> = (1..)
            .zip(songs)
            .map(|(n, (title, ms))| ListedSong {
                number: Some(n),
                title: (*title).into(),
                ms: Some(*ms),
                ..ListedSong::default()
            })
            .collect();
        let mut tx = w.store.write().await.unwrap();
        tx.put_album_list(release, Some(("musicbrainz", "x", &songs))).await.unwrap();
        tx.commit().await.unwrap();
    };
    list(&[("Loner", 200_000), ("Near Dark", 200_000)]).await;
    assert_eq!(w.place().await, 0, "the list lacks it");
    list(&[("Archangel", 320_000), ("Near Dark", 200_000)]).await;
    assert_eq!(w.place().await, 0, "another cut");
    list(&[("Archangel", 202_000), ("Near Dark", 200_000)]).await;
    assert_eq!(w.place().await, 1);

    let (w, m) = untrue().await;
    let mut long = file("a/1.mp3", "Archangel", 1, Codec::Mp3);
    long.duration = Some(DurationMs(420_000));
    add_file(&w.store, &long).await;
    w.hear_on(m, "Untrue", 2).await;
    assert_eq!(w.place().await, 0, "it has a recording of it");
}

#[tokio::test]
async fn what_somebody_took_back_or_moved_stays() {
    let (w, m) = untrue().await;
    w.hear_on(m, "Untrue", 2).await;
    assert_eq!(w.place().await, 1);
    let event = count(&w.store, "SELECT MAX(id) FROM event WHERE kind = 'set_override'").await;
    let mut tx = w.store.write().await.unwrap();
    tx.undo_event(event, &Actor::User(w.user)).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(w.album(m).await, "Archangel");
    assert_eq!(w.place().await, 0, "not done again");

    // Or moved by hand to an album of their choice.
    let (w, m) = untrue().await;
    let kindred = NewStream { album: Some("Kindred".into()), ..lone("S6xFAJoDCns", "Burial", "Loner") };
    let kindred = w.take(&kindred).await;
    w.hear_on(m, "Untrue", 2).await;
    assert_eq!(w.place().await, 1);
    let release = w.store.track(kindred.track).await.unwrap().unwrap().album_id;
    let mut tx = w.store.write().await.unwrap();
    let edit = crate::Edit::MoveTrack { track: m.track, release, disc: 1, position: None };
    tx.edit(&edit, &Actor::User(w.user)).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(w.place().await, 0);
    let named = NewStream { album: Some("Street Halo".into()), ..lone(ID, "Burial", "Archangel") };
    let now = w.take(&named).await;
    assert_eq!(w.album(now).await, "Kindred", "a provider doesn't take it from there either");
}

#[tokio::test]
async fn a_provider_that_names_the_album_later_is_believed() {
    let (w, m) = untrue().await;
    w.hear_on(m, "Untrue", 2).await;
    assert_eq!(w.place().await, 1);
    let named = NewStream { album: Some("Street Halo".into()), ..lone(ID, "Burial", "Archangel") };
    let now = w.take(&named).await;
    assert_eq!((now.recording, w.album(now).await.as_str()), (m.recording, "Street Halo"));
    assert_eq!(w.place().await, 0, "and it stays there");
}
