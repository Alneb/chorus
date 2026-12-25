use chorus_domain::audio::Codec;
use chorus_domain::copy_rule::Network;
use chorus_domain::like::Feeling;

use super::*;
use crate::testutil::{add_file, artist, file, store};
use crate::{PlaySource, RowSource};

fn hit(id: &str, who: &str, title: &str, ms: u64) -> NewStream {
    NewStream {
        stream: StreamRef::parse(ProviderId::YtMusic, id).unwrap(),
        title: title.into(),
        artists: vec![artist(who)],
        album: Some("Untrue".into()),
        year: Some(2007),
        duration: Some(DurationMs(ms)),
        place: TrackPlace::default(),
        explicit: false,
    }
}

async fn take(store: &Store, s: &NewStream) -> Materialised {
    let mut tx = store.write().await.unwrap();
    let m = tx.materialise_stream(s).await.unwrap();
    tx.commit().await.unwrap();
    m
}

#[tokio::test]
async fn a_stream_named_wrongly_moves_under_its_right_name_with_everything_done_to_it() {
    let (store, _dir) = store().await;
    let single =
        |who: &str, title: &str| NewStream { album: None, year: None, ..hit("4IJI6soiQhI", who, title, 201_000) };
    let wrong = take(&store, &single("Touch Off", "UVERworld")).await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("u").unwrap(), true).await.unwrap();
    let key = crate::LikeKey { recording: Some(wrong.recording), text: None, recording_mbid: None };
    tx.set_like(user, &key, Some(Feeling::Love)).await.unwrap();
    let right = tx.replace_stream(&single("UVERworld", "Touch Off")).await.unwrap().unwrap();
    tx.settle_library().await.unwrap();
    assert_eq!(tx.replace_stream(&single("UVERworld", "Touch Off")).await.unwrap(), None, "already there");
    tx.commit().await.unwrap();
    let now = take(&store, &single("UVERworld", "Touch Off")).await;
    assert_eq!((now.recording, now.copy, now.placed), (right, wrong.copy, Placed::Known));
    let track = store.track(now.track).await.unwrap().unwrap();
    assert_eq!(
        (track.title.as_str(), track.artist.as_str(), track.album.as_str()),
        ("Touch Off", "UVERworld", "Touch Off")
    );
    assert!(store.track(wrong.track).await.unwrap().is_none_or(|t| t.recording == right));
    let kept = store.streams_to_keep().await.unwrap();
    assert_eq!(kept.len(), 1, "still loved");
}

