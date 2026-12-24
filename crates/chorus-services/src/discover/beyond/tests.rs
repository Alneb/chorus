use std::sync::Arc;

use chorus_domain::audio::Codec;
use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, TrackKind};
use chorus_providers::stream::canned::Canned;
use chorus_providers::stream::{
    BoxFuture, Cause, ProviderHealth, RemoteAlbum, RemoteArtist, Resolved, SearchQuery, StreamProvider,
};
use chorus_store::testutil::{add_file, file, store};
use chorus_store::{AlbumOrder, Editions, Store};

use super::*;
use crate::Services;

type Answer<T> = std::result::Result<T, StreamError>;

/// [`Canned`] that counts what it is asked, and may be slow or paused.
#[derive(Debug)]
struct Fake {
    rows: Canned,
    delay: Duration,
    paused: bool,
    asked: Mutex<Vec<String>>,
}

impl Fake {
    fn new(songs: &[(&str, &str, &str, u64)]) -> Self {
        Self { rows: Canned::ytmusic(songs), delay: Duration::ZERO, paused: false, asked: Mutex::default() }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    async fn answers(&self, question: String) -> Answer<()> {
        self.asked.lock().unwrap().push(question);
        tokio::time::sleep(self.delay).await;
        if self.paused {
            return Err(StreamError::CircuitOpen(ProviderId::YtMusic, UnixMs(i64::MAX), Cause::Limited));
        }
        Ok(())
    }
}

impl StreamProvider for Fake {
    fn id(&self) -> ProviderId {
        self.rows.id
    }
    fn search<'a>(&'a self, q: &'a SearchQuery, kinds: Kinds) -> BoxFuture<'a, Answer<Vec<RemoteHit>>> {
        Box::pin(async move {
            self.answers(q.text().to_owned()).await?;
            self.rows.search(q, kinds).await
        })
    }
    fn song<'a>(&'a self, at: &'a StreamRef) -> BoxFuture<'a, Answer<RemoteHit>> {
        Box::pin(async move {
            self.answers(at.to_string()).await?;
            self.rows.song(at).await
        })
    }
    fn resolve<'a>(&'a self, at: &'a StreamRef) -> BoxFuture<'a, Answer<Resolved>> {
        Box::pin(async move {
            self.answers(format!("resolve {at}")).await?;
            self.rows.resolve(at).await
        })
    }
    fn album<'a>(&'a self, at: &'a AlbumRef) -> BoxFuture<'a, Answer<RemoteAlbum>> {
        self.rows.album(at)
    }
    fn artist<'a>(&'a self, at: &'a ArtistRef) -> BoxFuture<'a, Answer<RemoteArtist>> {
        self.rows.artist(at)
    }
    fn health(&self) -> BoxFuture<'_, ProviderHealth> {
        self.rows.health()
    }
}

/// A library with "Archangel" by Burial (200 s), and one provider.
struct Setup {
    store: Store,
    search: Search,
    discover: Discover,
    fake: Arc<Fake>,
    dir: tempfile::TempDir,
}

async fn setup(fake: Fake) -> Setup {
    let (store, dir) = store().await;
    add_file(&store, &file("Burial/02.opus", "Archangel", 2, Codec::Opus)).await;
    let search = Search::once(store.clone()).await.unwrap();
    let fake = Arc::new(fake);
    Setup { store, search, discover: Discover::new(vec![fake.clone()], None), fake, dir }
}

impl Setup {
    /// What follows the library's songs for these words, with `~` before the library's own rows.
    async fn follows(&self, device: i64, words: &str, count: usize) -> Vec<String> {
        let mine = self.search.tracks(words, 20, 0).await.unwrap();
        let rooms = Rooms { songs: count.saturating_sub(mine.len()), ..Rooms::default() };
        let heard = self.discover.typed(Typed { device: Id::from_raw(device), words, rooms }).await;
        let more = Services::new(&self.store).library().beyond(&self.discover, &self.search, &heard, &mine).await;
        more.into_iter()
            .map(|b| match b {
                Beyond::Here(row) => format!("~{}", row.title),
                Beyond::Found(song) => song.title,
            })
            .collect()
    }

