//! Which of people's words become genres, for what, how much they count, and when they go.

use chorus_domain::audio::Codec;
use chorus_domain::entity::Track;

use super::*;
use crate::merge::{Actor, Edit, GenresFor};
use crate::testutil::{add_file, file, store};

const LASTFM: Source = Source::LastFm;
const BANDCAMP: Source = Source::Bandcamp;
const LATER: UnixMs = UnixMs(i64::MAX / 2);

async fn song(store: &Store, n: u32, genres: &[&str]) -> (Id<Recording>, Id<Track>) {
    let mut f = file(&format!("Sync/U/{n}.opus"), &format!("Song {n}"), n, Codec::Opus);
    f.tags.genres = genres.iter().map(|g| (*g).to_owned()).collect();
    add_file(store, &f).await
}

/// Another artist's song, which MusicBrainz gives these genres: the genres this library knows.
async fn known_genres(store: &Store, names: &[&str]) {
    let mut f = file("Sync/Known/1.opus", "Known", 1, Codec::Opus);
    f.tags.album = "Known".into();
    f.tags.artists = vec![crate::testutil::artist("Somebody Else")];
    f.tags.album_artists.clone_from(&f.tags.artists);
    let (song, _) = add_file(store, &f).await;
    let mut tx = store.write().await.unwrap();
    let record = RecordRef::new(Source::MusicBrainz, RecordKind::Recording, "known").unwrap();
    let row = tx.put_payload(&record, "{}").await.unwrap();
    let field = FieldId::Recording(RecordingField::Genre);
    let claim = |name: &&str| NewClaim {
        field,
        entity: song.raw(),
        value: (*name).to_owned(),
        source: Source::MusicBrainz,
        share: Share::FULL,
    };
    tx.put_claims(Origin::Record(row), &names.iter().map(claim).collect::<Vec<_>>()).await.unwrap();
    tx.commit().await.unwrap();
}

async fn say(store: &Store, source: Source, about: WordsAbout, words: &[(&str, u32)]) -> usize {
    let words: Vec<(String, u32)> = words.iter().map(|(w, n)| ((*w).to_owned(), *n)).collect();
    let mut tx = store.write().await.unwrap();
    let kept = tx.put_words(source, about, &words).await.unwrap();
    tx.commit().await.unwrap();
    kept
}

async fn genres(store: &Store, track: Id<Track>) -> Vec<String> {
    store.track(track).await.unwrap().unwrap().genres
}

async fn weights(store: &Store, source: Source) -> Vec<(String, f64)> {
    sqlx::query_as(
        "SELECT t.name, e.weight FROM entity_tag e JOIN tag t ON t.id = e.tag_id WHERE e.source = ? ORDER BY 2 DESC, 1",
    )
    .bind(source.as_str())
    .fetch_all(store.reader())
    .await
    .unwrap()
}

/// Places, moods and names are dropped, and so is a word only a file has.
#[tokio::test]
async fn only_words_a_list_of_genres_knows_become_genres() {
    let (store, _dir) = store().await;
    known_genres(&store, &["hip hop", "dubstep", "ambient"]).await;
    song(&store, 1, &["Sofia"]).await;
    let (rec, track) = song(&store, 2, &[]).await;
    let words = [("London", 100), ("Hip-Hop", 80), ("dubstep", 40), ("Sofia", 30), ("seen live", 20), ("ambient", 7)];
    assert_eq!(say(&store, LASTFM, WordsAbout::Song(rec), &words).await, 2, "ambient is a joke or a mistake");
    assert_eq!(genres(&store, track).await, ["hip hop", "dubstep"], "as MusicBrainz spells them");
    assert_eq!(weights(&store, LASTFM).await, [("hip hop".into(), 0.3), ("dubstep".into(), 0.15)], "of the top genre");
    let named: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM genre WHERE name IN ('London', 'seen live')")
        .fetch_one(store.reader())
        .await
        .unwrap();
    assert_eq!(named, 0, "no genre is made of them");
}

/// Beside the others' word theirs stands last, and a second answer takes the place of the first.
#[tokio::test]
async fn free_words_stand_behind_a_files_tag() {
    let (store, _dir) = store().await;
    known_genres(&store, &["dubstep", "ambient", "garage"]).await;
    let (rec, track) = song(&store, 1, &["Garage"]).await;
    say(&store, LASTFM, WordsAbout::Song(rec), &[("ambient", 100)]).await;
    say(&store, BANDCAMP, WordsAbout::Song(rec), &[("dubstep", 1)]).await;
    assert_eq!(genres(&store, track).await, ["garage", "dubstep", "ambient"]);
    say(&store, BANDCAMP, WordsAbout::Song(rec), &[("London", 1)]).await;
    assert_eq!(genres(&store, track).await, ["garage", "ambient"]);
}

/// An album's words are for its songs nobody said anything of.
#[tokio::test]
async fn an_albums_words_are_for_its_silent_songs() {
    let (store, _dir) = store().await;
    known_genres(&store, &["dubstep", "garage"]).await;
    let (_, tagged) = song(&store, 1, &["Garage"]).await;
    let (_, silent) = song(&store, 2, &[]).await;
    let album = store.track(silent).await.unwrap().unwrap().album_id;
    assert!(!store.words_kept_since(BANDCAMP, WordsAbout::Album(album), UnixMs(0)).await.unwrap());
    say(&store, BANDCAMP, WordsAbout::Album(album), &[("dubstep", 1)]).await;
    assert!(store.words_kept_since(BANDCAMP, WordsAbout::Album(album), UnixMs(0)).await.unwrap());
    assert!(!store.words_kept_since(BANDCAMP, WordsAbout::Album(album), LATER).await.unwrap());
    assert_eq!(genres(&store, tagged).await, ["garage"]);
    assert_eq!(genres(&store, silent).await, ["dubstep"]);
}

