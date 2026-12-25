//! When people's words are asked for and forgotten, and what the pages of Bandcamp give.

use std::sync::{Arc, Mutex};

use chorus_domain::audio::Codec;
use chorus_domain::entity::Release;
use chorus_domain::id::{Id, Mbid, TrackId};
use chorus_domain::retry::RetryClass;
use chorus_domain::stream::{AlbumRef, ProviderId, RemoteRef, StreamRef, TrackKind};
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::SourceError;
use chorus_metadata::model::{FieldId, RecordKind, RecordRef, RecordingField, Share, Source};
use chorus_metadata::words::{Named, PeoplesWords, Standing, WordsFuture};
use chorus_providers::stream::RemoteAlbum;
use chorus_providers::stream::canned::Canned;
use chorus_store::testutil::{add_file, artist, file, store};
use chorus_store::{NewStream, Store, TrackPlace};

use super::Metadata;
use super::words::{album_page_says, song_page_says};
use crate::discover::Discover;

const DAY_MS: i64 = 24 * 3600 * 1000;
const PAGE: &str = "https://burial.bandcamp.com/album/untrue";
const SONG: &str = "https://burial.bandcamp.com/track/raver";

/// Says the same of the kinds it knows, or fails with `fails`, and remembers what it was asked.
#[derive(Debug)]
struct Told {
    standing: Mutex<Standing>,
    fails: Mutex<Option<RetryClass>>,
    of_songs: bool,
    asked: Mutex<Vec<Named>>,
}

impl PeoplesWords for Told {
    fn source(&self) -> Source {
        Source::LastFm
    }

    fn standing(&self) -> Standing {
        *self.standing.lock().unwrap()
    }

    fn words<'a>(&'a self, of: &'a Named) -> WordsFuture<'a> {
        self.asked.lock().unwrap().push(of.clone());
        let words = match of {
            Named::Song { .. } if self.of_songs => vec![("London".to_owned(), 100), ("dubstep".to_owned(), 60)],
            _ => vec![("seen live".to_owned(), 100)],
        };
        let said = match *self.fails.lock().unwrap() {
            Some(class) => Err(SourceError { origin: Source::LastFm, class, message: "no".into() }),
            None => Ok(words),
        };
        Box::pin(std::future::ready(said))
    }
}

fn told(standing: Standing) -> Arc<Told> {
    Arc::new(Told { standing: Mutex::new(standing), fails: Mutex::default(), of_songs: true, asked: Mutex::default() })
}

/// Another artist's song, which MusicBrainz calls dubstep.
async fn known_genre(store: &Store) {
    const ID: &str = "44444444-4444-4444-8444-444444444444";
    let mut f = file("Known/1.opus", "Known", 1, Codec::Opus);
    f.tags.album = "Known".into();
    f.tags.artists = vec![artist("Somebody Else")];
    f.tags.album_artists.clone_from(&f.tags.artists);
    f.tags.recording_mbid = Some(Mbid::parse(ID).unwrap());
    add_file(store, &f).await;
    let mut tx = store.write().await.unwrap();
    let said = RecordRef::new(Source::MusicBrainz, RecordKind::Recording, "genres:known").unwrap();
    let field = FieldId::Recording(RecordingField::Genre);
    tx.put_genres(&said, field, ID, &[("dubstep".into(), Share::FULL)]).await.unwrap();
    tx.commit().await.unwrap();
}

async fn silent_song(store: &Store) -> (TrackId, Id<Release>) {
    let (_, track) = add_file(store, &file("Burial/1.opus", "Raver", 1, Codec::Opus)).await;
    (track, store.track(track).await.unwrap().unwrap().album_id)
}

async fn genres(store: &Store, track: TrackId) -> Vec<String> {
    store.track(track).await.unwrap().unwrap().genres
}

fn in_days(days: i64) -> UnixMs {
    UnixMs(crate::scrobble::now().0 + days * DAY_MS)
}

/// The album first, then the artist, then the song; once each, and only a day after it came.
#[tokio::test]
async fn a_service_of_words_is_asked_last_and_once() {
    let (store, _dir) = store().await;
    known_genre(&store).await;
    let (track, _) = silent_song(&store).await;
    let words = told(Standing::Ready);
    let metadata = Metadata::new(store.clone(), Vec::new()).with_words(words.clone());
    let asked = || std::mem::take(&mut *words.asked.lock().unwrap());

    assert!(!metadata.genres_pass(10).await.unwrap());
    assert_eq!(asked(), [], "added just now: the other sources come first");
    metadata.ask_for_words(in_days(2), 10).await.unwrap();
    let (artist, title) = ("Burial".to_owned(), "Raver".to_owned());
    let album = Named::Album { artist: artist.clone(), title: "Untrue".into() };
    assert_eq!(asked(), [album, Named::Artist { artist: artist.clone() }, Named::Song { artist, title }]);
    assert_eq!(genres(&store, track).await, ["dubstep"]);
    metadata.ask_for_words(in_days(2), 10).await.unwrap();
    assert_eq!(asked(), []);
}

/// A few at a time: the artist isn't asked about while albums may be waiting.
#[tokio::test]
async fn a_full_round_leaves_the_rest_for_the_next() {
    let (store, _dir) = store().await;
    silent_song(&store).await;
    let words = told(Standing::Ready);
    let metadata = Metadata::new(store.clone(), Vec::new()).with_words(words.clone());
    metadata.ask_for_words(in_days(2), 1).await.unwrap();
    assert_eq!(words.asked.lock().unwrap().len(), 1);
    metadata.ask_for_words(in_days(2), 1).await.unwrap();
    assert_eq!(words.asked.lock().unwrap().len(), 2);
}