    async fn place(&self, discover: &Discover, stream: &StreamRef) -> Result<Id<Track>> {
        let key = ServerKey::load_or_create(&self.dir.path().join("server.key")).unwrap();
        let art = ArtCache::new(self.dir.path().join("art"), 1 << 20).unwrap();
        Services::new(&self.store).library().place_shown(discover, &key, &art, stream, crate::scrobble::now()).await
    }
}

fn at(video: &str) -> StreamRef {
    StreamRef::parse(ProviderId::YtMusic, video).unwrap()
}

#[tokio::test]
async fn found_songs_follow_and_none_is_there_twice() {
    let s = setup(Fake::new(&[
        ("4IJI6soiQh1", "Archangel (Official Video)", "Burial", 202),
        ("4IJI6soiQh2", "Archangel Street", "Burial", 260),
        ("4IJI6soiQh3", "Archangel (Live)", "Burial", 200),
        ("4IJI6soiQh4", "Archangel", "Somebody", 200),
    ]))
    .await;
    assert_eq!(s.follows(1, "archangel", 20).await, ["Archangel (Live)", "Archangel", "Archangel Street"]);
    assert_eq!(s.follows(1, "archangel", 2).await.len(), 1, "one place left after the library's song");
    assert_eq!(s.fake.asked(), ["archangel"], "the second answer was here");
    assert_eq!(s.follows(1, "archangel burial", 1).await, [""; 0]);
    assert_eq!(s.fake.asked().len(), 1, "a full page asks nobody");
    // These words don't find the library's song, so its own row follows, not a second one of it.
    assert_eq!(s.follows(1, "archangel official", 20).await, ["~Archangel"]);
}

#[tokio::test]
async fn a_late_provider_is_there_the_next_time() {
    let slow =
        Fake { delay: WAIT + Duration::from_millis(400), ..Fake::new(&[("4IJI6soiQh1", "Lucky", "Radiohead", 259)]) };
    let s = setup(slow).await;
    assert_eq!(s.follows(1, "lucky", 20).await, [""; 0]);
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(s.follows(1, "lucky", 20).await, ["Lucky"]);
    assert_eq!(s.fake.asked(), ["lucky"]);
}

#[tokio::test]
async fn a_paused_provider_leaves_the_librarys_answer() {
    let s = setup(Fake { paused: true, ..Fake::new(&[("4IJI6soiQh1", "Lucky", "Radiohead", 259)]) }).await;
    assert_eq!(s.follows(1, "lucky", 20).await, [""; 0]);
    assert!(matches!(s.place(&s.discover, &at("4IJI6soiQh1")).await, Err(ServiceError::NotFound(_))));
}

#[tokio::test]
async fn only_words_somebody_stops_at_are_asked() {
    let s = setup(Fake::new(&[("4IJI6soiQh1", "Lucky", "Radiohead", 259)])).await;
    for nothing in ["", "  ", "\"\"", "*", "l", "\"lu\"", "...!"] {
        assert!(s.follows(1, nothing, 500).await.is_empty(), "{nothing:?}");
    }
    assert_eq!(s.fake.asked(), [""; 0]);
    let typing = async |device: i64, words: &str, after: u64| {
        tokio::time::sleep(Duration::from_millis(after)).await;
        s.follows(device, words, 20).await
    };
    let (first, last, other) = tokio::join!(typing(1, "luc", 0), typing(1, "\"lucky\"", 100), typing(2, "radio", 50));
    assert!(first.is_empty(), "typed on");
    assert_eq!((last, other), (vec!["Lucky".to_owned()], vec!["Lucky".to_owned()]), "another device types for itself");
    let mut asked = s.fake.asked();
    asked.sort();
    assert_eq!(asked, ["lucky", "radio"]);
    s.follows(1, "夜明", 20).await;
    assert_eq!(s.fake.asked().len(), 3, "two characters are a name");
}

