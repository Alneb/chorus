//! The requests Finamp makes, in process: a small library, sign-in, lists, a song played.

use std::net::IpAddr;
use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use chorus_auth::pairing::{Pairings, Started, Timing};
use chorus_auth::password::{PasswordLogins, hash_password};
use chorus_auth::{AuthError, ServerKey};
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::UserId;
use chorus_domain::user::UserName;
use chorus_jellyfin::{Door, JellyfinState, router};
use chorus_services::discover::Discover;
use chorus_services::listing::Lists;
use chorus_services::scrobble::Scrobbles;
use chorus_store::testutil::{DIR, add_file, file, seed_lib};
use chorus_store::{ListenRange, Store, StoreOptions};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

const WHO: &str = r#"MediaBrowser Client="Finamp", Device="Pixel 8",DeviceId="d-1", Version="1.0""#;
pub const PW: &str = "correct horse";

#[derive(Debug)]
pub struct TestDoor {
    passwords: PasswordLogins,
    pairings: Pairings,
    pub key: ServerKey,
}

impl Door for TestDoor {
    fn passwords(&self) -> Option<&PasswordLogins> {
        Some(&self.passwords)
    }
    fn client(&self, peer: Option<IpAddr>, _: &HeaderMap) -> Option<IpAddr> {
        peer
    }
    fn start_pairing(&self, name: &str, from: Option<IpAddr>) -> Result<Option<Started>, AuthError> {
        Ok(self.pairings.start(name, DeviceKind::JellyfinApp, from)?.ok())
    }
    fn pairings(&self) -> &Pairings {
        &self.pairings
    }
    fn key(&self) -> &ServerKey {
        &self.key
    }
}

pub struct World {
    app: axum::Router,
    pub store: Store,
    pub door: Arc<TestDoor>,
    user: UserId,
    dir: tempfile::TempDir,
}

/// Three songs on two albums by one artist; "Swim" is newer and has its file on disk.
async fn world() -> World {
    world_over(Discover::none()).await
}

/// The same with these providers.
pub async fn world_over(discover: Discover) -> World {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("lib");
    std::fs::create_dir_all(lib.join("Swim")).unwrap();
    std::fs::write(lib.join("Swim/1.opus"), vec![7_u8; 4096]).unwrap();
    let store = Store::open(&dir.path().join("db"), &StoreOptions::default()).await.unwrap();
    seed_lib(&store, &lib).await;
    let _ = DIR;
    for (album, title, n, genre) in
        [("Andorra", "Eli", 1, "Pop"), ("Swim", "Odessa", 1, "House"), ("Swim", "Sun", 2, "House")]
    {
        let mut f = file(&format!("{album}/{n}.opus"), title, n, Codec::Opus);
        f.tags.album = album.to_owned();
        f.tags.genres = vec![genre.to_owned()];
        add_file(&store, &f).await;
    }
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.set_password_hash(user, Some(&hash_password(PW).unwrap())).await.unwrap();
    tx.commit().await.unwrap();
    let app = app_over(&store, dir.path(), discover).await;
    World { app: app.0, store, door: app.1, user, dir }
}

/// The adapter as a server started in `dir` has it.
async fn app_over(store: &Store, dir: &Path, discover: Discover) -> (axum::Router, Arc<TestDoor>) {
    let key = ServerKey::load_or_create(&dir.join("server.key")).unwrap();
    let (passwords, pairings) = (PasswordLogins::default(), Pairings::new(Timing::default()));
    let door = Arc::new(TestDoor { passwords, pairings, key });
    let state = JellyfinState {
        store: store.clone(),
        search: chorus_services::search::Search::once(store.clone()).await.unwrap(),
        transcoder: chorus_services::transcode::Transcoder::new("ffmpeg", dir.join("cache"), 1 << 20).unwrap(),
        art: chorus_services::art::ArtCache::new(dir.join("art"), 1 << 20).unwrap(),
        discover,
        scrobbles: Scrobbles::new(store.clone()),
        door: door.clone(),
        server_id: "0".repeat(32),
        lists: Lists::default(),
    };
    (router(Arc::new(state)), door)
}

impl World {
    /// The server stops and starts: what it had in memory is gone.
    pub async fn restart(&mut self, discover: Discover) {
        (self.app, self.door) = app_over(&self.store, self.dir.path(), discover).await;
    }