/// What it said goes after a month, and at once when the key goes. Without a key nobody is asked.
#[tokio::test]
async fn words_go_with_time_and_with_the_key() {
    let (store, _dir) = store().await;
    known_genre(&store).await;
    let (track, _) = silent_song(&store).await;
    let words = told(Standing::NoKey);
    let metadata = Metadata::new(store.clone(), Vec::new()).with_words(words.clone());
    metadata.ask_for_words(in_days(2), 10).await.unwrap();
    assert_eq!(*words.asked.lock().unwrap(), []);

    *words.standing.lock().unwrap() = Standing::Ready;
    metadata.ask_for_words(in_days(2), 10).await.unwrap();
    // Any newer claim: the newest one stays a while.
    let mut later = file("Known/2.opus", "Later", 2, Codec::Opus);
    later.tags.genres = vec!["Garage".into()];
    later.tags.artists = vec![artist("Somebody Else")];
    later.tags.album_artists.clone_from(&later.tags.artists);
    add_file(&store, &later).await;
    metadata.forget_words(in_days(29), 1).await.unwrap();
    assert_eq!(genres(&store, track).await, ["dubstep"]);
    metadata.forget_words(in_days(31), 1).await.unwrap();
    assert_eq!(genres(&store, track).await, [""; 0]);

    words.asked.lock().unwrap().clear();
    metadata.ask_for_words(in_days(2), 10).await.unwrap();
    assert_eq!(words.asked.lock().unwrap().len(), 3, "asked anew");
    let mut newer = later;
    newer.path = chorus_domain::path::LibPath::existing("Known/3.opus").unwrap();
    newer.tags.title = "Newer".into();
    add_file(&store, &newer).await;
    assert_eq!(genres(&store, track).await, ["dubstep"]);
    *words.standing.lock().unwrap() = Standing::NoKey;
    metadata.genres_pass(10).await.unwrap();
    assert_eq!(genres(&store, track).await, [""; 0]);
}

/// A refused key ends the round and is no failure of the job; an outage is; a question it can't take is answered.
#[tokio::test]
async fn a_refusal_is_no_answer() {
    let (store, _dir) = store().await;
    silent_song(&store).await;
    let words = told(Standing::Ready);
    let metadata = Metadata::new(store.clone(), Vec::new()).with_words(words.clone());
    for (class, ok) in [(RetryClass::Auth, true), (RetryClass::Transient, false)] {
        *words.fails.lock().unwrap() = Some(class);
        words.asked.lock().unwrap().clear();
        assert_eq!(metadata.ask_for_words(in_days(2), 10).await.is_ok(), ok, "{class:?}");
        assert_eq!(words.asked.lock().unwrap().len(), 1, "the rest waits for a round that works");
    }
    *words.fails.lock().unwrap() = Some(RetryClass::Permanent);
    metadata.ask_for_words(in_days(2), 10).await.unwrap();
    words.asked.lock().unwrap().clear();
    metadata.ask_for_words(in_days(2), 10).await.unwrap();
    assert_eq!(*words.asked.lock().unwrap(), []);
}

fn bandcamp(tags: &[&str]) -> (Discover, AlbumRef) {
    let at = AlbumRef::parse(ProviderId::Bandcamp, PAGE).unwrap();
    let mut page = Canned::ytmusic(&[("4IJI6soiQhI", "Raver", "Burial", 240)]);
    page.id = ProviderId::Bandcamp;
    page.rows[0].target = RemoteRef::Track { stream: song(), kind: TrackKind::Upload };
    page.tags = tags.iter().map(|t| (*t).to_owned()).collect();
    page.album = Some(RemoteAlbum {
        target: at.clone(),
        title: "Untrue".into(),
        artists: vec!["Burial".into()],
        year: None,
        album_type: None,
        thumbnail: None,
        tracks: page.rows.clone(),
        tags: page.tags.clone(),
    });
    let page = page.playing("http://127.0.0.1:1/raver.mp3".into(), "mp3", Vec::new());
    (Discover::new(vec![Arc::new(page)], None), at)
}

fn song() -> StreamRef {
    StreamRef::parse(ProviderId::Bandcamp, SONG).unwrap()
}

/// The tags of an album's page count for our album, once the page was read; no page is read for them.
#[tokio::test]
async fn an_album_page_that_was_read_gives_its_tags() {
    let (store, _dir) = store().await;
    known_genre(&store).await;
    let (track, album) = silent_song(&store).await;
    let (discover, at) = bandcamp(&["Dubstep", "London"]);
    album_page_says(&store, &discover, album, &at).await;
    assert_eq!(genres(&store, track).await, [""; 0], "nobody read the page");
    discover.album(&at).await.unwrap();
    album_page_says(&store, &discover, album, &at).await;
    assert_eq!(genres(&store, track).await, ["dubstep"], "a place is no genre");
}

/// The tags of a song's page count for that song, when it is here.
#[tokio::test]
async fn a_song_page_that_was_read_gives_its_tags() {
    let (store, _dir) = store().await;
    known_genre(&store).await;
    let (discover, _) = bandcamp(&["dubstep"]);
    let audio = discover.audio(&song()).await.unwrap();
    song_page_says(&store, &song(), audio.resolved()).await;
    let stream = NewStream {
        stream: song(),
        title: "Raver".into(),
        artists: vec![artist("Burial")],
        album: None,
        year: None,
        duration: None,
        place: TrackPlace::default(),
        explicit: false,
    };
    let mut tx = store.write().await.unwrap();
    let made = tx.materialise_stream(&stream).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(genres(&store, made.track).await, [""; 0], "it wasn't here when the page was read");
    song_page_says(&store, &song(), audio.resolved()).await;
    assert_eq!(genres(&store, made.track).await, ["dubstep"]);
}
