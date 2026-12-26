//! "Mala Vida" by Mano Negra (owner, 2026-12-26) with invented names: YouTube Music has the song, SoundCloud a
//! stranger's mashup of it with the same length.

use std::sync::Arc;

use chorus_auth::ServerKey;
use chorus_domain::id::{RecordingId, UserId};
use chorus_domain::like::Feeling;
use chorus_domain::link::{Link, LinkMethod};
use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
use chorus_domain::playlist::EntryMatch;
use chorus_domain::stream::{ProviderId, RemoteRef, StreamRef};
use chorus_domain::stream_match::Poster;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_providers::stream::canned::Canned;
use chorus_store::testutil::{scrobbler, store, texts};
use chorus_store::{LikeKey, NewEntry, NewStream, Place, RetryBefore, TrackPlace};

use super::*;
use crate::art::ArtCache;
use crate::discover::Discover;
use crate::scrobble::Scrobbles;

const OWN: &str = "ytmusic:4IJI6soiQhI";
const MASHUP: &str = "soundcloud:1705";
const TEXT: (&str, &str) = ("Kite Vs Moth - Night Forest", "DJ Somebody");

struct World {
    store: Store,
    user: UserId,
    client: chorus_domain::id::DeviceId,
    art: ArtCache,
    key: ServerKey,
    _dir: tempfile::TempDir,
}

async fn world() -> World {
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let (user, client) = scrobbler(&mut tx).await;
    tx.commit().await.unwrap();
    let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
    let key = ServerKey::load_or_create(&dir.path().join("server.key")).unwrap();
    World { store, user, client, art, key, _dir: dir }
}

/// YouTube Music with `songs`, and SoundCloud with the mashup.
fn providers(songs: &[(&str, &str, &str, u64)]) -> Discover {
    let mut cloud = Canned::ytmusic(&[("aaaaaaaaaaa", TEXT.0, TEXT.1, 174)]);
    cloud.id = ProviderId::SoundCloud;
    cloud.rows[0].target = RemoteRef::Track { stream: MASHUP.parse().unwrap(), kind: TrackKind::Upload };
    Discover::new(vec![Arc::new(Canned::ytmusic(songs)), Arc::new(cloud)], None)
}

const SONG: (&str, &str, &str, u64) = ("4IJI6soiQhI", "Night Forest", "Kite", 175);

impl World {
    const fn finder<'a>(&'a self, discover: &'a Discover) -> Finder<'a> {
        Finder { discover, key: &self.key, art: &self.art, now: UnixMs(1_800_000_000_000) }
    }

    async fn pass(&self, discover: &Discover) -> EntryLookups {
        replace_uploads(&self.store, self.finder(discover), 10, Duration::ZERO).await.unwrap()
    }

    fn text() -> ListenText {
        let mut text = ListenText::new("Kite", "Night Forest", None).unwrap();
        text.duration = Some(DurationMs(174_000));
        text
    }

    async fn listen(&self) {
        self.listen_of(Some(DurationMs(174_000))).await;
    }

    /// Another player says that the song was heard, and how long it is.
    async fn listen_of(&self, duration: Option<DurationMs>) {
        let mut text = Self::text();
        text.duration = duration;
        let one = NewListen {
            user: self.user,
            at: UnixMs(1_700_000_000_000),
            text,
            origin: ListenOrigin::External { client: self.client },
            recording: None,
        };
        Scrobbles::new(self.store.clone()).submit(&[one]).await.unwrap();
    }

    /// As it was: the mashup became the song, which was heard, loved and put into a playlist.
    async fn mashup_plays(&self, method: LinkMethod) -> RecordingId {
        self.listen().await;
        self.upload_plays(method, TEXT, 174_000).await
    }

    /// A stranger's upload that long, called `said`, plays for the song.
    async fn upload_plays(&self, method: LinkMethod, said: (&str, &str), ms: u64) -> RecordingId {
        self.upload_plays_on(None, method, said, ms).await
    }

