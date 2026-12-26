//! Parity after edits nobody planned: random changes to the library (new and retagged files, merges,
//! splits, renames, hiding, credit rules, undos) and to one's own things, a sync now and then, and the
//! mirror must answer as the server does each time. `PARITY_SEED` and `PARITY_ROUNDS` run others.

use chorus_client_core::api::Api;
use chorus_client_core::sync::SyncEngine;
use chorus_domain::audio::Codec;
use chorus_domain::catalog::CreditRole;
use chorus_domain::time::UnixMs;
use chorus_store::testutil::{add_file, artist, file};
use serde_json::{Value, json};

use crate::parity::{Ids, compare, flat_pages_agree, ids_of, routes_agree};
use crate::support::{self, Server};

/// SplitMix64: the same edits for the same seed.
pub(super) struct Dice(pub(super) u64);

impl Dice {
    pub(super) fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((z ^ (z >> 31)) % n.max(1) as u64).unwrap()
    }

    pub(super) fn of<T: Clone>(&mut self, all: &[T]) -> Option<T> {
        (!all.is_empty()).then(|| all[self.below(all.len())].clone())
    }

    pub(super) fn word(&mut self) -> &'static str {
        self.of(&["Burial", "Four Tet", "Untrue", "Rounds", "Moth", "éclair", "日本", "B & C", "!!!", "The A"]).unwrap()
    }
}

/// A server whose library and lists are changed at random.
pub(super) struct World {
    pub(super) server: Server,
    pub(super) admin: Api,
    pub(super) dice: Dice,
    pub(super) mtime: i64,
    pub(super) said: Vec<String>,
}

impl World {
    pub(super) async fn ask(&mut self, method: &str, path: &str, body: Option<Value>) -> Option<Value> {
        let sent = body.as_ref().map(|b| b.to_string().into_bytes());
        let kind = sent.is_some().then_some("application/json");
        let r = self.admin.raw(method.parse().unwrap(), path, kind, sent.unwrap_or_default()).await.unwrap();
        let status = r.status.as_u16();
        assert!(status < 500, "{method} {path} {body:?}: {status}");
        let shown = body.map(|b| b.to_string()).unwrap_or_default();
        self.said.push(format!("{method} {path} {shown} -> {status}"));
        (status < 300).then(|| serde_json::from_slice(&r.body).unwrap_or(Value::Null))
    }

    pub(super) async fn get(&self, path: &str) -> Value {
        let r = self.admin.raw(reqwest::Method::GET, path, None, Vec::new()).await.unwrap();
        serde_json::from_slice(&r.body).unwrap_or(Value::Null)
    }

    /// One of few places, so that a second file there is a retag.
    pub(super) async fn a_file(&mut self) {
        let (n, album, who, title) =
            (self.dice.below(3) + 1, self.dice.word(), self.dice.word(), ["One", "Two", "Three"][self.dice.below(3)]);
        let folder = if self.dice.below(3) == 0 { "x" } else { album };
        let mut f = file(&format!("Sync/{folder}/0{n}.opus"), title, u32::try_from(n).unwrap(), Codec::Opus);
        f.tags.album = album.to_owned();
        f.tags.artists = vec![artist(who)];
        f.tags.album_artists = vec![artist(if self.dice.below(4) == 0 { self.dice.word() } else { who })];
        if self.dice.below(2) == 0 {
            f.tags.people = vec![(CreditRole::Composer, artist(self.dice.word()))];
            f.tags.genres = vec![["Ambient", "Electronic", "Pop"][self.dice.below(3)].to_owned()];
        }
        self.mtime += 1;
        f.mtime = UnixMs(self.mtime);
        add_file(&self.server.store, &f).await;
        // As every scan ends.
        let mut tx = self.server.store.write().await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        self.said.push(format!("file {} {title:?} by {who:?} on {album:?}", f.path.as_path().display()));
    }

