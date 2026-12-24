//! Playlists at ListenBrainz, with one on 127.0.0.1 that keeps what it is told.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use chorus_auth::ServerKey;
use chorus_domain::audio::Codec;
use chorus_domain::id::RecordingId;
use chorus_domain::playlist::EntryMatch;
use chorus_domain::user::UserName;
use chorus_store::testutil::{add_file, file, store};
use chorus_store::{NewAccount, Place};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::*;

const ID: &str = "32eb8dad-da2e-4f70-bddf-be573556ae6c";
const EXT: &str = "https://musicbrainz.org/doc/jspf#playlist";

fn mbid(n: u32) -> String {
    format!("{n:08}-0000-4000-8000-000000000000")
}

#[derive(Debug, Clone, Default)]
struct List {
    title: String,
    public: bool,
    /// (recording, title, artist)
    songs: Vec<(String, String, String)>,
}

#[derive(Debug, Default)]
struct Served {
    lists: BTreeMap<String, List>,
    /// `METHOD path`, as asked.
    asked: Vec<String>,
    /// Answer everything with this.
    down: Option<u16>,
}

/// A small ListenBrainz: one account, whose token is `token`.
#[derive(Debug, Clone)]
struct Fake {
    base: BaseUrl,
    served: Arc<Mutex<Served>>,
}

impl Fake {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = BaseUrl::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let served = Arc::new(Mutex::new(Served::default()));
        let fake = Self { base, served };
        let on = fake.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                on.answer(stream).await;
            }
        });
        fake
    }

    async fn answer(&self, mut stream: TcpStream) {
        let (mut got, mut part) = (Vec::new(), [0; 4096]);
        let (head, body) = loop {
            let n = stream.read(&mut part).await.unwrap();
            assert!(n > 0, "a request was cut off");
            got.extend_from_slice(&part[..n]);
            let text = String::from_utf8_lossy(&got);
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                let head = head.to_lowercase();
                let long = head.lines().find_map(|l| l.strip_prefix("content-length: ")?.parse().ok()).unwrap_or(0);
                if body.len() >= long {
                    break (head, body.to_owned());
                }
            }
        };
        let (status, said) = self.served.lock().unwrap().say(&head, &body);
        let said = said.to_string();
        let answer = format!(
            "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}",
            said.len()
        );
        stream.write_all(answer.as_bytes()).await.unwrap();
    }

    fn put(&self, id: &str, title: &str, public: bool, songs: &[(u32, &str)]) {
        let songs = songs.iter().map(|(n, t)| (mbid(*n), (*t).to_owned(), "Burial".to_owned())).collect();
        self.served.lock().unwrap().lists.insert(id.into(), List { title: title.into(), public, songs });
    }

    fn list(&self, id: &str) -> Option<List> {
        self.served.lock().unwrap().lists.get(id).cloned()
    }

    fn songs(&self, id: &str) -> Vec<String> {
        self.list(id).unwrap().songs.into_iter().map(|s| s.0).collect()
    }

    fn down(&self, status: Option<u16>) {
        self.served.lock().unwrap().down = status;
    }

    /// What was asked since the last time.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.served.lock().unwrap().asked)
    }
}

