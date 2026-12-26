//! Albums and artists in full, over the API.

use std::sync::Arc;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::ports::{BoxFuture, LyricsFetch, Ports};
use chorus_api::router;
use chorus_domain::audio::Codec;
use chorus_domain::entity::{Artist, Recording};
use chorus_domain::id::{Id, Mbid};
use chorus_domain::lyrics::{LyricsKind, LyricsSource, Version};
use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, RemoteRef};
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::{Record, Related, RelatedRecord, Stated};
use chorus_metadata::model::{ArtistField, Facts, FieldId, RecordKind, RecordRef, Share, Source};
use chorus_services::Services;
use chorus_services::discover::{Canned, Discover, RemoteAlbum, RemoteArtist, RemoteHit};
use chorus_services::lyrics_fetch::{Fetched, LookupError, LookupNow, LyricsLookup, SongFacts, lookup_now};
use chorus_services::metadata::Metadata;
use chorus_services::metadata::fixed::FixedSource;
use chorus_store::testutil::{DIR, add_file, file};
use serde_json::{Value, json};

use crate::common::{self, json_of, req};

const PAGE: &str = "ytmusic:MPREb_untrue01";
/// Later than anything waits.
const FAR: UnixMs = UnixMs(i64::MAX / 2);
const MBID: &str = "5b11f4ce-a62d-471e-81fc-a69a8278c7da";

/// The server's own lookup, of a provider that has nothing: what it answers depends on the words that
/// are there already.
#[derive(Debug)]
struct Words(chorus_store::Store);

impl LyricsFetch for Words {
    fn lookup_now(&self, recording: Id<Recording>) -> BoxFuture<'_, Option<Result<LookupNow, String>>> {
        Box::pin(async move { Some(lookup_now(&self.0, self, recording).await.map_err(|e| e.to_string())) })
    }
}

impl LyricsLookup for Words {
    fn source(&self) -> LyricsSource {
        LyricsSource::Lrclib
    }

    fn get(&self, _: &SongFacts) -> impl Future<Output = Result<Fetched, LookupError>> + Send {
        std::future::ready(Ok(Fetched::NotFound))
    }
}

/// A library with one song of Untrue, and a provider whose album page has two.
struct World {
    app: axum::Router,
    state: Arc<chorus_api::ApiState>,
    archangel: chorus_domain::id::RecordingId,
    key: String,
    _dir: tempfile::TempDir,
}

impl World {
    async fn new(source: bool) -> Self {
        Self::listing(source.then_some("Untrue")).await
    }

    /// With a metadata source that lists an album of this title.
    async fn listing(source: Option<&str>) -> Self {
        Self::with(source, &[]).await
    }