#[tokio::test]
async fn a_found_song_gets_its_row_on_the_first_use() {
    let s = setup(Fake::new(&[("4IJI6soiQh1", "Lucky", "Radiohead", 259)])).await;
    let lucky = at("4IJI6soiQh1");
    assert_eq!(s.follows(1, "lucky", 20).await, ["Lucky"]);
    assert_eq!(s.store.track_of_stream(&lucky).await.unwrap(), None, "shown only");
    assert_eq!(s.discover.shown(&lucky).unwrap().artists, ["Radiohead"]);
    let track = s.place(&s.discover, &lucky).await.unwrap();
    assert_eq!(s.place(&s.discover, &lucky).await.unwrap(), track);
    assert_eq!(s.fake.asked(), ["lucky"], "what the search said is enough, and nothing is resolved");
    // A second search shows the row it has now.
    assert_eq!(s.follows(1, "lucky", 20).await, ["~Lucky"]);
}

#[tokio::test]
async fn a_song_nobody_remembers_is_asked_for_once() {
    let s = setup(Fake::new(&[("4IJI6soiQh1", "Lucky", "Radiohead", 259)])).await;
    let lucky = at("4IJI6soiQh1");
    assert!(s.discover.shown(&lucky).is_none(), "as after a restart");
    let (one, two) = tokio::join!(s.place(&s.discover, &lucky), s.place(&s.discover, &lucky));
    assert_eq!(one.unwrap(), two.unwrap());
    assert_eq!(s.fake.asked(), ["ytmusic:4IJI6soiQh1"]);
    assert!(matches!(s.place(&s.discover, &at("4IJI6soiQh9")).await, Err(ServiceError::NotFound(_))));
    assert!(matches!(s.place(&Discover::none(), &at("4IJI6soiQh8")).await, Err(ServiceError::NotFound(_))));
}

/// A Bandcamp song's uuid holds only a hash of its page.
#[tokio::test]
async fn a_bandcamp_songs_uuid_is_found_again_once_it_was_used() {
    let page: StreamRef = "bandcamp:https://burial.bandcamp.com/track/lucky".parse().unwrap();
    let mut rows = Canned::ytmusic(&[("4IJI6soiQh1", "Lucky", "Radiohead", 259)]);
    rows.id = ProviderId::Bandcamp;
    rows.rows[0].target = RemoteRef::Track { stream: page.clone(), kind: TrackKind::Upload };
    let s = setup(Fake { rows, ..Fake::new(&[]) }).await;
    let key = ServerKey::load_or_create(&s.dir.path().join("server.key")).unwrap();
    let id = crate::discover::guid::guid(&key, &page);
    let named = async |discover: &Discover| {
        let library = Services::new(&s.store).library();
        library.streams_of_guids(discover, &key, &[id]).await.unwrap().remove(&id)
    };
    assert_eq!(named(&s.discover).await, None, "never shown");
    assert_eq!(s.follows(1, "lucky", 20).await, ["Lucky"]);
    assert_eq!(named(&s.discover).await, Some(page.clone()));
    let restarted = Discover::new(vec![s.fake.clone()], None);
    assert_eq!(named(&restarted).await, None, "nobody used it");
    s.place(&s.discover, &page).await.unwrap();
    assert_eq!(named(&restarted).await, Some(page));
}

fn page_of(title: &str, artists: &[&str], songs: Vec<RemoteHit>) -> RemoteAlbum {
    RemoteAlbum {
        target: AlbumRef::parse(ProviderId::YtMusic, "MPREb_burial00001").unwrap(),
        title: title.into(),
        artists: artists.iter().map(|a| (*a).to_owned()).collect(),
        year: Some(2007),
        album_type: None,
        thumbnail: Some("https://yt3.googleusercontent.com/cover".into()),
        tracks: songs,
        tags: Vec::new(),
    }
}

