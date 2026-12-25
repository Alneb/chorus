//! Playlists at ListenBrainz over the API [G-069], with one on 127.0.0.1 in its place.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{Method, StatusCode, Uri};
use chorus_api::mode::Deployment;
use chorus_api::ports::{BoxFuture, LastFmSession, LinkError, Ports, SinkLinks, Unwired};
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::device::DeviceKind;
use chorus_domain::outbox::{BaseUrl, Sink};
use chorus_domain::playlist::{EntryHints, EntryMatch, Role};
use chorus_domain::secret::Secret;
use chorus_domain::user::UserName;
use chorus_store::testutil::store;
use chorus_store::{NewEntry, Place, Store};
use serde_json::{Value, json};

use crate::common::{self, req};

const ID: &str = "32eb8dad-da2e-4f70-bddf-be573556ae6c";
const SONG: &str = "13dd61c7-ce73-4e97-9f0c-9f0e53144411";

/// Accounts go to the server of the test, and every token is good there.
#[derive(Debug)]
struct Links(BaseUrl);

impl SinkLinks for Links {
    fn lastfm_available(&self) -> bool {
        false
    }

    fn default_url(&self, _: Sink) -> BaseUrl {
        self.0.clone()
    }

    fn check_lb_token<'a>(&'a self, _: &'a BaseUrl, _: &'a Secret<String>) -> BoxFuture<'a, Result<String, LinkError>> {
        Box::pin(async { Ok("rob".to_owned()) })
    }

    fn set_lastfm_app(&self, key: Secret<String>, secret: Secret<String>) -> BoxFuture<'_, Result<(), LinkError>> {
        Unwired.set_lastfm_app(key, secret)
    }

    fn lastfm_start<'a>(&'a self, url: &'a BaseUrl) -> BoxFuture<'a, Result<(String, String), LinkError>> {
        Unwired.lastfm_start(url)
    }

    fn lastfm_session<'a>(
        &'a self,
        url: &'a BaseUrl,
        token: &'a str,
    ) -> BoxFuture<'a, Result<Option<LastFmSession>, LinkError>> {
        Unwired.lastfm_session(url, token)
    }
}

struct World {
    app: Router,
    store: Store,
    /// `METHOD path` of what ListenBrainz was asked, and whether it is there.
    asked: Arc<Mutex<Vec<String>>>,
    down: Arc<Mutex<bool>>,
    me: String,
    friend: String,
    _dir: tempfile::TempDir,
}

/// Has one playlist, and takes whatever it is sent.
fn said(method: &Method, path: &str) -> String {
    if *method == Method::GET && path.ends_with(ID) {
        json!({ "playlist": { "title": "Rain", "creator": "ann", "track": [
            { "identifier": [format!("https://musicbrainz.org/recording/{SONG}")], "title": "Closer", "creator": "Nine Inch Nails" },
        ] } })
        .to_string()
    } else {
        json!({ "status": "ok", "playlist_mbid": ID }).to_string()
    }
}

impl World {
    /// `guest`: both are guests.
    async fn of(guest: bool) -> Self {
        let (store, dir) = store().await;
        let (asked, down) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(false)));
        let (log, off) = (asked.clone(), down.clone());
        let lb = Router::new().fallback(move |method: Method, uri: Uri| {
            log.lock().unwrap().push(format!("{method} {}", uri.path()));
            let status = if *off.lock().unwrap() { StatusCode::SERVICE_UNAVAILABLE } else { StatusCode::OK };
            let said = said(&method, uri.path());
            async move { (status, said) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = BaseUrl::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        tokio::spawn(async move { axum::serve(listener, lb).await.unwrap() });

        let mut keys = Vec::new();
        for name in ["me", "friend"] {
            let mut tx = store.write().await.unwrap();
            let user = tx.create_user(&UserName::parse(name).unwrap(), false).await.unwrap();
            tx.set_guest(user, guest).await.unwrap();
            tx.commit().await.unwrap();
            let device = register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap();
            keys.push(device.api_key.expose().to_owned());
        }
        let mut state = common::state(store.clone(), dir.path(), Deployment::local(), false);
        state.ports = Ports::new(Arc::new(Links(base)), Arc::new(Unwired));
        let (friend, me) = (keys.pop().unwrap(), keys.pop().unwrap());
        Self { app: router(Arc::new(state)), store, asked, down, me, friend, _dir: dir }
    }

    async fn call(&self, method: &str, uri: &str, key: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, text) = common::call(&self.app, req(method, uri, key, body.as_ref())).await;
        (status, serde_json::from_str(&text).unwrap_or_default())
    }

    /// A playlist of mine with a song MusicBrainz knows and one it doesn't, shared with my friend.
    async fn night(&self) -> String {
        let (_, made) = self.call("POST", "/api/playlists", &self.me, Some(json!({"name": "Night"}))).await;
        let users = self.store.users().await.unwrap();
        let of = |name: &str| users.iter().find(|u| u.user.name == name).unwrap().user.id;
        let list = self.store.playlists(of("me")).await.unwrap().remove(0).id;
        let song = |mbid: Option<&str>| NewEntry {
            matched: EntryMatch::Unresolved,
            hints: EntryHints {
                title: Some("Closer".into()),
                recording_mbid: mbid.map(str::to_owned),
                ..EntryHints::default()
            },
        };
        let mut tx = self.store.write().await.unwrap();
        tx.add_playlist_entries(of("me"), list, Place::End, &[song(Some(SONG)), song(None)]).await.unwrap();
        tx.set_playlist_member(of("me"), list, of("friend"), Some(Role::Editor)).await.unwrap();
        tx.commit().await.unwrap();
        format!("/api/playlists/{}", made["id"].as_str().unwrap())
    }
}