    /// And a provider whose page of Burial has these albums.
    async fn with(source: Option<&str>, page_of_burial: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = common::store(dir.path()).await;
        let (archangel, _) = add_file(&store, &file("Sync/Burial/Untrue/02.opus", "Archangel", 2, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let alice = tx.create_user(&chorus_domain::user::UserName::parse("alice").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let key = common::session(&store, alice).await;
        let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
        let page = AlbumRef::parse(ProviderId::YtMusic, "MPREb_untrue01").unwrap();
        let songs = [("4IJI6soiQhI", "Archangel", "Burial", 200), ("tIOBLlehkpA", "Raver", "Burial", 310)];
        let mut canned = Canned::ytmusic(&songs);
        let row = |(id, title): &(&str, &str)| RemoteHit {
            target: RemoteRef::Album(AlbumRef::parse(ProviderId::YtMusic, id).unwrap()),
            title: (*title).to_owned(),
            ..canned.rows[0].clone()
        };
        canned.artist = (!page_of_burial.is_empty()).then(|| RemoteArtist {
            target: ArtistRef::parse(ProviderId::YtMusic, "UCburial0000000000000000").unwrap(),
            name: "Burial".into(),
            thumbnail: None,
            songs: canned.rows.clone(),
            albums: page_of_burial.iter().map(row).collect(),
            singles: Vec::new(),
            related: Vec::new(),
        });
        canned.album = Some(RemoteAlbum {
            target: page,
            title: "Untrue".into(),
            artists: vec!["Burial".into()],
            year: None,
            album_type: Some("Album".into()),
            thumbnail: Some("https://lh3.googleusercontent.com/abc=w60-h60".into()),
            tracks: canned.rows.clone(),
            tags: Vec::new(),
        });
        state.discover = Discover::new(vec![Arc::new(canned)], None);
        if let Some(title) = source {
            let songs = [("Archangel", 200_000), ("Raver", 310_000), ("Nobody Has This", 1_000)];
            let fixed = FixedSource::release(MBID, title, "Burial", &songs).unwrap();
            state.ports = Ports::none().with_metadata(Metadata::new(store, vec![Arc::new(fixed)]));
        }
        state.ports = state.ports.with_lyrics(Arc::new(Words(state.store.clone())));
        let state = Arc::new(state);
        Self { app: router(state.clone()), state, archangel, key, _dir: dir }
    }

    async fn may_download(&self) {
        let alice = self.state.store.user_by_name("alice").await.unwrap().unwrap().id;
        let mut tx = self.state.store.write().await.unwrap();
        assert!(tx.set_curator(alice, true).await.unwrap());
        tx.commit().await.unwrap();
    }

    async fn try_call(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, String) {
        common::call(&self.app, req(method, uri, &self.key, body.as_ref())).await
    }

    /// One pass of the search for saved albums' songs.
    async fn look(&self, now: UnixMs) -> bool {
        let s = &self.state;
        let whole = Services::new(&s.store).whole(&s.discover, s.ports.metadata.as_ref(), &s.art, &s.key);
        whole.look_for_saved(now).await.unwrap()
    }

    async fn call(&self, method: &str, uri: &str, body: Option<Value>) -> Value {
        let (status, text) = self.try_call(method, uri, body).await;
        assert!(status.is_success(), "{method} {uri}: {status} {text}");
        json_of(&text)
    }

    async fn call_empty(&self, method: &str, uri: &str) {
        assert_eq!(self.try_call(method, uri, None).await.0, StatusCode::NO_CONTENT, "{method} {uri}");
    }
}

/// `title: how it plays` of every row.
fn rows(album: &Value) -> Vec<String> {
    let tracks = album["tracks"].as_array().unwrap().iter();
    tracks.map(|t| format!("{}: {}", t["title"].as_str().unwrap(), t["play"]["kind"].as_str().unwrap())).collect()
}

#[tokio::test]
async fn an_album_of_ours_opens_whole_and_is_saved_whole() {
    let w = World::new(false).await;
    let albums = w.call("GET", "/api/library/albums", None).await;
    let id = albums["items"][0]["id"].as_str().unwrap().to_owned();
    let at = format!("/api/discover/album?at=chorus:{id}");
    let album = w.call("GET", &at, None).await;
    assert_eq!(rows(&album), ["Archangel: ours", "Raver: hit"], "{album}");
    assert_eq!((&album["list_from"], &album["complete"]), (&json!("ytmusic"), &json!(true)));

    let saved = w.call("POST", "/api/discover/save", Some(json!({"at": format!("chorus:{id}")}))).await;
    assert_eq!(saved, json!({"album": id, "songs": 1, "left": 0, "asked": 0}));
    assert_eq!(rows(&w.call("GET", &at, None).await), ["Archangel: ours", "Raver: ours"], "its stream is here now");
    let again = w.call("POST", "/api/discover/save", Some(json!({"at": format!("chorus:{id}")}))).await;
    assert_eq!(again, json!({"album": id, "songs": 0, "left": 0, "asked": 0}), "twice changes nothing");
    let stars = w.call("GET", "/api/stars", None).await.to_string();
    assert!(stars.contains("release_group"), "loved: {stars}");
}

#[tokio::test]
async fn a_providers_album_opens_whole_and_bad_addresses_are_refused() {
    let w = World::new(false).await;
    let album = w.call("GET", &format!("/api/discover/album?at={PAGE}"), None).await;
    assert_eq!(album["tracks"].as_array().unwrap().len(), 2, "{album}");
    assert!(album["cover_url"].as_str().unwrap().starts_with("/cover/found/"), "through chorusd: {album}");
    assert_eq!(
        (&album["at"], &album["title"], &album["album_type"]),
        (&json!(PAGE), &json!("Untrue"), &json!("album"))
    );
    for (uri, want) in [
        ("/api/discover/album?at=nonsense", StatusCode::BAD_REQUEST),
        ("/api/discover/album?at=lastfm:1", StatusCode::BAD_REQUEST),
        ("/api/discover/album?at=ytmusic:MPREb_other001", StatusCode::NOT_FOUND),
        ("/api/discover/album?at=catalogue:1", StatusCode::NOT_FOUND),
        ("/api/discover/artist?at=musicbrainz:1", StatusCode::NOT_FOUND),
    ] {
        assert_eq!(w.try_call("GET", uri, None).await.0, want, "{uri}");
    }
}

#[tokio::test]
async fn a_song_only_a_source_lists_is_looked_for_and_never_chosen() {
    let w = World::new(true).await;
    let at = format!("musicbrainz:{MBID}");
    let album = w.call("GET", &format!("/api/discover/album?at={at}"), None).await;
    assert_eq!(rows(&album), ["Archangel: ours", "Raver: find", "Nobody Has This: find"], "{album}");
    assert_eq!((&album["list_from"], &album["complete"]), (&json!("musicbrainz"), &json!(true)));

    let find = async |row: usize| {
        let id = &album["tracks"][row]["play"]["id"];
        w.call("POST", "/api/discover/find", Some(json!({ "id": id }))).await
    };
    let raver = find(1).await;
    assert_eq!((&raver["outcome"], &raver["offers"][0]["title"]), (&json!("found"), &json!("Raver")), "{raver}");
    assert!(raver["offers"][0]["hit"].is_string(), "it can be played");
    assert_eq!(find(2).await, json!({"outcome": "no_result", "offers": [], "why": null}));
    let (status, _) = w.try_call("POST", "/api/discover/find", Some(json!({"id": "bm9wZQ.00"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "only songs this server listed");

    let saved = w.call("POST", "/api/discover/save", Some(json!({ "at": at }))).await;
    assert_eq!((&saved["album"], &saved["songs"], &saved["left"]), (&album["ours"], &json!(0), &json!(2)), "{saved}");
    let page = format!("/api/discover/album?at={at}");
    assert_eq!(w.call("GET", &page, None).await["saving"], "looking");
    assert!(w.look(FAR).await, "one album waited");
    assert!(!w.look(FAR).await, "and no other");
    let album = w.call("GET", &page, None).await;
    assert_eq!(rows(&album), ["Archangel: ours", "Raver: ours", "Nobody Has This: find"], "only the sure one: {album}");
    assert!(album["saving"].is_null(), "{album}");
}

/// One press downloads the whole of it: a song found only later is on its way without another (2026-12-26: the album
/// had to be asked for several times).
#[tokio::test]
async fn an_album_asked_for_once_is_downloaded_with_what_is_found_later() {
    let w = World::new(true).await;
    w.may_download().await;
    let at = format!("musicbrainz:{MBID}");
    let waiting = async || w.call("GET", "/api/downloads", None).await["items"].as_array().unwrap().len();
    let saved = w.call("POST", "/api/discover/save", Some(json!({ "at": at, "own": true }))).await;
    assert_eq!((&saved["asked"], &saved["left"]), (&json!(0), &json!(2)), "one is a file, two are looked for: {saved}");
    assert_eq!(waiting().await, 0);
    assert!(w.look(FAR).await);
    let list = w.call("GET", "/api/downloads", None).await;
    let titles: Vec<_> = list["items"].as_array().unwrap().iter().map(|d| &d["track"]["title"]).collect();
    assert_eq!(titles, [&json!("Raver")], "{list}");

    // Only loved, or only given its place for a phone: nothing is downloaded.
    let w = World::new(true).await;
    w.may_download().await;
    let saved = w.call("POST", "/api/discover/save", Some(json!({ "at": at, "unloved": true }))).await;
    assert_eq!(saved["left"], 2, "{saved}");
    assert!(!w.call("GET", "/api/stars", None).await.to_string().contains("release_group"), "not loved");
    assert!(w.look(FAR).await);
    assert_eq!(w.call("GET", "/api/downloads", None).await["items"], json!([]));
}

#[tokio::test]
async fn an_album_is_wanted_until_it_is_taken_off() {
    let w = World::new(true).await;
    let at = format!("musicbrainz:{MBID}");
    let one = w.call("POST", "/api/wanted", Some(json!({ "at": at }))).await;
    assert_eq!((&one["have"], &one["songs"], &one["better"]), (&json!(1), &json!(3), &json!(false)), "{one}");
    assert!(one["at"].as_str().unwrap().starts_with("chorus:"), "it is in the library: {one}");
    let theirs = w.call("POST", "/api/wanted", Some(json!({ "at": PAGE }))).await;
    assert_eq!(theirs["shops"].as_array().unwrap().len(), 3, "{theirs}");
    let burial = w.call("POST", "/api/wanted/artists", Some(json!({"at": "name:Burial", "name": "Burial"}))).await;

    let list = w.call("GET", "/api/wanted", None).await;
    assert_eq!(list["artists"], json!([burial]));
    for album in list["albums"].as_array().unwrap() {
        w.call_empty("DELETE", &format!("/api/wanted/{}", album["id"])).await;
    }
    w.call_empty("DELETE", &format!("/api/wanted/artists/{}", burial["id"])).await;
    assert_eq!(w.call("GET", "/api/wanted", None).await, json!({"albums": [], "artists": []}));
    for (method, uri, body, want) in [
        ("DELETE", "/api/wanted/1", None, StatusCode::NOT_FOUND),
        ("DELETE", "/api/wanted/artists/1", None, StatusCode::NOT_FOUND),
        ("POST", "/api/wanted", Some(json!({"at": "nonsense"})), StatusCode::BAD_REQUEST),
        ("POST", "/api/wanted", Some(json!({"at": "ytmusic:MPREb_other001"})), StatusCode::NOT_FOUND),
        ("POST", "/api/wanted/artists", Some(json!({"at": "name:", "name": " "})), StatusCode::BAD_REQUEST),
    ] {
        assert_eq!(w.try_call(method, uri, body).await.0, want, "{method} {uri}");
    }
}

#[tokio::test]
async fn an_album_nothing_of_is_here_is_saved_once_a_song_of_it_is_found() {
    let w = World::listing(Some("Another Album")).await;
    let page = format!("/api/discover/album?at=musicbrainz:{MBID}");
    let before = w.call("GET", &page, None).await;
    assert_eq!((&before["ours"], &before["tracks"][1]["play"]["kind"]), (&Value::Null, &json!("find")), "{before}");
    let body = json!({ "at": format!("musicbrainz:{MBID}") });
    let saved = w.call("POST", "/api/discover/save", Some(body)).await;
    assert_eq!((&saved["album"], &saved["left"]), (&Value::Null, &json!(3)), "{saved}");
    assert!(w.look(FAR).await);
    let after = w.call("GET", &page, None).await;
    assert_eq!(after["tracks"][1]["play"]["kind"], "ours", "{after}");
    assert!(after["ours"].is_string() && after["saving"].is_null(), "{after}");
    let saved = w.call("GET", "/api/library/albums?saved=true", None).await;
    let names = |page: &Value| -> Vec<String> {
        page["items"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(names(&saved), ["Another Album"]);
    assert_eq!(names(&w.call("GET", "/api/library/albums", None).await), ["Untrue"], "files only");
    let stars = w.call("GET", "/api/stars", None).await.to_string();
    assert!(stars.contains("release_group"), "loved: {stars}");
}

#[tokio::test]
async fn a_song_a_person_hid_stays_away_from_its_albums_page() {
    let w = World::new(true).await;
    let mut tx = w.state.store.write().await.unwrap();
    tx.edit(&chorus_store::Edit::HideRecording(w.archangel, true), &chorus_store::Actor::Auto).await.unwrap();
    tx.commit().await.unwrap();
    let album = w.call("GET", &format!("/api/discover/album?at=musicbrainz:{MBID}"), None).await;
    assert!(!rows(&album).iter().any(|r| r.starts_with("Archangel")), "{album}");
}

#[tokio::test]
async fn an_artist_of_ours_shows_what_is_held() {
    let w = World::new(false).await;
    let artists = w.call("GET", "/api/library/artists", None).await;
    let id = artists["items"][0]["id"].as_str().unwrap();
    let artist = w.call("GET", &format!("/api/discover/artist?at=chorus:{id}"), None).await;
    assert_eq!((&artist["name"], &artist["complete"]), (&json!("Burial"), &json!(false)));
    assert_eq!((&artist["albums"][0]["title"], &artist["albums"][0]["held"]), (&json!("Untrue"), &json!(1)));
    let cover = artist["albums"][0]["cover_url"].as_str().unwrap();
    assert!(cover.starts_with("/cover/") && !cover.starts_with("/cover/found/"), "our own: {cover}");
}

#[tokio::test]
async fn a_providers_page_lists_an_artists_other_albums_unless_it_is_a_namesake() {
    let titles = async |page: &[(&str, &str)]| {
        let w = World::with(None, page).await;
        let artists = w.call("GET", "/api/library/artists", None).await;
        let id = artists["items"][0]["id"].as_str().unwrap();
        let artist = w.call("GET", &format!("/api/discover/artist?at=chorus:{id}"), None).await;
        assert_eq!(artist["complete"], json!(false), "a page's first albums are not all of them");
        let mut titles: Vec<_> =
            artist["albums"].as_array().unwrap().iter().map(|a| a["title"].as_str().unwrap().to_owned()).collect();
        titles.sort();
        titles
    };
    assert_eq!(titles(&[("MPREb_untrue01", "Untrue"), ("MPREb_antidawn1", "Antidawn")]).await, ["Antidawn", "Untrue"]);
    assert_eq!(titles(&[("MPREb_hunger001", "Hunger")]).await, ["Untrue"], "another Burial");
}

#[tokio::test]
async fn an_artists_best_known_songs_play_what_is_here() {
    let w = World::with(None, &[("MPREb_untrue01", "Untrue")]).await;
    let artists = w.call("GET", "/api/library/artists", None).await;
    let id = artists["items"][0]["id"].as_str().unwrap();
    let known = w.call("GET", &format!("/api/discover/artist/songs?at=chorus:{id}"), None).await;
    let plays = |v: &Value| -> Vec<String> {
        let songs = v["songs"].as_array().unwrap().iter();
        songs.map(|t| format!("{}: {}", t["title"].as_str().unwrap(), t["play"]["kind"].as_str().unwrap())).collect()
    };
    assert_eq!(plays(&known), ["Archangel: ours", "Raver: hit"], "ours by its title: {known}");
    assert_eq!(known["list_from"], json!("ytmusic"));
    let page = w.call("GET", "/api/discover/artist/songs?at=ytmusic:UCburial0000000000000000", None).await;
    assert_eq!(plays(&page), ["Archangel: hit", "Raver: hit"], "a page of nobody here: {page}");

    let nobody = World::new(false).await;
    let artists = nobody.call("GET", "/api/library/artists", None).await;
    let id = artists["items"][0]["id"].as_str().unwrap();
    let known = nobody.call("GET", &format!("/api/discover/artist/songs?at=chorus:{id}"), None).await;
    assert_eq!(known["songs"], json!([]), "nobody can tell");
}

/// A provider's artist opens chorus's own page of that name (owner, 2026-12-14): the library's when it
/// knows the name, else every album the providers have to it. Bandcamp's artists have no page to read.
#[tokio::test]
async fn an_artist_known_by_name_has_one_page() {
    let w = World::with(None, &[("MPREb_untrue01", "Untrue"), ("MPREb_tunes0001", "Tunes")]).await;
    let ours = w.call("GET", "/api/discover/artist?at=name:burial", None).await;
    assert!(ours["at"].as_str().unwrap().starts_with("chorus:"), "{ours}");

    let dir = tempfile::tempdir().unwrap();
    let store = common::store(dir.path()).await;
    let mut tx = store.write().await.unwrap();
    let bob = tx.create_user(&chorus_domain::user::UserName::parse("bob").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let key = common::session(&store, bob).await;
    let mut state = common::state(store, dir.path(), Deployment::local(), false);
    state.discover = w.state.discover.clone();
    let app = router(Arc::new(state));
    let (status, page) = common::call(&app, req("GET", "/api/discover/artist?at=name:Burial", &key, None)).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let page = json_of(&page);
    let mut titles: Vec<&str> =
        page["albums"].as_array().unwrap().iter().map(|a| a["title"].as_str().unwrap()).collect();
    titles.sort_unstable();
    assert_eq!(titles, ["Tunes", "Untrue"], "each album once: {page}");
    let songs = common::call(&app, req("GET", "/api/discover/artist/songs?at=name:Burial", &key, None)).await;
    assert_eq!(songs.0, StatusCode::OK, "{}", songs.1);
    let songs = json_of(&songs.1);
    let titles: Vec<_> = songs["songs"].as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Archangel", "Raver"], "by the name too: {songs}");
    let (status, _) = common::call(&app, req("GET", "/api/discover/artist?at=name:Nobody", &key, None)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Known by one streamed song that is on none of the page's albums: the page is theirs all the same.
    let found = json_of(&common::call(&app, req("GET", "/api/discover/search?q=Archangel", &key, None)).await.1);
    let hit = json!({ "hit": found["hits"][0]["hit"] });
    let (status, text) = common::call(&app, req("POST", "/api/discover/materialise", &key, Some(&hit))).await;
    assert!(status.is_success(), "{text}");
    let page = json_of(&common::call(&app, req("GET", "/api/discover/artist?at=name:Burial", &key, None)).await.1);
    assert!(page["at"].as_str().unwrap().starts_with("chorus:"), "{page}");
    let titles: Vec<_> = page["albums"].as_array().unwrap().iter().map(|a| a["title"].as_str().unwrap()).collect();
    assert!(titles.contains(&"Tunes") && titles.contains(&"Untrue"), "{page}");
}

/// The page of an artist nobody here has says who of the library is near them, but not to a guest.
#[tokio::test]
async fn an_unknown_artist_stands_near_those_of_the_library() {
    let w = World::with(None, &[("MPREb_untrue01", "Untrue")]).await;
    let store = &w.state.store;
    let kode9: Mbid<Artist> = Mbid::parse("22222222-2222-4222-8222-222222222222").unwrap();
    let mut f = file("Sync/Kode9/Memories/01.opus", "Glass", 1, Codec::Opus);
    for a in f.tags.artists.iter_mut().chain(&mut f.tags.album_artists) {
        (a.name, a.mbid) = ("Kode9".into(), Some(kode9));
    }
    add_file(store, &f).await;
    let artist = |id: &str| RecordRef::new(Source::MusicBrainz, RecordKind::Artist, id).unwrap();
    let burial = RelatedRecord {
        relation: Related::Similar,
        reference: artist("11111111-1111-4111-8111-111111111111"),
        name: "Burial".into(),
        credited_as: None,
        share: Share::of(1, 1),
    };
    let mut tx = store.write().await.unwrap();
    tx.put_record(&Record {
        reference: artist(&kode9.to_string()),
        facts: Facts::default(),
        tracks: vec![],
        stated: vec![],
        related: vec![burial],
        payload: "{}".into(),
    })
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let page = "/api/discover/artist?at=ytmusic:UCburial0000000000000000";
    let near = w.call("GET", page, None).await["near"].clone();
    assert_eq!((near.as_array().unwrap().len(), &near[0]["name"]), (1, &json!("Kode9")), "{near}");
    assert!(near[0]["id"].is_string(), "{near}");

    let alice = store.user_by_name("alice").await.unwrap().unwrap().id;
    let mut tx = store.write().await.unwrap();
    tx.set_guest(alice, true).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(w.call("GET", page, None).await["near"], json!([]), "whose library it is, isn't told");
}

/// A source that knows one artist, who has these fields.
fn knows(reference: RecordRef, says: &[(ArtistField, &str)]) -> Arc<FixedSource> {
    let say = |(field, value): &(ArtistField, &str)| Stated {
        field: FieldId::Artist(*field),
        value: (*value).into(),
        share: Share::FULL,
    };
    let (facts, stated) = (Facts::default(), says.iter().map(say).collect());
    let record = Record { reference, facts, tracks: vec![], stated, related: vec![], payload: "{}".into() };
    Arc::new(FixedSource { record })
}

/// The text about an artist nobody here has, where MusicBrainz's record leads to one; everywhere else
/// there is quietly nothing, and no provider is asked for a page nobody opened.
#[tokio::test]
async fn an_artist_who_is_not_here_has_a_text() {
    let w = World::new(false).await;
    let artist = |source, id| RecordRef::new(source, RecordKind::Artist, id).unwrap();
    let page = "wikipedia https://en.wikipedia.org/wiki/Kode9";
    let dir = tempfile::tempdir().unwrap();
    let mut state = common::state(w.state.store.clone(), dir.path(), Deployment::local(), false);
    state.discover = w.state.discover.clone();
    state.ports = Ports::none().with_metadata(Metadata::new(
        w.state.store.clone(),
        vec![
            knows(
                artist(Source::MusicBrainz, MBID),
                &[(ArtistField::Link, "wikidata https://www.wikidata.org/wiki/Q9")],
            ),
            knows(
                artist(Source::Wikidata, "Q9"),
                &[(ArtistField::Biography, "Runs Hyperdub."), (ArtistField::Link, page)],
            ),
        ],
    ));
    let app = router(Arc::new(state));
    let ask = async |uri: &str| common::call(&app, req("GET", uri, &w.key, None)).await;

    let (status, info) = ask(&format!("/api/discover/artist/info?at=musicbrainz:{MBID}")).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    let info = json_of(&info);
    let text = &info["text"];
    assert_eq!((&text["text"], &text["source"]), (&json!("Runs Hyperdub."), &json!("wikidata")), "{info}");
    assert_eq!((&text["page"], &text["licence"]), (&json!(page.split(' ').nth(1)), &json!("CC BY-SA 4.0")));
    assert_eq!((&info["mbid"], &info["links"][0]["kind"]), (&json!(MBID), &json!("wikipedia")));

    for uri in [
        "/api/discover/artist/info?at=ytmusic:UCburial0000000000000000",
        "/api/discover/album/info?at=ytmusic:MPREb_other001",
        "/api/discover/album/info?at=musicbrainz:22222222-2222-4222-8222-222222222222",
    ] {
        let (status, none) = ask(uri).await;
        let none = json_of(&none);
        assert_eq!((status, &none["text"], &none["links"]), (StatusCode::OK, &Value::Null, &json!([])), "{uri}");
    }
    assert_eq!(ask("/api/discover/artist/info?at=nonsense").await.0, StatusCode::BAD_REQUEST);
}

/// A band that isn't here names its members: the one who is here by the library's page, and that is where
/// a source's page of them leads too.
#[tokio::test]
async fn a_bands_member_who_is_here_opens_the_librarys_page() {
    const BAND: &str = "33333333-3333-4333-8333-333333333333";
    let w = World::new(false).await;
    let store = &w.state.store;
    let kode9: Mbid<Artist> = Mbid::parse("22222222-2222-4222-8222-222222222222").unwrap();
    let mut f = file("Sync/Kode9/Memories/01.opus", "Glass", 1, Codec::Opus);
    for a in f.tags.artists.iter_mut().chain(&mut f.tags.album_artists) {
        (a.name, a.mbid) = ("Kode9".into(), Some(kode9));
    }
    add_file(store, &f).await;
    let artist = |id: &str| RecordRef::new(Source::MusicBrainz, RecordKind::Artist, id).unwrap();
    let member = |name: &str, id: &str| RelatedRecord {
        relation: Related::Member,
        reference: artist(id),
        name: name.into(),
        credited_as: None,
        share: Share::FULL,
    };
    let mut band = Arc::unwrap_or_clone(knows(artist(BAND), &[]));
    band.record.related = vec![member("Kode9", &kode9.to_string()), member("Spaceape", MBID)];
    let dir = tempfile::tempdir().unwrap();
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    state.discover = w.state.discover.clone();
    state.ports = Ports::none().with_metadata(Metadata::new(store.clone(), vec![Arc::new(band)]));
    let app = router(Arc::new(state));
    let ask = async |uri: String| json_of(&common::call(&app, req("GET", &uri, &w.key, None)).await.1);

    let info = ask(format!("/api/discover/artist/info?at=musicbrainz:{BAND}")).await;
    assert_eq!((&info["members"][0]["name"], &info["members"][1]["name"]), (&json!("Kode9"), &json!("Spaceape")));
    assert_eq!(info["members"][1]["at"], json!(format!("musicbrainz:{MBID}")), "{info}");
    let here = info["members"][0]["at"].clone();
    assert!(here.as_str().unwrap().starts_with("chorus:"), "{info}");
    let page = ask(format!("/api/discover/artist?at=musicbrainz:{kode9}")).await;
    assert_eq!((&page["at"], &page["name"]), (&here, &json!("Kode9")), "{page}");

    let alice = store.user_by_name("alice").await.unwrap().unwrap().id;
    let mut tx = store.write().await.unwrap();
    tx.set_guest(alice, true).await.unwrap();
    tx.commit().await.unwrap();
    let info = ask(format!("/api/discover/artist/info?at=musicbrainz:{BAND}")).await;
    assert_eq!(info["members"][0]["at"], json!(format!("musicbrainz:{kode9}")), "who is here, a guest isn't told");
}

/// The owner has Untrue and Burial; to a guest these pages are the provider's and the source's alone,
/// and so are the words of a song both reached.
#[tokio::test]
async fn a_guests_pages_know_nothing_of_the_library() {
    let w = World::with(Some("Untrue"), &[("MPREb_untrue01", "Untrue")]).await;
    let pages = [format!("/api/discover/album?at={PAGE}"), format!("/api/discover/album?at=musicbrainz:{MBID}")];
    let named = "/api/discover/artist?at=name:Burial";
    let before = w.call("GET", &pages[0], None).await;
    assert_eq!(rows(&before), ["Archangel: ours", "Raver: hit"], "what this is about: {before}");
    assert!(before["ours"].is_string());
    let artist = w.call("GET", named, None).await["at"].clone();
    assert!(artist.as_str().unwrap().starts_with("chorus:"), "{artist}");

    let store = &w.state.store;
    let alice = store.user_by_name("alice").await.unwrap().unwrap().id;
    let mut tx = store.write().await.unwrap();
    tx.set_guest(alice, true).await.unwrap();
    tx.commit().await.unwrap();

    let album_of = async |uri: &str| w.call("GET", uri, None).await;
    let (theirs, record) = (album_of(&pages[0]).await, album_of(&pages[1]).await);
    assert_eq!(rows(&theirs), ["Archangel: hit", "Raver: hit"], "{theirs}");
    assert_eq!(rows(&record), ["Archangel: find", "Raver: find", "Nobody Has This: find"], "{record}");
    assert_eq!((&theirs["ours"], &record["ours"]), (&Value::Null, &Value::Null));
    let page = w.call("GET", named, None).await;
    assert!(page["at"].as_str().unwrap().starts_with("ytmusic:"), "{page}");
    assert_eq!((&page["albums"][0]["ours"], &page["albums"][0]["held"]), (&Value::Null, &json!(0)), "{page}");
    let songs = format!("/api/discover/artist/songs?at={}", page["at"].as_str().unwrap());
    let known = w.call("GET", &songs, None).await;
    assert!(known["songs"].as_array().unwrap().iter().all(|s| s["play"]["kind"] == "hit"), "{known}");
    let find = json!({ "id": record["tracks"][1]["play"]["id"] });
    assert_eq!(w.call("POST", "/api/discover/find", Some(find)).await["outcome"], "found");
    words_of_a_shared_song(&w, &theirs["tracks"][0]["play"]["id"]).await;
}

async fn words_of_a_shared_song(w: &World, hit: &Value) {
    let store = &w.state.store;
    let uid = store.uid_of(w.archangel).await.unwrap().unwrap();
    let lyrics = format!("/api/library/recordings/{uid}/lyrics");
    let words = |text: &str| Version::from_text(text, LyricsKind::Original, None).unwrap();
    let mut tx = store.write().await.unwrap();
    tx.replace_fetched_lyrics(w.archangel, LyricsSource::User, &[words("typed by the owner")]).await.unwrap();
    tx.commit().await.unwrap();

    let placed = w.call("POST", "/api/discover/materialise", Some(json!({ "hit": hit }))).await;
    assert_eq!(placed["track"]["recording"], json!(uid), "the owner's song, or this shows nothing");
    assert_eq!((&placed["track"]["album"], &placed["owned_song"]), (&json!("Untrue"), &json!(false)));
    assert_eq!(w.call("GET", &lyrics, None).await["versions"], json!([]));
    let mut tx = store.write().await.unwrap();
    tx.replace_fetched_lyrics(w.archangel, LyricsSource::Lrclib, &[words("found by anybody")]).await.unwrap();
    tx.commit().await.unwrap();
    let shown = w.call("GET", &lyrics, None).await["versions"].clone();
    assert_eq!((shown.as_array().unwrap().len(), &shown[0]["source"]), (1, &json!("lrclib")), "{shown}");

    // The words in the owner's file are shown as found, not as a file's.
    let scan = store.begin_scan(DIR).await.unwrap();
    let file = file("Sync/Burial/Untrue/02.opus", "Archangel", 2, Codec::Opus).path;
    let mut tx = store.write().await.unwrap();
    tx.replace_fetched_lyrics(w.archangel, LyricsSource::Lrclib, &[]).await.unwrap();
    tx.replace_embedded_lyrics(scan, &file, &[words("[00:01.00] of the file")]).await.unwrap();
    tx.commit().await.unwrap();
    let shown = w.call("GET", &lyrics, None).await["versions"].clone();
    assert_eq!((shown.as_array().unwrap().len(), &shown[0]["source"]), (1, &json!("lrclib")), "{shown}");
    let track = placed["track"]["id"].as_str().unwrap();
    assert_eq!(w.call("GET", &format!("/api/library/tracks/{track}/waveform"), None).await["levels"], json!([]));
}

/// Its own search finds none of these songs: the provider writes them in another script [G-170].
#[tokio::test]
async fn a_saved_albums_songs_are_known_by_the_whole_list() {
    let dir = tempfile::tempdir().unwrap();
    let store = common::store(dir.path()).await;
    let mut tx = store.write().await.unwrap();
    let alice = tx.create_user(&chorus_domain::user::UserName::parse("alice").unwrap(), false).await.unwrap();
    tx.commit().await.unwrap();
    let key = common::session(&store, alice).await;
    let theirs = ["朝", "昼", "夕", "夜", "夢"];
    let ours = ["Morning", "Noon", "Evening", "Night", "Dream"];
    let lengths = [200, 310, 95, 244, 420];
    let ids: Vec<String> = (0..5).map(|i| format!("bylistsong{i}")).collect();
    let rows: Vec<(&str, &str, &str, u64)> =
        (0..5).map(|i| (ids[i].as_str(), theirs[i], "Burial", lengths[i] + 1)).collect();
    let mut canned = Canned::ytmusic(&rows);
    canned.album = Some(RemoteAlbum {
        target: AlbumRef::parse(ProviderId::YtMusic, "MPREb_untrue01").unwrap(),
        title: "One Day".into(),
        artists: vec!["Burial".into()],
        year: None,
        album_type: Some("Album".into()),
        thumbnail: None,
        tracks: canned.rows.clone(),
        tags: Vec::new(),
    });
    let songs: Vec<(&str, u64)> = (0..5).map(|i| (ours[i], lengths[i] * 1000)).collect();
    let source = FixedSource::release(MBID, "One Day", "Burial", &songs).unwrap();
    let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
    state.discover = Discover::new(vec![Arc::new(canned)], None);
    state.ports = Ports::none().with_metadata(Metadata::new(store, vec![Arc::new(source)]));
    let s = Arc::new(state);
    let app = router(s.clone());
    let at = json!({ "at": format!("musicbrainz:{MBID}") });
    // One of them alone, as somebody presses it on the album's page.
    let uri = format!("/api/discover/album?at=musicbrainz:{MBID}");
    let page = json_of(&common::call(&app, req("GET", &uri, &key, None)).await.1);
    let find = json!({ "id": page["tracks"][3]["play"]["id"] });
    let found = json_of(&common::call(&app, req("POST", "/api/discover/find", &key, Some(&find))).await.1);
    assert_eq!((&found["outcome"], &found["offers"][0]["title"]), (&json!("found"), &json!("夜")), "{found}");

    let (status, text) = common::call(&app, req("POST", "/api/discover/save", &key, Some(&at))).await;
    assert_eq!((status, &json_of(&text)["left"]), (StatusCode::OK, &json!(5)), "{text}");
    let whole = Services::new(&s.store).whole(&s.discover, s.ports.metadata.as_ref(), &s.art, &s.key);
    assert!(whole.look_for_saved(FAR).await.unwrap());
    for id in ids {
        let stream = format!("ytmusic:{id}").parse().unwrap();
        assert!(s.store.recording_of_stream(&stream).await.unwrap().is_some(), "{id}");
    }
}

/// What a search or an artist's page shows first is there before it is opened, and only of the last one looked at.
#[tokio::test]
async fn an_album_found_is_loaded_before_it_is_opened() {
    let w = World::new(false).await;
    let page = AlbumRef::parse(ProviderId::YtMusic, "MPREb_untrue01").unwrap();
    let loaded = async |secs: u64| {
        for _ in 0..secs * 10 {
            if w.state.discover.has_album(&page) {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        false
    };
    w.call("GET", "/api/discover/search?q=untrue", None).await;
    assert!(!w.state.discover.has_album(&page), "whoever still types isn't searching yet");
    assert!(loaded(20).await);
}