/// Albums and artists follow the library's own, open as their provider has them, and store nothing.
#[tokio::test]
async fn found_albums_and_artists_open_without_a_row() {
    let mut rows =
        Canned::ytmusic(&[("4IJI6soiQh1", "Raver", "", 300), ("4IJI6soiQh2", "Shell of Light", "Burial", 280)]);
    let album = page_of("Tunes", &["Burial"], rows.rows.clone());
    let who = ArtistRef::parse(ProviderId::YtMusic, "UCburial000000000000000a").unwrap();
    rows.artist = Some(RemoteArtist {
        target: who.clone(),
        name: "Burial Hex".into(),
        thumbnail: None,
        songs: vec![rows.rows[1].clone()],
        albums: vec![RemoteHit { artists: Vec::new(), ..album.as_hit() }],
        singles: Vec::new(),
        related: Vec::new(),
    });
    rows.album = Some(album.clone());
    let s = setup(Fake { rows, ..Fake::new(&[]) }).await;
    let library = Services::new(&s.store).library();
    let ask = async |words: &str| {
        let rooms = Rooms { songs: 0, albums: 9, artists: 9 };
        let heard = s.discover.typed(Typed { device: Id::from_raw(1), words, rooms }).await;
        let albums = library.albums_beyond(&s.discover, &s.search, &heard, &[]).await;
        let artists = library.artists_beyond(&s.discover, &s.search, &heard, &[]).await;
        (albums, artists)
    };
    let (albums, artists) = ask("tunes burial hex").await;
    let ([Follows::Found(tunes)], [Follows::Found(hex)]) = (albums.as_slice(), artists.as_slice()) else {
        panic!("{albums:?} {artists:?}")
    };
    assert_eq!((tunes.title.as_str(), hex.name.as_str()), ("Tunes", "Burial Hex"));
    assert_eq!(s.fake.asked().len(), 1, "one question for both kinds");
    assert_eq!(s.discover.shown_album(&tunes.at).as_ref(), Some(&**tunes));

    let open = s.discover.open_album(&tunes.at).await.unwrap();
    let songs: Vec<_> = open.songs.iter().map(|t| (t.number, t.title.as_str(), t.artists[0].as_str())).collect();
    assert_eq!(songs, [(Some(1), "Raver", "Burial"), (Some(2), "Shell of Light", "Burial")]);
    assert_eq!((open.songs[0].album.as_deref(), open.songs[0].year), (Some("Tunes"), Some(2007)));
    assert!(s.discover.shown(&at("4IJI6soiQh1")).is_some(), "its songs can be asked about");
    let artist = s.discover.open_artist(&who).await.unwrap();
    assert_eq!(artist.albums[0].artists, ["Burial Hex"], "their page needn't say it");
    assert_eq!(s.store.track_of_stream(&at("4IJI6soiQh1")).await.unwrap(), None);

    let key = ServerKey::load_or_create(&s.dir.path().join("server.key")).unwrap();
    let target = RemoteRef::Album(tunes.at.clone());
    let id = crate::discover::guid::page_guid(&key, &target);
    assert_eq!(s.discover.page_of_guid(&key, id), Some(target));
    assert!(library.streams_of_guids(&s.discover, &key, &[id]).await.unwrap().is_empty(), "no song's");
    let gone = AlbumRef::parse(ProviderId::YtMusic, "MPREb_nothing0001").unwrap();
    assert!(matches!(s.discover.open_album(&gone).await, Err(ServiceError::NotFound(_))));
}

/// What the library has is its own row, also when the words didn't find it.
#[tokio::test]
async fn an_album_and_an_artist_of_the_library_are_not_found_again() {
    let mut rows = Canned::ytmusic(&[]);
    let (store, _dir) = store().await;
    add_file(&store, &file("Burial/02.opus", "Archangel", 2, Codec::Opus)).await;
    let own = store.albums(AlbumOrder::AlphabeticalByName, Editions::Every, 0, 9).await.unwrap().remove(0);
    rows.album = Some(page_of(&own.name, &[&own.artist], Vec::new()));
    let discover = Discover::new(vec![Arc::new(rows)], None);
    let search = Search::once(store.clone()).await.unwrap();
    let rooms = Rooms { albums: 9, ..Rooms::default() };
    let words = format!("{} official", own.name);
    let heard = discover.typed(Typed { device: Id::from_raw(1), words: &words, rooms }).await;
    let library = Services::new(&store).library();
    let more = library.albums_beyond(&discover, &search, &heard, &[]).await;
    assert!(matches!(more.as_slice(), [Follows::Here(row)] if row.id == own.id), "{more:?}");
    assert!(library.albums_beyond(&discover, &search, &heard, &[own]).await.is_empty());
}