    /// The same for a song of `album`.
    async fn upload_plays_on(
        &self,
        album: Option<&str>,
        method: LinkMethod,
        said: (&str, &str),
        ms: u64,
    ) -> RecordingId {
        let stream: StreamRef = MASHUP.parse().unwrap();
        let new = NewStream {
            stream: stream.clone(),
            title: "Night Forest".into(),
            artists: vec![chorus_store::testutil::artist("Kite")],
            album: album.map(str::to_owned),
            year: None,
            duration: Some(DurationMs(ms)),
            place: TrackPlace::default(),
            explicit: false,
        };
        let mut tx = self.store.write().await.unwrap();
        let song = tx.materialise_stream(&new).await.unwrap().recording;
        tx.keep_poster(&stream, Poster::Other, Some(said)).await.unwrap();
        tx.link_key(self.user, &Self::text().key(), &Link::new(song, method, "found").unwrap()).await.unwrap();
        let love = LikeKey { recording: Some(song), text: None, recording_mbid: None };
        tx.set_like(self.user, &love, Some(Feeling::Love)).await.unwrap();
        let list = tx.create_playlist(self.user, None, "List").await.unwrap();
        let entry = NewEntry { matched: EntryMatch::Resolved(song), hints: EntryHints::default() };
        tx.add_playlist_entries(self.user, list, Place::End, &[entry]).await.unwrap();
        tx.commit().await.unwrap();
        song
    }

    /// The song the listen is linked to, and the streams that play, the first pick first.
    async fn plays(&self) -> (RecordingId, Vec<String>) {
        let song = self.store.link_of(self.user, &Self::text().key()).await.unwrap().unwrap().recording;
        let playing = "SELECT provider || ':' || provider_ref FROM copy WHERE playable = 1 ORDER BY pick_rank DESC, id";
        let all = texts(&self.store, playing).await;
        (song, all)
    }

    async fn kept(&self, song: RecordingId) {
        assert_eq!(self.store.feeling_about(self.user, song).await.unwrap(), Some(Feeling::Love));
        let listed = texts(&self.store, "SELECT CAST(recording_id AS TEXT) FROM playlist_entry").await;
        assert_eq!(listed, [song.raw().to_string()]);
    }
}

#[tokio::test]
async fn an_imported_listen_gets_the_artists_own_stream() {
    let w = world().await;
    w.listen().await;
    let discover = providers(&[SONG]);
    let scrobbles = Scrobbles::new(w.store.clone());
    let retry = RetryBefore { answered: UnixMs(0), failed: UnixMs(0) };
    let done = scrobbles.look_up_streams(w.finder(&discover), retry, 10, Duration::ZERO).await.unwrap();
    assert_eq!((done.tried, done.found), (1, 1));
    assert_eq!(w.plays().await.1, [OWN]);
}