impl Served {
    fn say(&mut self, head: &str, body: &str) -> (u16, Value) {
        let mut line = head.lines().next().unwrap().split(' ');
        let (method, path) = (line.next().unwrap(), line.next().unwrap());
        let path = path.split('?').next().unwrap();
        self.asked.push(format!("{method} {path}"));
        if let Some(status) = self.down {
            return (status, json!({ "error": "no" }));
        }
        let mine = head.contains("authorization: token token");
        let body: Value = serde_json::from_str(body).unwrap_or_default();
        let ok = (200, json!({ "status": "ok" }));
        let parts: Vec<&str> = path.trim_start_matches("/1/playlist/").split('/').collect();
        if parts == ["create"] {
            assert!(mine);
            let id = format!("{:08}-1111-4000-8000-000000000000", self.lists.len());
            let songs = songs_in(&body);
            let list =
                List { title: title_in(&body), public: body["playlist"]["extension"][EXT]["public"] == true, songs };
            self.lists.insert(id.clone(), list);
            return (200, json!({ "status": "ok", "playlist_mbid": id }));
        }
        let id = if parts[0] == "edit" { parts[1] } else { parts[0] };
        let Some(list) = self.lists.get_mut(id).filter(|l| l.public || mine) else {
            return (404, json!({ "code": 404, "error": "Cannot find playlist" }));
        };
        match parts[..] {
            [_] => {
                let track: Vec<_> = list
                    .songs
                    .iter()
                    .map(|(m, t, a)| json!({ "identifier": [format!("https://musicbrainz.org/recording/{m}")], "title": t, "creator": a }))
                    .collect();
                let own = json!({ "public": list.public, "creator": "rob" });
                return (
                    200,
                    json!({ "playlist": { "title": list.title, "creator": "rob", "track": track, "extension": { EXT: own } } }),
                );
            }
            ["edit", _] => {
                list.title = title_in(&body);
                list.public = body["playlist"]["extension"][EXT]["public"] == true;
            }
            [_, "item", "add", at] => {
                let at: usize = at.parse().unwrap();
                list.songs.splice(at..at, songs_in(&body));
            }
            [_, "item", "delete"] => {
                let n = |k: &str| usize::try_from(body[k].as_u64().unwrap()).unwrap();
                list.songs.drain(n("index")..n("index") + n("count"));
            }
            [_, "delete"] => {
                self.lists.remove(id);
            }
            _ => panic!("asked for {path}"),
        }
        ok
    }
}

fn title_in(body: &Value) -> String {
    body["playlist"]["title"].as_str().unwrap().to_owned()
}

fn songs_in(body: &Value) -> Vec<(String, String, String)> {
    let id = |t: &Value| t["identifier"][0].as_str().unwrap().rsplit('/').next().unwrap().to_owned();
    body["playlist"]["track"].as_array().unwrap().iter().map(|t| (id(t), String::new(), String::new())).collect()
}

struct World {
    store: Store,
    lb: Fake,
    sealer: Sealer,
    me: UserId,
    raver: RecordingId,
    dir: tempfile::TempDir,
}

impl World {
    async fn new() -> Self {
        let (store, dir) = store().await;
        let mut f = file("Burial/1.opus", "Raver", 1, Codec::Opus);
        f.tags.recording_mbid = Some(chorus_domain::id::Mbid::parse(&mbid(1)).unwrap());
        let raver = add_file(&store, &f).await.0;
        let mut tx = store.write().await.unwrap();
        let me = tx.create_user(&UserName::parse("me").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        let sealer = Sealer::for_sinks(&ServerKey::load_or_create(&dir.path().join("server.key")).unwrap());
        Self { store, lb: Fake::start().await, sealer, me, raver, dir }
    }

    async fn connect(&self, token: &str) -> ScrobbleAccountId {
        let (user, protocol, base_url) = (self.me, Sink::ListenBrainz, &self.lb.base);
        let sealed = self.sealer.seal_sink(user, protocol, base_url, &Secret::new(token.to_owned())).unwrap();
        let new = NewAccount { user, protocol, base_url, account_name: "rob", sealed: &sealed, backfill_since: None };
        let mut tx = self.store.write().await.unwrap();
        let (id, _) = tx.put_sink_account(&new).await.unwrap();
        tx.commit().await.unwrap();
        id
    }

    fn at(&self) -> ListenBrainz<'_> {
        Services::new(&self.store).listenbrainz(&self.sealer, &self.lb.base)
    }

    /// A playlist of mine with these songs; 0 has no recording.
    async fn list(&self, songs: &[u32]) -> PlaylistId {
        let mut tx = self.store.write().await.unwrap();
        let p = tx.create_playlist(self.me, None, "Night").await.unwrap();
        tx.commit().await.unwrap();
        self.add(p, songs).await;
        p
    }