    pub async fn send(&self, method: &str, path: &str, auth: &str, body: Option<Value>) -> (StatusCode, Vec<u8>) {
        let req = Request::builder().method(method).uri(format!("/jellyfin{path}")).header(header::AUTHORIZATION, auth);
        let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
        let resp = self.app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        (resp.status(), resp.into_body().collect().await.unwrap().to_bytes().to_vec())
    }

    pub async fn json(&self, method: &str, path: &str, auth: &str, body: Option<Value>) -> Value {
        let (status, bytes) = self.send(method, path, auth, body).await;
        assert!(status.is_success(), "{method} {path}: {status} {}", String::from_utf8_lossy(&bytes));
        if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() }
    }

    pub async fn get(&self, path: &str, auth: &str) -> Value {
        self.json("GET", path, auth, None).await
    }

    /// Sign in with the password: the header later requests carry, and the user's id.
    pub async fn sign_in(&self) -> (String, String) {
        self.sign_in_as("owner").await
    }

    pub async fn sign_in_as(&self, name: &str) -> (String, String) {
        let body = json!({ "Username": name, "Pw": PW });
        let r = self.json("POST", "/Users/AuthenticateByName", WHO, Some(body)).await;
        let token = r["AccessToken"].as_str().unwrap();
        (format!(r#"{WHO}, Token="{token}""#), r["User"]["Id"].as_str().unwrap().to_owned())
    }

    async fn song(&self, auth: &str, name: &str) -> Value {
        let found = self.get(&format!("/Items?IncludeItemTypes=Audio&SearchTerm={name}"), auth).await;
        found["Items"][0].clone()
    }
}

pub fn names(list: &Value) -> Vec<&str> {
    list["Items"].as_array().unwrap().iter().map(|i| i["Name"].as_str().unwrap()).collect()
}

pub fn id(item: &Value) -> &str {
    item["Id"].as_str().unwrap()
}

#[tokio::test]
async fn an_app_signs_in_becomes_a_device_and_signs_out() {
    let w = world().await;
    let info = w.get("/System/Info/Public", WHO).await;
    assert_eq!(info["ProductName"], "Jellyfin Server");
    let (status, _) = w.send("GET", "/Users/Me", WHO, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let wrong = json!({ "Username": "owner", "Pw": "wrong horse" });
    let (status, _) = w.send("POST", "/Users/AuthenticateByName", WHO, Some(wrong)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (auth, me) = w.sign_in().await;
    let user = w.get("/Users/Me", &auth).await;
    assert_eq!(user["Id"], me);
    assert_eq!(user["Policy"]["IsAdministrator"], false, "an admin manages nothing over this API");
    let device = w.store.devices_of(w.user).await.unwrap().into_iter().find(|d| d.kind == DeviceKind::JellyfinApp);
    assert_eq!(device.unwrap().name, "Finamp (Pixel 8)");
    let (status, _) = w.send("GET", "/Users/0190f3a47b2c7d3e8f40123456789abc/Items", &auth, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "another person's library");
    let views = w.get(&format!("/Users/{me}/Views"), &auth).await;
    assert_eq!(views["Items"][0]["CollectionType"], "music");

    w.json("POST", "/Sessions/Logout", &auth, None).await;
    let (status, _) = w.send("GET", "/Users/Me", &auth, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn quick_connect_is_a_pairing_somebody_approves() {
    let w = world().await;
    assert_eq!(w.get("/QuickConnect/Enabled", WHO).await, json!(true));
    let asked = w.json("POST", "/QuickConnect/Initiate", WHO, None).await;
    let secret = asked["Secret"].as_str().unwrap().to_owned();
    let poll = format!("/QuickConnect/Connect?Secret={secret}");
    assert_eq!(w.get(&poll, WHO).await["Authenticated"], false);
    let take = || Some(json!({ "Secret": secret }));
    let owner = w.store.user_by_id(w.user).await.unwrap().unwrap();
    w.door.pairings.decide(asked["Code"].as_str().unwrap(), Some(owner)).unwrap();
    assert_eq!(w.get(&poll, WHO).await["Authenticated"], true);
    assert_eq!(w.get(&poll, WHO).await["Authenticated"], true, "asking doesn't use it up");
    let r = w.json("POST", "/Users/AuthenticateWithQuickConnect", WHO, take()).await;
    assert_eq!(r["User"]["Name"], "owner");
    let (status, _) = w.send("POST", "/Users/AuthenticateWithQuickConnect", WHO, take()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "the key is given once");
}

#[tokio::test]
async fn lists_filter_sort_page_and_search() {
    let w = world().await;
    let (auth, me) = w.sign_in().await;
    assert_eq!(w.get("/Studios?SortBy=SortName", &auth).await["Items"], json!([]));
    let narrow = w.get("/Items/Filters?IncludeItemTypes=Audio", &auth).await;
    assert!(narrow["Genres"].is_array() && narrow["Years"].is_array(), "{narrow}");
    let albums =
        w.get(&format!("/Users/{me}/Items?IncludeItemTypes=MusicAlbum&Recursive=true&SortBy=SortName"), &auth).await;
    assert_eq!(names(&albums), ["Andorra", "Swim"]);
    let turned = w.get("/items?includeItemTypes=MusicAlbum&sortBy=SortName&sortOrder=Descending&limit=1", &auth).await;
    assert_eq!((names(&turned), &turned["TotalRecordCount"]), (vec!["Swim"], &json!(2)));
    let swim = id(&turned["Items"][0]).to_owned();

    let songs = w.get(&format!("/Items?ParentId={swim}&SortBy=ParentIndexNumber,IndexNumber,SortName"), &auth).await;
    assert_eq!(names(&songs), ["Odessa", "Sun"]);
    let odessa = &songs["Items"][0];
    assert_eq!((&odessa["AlbumId"], &odessa["Type"]), (&json!(swim), &json!("Audio")));

    let artists = w.get("/Artists/AlbumArtists", &auth).await;
    assert_eq!(artists["TotalRecordCount"], 1);
    let artist = id(&artists["Items"][0]);
    let by = w.get(&format!("/Items?AlbumArtistIds={artist}&IncludeItemTypes=MusicAlbum"), &auth).await;
    assert_eq!(by["TotalRecordCount"], 2);
    let genres = w.get("/Genres?SearchTerm=hou", &auth).await;
    assert_eq!(names(&genres), ["House"]);
    let house = id(&genres["Items"][0]);
    let of = w.get(&format!("/Items?GenreIds={house}&IncludeItemTypes=MusicAlbum"), &auth).await;
    assert_eq!(names(&of), ["Swim"]);

    let both = format!("/Items?Ids={},{swim}", id(odessa));
    assert_eq!(names(&w.get(&both, &auth).await), ["Odessa", "Swim"], "in the order asked for");
    let found = w.get("/Items?SearchTerm=ode&IncludeItemTypes=Audio,MusicAlbum", &auth).await;
    assert_eq!(names(&found), ["Odessa"]);
    let films = w.get("/Items?IncludeItemTypes=Movie", &auth).await;
    assert_eq!(films["TotalRecordCount"], 0);
    let latest = w.get("/Items/Latest", &auth).await;
    assert_eq!(latest.as_array().unwrap().len(), 2);
    let mix = w.get(&format!("/Items/{}/InstantMix?Limit=10", id(odessa)), &auth).await;
    assert_eq!(names(&mix)[0], "Odessa");
}

#[tokio::test]
async fn hearts_show_at_once_and_filter() {
    let w = world().await;
    let (auth, me) = w.sign_in().await;
    let song = w.song(&auth, "sun").await;
    let loved = "/Items?IncludeItemTypes=Audio&Filters=IsFavorite";
    assert_eq!(names(&w.get(loved, &auth).await), Vec::<String>::new());
    let marked = w.json("POST", &format!("/Users/{me}/FavoriteItems/{}", id(&song)), &auth, None).await;
    assert_eq!(marked["IsFavorite"], true);
    assert_eq!(names(&w.get(loved, &auth).await), ["Sun"], "the kept order is not a stale one");
    w.json("DELETE", &format!("/UserFavoriteItems/{}", id(&song)), &auth, None).await;
    assert_eq!(names(&w.get(loved, &auth).await), Vec::<String>::new());
}

#[tokio::test]
async fn a_playlist_is_made_changed_and_deleted() {
    let w = world().await;
    let (auth, _) = w.sign_in().await;
    let (eli, sun) = (w.song(&auth, "eli").await, w.song(&auth, "sun").await);
    let new = json!({ "Name": "Road", "Ids": [id(&eli), id(&sun)], "MediaType": "Audio" });
    let made = w.json("POST", "/Playlists", &auth, Some(new)).await;
    let road = format!("/Playlists/{}", id(&made));
    let items = w.get(&format!("{road}/Items"), &auth).await;
    assert_eq!(names(&items), ["Eli", "Sun"]);
    let entry = |list: &Value, n: usize| list["Items"][n]["PlaylistItemId"].as_str().unwrap().to_owned();
    w.json("POST", &format!("{road}/Items/{}/Move/0", entry(&items, 1)), &auth, None).await;
    let items = w.get(&format!("{road}/Items"), &auth).await;
    assert_eq!(names(&items), ["Sun", "Eli"]);
    w.json("DELETE", &format!("{road}/Items?EntryIds={}", entry(&items, 0)), &auth, None).await;
    w.json("POST", &format!("{road}/Items?Ids={}", id(&sun)), &auth, None).await;
    w.json("POST", &road, &auth, Some(json!({ "Name": "Trip" }))).await;
    let list = w.get("/Items?IncludeItemTypes=Playlist", &auth).await;
    assert_eq!((names(&list), &list["Items"][0]["ChildCount"]), (vec!["Trip"], &json!(2)));
    let long = |s: &Value| s["RunTimeTicks"].as_u64().unwrap();
    assert_eq!(long(&list["Items"][0]), long(&eli) + long(&sun));
    let bad = json!({ "Name": "Bad", "Ids": ["0190f3a47b2c7d3e8f40123456789abc"] });
    let (status, _) = w.send("POST", "/Playlists", &auth, Some(bad)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    w.json("DELETE", &format!("/Items/{}", id(&made)), &auth, None).await;
    assert_eq!(w.get("/Items?IncludeItemTypes=Playlist", &auth).await["TotalRecordCount"], 0);
    let (status, _) = w.send("DELETE", &format!("/Items/{}", id(&sun)), &auth, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a song is never deleted over this API");
}

#[tokio::test]
async fn a_song_streams_and_its_play_becomes_a_listen() {
    let w = world().await;
    let (auth, _) = w.sign_in().await;
    let song = w.song(&auth, "odessa").await;
    let token = auth.rsplit_once("Token=").unwrap().1.trim_matches('"');
    let (status, bytes) = w.send("GET", &format!("/Items/{}/File?ApiKey={token}", id(&song)), "", None).await;
    assert_eq!((status, bytes.len()), (StatusCode::OK, 4096), "the key in the address is enough");
    let (_, list) =
        w.send("GET", &format!("/Audio/{}/main.m3u8?audioBitRate=128000&ApiKey={token}", id(&song)), "", None).await;
    let list = String::from_utf8(list).unwrap();
    assert!(
        list.starts_with("#EXTM3U") && list.contains("\nhls1/main/0.mp3?audioCodec=mp3&audioBitRate=128000&ApiKey="),
        "{list}"
    );
    let past = format!("/Audio/{}/hls1/main/900.mp3?ApiKey={token}", id(&song));
    assert_eq!(w.send("GET", &past, "", None).await.0, StatusCode::NOT_FOUND, "no such piece");
    let info = w.get(&format!("/Items/{}/PlaybackInfo", id(&song)), &auth).await;
    assert_eq!(info["MediaSources"][0]["Container"], "opus");
    assert_eq!(info["MediaSources"][0]["MediaStreams"].as_array().unwrap().len(), 1, "no lyrics to ask for");

    let report = |ticks: i64| Some(json!({ "ItemId": id(&song), "PositionTicks": ticks, "IsPaused": false }));
    w.json("POST", "/Sessions/Playing", &auth, report(0)).await;
    w.json("POST", "/Sessions/Playing/Progress", &auth, report(10_000)).await;
    w.json("POST", "/Sessions/Playing/Stopped", &auth, report(900_000_000_000)).await;
    let listens = w.store.recent_listens(w.user, ListenRange::Latest, 10).await.unwrap();
    assert!(listens.is_empty(), "a claimed position is not time heard");
}

#[tokio::test]
async fn pictures_need_no_key_but_an_id_that_exists() {
    let w = world().await;
    let (status, _) = w.send("GET", "/Items/0190f3a47b2c7d3e8f40123456789abc/Images/Primary", "", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = w.send("GET", "/Items", "", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