#[tokio::test]
async fn an_owner_puts_a_playlist_on_listenbrainz_and_takes_it_off() {
    for guest in [false, true] {
        an_owner_puts_a_playlist_on_listenbrainz_and_takes_it_off_for(World::of(guest).await).await;
    }
}

async fn an_owner_puts_a_playlist_on_listenbrainz_and_takes_it_off_for(w: World) {
    let night = w.night().await;
    let there = format!("{night}/listenbrainz");
    let (status, e) = w.call("PUT", &there, &w.me, Some(json!({}))).await;
    assert_eq!(
        (status, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("Connect your ListenBrainz account in Settings first."))
    );
    let token = json!({ "token": "not-real" });
    let connected = w.call("PUT", "/api/sinks/listenbrainz/token", &w.me, Some(token)).await;
    assert_eq!(connected.0, StatusCode::OK, "{connected:?}");

    let (status, _) = w.call("PUT", &there, &w.friend, Some(json!({"public": true}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "an editor is not its owner");
    let (status, on) = w.call("PUT", &there, &w.me, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{on}");
    assert_eq!(
        (on["public"].as_bool(), on["songs"].as_u64(), on["left_out"].as_u64()),
        (Some(false), Some(1), Some(1))
    );
    assert_eq!(on["address"], format!("https://listenbrainz.org/playlist/{ID}"));
    assert_eq!(w.call("GET", &night, &w.me, None).await.1["on_listenbrainz"], on);
    assert_eq!(w.call("GET", &night, &w.friend, None).await.1.get("on_listenbrainz"), None, "the owner's own affair");
    assert_eq!(*w.asked.lock().unwrap(), ["POST /1/playlist/create"]);

    *w.down.lock().unwrap() = true;
    let (status, e) = w.call("DELETE", &format!("{there}?delete=true"), &w.me, None).await;
    assert_eq!(
        (status, e["error"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("ListenBrainz does not answer. Try again later."))
    );
    // To leave it there, nobody has to answer.
    assert_eq!(w.call("DELETE", &there, &w.me, None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(w.call("DELETE", &there, &w.me, None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.call("GET", &night, &w.me, None).await.1.get("on_listenbrainz"), None);
}

#[tokio::test]
async fn a_playlist_of_listenbrainz_is_followed_and_says_where_it_is_from() {
    for guest in [false, true] {
        a_playlist_of_listenbrainz_is_followed_and_says_where_it_is_from_for(World::of(guest).await).await;
    }
}

async fn a_playlist_of_listenbrainz_is_followed_and_says_where_it_is_from_for(w: World) {
    let address = json!({ "address": format!("https://listenbrainz.org/playlist/{ID}") });
    let (status, made) = w.call("POST", "/api/playlists/follow", &w.me, Some(address.clone())).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    assert_eq!((made["name"].as_str(), made["entries"].as_u64()), (Some("Rain"), Some(1)));
    let follows = json!({ "address": address["address"], "by": "ann", "gone": false });
    assert_eq!(made["follows"], follows);
    let list = w.call("GET", "/api/playlists", &w.me, None).await.1;
    assert_eq!(list["playlists"][0]["follows"], follows);
    assert_eq!(w.call("POST", "/api/playlists/follow", &w.me, Some(address)).await.0, StatusCode::CONFLICT);

    let at = format!("/api/playlists/{}", made["id"].as_str().unwrap());
    let entry = w.call("GET", &at, &w.me, None).await.1["entries"][0]["id"].clone();
    let (status, _) = w.call("POST", &format!("{at}/entries/remove"), &w.me, Some(json!({"entries": [entry]}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, copy) = w.call("POST", &format!("{at}/copy"), &w.me, Some(json!({"name": "Mine"}))).await;
    assert_eq!((status, copy.get("follows")), (StatusCode::CREATED, None), "a copy is one's own");

    let elsewhere = json!({ "address": "https://example.org/playlist" });
    let (status, e) = w.call("POST", "/api/playlists/follow", &w.me, Some(elsewhere)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(e["error"], "This is not the address of a ListenBrainz playlist.");
}