/// Without YouTube Music's row the mashup is no guess either.
#[tokio::test]
async fn a_mashup_alone_stands_for_nothing() {
    let w = world().await;
    w.listen().await;
    let discover = providers(&[]);
    let scrobbles = Scrobbles::new(w.store.clone());
    let retry = RetryBefore { answered: UnixMs(0), failed: UnixMs(0) };
    let done = scrobbles.look_up_streams(w.finder(&discover), retry, 10, Duration::ZERO).await.unwrap();
    assert_eq!((done.tried, done.found), (1, 0));
    let key = World::text().key();
    assert!(w.store.link_of(w.user, &key).await.unwrap().is_none());
    assert!(w.store.text_guesses(w.user, &[&key]).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_wrong_copy_is_replaced_and_the_song_keeps_all() {
    let w = world().await;
    let song = w.mashup_plays(LinkMethod::Provider).await;
    let done = w.pass(&providers(&[SONG])).await;
    assert_eq!((done.tried, done.found), (1, 1));
    assert_eq!(w.plays().await, (song, vec![OWN.to_owned()]));
    w.kept(song).await;
    assert_eq!(w.pass(&providers(&[SONG])).await.tried, 0);
}

/// The mashup's length says nothing about the song it isn't.
#[tokio::test]
async fn a_mashup_of_another_length_is_replaced_too() {
    let w = world().await;
    let song = w.mashup_plays(LinkMethod::Provider).await;
    assert_eq!(w.pass(&providers(&[("4IJI6soiQhI", "Night Forest", "Kite", 230)])).await.found, 1);
    assert_eq!(w.plays().await, (song, vec![OWN.to_owned()]));
}

const PLAIN: (&str, &str) = ("Kite - Night Forest", "Somebody");

async fn lengths(w: &World) -> Vec<String> {
    texts(
        &w.store,
        "SELECT CAST(duration_ms AS TEXT) FROM recording UNION ALL SELECT CAST(duration_ms AS TEXT) FROM track",
    )
    .await
}

/// Sped up by whoever put it there: the length chorus keeps is the upload's own, and no reason against the song.
#[tokio::test]
async fn an_uploads_own_length_says_nothing_about_the_song() {
    let w = world().await;
    w.listen_of(None).await;
    let song = w.upload_plays(LinkMethod::Provider, PLAIN, 158_000).await;
    assert_eq!(w.pass(&providers(&[SONG])).await.found, 1);
    assert_eq!(w.plays().await, (song, vec![OWN.to_owned()]));
    assert_eq!(lengths(&w).await, ["175000", "175000"], "the song is as long as its own stream");
}

/// A concert's song (the owner's "Sheep", 2026-12-26) got the studio's, as nothing but the album says that it is live.
#[tokio::test]
async fn a_song_of_a_concert_is_not_the_studios() {
    let w = world().await;
    w.listen_of(None).await;
    let album = Some("Live From the Harbour Hall, Porto (May 12, 1977)");
    let song = w.upload_plays_on(album, LinkMethod::Provider, PLAIN, 198_000).await;
    assert_eq!(w.pass(&providers(&[SONG])).await.found, 0);
    assert_eq!(w.plays().await, (song, vec![MASHUP.to_owned()]));
}

/// What another player said is the song's length: the stream that long is it, and another one isn't.
#[tokio::test]
async fn a_length_told_elsewhere_counts() {
    let w = world().await;
    w.listen().await;
    let song = w.upload_plays(LinkMethod::Provider, PLAIN, 158_000).await;
    assert_eq!(w.pass(&providers(&[("4IJI6soiQhI", "Night Forest", "Kite", 230)])).await.found, 0);
    assert_eq!(w.plays().await, (song, vec![MASHUP.to_owned()]));

    let w = world().await;
    w.listen().await;
    let song = w.upload_plays(LinkMethod::Provider, PLAIN, 158_000).await;
    let two = [("aaaaaaaaaab", "Night Forest", "Kite", 230), SONG];
    assert_eq!(w.pass(&providers(&two)).await.found, 1);
    assert_eq!(w.plays().await, (song, vec![OWN.to_owned()]));
}

/// The stream is here already as a song of its own: the two become one.
#[tokio::test]
async fn an_own_stream_that_is_here_as_another_song_takes_all_over() {
    let w = world().await;
    let discover = providers(&[SONG]);
    w.mashup_plays(LinkMethod::Provider).await;
    let hit = Canned::ytmusic(&[("4IJI6soiQhI", "Night Forest", "Kite & Owl", 175)]).rows.remove(0);
    let with = w.finder(&discover);
    let own = crate::guess::place(
        &w.store,
        with,
        &hit,
        crate::discover::hits::Wished { title: "Night Forest", artist: "Kite & Owl" },
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(w.pass(&discover).await.found, 1);
    assert_eq!(w.plays().await, (own, vec![OWN.to_owned()]));
    w.kept(own).await;
}

#[tokio::test]
async fn a_mashup_no_service_has_the_song_of_plays_no_more_and_a_chosen_one_does() {
    let w = world().await;
    let song = w.mashup_plays(LinkMethod::Provider).await;
    let done = w.pass(&providers(&[])).await;
    assert_eq!((done.tried, done.found), (1, 0));
    assert_eq!(w.plays().await, (song, vec![]));
    w.kept(song).await;

    let w = world().await;
    let song = w.mashup_plays(LinkMethod::Manual).await;
    assert_eq!(w.pass(&providers(&[SONG])).await.tried, 0, "a person said that this is it");
    assert_eq!(w.plays().await, (song, vec![MASHUP.to_owned()]));
}

/// YouTube Music's silence says nothing about the song: it is asked again.
#[tokio::test]
async fn nothing_changes_while_youtube_music_is_silent() {
    let w = world().await;
    let song = w.mashup_plays(LinkMethod::Provider).await;
    let nobody = Discover::new(Vec::new(), None);
    w.pass(&nobody).await;
    assert_eq!(w.plays().await, (song, vec![MASHUP.to_owned()]));
    assert_eq!(w.pass(&providers(&[SONG])).await.found, 1);
}