    pub(super) async fn merge(&mut self, ids: &Ids) {
        macro_rules! two {
            ($kind:literal, $all:expr) => {{
                let all: Vec<_> = $all.iter().copied().collect();
                ($kind, self.dice.of(&all).map(|id| id.to_string()), self.dice.of(&all).map(|id| id.to_string()))
            }};
        }
        let (kind, from, into) = match self.dice.below(4) {
            0 => two!("recording", ids.recordings),
            1 => two!("release", ids.releases),
            2 => two!("release_group", ids.groups),
            _ => two!("artist", ids.artists),
        };
        let body = json!({"from": {"kind": kind, "id": from}, "into": {"kind": kind, "id": into}});
        self.ask("POST", "/api/merges", Some(body)).await;
    }

    /// A track of an edition, and that edition.
    async fn a_track(&mut self, ids: &Ids) -> Option<(String, String)> {
        let release = self.dice.of(&ids.releases.iter().copied().collect::<Vec<_>>())?;
        let page = self.get(&format!("/api/library/releases/{release}")).await;
        let tracks: Vec<String> = page["media"]
            .as_array()?
            .iter()
            .flat_map(|m| m["tracks"].as_array().unwrap())
            .map(|t| t["id"].as_str().unwrap().to_owned())
            .collect();
        Some((self.dice.of(&tracks)?, release.to_string()))
    }

    pub(super) async fn library(&mut self, ids: &Ids) {
        macro_rules! any {
            ($all:expr) => {
                match self.dice.of(&$all.iter().copied().collect::<Vec<_>>()) {
                    Some(id) => id,
                    None => return,
                }
            };
        }
        let word = self.dice.word();
        match self.dice.below(13) {
            0 => {
                let (id, body) = (any!(ids.artists), json!({"name": word}));
                self.ask("PATCH", &format!("/api/library/artists/{id}"), Some(body)).await;
            }
            1 => {
                let body = [json!({"sort_name": word}), json!({"kind": "group"}), json!({"disambiguation": word})];
                let (id, body) = (any!(ids.artists), self.dice.of(&body));
                self.ask("PATCH", &format!("/api/library/artists/{id}"), body).await;
            }
            2 => {
                let body = [json!({"title": word}), json!({"version": "live"}), json!({"version": null})];
                let (id, body) = (any!(ids.recordings), self.dice.of(&body));
                self.ask("PATCH", &format!("/api/library/recordings/{id}"), body).await;
            }
            3 | 4 => {
                let (id, hidden) = (any!(ids.recordings), self.dice.below(2) == 0);
                self.ask("PATCH", &format!("/api/library/recordings/{id}"), Some(json!({"hidden": hidden}))).await;
            }
            5 => {
                let body = [json!({"title": word}), json!({"date": "2007-11"}), json!({"date": null})];
                let (id, body) = (any!(ids.releases), self.dice.of(&body));
                self.ask("PATCH", &format!("/api/library/releases/{id}"), body).await;
            }
            6 => {
                let release = any!(ids.releases);
                let body = [
                    json!({"primary_type": "ep"}),
                    json!({"artists": [{"name": word, "join": ""}]}),
                    json!({"default_edition": release}),
                    json!({"default_edition": null}),
                ];
                let (id, body) = (any!(ids.groups), self.dice.of(&body));
                self.ask("PATCH", &format!("/api/library/release-groups/{id}"), body).await;
            }
            7 => {
                let Some((track, _)) = self.a_track(ids).await else { return };
                let (to, disc) = (any!(ids.releases), self.dice.below(2) + 1);
                let body = json!({"release": to, "disc": disc});
                self.ask("POST", &format!("/api/library/tracks/{track}/move"), Some(body)).await;
            }
            8 => {
                let Some((track, release)) = self.a_track(ids).await else { return };
                self.ask("POST", &format!("/api/library/releases/{release}/split"), Some(json!({"tracks": [track]})))
                    .await;
            }
            9 => {
                let Some((track, _)) = self.a_track(ids).await else { return };
                let id = any!(ids.recordings);
                self.ask("POST", &format!("/api/library/recordings/{id}/split"), Some(json!({"tracks": [track]})))
                    .await;
            }
            11 => {
                let (artist, album) = (any!(ids.artists), any!(ids.groups));
                let body = json!({"albums": [album], "disambiguation": word});
                self.ask("POST", &format!("/api/library/artists/{artist}/split"), Some(body)).await;
            }
            10 => {
                let (group, release) = (any!(ids.groups), any!(ids.releases));
                let body = json!({"editions": [release]});
                self.ask("POST", &format!("/api/library/release-groups/{group}/split"), Some(body)).await;
            }
            _ => {
                let parts = json!([{"name": "B", "join": " & "}, {"name": word, "join": ""}]);
                let body = json!({"text": "B & C", "parts": parts});
                self.ask("PUT", "/api/library/credit-rules", Some(body)).await;
            }
        }
    }