/// What a person set for the artist stands before the words said of a song or an album, whichever came first.
#[tokio::test]
async fn a_genre_set_by_hand_beats_free_words() {
    let (store, _dir) = store().await;
    known_genres(&store, &["dubstep", "garage"]).await;
    let (rec, one) = song(&store, 1, &[]).await;
    let (_, two) = song(&store, 2, &[]).await;
    let row = store.track(one).await.unwrap().unwrap();
    let (who, album) = (row.artist_id.unwrap(), row.album_id);
    say(&store, LASTFM, WordsAbout::Song(rec), &[("garage", 100)]).await;
    say(&store, LASTFM, WordsAbout::Album(album), &[("dubstep", 100)]).await;
    let both = async || (genres(&store, one).await, genres(&store, two).await);
    let sources = (vec!["garage".to_owned()], vec!["dubstep".to_owned()]);
    let by_hand = (vec!["Ska".to_owned()], vec!["Ska".to_owned()]);
    assert_eq!(both().await, sources);

    let mut tx = store.write().await.unwrap();
    let event = tx.edit(&Edit::Genres(GenresFor::Artist(who), Some(vec!["Ska".into()])), &Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(both().await, by_hand);
    say(&store, BANDCAMP, WordsAbout::Album(album), &[("garage", 1)]).await;
    assert_eq!(both().await, by_hand, "said after it");

    let mut tx = store.write().await.unwrap();
    tx.undo_event(event, &Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(both().await, (vec!["garage".to_owned()], vec!["garage".to_owned(), "dubstep".to_owned()]));
}

/// Only what no source knows a genre for is asked about, and not again while the answer is fresh.
#[tokio::test]
async fn only_music_without_a_genre_is_asked_about() {
    let (store, _dir) = store().await;
    known_genres(&store, &["dubstep"]).await;
    let (_, tagged) = song(&store, 1, &["Garage"]).await;
    let (rec, silent) = song(&store, 2, &[]).await;
    let row = store.track(silent).await.unwrap().unwrap();
    let (who, album) = (row.artist_id.unwrap(), row.album_id);
    let ask = async |kind, now, added_before| store.unplaced(LASTFM, kind, now, added_before, 10).await.unwrap();
    let now = crate::now();
    let artist = row.artist.clone();
    assert_eq!(
        ask(RecordKind::ReleaseGroup, now, LATER).await,
        [Unplaced {
            about: WordsAbout::Album(album),
            named: Named::Album { artist: artist.clone(), title: row.album }
        }]
    );
    assert_eq!(
        ask(RecordKind::Artist, now, LATER).await,
        [Unplaced { about: WordsAbout::Artist(who), named: Named::Artist { artist: artist.clone() } }]
    );
    assert_eq!(
        ask(RecordKind::Recording, now, LATER).await,
        [Unplaced { about: WordsAbout::Song(rec), named: Named::Song { artist, title: "Song 2".into() } }]
    );
    assert_eq!(ask(RecordKind::Recording, now, UnixMs(0)).await, [], "just added: the others have their say first");
    assert_eq!(ask(RecordKind::Release, now, LATER).await, []);

    say(&store, LASTFM, WordsAbout::Song(rec), &[("London", 100)]).await;
    assert_eq!(ask(RecordKind::Recording, now, LATER).await, [], "it knew nothing");
    assert_eq!(ask(RecordKind::Recording, LATER, LATER).await.len(), 1, "asked again later");
    say(&store, LASTFM, WordsAbout::Album(album), &[("dubstep", 100)]).await;
    assert_eq!(ask(RecordKind::Artist, now, LATER).await, [], "the album has one now");
    assert_eq!(genres(&store, tagged).await, ["Garage"]);
}

/// What Last.fm said goes after a while, claims and all; the others' words stay.
#[tokio::test]
async fn old_words_are_forgotten_whole() {
    let (store, _dir) = store().await;
    known_genres(&store, &["dubstep", "garage"]).await;
    let (rec, track) = song(&store, 1, &[]).await;
    say(&store, LASTFM, WordsAbout::Song(rec), &[("dubstep", 100)]).await;
    say(&store, BANDCAMP, WordsAbout::Song(rec), &[("garage", 1)]).await;
    let forget = async |before| {
        let mut tx = store.write().await.unwrap();
        let gone = tx.forget_words(LASTFM, before, 10).await.unwrap();
        tx.commit().await.unwrap();
        gone
    };
    assert_eq!(forget(UnixMs(0)).await, 0, "still fresh");
    assert_eq!(genres(&store, track).await, ["garage", "dubstep"]);
    assert_eq!(forget(LATER).await, 1);
    assert_eq!(genres(&store, track).await, ["garage"]);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM claim WHERE source = 'lastfm'")
        .fetch_one(store.reader())
        .await
        .unwrap();
    assert_eq!(left, 0);
    assert!(!store.words_kept_since(LASTFM, WordsAbout::Song(rec), UnixMs(0)).await.unwrap(), "it may be asked again");
}