    async fn add(&self, p: PlaylistId, songs: &[u32]) {
        let one = |n: &u32| NewEntry {
            matched: EntryMatch::Unresolved,
            hints: EntryHints {
                title: Some(format!("Song {n}")),
                recording_mbid: (*n > 0).then(|| mbid(*n)),
                ..EntryHints::default()
            },
        };
        let songs: Vec<_> = songs.iter().map(one).collect();
        let mut tx = self.store.write().await.unwrap();
        tx.add_playlist_entries(self.me, p, Place::End, &songs).await.unwrap();
        tx.commit().await.unwrap();
    }

    async fn titles(&self, p: PlaylistId) -> Vec<String> {
        let rows = self.store.playlist_entries(self.me, p).await.unwrap();
        rows.into_iter().map(|e| e.hints.title.unwrap_or_default()).collect()
    }
}

/// So many minutes from now.
fn in_minutes(n: i64) -> UnixMs {
    UnixMs(now().0 + n * MINUTE_MS)
}

fn why(e: &LbError) -> &str {
    match e {
        LbError::Service(ServiceError::Refused(why) | ServiceError::Conflict(why)) => why,
        LbError::Away(why) => why,
        e => panic!("{e:?}"),
    }
}

#[tokio::test]
async fn a_playlist_goes_to_listenbrainz_and_is_kept_up_to_date() {
    let w = World::new().await;
    let p = w.list(&[1, 0, 2]).await;
    let none = w.at().put(w.me, p, false).await.unwrap_err();
    assert_eq!(why(&none), "Connect your ListenBrainz account in Settings first.");
    w.connect("token").await;
    assert_eq!(w.at().keep_up(now()).await.unwrap(), 0);
    assert_eq!(w.lb.asked(), [] as [&str; 0], "nothing goes there by itself");

    let on = w.at().put(w.me, p, false).await.unwrap();
    assert_eq!((on.songs, on.left_out, on.public), (2, 1, false));
    let there = w.lb.list(&on.remote).unwrap();
    assert_eq!((there.title.as_str(), there.public), ("Night", false));
    assert_eq!(w.lb.songs(&on.remote), [mbid(1), mbid(2)]);
    assert_eq!(w.lb.asked().len(), 1);

    // Nothing changed: nothing is asked. A song more: one look and one addition.
    assert_eq!(w.at().keep_up(now()).await.unwrap(), 0);
    assert_eq!(w.lb.asked().len(), 0);
    w.add(p, &[3]).await;
    assert_eq!(w.at().keep_up(now()).await.unwrap(), 1);
    assert_eq!(w.lb.songs(&on.remote), [mbid(1), mbid(2), mbid(3)]);
    let to = |what: &str| format!("{what} /1/playlist/{}", on.remote);
    assert_eq!(w.lb.asked(), [to("get"), to("post") + "/item/add/2"]);

    // Made public there: a new name here leaves it so.
    w.lb.served.lock().unwrap().lists.get_mut(&on.remote).unwrap().public = true;
    let mut tx = w.store.write().await.unwrap();
    tx.rename_playlist(w.me, p, "Dusk").await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(w.at().keep_up(now()).await.unwrap(), 1);
    let there = w.lb.list(&on.remote).unwrap();
    assert_eq!((there.title.as_str(), there.public), ("Dusk", true));
    assert!(w.store.playlist_on_lb(p).await.unwrap().unwrap().public);
    let on = w.at().put(w.me, p, false).await.unwrap();
    assert!(!on.public && !w.lb.list(&on.remote).unwrap().public, "the same one, private again");
    assert_eq!(w.lb.served.lock().unwrap().lists.len(), 1);
}