    pub(super) async fn undo(&mut self) {
        let list = self.get("/api/history?limit=20").await;
        let ids: Vec<Value> = list["items"].as_array().into_iter().flatten().map(|e| e["id"].clone()).collect();
        if let Some(id) = self.dice.of(&ids) {
            self.ask("POST", &format!("/api/history/{}/undo", id.as_str().unwrap_or(&id.to_string())), None).await;
        }
    }

    async fn own(&mut self, ids: &Ids) {
        match self.dice.below(8) {
            0..=4 => self.a_mark(ids).await,
            _ => self.a_setting(ids).await,
        }
    }

    async fn a_mark(&mut self, ids: &Ids) {
        let Some(song) = self.dice.of(&ids.recordings.iter().copied().collect::<Vec<_>>()) else { return };
        let album = self.dice.of(&ids.groups.iter().copied().collect::<Vec<_>>());
        let who = self.dice.of(&ids.artists.iter().copied().collect::<Vec<_>>());
        let (kind, id) = match (self.dice.below(3), album, who) {
            (0, Some(a), _) => ("release_group", a.to_string()),
            (1, _, Some(a)) => ("artist", a.to_string()),
            _ => ("recording", song.to_string()),
        };
        let on = self.dice.below(3) > 0;
        let method = if on { "PUT" } else { "DELETE" };
        match self.dice.below(5) {
            0 | 1 => {
                let feeling = self.dice.of(&["love", "hate"]);
                self.ask(method, &format!("/api/likes/{song}"), on.then(|| json!({"feeling": feeling}))).await;
            }
            2 => drop(self.ask(method, &format!("/api/stars/{kind}/{id}"), None).await),
            3 => {
                let stars = self.dice.below(5) + 1;
                self.ask(method, &format!("/api/ratings/{kind}/{id}"), on.then(|| json!({"stars": stars}))).await;
            }
            _ => {
                let path = format!("/api/exclusions/{kind}/{id}?scope=shuffle_radio");
                self.ask(method, &path, None).await;
            }
        }
    }

    /// Which copy of a song plays, whether hidden songs show, and the queue.
    pub(super) async fn a_setting(&mut self, ids: &Ids) {
        let Some(song) = self.dice.of(&ids.recordings.iter().copied().collect::<Vec<_>>()) else { return };
        let on = self.dice.below(3) > 0;
        let method = if on { "PUT" } else { "DELETE" };
        match self.dice.below(3) {
            0 => {
                let copies = self.get(&format!("/api/library/recordings/{song}/copies")).await;
                let all: Vec<Value> =
                    copies["copies"].as_array().into_iter().flatten().map(|c| c["id"].clone()).collect();
                let Some(copy) = self.dice.of(&all) else { return };
                self.ask(method, &format!("/api/copy-pins/{song}"), on.then(|| json!({"copy": copy}))).await;
            }
            1 => {
                let body = json!({"show_hidden": on});
                self.ask("PATCH", "/api/me/settings", Some(body)).await;
            }
            _ => {
                let Some((track, _)) = self.a_track(ids).await else { return };
                let version = self.get("/api/queue").await["version"].clone();
                let op = json!({"op": "append", "tracks": [track]});
                self.ask("POST", "/api/queue", Some(json!({"expect": version, "op": op}))).await;
            }
        }
    }