/// A credit rule reads what a service names as it reads a file's tags.
#[tokio::test]
async fn a_streams_artists_are_read_by_the_credit_rules() {
    let (store, _dir) = store().await;
    let part = |name: &str, join: &str| chorus_domain::split::NamePart { name: name.into(), join: join.into() };
    let rule = crate::Edit::CreditRule {
        text: "Ana Ríos & Leo".into(),
        parts: vec![part("Ana Ríos", " & "), part("Leo", "")],
    };
    let mut tx = store.write().await.unwrap();
    tx.edit(&rule, &Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
    take(&store, &hit("aIOBLlehkpA", "Ana Ríos & Leo", "Marea", 204_000)).await;
    let names: Vec<String> =
        sqlx::query_scalar("SELECT text FROM artist_alias ORDER BY text").fetch_all(store.reader()).await.unwrap();
    assert_eq!(names, ["Ana Ríos", "Leo"]);
}

#[tokio::test]
async fn a_song_filed_alone_goes_onto_the_album_that_lists_it() {
    let (store, _dir) = store().await;
    let alone = take(&store, &NewStream { album: None, ..hit("4IJI6soiQhI", "Burial", "Archangel", 201_000) }).await;
    let listed = NewStream {
        place: TrackPlace { disc: None, number: Some(2) },
        ..hit("4IJI6soiQhI", "Burial", "Archangel", 201_000)
    };
    let now = take(&store, &listed).await;
    assert_eq!((now.recording, now.copy), (alone.recording, alone.copy));
    let row = store.track(now.track).await.unwrap().unwrap();
    assert_eq!((row.album.as_str(), row.number), ("Untrue", Some(2)));
    assert_eq!(take(&store, &listed).await.track, now.track, "once");
    // The single's own stream is the single's; the song is one, and usually the album's.
    let single = NewStream {
        stream: StreamRef::parse(ProviderId::YtMusic, "S6xFAJoDCns").unwrap(),
        album: Some("Archangel".into()),
        place: TrackPlace { disc: None, number: Some(1) },
        ..hit("4IJI6soiQhI", "Burial", "Archangel", 201_000)
    };
    let single = take(&store, &single).await;
    assert_eq!(single.recording, now.recording);
    assert_eq!(store.track(single.track).await.unwrap().unwrap().album, "Archangel");
    let usual = store.playable_tracks(&[now.recording]).await.unwrap().remove(&now.recording).unwrap();
    assert_eq!(usual.album, "Untrue");
    // Heard alone again, it stays on its album.
    let again = take(&store, &NewStream { album: None, ..hit("4IJI6soiQhI", "Burial", "Archangel", 201_000) }).await;
    assert_eq!(again.track, now.track);
}

#[tokio::test]
async fn an_upload_called_like_an_owned_album_leaves_it() {
    let (store, _dir) = store().await;
    add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
    assert_eq!(store.strays().await.unwrap(), []);
    // As it was filed before: on the album of its name.
    let upload = NewStream {
        stream: StreamRef::parse(ProviderId::SoundCloud, "132761225").unwrap(),
        ..hit("4IJI6soiQhI", "Burial", "Untrue", 169_000)
    };
    let was = take(&store, &upload).await;
    let stray = store.strays().await.unwrap().remove(0);
    let mut tx = store.write().await.unwrap();
    assert!(tx.replace_stream(&stray).await.unwrap().is_some());
    tx.settle_library().await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(store.strays().await.unwrap(), []);
    let now = take(&store, &upload).await;
    assert_eq!(now.copy, was.copy);
    let album = store.tracks_page(10, 0).await.unwrap().remove(0).album_id;
    assert_eq!(store.album_tracks(album).await.unwrap().len(), 1, "the album has its own song only");
}

async fn shown(store: &Store) -> (u64, u64) {
    let c = store.counts().await.unwrap();
    (c.recordings, c.artists)
}

#[tokio::test]
async fn a_stream_of_an_owned_song_is_another_copy_and_the_file_still_plays() {
    let (store, _dir) = store().await;
    let (rec, track) = add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
    let s = hit("4IJI6soiQhI", "burial", "Archangel", 201_000);
    let m = take(&store, &s).await;
    assert_eq!((m.recording, m.track, m.placed), (rec, track, Placed::Attached));
    assert_eq!(take(&store, &s).await, Materialised { placed: Placed::Known, ..m }, "idempotent");
    assert_eq!(store.recording_of_stream(&s.stream).await.unwrap(), Some(rec));
    let best = store.best_source(track, None, Network::Any).await.unwrap().unwrap();
    assert!(matches!(best, PlaySource::File(_)), "Opus streams never beat an owned file by themselves");
    let PlaySource::Stream(got) = store.copy_source(m.copy).await.unwrap().unwrap() else { panic!("a stream") };
    assert_eq!(got.stream, s.stream);
    let copies = store.recording_copies(rec, chorus_domain::catalog::HiddenRows::Exclude, None).await.unwrap();
    assert!(copies.iter().all(|c| c.streamable) && copies.len() == 2);
}

#[tokio::test]
async fn a_stream_without_an_album_never_joins_the_album_named_like_it() {
    let (store, _dir) = store().await;
    let (_, track) = add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
    let owned = store.track(track).await.unwrap().unwrap().album_id;
    let upload = NewStream { album: None, ..hit("4IJI6soiQhI", "Burial", "Untrue", 169_000) };
    let m = take(&store, &upload).await;
    assert_ne!(store.track(m.track).await.unwrap().unwrap().album_id, owned);
    assert_eq!(store.album_tracks(owned).await.unwrap().len(), 1);
    // The album's own song of that name, from a row that says so, does.
    let named = take(&store, &hit("tIOBLlehkpA", "Burial", "Untrue", 376_000)).await;
    assert_eq!(store.track(named.track).await.unwrap().unwrap().album_id, owned);
}

#[tokio::test]
async fn a_streamed_albums_songs_stand_in_its_order_even_one_heard_before() {
    let (store, _dir) = store().await;
    let place = |number| TrackPlace { disc: Some(1), number: Some(number) };
    let (archangel, raver) = (hit("4IJI6soiQhI", "Burial", "Archangel", 1), hit("tIOBLlehkpA", "Burial", "Raver", 2));
    let m = take(&store, &archangel).await;
    take(&store, &NewStream { place: place(1), ..raver }).await;
    take(&store, &NewStream { place: place(2), ..archangel }).await;
    let album = store.track(m.track).await.unwrap().unwrap().album_id;
    let rows = store.album_tracks(album).await.unwrap();
    let rows: Vec<_> = rows.iter().map(|t| (t.title.as_str(), t.number)).collect();
    assert_eq!(rows, [("Raver", Some(1)), ("Archangel", Some(2))]);
}

#[tokio::test]
async fn a_stream_stays_out_of_the_lists_whoever_loves_it() {
    let (store, _dir) = store().await;
    add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let before = shown(&store).await;
    let m = take(&store, &hit("4IJI6soiQhI", "Four Tet", "Moth", 300_000)).await;
    assert_eq!(m.placed, Placed::New);
    assert_eq!(shown(&store).await, before, "played once: not in the library");
    let row = store.track(m.track).await.unwrap().expect("a queue can still show and play it");
    assert_eq!((row.title.as_str(), row.source), ("Moth", RowSource::Stream(ProviderId::YtMusic)));
    assert_eq!(row.artist, "Four Tet");
    // In every other way a song like the rest: its pages open, and the sources are asked.
    let album = store.album(row.album_id).await.unwrap().expect("its album's page");
    assert_eq!((album.song_count, store.album_tracks(row.album_id).await.unwrap().len()), (1, 1));
    let page = store.recording_detail(m.recording, chorus_domain::catalog::HiddenRows::Exclude).await.unwrap();
    assert!(!page.expect("its own page").owned);
    let words = chorus_domain::lyrics::LyricsSource::Lrclib;
    assert!(store.lyrics_candidates(words, chorus_domain::time::UnixMs(0), 10).await.unwrap().contains(&m.recording));

    // Loved, it is among the loved songs (owner, 2026-12-13), and still in no library list.
    let mut tx = store.write().await.unwrap();
    let key = crate::LikeKey { recording: Some(m.recording), text: None, recording_mbid: None };
    tx.set_like(user, &key, Some(Feeling::Love)).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(shown(&store).await, before);
    assert_eq!(store.tracks_page(10, 0).await.unwrap().len(), 1);
    assert_eq!(store.artists().await.unwrap().len(), 1);

    // Its file arrives: now it is the library's.
    let mut f = file("a/moth.flac", "Moth", 1, Codec::Flac);
    f.tags.artists = vec![crate::testutil::artist("Four Tet")];
    f.tags.album_artists = f.tags.artists.clone();
    add_file(&store, &f).await;
    assert_eq!(shown(&store).await, (before.0 + 1, before.1 + 1));
}

#[tokio::test]
async fn a_doubtful_match_is_its_own_song_with_a_question() {
    let (store, _dir) = store().await;
    let (rec, _) = add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
    let elsewhere = NewStream { album: Some("Tunes".into()), ..hit("4IJI6soiQhI", "Burial", "Archangel", 204_000) };
    let m = take(&store, &elsewhere).await;
    assert!(m.placed == Placed::New && m.recording != rec);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM review_item WHERE kind = 'merge_recordings'")
        .fetch_one(store.reader())
        .await
        .unwrap();
    assert_eq!(n, 1);
    let same = take(&store, &hit("bIOBLlehkpA", "Burial", "Archangel", 204_000)).await;
    assert_eq!((same.placed, same.recording), (Placed::Attached, rec), "named as its album's, it is that song");
    // Another version is another song, and nobody is asked.
    let live = take(&store, &hit("tIOBLlehkpA", "Burial", "Archangel (Live)", 200_000)).await;
    assert!(live.placed == Placed::New && live.recording != m.recording);
}

/// Two uploads that name no album were one song by their name alone, a three-minute song and its live
/// version of eight.
#[tokio::test]
async fn uploads_of_one_name_and_another_length_are_two_songs() {
    let (store, _dir) = store().await;
    let upload = |id: &str, ms: u64| NewStream { album: None, year: None, ..hit(id, "Los Faroles", "Marea", ms) };
    let short = take(&store, &upload("4IJI6soiQhI", 201_000)).await;
    let long = take(&store, &upload("aIOBLlehkpA", 480_000)).await;
    assert_ne!((short.recording, short.track), (long.recording, long.track));
    assert_eq!(long.placed, Placed::New);
    // A third goes to the one of its length, and one of no known length to the one there is.
    assert_eq!(take(&store, &upload("bIOBLlehkpA", 481_000)).await.recording, long.recording);
    let unknown = NewStream { duration: None, ..upload("cIOBLlehkpA", 0) };
    assert!([short.recording, long.recording].contains(&take(&store, &unknown).await.recording));
    // Read again under its own name, each stays.
    let mut tx = store.write().await.unwrap();
    assert_eq!(tx.replace_stream(&upload("4IJI6soiQhI", 201_000)).await.unwrap(), None);
    assert_eq!(tx.replace_stream(&upload("aIOBLlehkpA", 480_000)).await.unwrap(), None);
    tx.commit().await.unwrap();
}

/// YouTube Music names one song in English and in Japanese. The one kept first stays, and so does its artist.
#[tokio::test]
async fn a_stream_found_by_its_names_in_another_language_is_the_same_song() {
    let (store, _dir) = store().await;
    let on = |album: &str, s: NewStream| NewStream { album: Some(album.into()), ..s };
    let english = on("Bakebake", hit("3coZho08LJ4", "kensuke ushio", "夜明け前 - before the dawn", 119_000));
    let kept = take(&store, &english).await;
    let own = on("ばけばけ", hit("3coZho08LJ4", "牛尾憲輔", "夜明け前", 119_000));
    let again = take(&store, &own).await;
    assert_eq!((again.recording, again.track, again.placed), (kept.recording, kept.track, Placed::Known));
    // Another song of the album, as the search gives it: its own title, the names the artist and album have here.
    take(&store, &on("Bakebake", hit("Auk6Q8zcNwo", "kensuke ushio", "もう一つの歌", 200_000))).await;
    for (table, there) in [("artist", 1), ("release", 1), ("recording", 2)] {
        let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(count, there, "{table}");
    }
}

/// The mark comes with the stream, also to one that was here before it was told, and is never taken back.
#[tokio::test]
async fn a_streams_explicit_mark_is_kept() {
    let (store, _dir) = store().await;
    let plain = hit("4IJI6soiQhI", "Burial", "Archangel", 201_000);
    let m = take(&store, &plain).await;
    let marked = async || store.track(m.track).await.unwrap().unwrap().explicit;
    assert!(!marked().await);
    take(&store, &NewStream { explicit: true, ..plain.clone() }).await;
    assert!(marked().await);
    take(&store, &plain).await;
    assert!(marked().await);
    let of = store.track(m.track).await.unwrap().unwrap().recording;
    let copies = store.recording_copies(of, chorus_domain::catalog::HiddenRows::Exclude, None).await.unwrap();
    assert_eq!(copies.iter().map(|c| c.explicit).collect::<Vec<_>>(), [true]);
}