#[tokio::test]
async fn taking_it_off_keeps_or_deletes_the_copy_there() {
    let w = World::new().await;
    w.connect("token").await;
    let (kept, deleted) = (w.list(&[1]).await, w.list(&[2]).await);
    let (a, b) = (w.at().put(w.me, kept, true).await.unwrap(), w.at().put(w.me, deleted, false).await.unwrap());
    w.at().take_off(w.me, kept, false).await.unwrap();
    assert!(w.lb.list(&a.remote).unwrap().public);

    w.lb.down(Some(503));
    let e = w.at().take_off(w.me, deleted, true).await.unwrap_err();
    assert_eq!(why(&e), "ListenBrainz does not answer. Try again later.");
    assert!(w.store.playlist_on_lb(deleted).await.unwrap().is_some(), "still on, as it is still there");
    w.lb.down(None);
    w.at().take_off(w.me, deleted, true).await.unwrap();
    assert!(w.lb.list(&b.remote).is_none());
    assert!(w.store.playlist_on_lb(deleted).await.unwrap().is_none());
    let again = w.at().take_off(w.me, deleted, true).await;
    assert!(matches!(again, Err(LbError::Service(ServiceError::NotFound(_)))), "{again:?}");

    let empty = w.list(&[0]).await;
    let e = w.at().put(w.me, empty, false).await.unwrap_err();
    assert!(why(&e).starts_with("None of its songs"), "{e}");
}

#[tokio::test]
async fn failures_wait_and_a_copy_deleted_there_is_not_made_again_by_itself() {
    let w = World::new().await;
    w.connect("token").await;
    let p = w.list(&[1]).await;
    let on = w.at().put(w.me, p, false).await.unwrap();
    w.add(p, &[2]).await;
    w.lb.down(Some(500));
    w.lb.asked();
    assert_eq!(w.at().keep_up(now()).await.unwrap(), 0);
    let failed = w.store.playlist_on_lb(p).await.unwrap().unwrap();
    assert_eq!((failed.failures, failed.failure.is_some()), (1, true));
    w.lb.down(None);
    assert_eq!(w.at().keep_up(now()).await.unwrap(), 0, "not yet");
    assert_eq!(w.lb.asked().len(), 1);
    assert_eq!(w.at().keep_up(in_minutes(24 * 60)).await.unwrap(), 1);
    assert_eq!(w.lb.songs(&on.remote), [mbid(1), mbid(2)]);
    assert_eq!(w.store.playlist_on_lb(p).await.unwrap().unwrap().failure, None);

    w.lb.served.lock().unwrap().lists.clear();
    w.add(p, &[3]).await;
    assert_eq!(w.at().keep_up(now()).await.unwrap(), 1);
    assert!(w.store.playlist_on_lb(p).await.unwrap().unwrap().gone);
    w.lb.asked();
    assert_eq!(w.at().keep_up(in_minutes(24 * 60)).await.unwrap(), 0);
    assert_eq!(w.lb.asked().len(), 0);
    let anew = w.at().put(w.me, p, false).await.unwrap();
    assert_eq!((anew.songs, anew.gone), (3, false));

    // A refused token: its account needs a new one, and nothing is asked with this one again.
    w.lb.down(Some(401));
    w.add(p, &[4]).await;
    assert_eq!(w.at().keep_up(now()).await.unwrap(), 0);
    let account = w.store.sink_accounts(w.me).await.unwrap().remove(0);
    assert_eq!(account.state, AccountState::NeedsAuth);
    w.lb.asked();
    assert_eq!(w.at().keep_up(in_minutes(24 * 60)).await.unwrap(), 0);
    assert_eq!(w.lb.asked().len(), 0);
    assert_eq!(why(&w.at().put(w.me, p, false).await.unwrap_err()), TOKEN_REFUSED);
}