    async fn a_playlist(&mut self, ids: &Ids) {
        let Some(song) = self.dice.of(&ids.recordings.iter().copied().collect::<Vec<_>>()) else { return };
        let Some(id) = self.dice.of(&ids.playlists.iter().copied().collect::<Vec<_>>()) else {
            return drop(self.ask("POST", "/api/playlists", Some(json!({"name": "one"}))).await);
        };
        let page = self.get(&format!("/api/playlists/{id}")).await;
        let entries: Vec<Value> = page["entries"].as_array().into_iter().flatten().map(|e| e["id"].clone()).collect();
        let (a, b) = (self.dice.of(&entries), self.dice.of(&entries));
        let at = format!("/api/playlists/{id}");
        match self.dice.below(9) {
            0..=2 => drop(self.ask("POST", &format!("{at}/entries"), Some(json!({"recordings": [song, song]}))).await),
            3 => drop(self.ask("POST", &format!("{at}/entries/move"), Some(json!({"entry": a, "before": b}))).await),
            4 => drop(self.ask("POST", &format!("{at}/entries/remove"), Some(json!({"entries": [a]}))).await),
            5 => {
                let name = self.dice.word();
                self.ask("PATCH", &at, Some(json!({"name": name}))).await;
            }
            6 => drop(self.ask("POST", &format!("{at}/copy"), Some(json!({}))).await),
            7 => {
                let edits = self.get(&format!("{at}/history")).await;
                let all: Vec<Value> = edits["items"]
                    .as_array()
                    .or(edits.as_array())
                    .into_iter()
                    .flatten()
                    .map(|e| e["id"].clone())
                    .collect();
                if let Some(e) = self.dice.of(&all) {
                    self.ask("POST", &format!("{at}/history/{}/undo", e.as_str().unwrap_or(&e.to_string())), None)
                        .await;
                }
            }
            _ => drop(self.ask("DELETE", &at, None).await),
        }
    }
}

pub(super) fn from_env(name: &str, otherwise: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(otherwise)
}

#[tokio::test]
#[ignore = "a hunt, run by hand: what the passes and the daily look leave different"]
async fn random_edits_reach_the_mirror() {
    let server = support::start().await;
    let (api, admin) = (server.api(), server.admin_api());
    let mut w = World { server, admin, dice: Dice(from_env("PARITY_SEED", 1)), mtime: 100, said: Vec::new() };
    for _ in 0..6 {
        w.a_file().await;
    }
    let dir = tempfile::tempdir().unwrap();
    let mirror = w.server.mirror(dir.path()).await;
    let engine = SyncEngine::new(api.clone(), mirror.clone());
    engine.pass().await.unwrap();
    let mut ever = Ids::default();
    for round in 0..from_env("PARITY_ROUNDS", 40) {
        for _ in 0..=w.dice.below(4) {
            let ids = ids_of(&api, &Ids::default()).await;
            match w.dice.below(10) {
                0 | 1 => w.a_file().await,
                2 => w.merge(&ids).await,
                3..=5 => w.library(&ids).await,
                6 => w.undo().await,
                7 | 8 => w.own(&ids).await,
                _ => w.a_playlist(&ids).await,
            }
            // What was once there must be gone, or lead on, alike.
            ever = ids_of(&api, &ever).await;
        }
        engine.pass().await.unwrap();
        // What a pass can't know of (composers, years, hidden rows), the daily look finds.
        engine.mend(engine.look_over().await.unwrap()).await.unwrap();
        let mut d = compare(&api, &mirror, &ever).await;
        d.extend(routes_agree(&api, &mirror, &ever).await);
        d.extend(flat_pages_agree(&api, &mirror, false).await);
        let some = if std::env::var_os("PARITY_LOUD").is_some() { w.said.len() } else { 12 };
        let last = &w.said[w.said.len().saturating_sub(some)..];
        assert!(d.is_empty(), "round {round}, after\n  {}\n{}", last.join("\n  "), d.join("\n"));
    }
    if std::env::var_os("PARITY_LOUD").is_some() {
        println!("{}", w.said.join("\n"));
    }
}