#[tokio::test]
async fn a_public_playlist_is_followed_by_its_address() {
    let w = World::new().await;
    w.lb.put(ID, "Rain/Night", true, &[(1, "Raver"), (2, "Elsewhere")]);
    let address = format!("https://listenbrainz.org/playlist/{ID}/");
    // Nobody's account is needed.
    let p = w.at().follow(w.me, &address).await.unwrap();
    let row = w.store.playlist(w.me, p).await.unwrap();
    assert_eq!((row.name.as_str(), row.entries, row.unresolved), ("Rain∕Night", 2, 1));
    let entries = w.store.playlist_entries(w.me, p).await.unwrap();
    assert_eq!(entries[0].matched, EntryMatch::Resolved(w.raver), "a song of the library is that song");
    assert_eq!(w.store.playlist_follow(p).await.unwrap().unwrap().creator.as_deref(), Some("rob"));
    assert_eq!(why(&w.at().follow(w.me, &address).await.unwrap_err()), "You have this playlist already.");

    // Changed there: what stayed is the same entry, so what was found for it stays too.
    assert_eq!(w.at().refresh(now()).await.unwrap(), 0, "read a moment ago");
    w.lb.put(ID, "Rain", true, &[(3, "Third"), (2, "Elsewhere")]);
    assert_eq!(w.at().refresh(in_minutes(24 * 60)).await.unwrap(), 1);
    assert_eq!(w.titles(p).await, ["Third", "Elsewhere"]);
    assert_eq!(w.store.playlist_entries(w.me, p).await.unwrap()[1].id, entries[1].id);
    assert_eq!(w.store.playlist(w.me, p).await.unwrap().name, "Rain∕Night", "its name here is its own");
    let revision = w.store.playlist(w.me, p).await.unwrap().revision;
    assert_eq!(w.at().refresh(in_minutes(48 * 60)).await.unwrap(), 0);
    assert_eq!(w.store.playlist(w.me, p).await.unwrap().revision, revision);

    // Not put back where it comes from.
    w.connect("token").await;
    assert_eq!(why(&w.at().put(w.me, p, false).await.unwrap_err()), "This playlist comes from ListenBrainz.");

    // No longer public: its songs stay, and it says so.
    w.lb.put(ID, "Rain", false, &[]);
    assert_eq!(w.at().refresh(in_minutes(72 * 60)).await.unwrap(), 1);
    assert!(w.store.playlist_follow(p).await.unwrap().unwrap().gone);
    assert_eq!(w.titles(p).await.len(), 2);
}

#[tokio::test]
async fn only_a_public_playlist_of_listenbrainz_is_followed() {
    let w = World::new().await;
    w.lb.put(ID, "Mine", false, &[(1, "Raver")]);
    let page = format!("listenbrainz.org/playlist/{ID}");
    let e = w.at().follow(w.me, &page).await.unwrap_err();
    assert_eq!(why(&e), "ListenBrainz has no public playlist at this address.");
    w.lb.asked();
    for not in
        ["", "https://example.org/playlist/32eb8dad-da2e-4f70-bddf-be573556ae6c", "https://listenbrainz.org/user/rob"]
    {
        let e = w.at().follow(w.me, not).await.unwrap_err();
        assert_eq!(why(&e), "This is not the address of a ListenBrainz playlist.", "{not}");
    }
    assert_eq!(w.lb.asked().len(), 0);
    w.lb.down(Some(503));
    assert!(matches!(w.at().follow(w.me, &page).await, Err(LbError::Away(_))));
    assert_eq!(w.store.playlists(w.me).await.unwrap().len(), 0);
}

/// Its files are written like any playlist's; what somebody changes in them doesn't count.
#[tokio::test]
async fn a_followed_playlists_file_is_written_over() {
    let w = World::new().await;
    w.lb.put(ID, "Rain", true, &[(1, "Raver"), (2, "Elsewhere")]);
    let p = w.at().follow(w.me, &page_of(ID)).await.unwrap();
    crate::playlist_files::sync::sync_configured(&w.store).await.unwrap();
    let files = w.store.playlist_files(p).await.unwrap();
    assert!(!files.is_empty());
    let places = crate::playlist_files::places::Places::configured(&w.store).await.unwrap().unwrap();
    let at = places.file(&files[0].location).unwrap();
    assert!(at.starts_with(w.dir.path()), "a test writes in its own folder: {}", at.display());
    let before = std::fs::read(&at).unwrap();
    std::fs::write(&at, "#EXTM3U\n").unwrap();
    crate::playlist_files::sync::sync_configured(&w.store).await.unwrap();
    assert_eq!(std::fs::read(&at).unwrap(), before);
    assert_eq!(w.titles(p).await.len(), 2);
}

#[test]
fn a_failure_is_tried_again_later_each_time() {
    let wait = |n| retry_at(UnixMs(0), n).0 / MINUTE_MS;
    assert_eq!([1, 2, 3, 8, 9, 60].map(wait), [10, 20, 40, 1280, 1440, 1440]);
}
