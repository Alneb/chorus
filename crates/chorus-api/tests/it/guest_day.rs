//! What a guest does in a day, page by page [G-442]: all of it works as for anybody, and a song only the owner has a
//! file of streams. Linked accounts, followed playlists and imported histories are tested for a guest beside the same
//! for a member (`accounts.rs`, `listenbrainz.rs`).

use axum::http::StatusCode;
use chorus_domain::device::DeviceKind;
use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
use chorus_domain::time::UnixMs;
use serde_json::{Value, json};

use crate::common::json_of;
use crate::guest_reach::World;
use crate::own_library::{BY, HERS, Two, silent};

/// The provider has the owner's "Ghost Hardware" too.
async fn world() -> World {
    World::of(&[
        ("4IJI6soiQhI", "Archangel", "Burial", 200),
        ("aaaaaaaaaaa", "Ghost Hardware", "Burial", 200),
        ("1lyu1KKwC74", "Karma Police", "Radiohead", 264),
    ])
    .await
}

fn id(v: &Value) -> &str {
    v.as_str().unwrap_or_else(|| panic!("no id: {v}"))
}

/// The owner's playlist is of files. To the guest they are songs that stream, before a stream was looked for too, and
/// the owner's playlist is as it was.
#[tokio::test]
async fn a_shared_playlist_plays_for_a_guest() {
    let w = world().await;
    let hers = w.ok(&w.owner, "GET", "/api/library/tracks", None).await;
    let song = hers["items"].as_array().unwrap().iter().find(|t| t["title"] == "Ghost Hardware").unwrap().clone();
    let list = w.ok(&w.owner, "POST", "/api/playlists", Some(json!({"name": "Shared"}))).await;
    let list = format!("/api/playlists/{}", id(&list["id"]));
    w.ok(&w.owner, "POST", &format!("{list}/entries"), Some(json!({"recordings": [song["recording"]]}))).await;
    w.ok(&w.owner, "PUT", &format!("{list}/members"), Some(json!({"user": "friend", "role": "viewer"}))).await;
    let before = w.ok(&w.owner, "GET", &list, None).await;

    let entry = async |who: &str| w.ok(who, "GET", &list, None).await["entries"][0].clone();
    let seen = entry(&w.guest).await;
    assert_eq!((&seen["song"]["kind"], &seen["resolution"]), (&json!("sure"), &json!("resolved")), "{seen}");
    let track = &seen["track"];
    assert_eq!((&track["title"], &track["streamed"]), (&json!("Ghost Hardware"), &json!("ytmusic")), "{seen}");

    let find = json!({"entry": seen["id"]});
    let found = w.ok(&w.guest, "POST", &format!("{list}/entries/find"), Some(find)).await;
    assert_eq!((&found["outcome"], &found["track"]["title"]), (&json!("found"), &json!("Ghost Hardware")), "{found}");
    let seen = entry(&w.guest).await;
    assert_eq!((&seen["song"]["kind"], &seen["track"]["streamed"]), (&json!("sure"), &json!("ytmusic")), "{seen}");
    w.words_in_file("Sync/Burial/Untrue/04.opus", "[00:01.00] the words").await;
    let words = format!("/api/library/recordings/{}/lyrics", id(&seen["track"]["recording"]));
    let words = w.ok(&w.guest, "GET", &words, None).await;
    assert!(words.to_string().contains("the words"), "the owner's file holds them: {words}");
    let hers = entry(&w.owner).await;
    assert_eq!(hers["recording"], before["entries"][0]["recording"]);
    assert_eq!(hers["track"].get("streamed").unwrap_or(&Value::Null), &Value::Null, "hers is her file: {hers}");
}

/// A playlist of a guest's own that names the owner's song, as one brought from Spotify does: the server looks for it
/// by itself too.
#[tokio::test]
async fn the_server_finds_streams_for_what_a_guest_keeps() {
    let w = world().await;
    let of = async |who: &str, name: &str| {
        let list = w.ok(who, "POST", "/api/playlists", Some(json!({"name": name}))).await;
        format!("/api/playlists/{}", id(&list["id"]))
    };
    let hers = w.ok(&w.owner, "GET", "/api/library/tracks", None).await;
    let song = |title: &str| {
        let all = hers["items"].as_array().unwrap();
        all.iter().find(|t| t["title"] == title).unwrap()["recording"].clone()
    };
    let list = of(&w.guest, "Brought").await;
    let both = json!({"recordings": [song("Ghost Hardware"), song("Endorphin")]});
    w.ok(&w.guest, "POST", &format!("{list}/entries"), Some(both)).await;
    assert_eq!(w.voice().await, (2, 1), "one is at the provider");
    let kinds = w.ok(&w.guest, "GET", &list, None).await["entries"].clone();
    assert_eq!((&kinds[0]["song"]["kind"], &kinds[1]["song"]["kind"]), (&json!("sure"), &json!("sure")), "{kinds}");
    let from = |n: usize| &kinds[n]["track"]["streamed"];
    assert_eq!((from(0), from(1)), (&json!("ytmusic"), &json!("ytmusic")), "nothing tells them apart: {kinds}");
}

/// Search, open, love, list, shuffle, share: each page has what the one before made.
#[tokio::test]
async fn a_guest_has_a_day_like_anybody() {
    let w = world().await;
    let get = async |uri: &str| w.ok(&w.guest, "GET", uri, None).await;
    let song = w.open(&w.guest, "Karma Police").await;
    let (track, recording) = (id(&song["id"]).to_owned(), id(&song["recording"]).to_owned());
    w.ok(&w.guest, "PUT", &format!("/api/likes/{recording}"), Some(json!({"feeling": "love"}))).await;

    w.state.search.refresh().await.unwrap();
    let found = get("/api/search?q=karma").await;
    assert_eq!(found["tracks"][0]["title"], "Karma Police", "what they love is in their search: {found}");
    for uri in [
        format!("/api/library/tracks/{track}"),
        format!("/api/library/albums/{}", id(&song["album_id"])),
        format!("/api/library/artists/{}", id(&song["artist_id"])),
        format!("/api/library/recordings/{recording}"),
        format!("/api/library/recordings/{recording}/playlists"),
        format!("/api/library/recordings/{recording}/versions"),
        "/api/me".to_owned(),
        "/api/me/settings".to_owned(),
        "/api/queue".to_owned(),
        "/api/listens".to_owned(),
        "/api/listens/recap?year=2026".to_owned(),
        "/api/sinks".to_owned(),
        "/api/imports".to_owned(),
    ] {
        let (status, body) = w.ask(&w.guest, "GET", &uri, None).await;
        assert!(status.is_success(), "{uri}: {status} {body}");
    }

    let shuffled = get("/api/library/shuffled").await;
    assert_eq!(shuffled["tracks"], json!([track]), "their library is what they love");
    assert_eq!(get("/api/library/random-tracks").await["items"][0]["title"], "Karma Police");

    let rules = json!({"rules": [{"about": "title", "how": "contains", "text": "karma"}], "order": "title"});
    let smart = w.ok(&w.guest, "POST", "/api/playlists", Some(json!({"name": "K", "rules": rules}))).await;
    assert_eq!((&smart["kind"], &smart["entries"]), (&json!("smart"), &json!(1)), "{smart}");

    let list = w.ok(&w.guest, "POST", "/api/playlists", Some(json!({"name": "For you"}))).await;
    let list = format!("/api/playlists/{}", id(&list["id"]));
    w.ok(&w.guest, "POST", &format!("{list}/entries"), Some(json!({"recordings": [recording]}))).await;
    w.ok(&w.guest, "PUT", &format!("{list}/members"), Some(json!({"user": "owner", "role": "viewer"}))).await;
    let shown = w.ok(&w.owner, "GET", &list, None).await;
    assert_eq!(shown["entries"][0]["track"]["title"], "Karma Police", "a guest shares too: {shown}");
}

/// Their history is theirs to correct: a listen is said to be a song they found, or none, and it can be taken back, also
/// where chorus had taken it for a song that is only in the owner's library.
#[tokio::test]
async fn a_guest_says_which_song_a_listen_was() {
    let w = world().await;
    chorus_auth::register_device(&w.store, w.guest_id, "pano", DeviceKind::Scrobbler).await.unwrap();
    let client = w.store.devices().await.unwrap().into_iter().find(|d| d.name == "pano").unwrap().id;
    let heard = NewListen {
        user: w.guest_id,
        at: UnixMs(1_700_000_000_000),
        text: ListenText::new("Burial", "Ghost Hardware", None).unwrap(),
        origin: ListenOrigin::External { client },
        recording: None,
    };
    let taken_for = chorus_services::scrobble::resolve::find(&w.store, &heard.text).await.unwrap();
    assert!(taken_for.is_some(), "the owner has it, or this shows nothing");
    let mut tx = w.store.write().await.unwrap();
    tx.insert_listen(&heard, None, taken_for.as_ref()).await.unwrap();
    tx.commit().await.unwrap();

    let listen = async || w.ok(&w.guest, "GET", "/api/listens", None).await[0].clone();
    let link = format!("/api/listens/links/{}", id(&listen().await["key"]));
    let song = w.open(&w.guest, "Karma Police").await;
    let said = w.ok(&w.guest, "PUT", &link, Some(json!({"recording": song["recording"]}))).await;
    let now = listen().await;
    assert_eq!((&now["song"]["kind"], &now["song"]["track"]["id"]), (&json!("sure"), &song["id"]), "{now}");
    assert_eq!(now["title"], "Ghost Hardware", "it stays as it was heard");

    w.ok(&w.guest, "PUT", &link, Some(json!({"recording": said["before"]}))).await;
    let back = listen().await;
    assert!(!back.to_string().contains("Karma Police"), "{back}");
    assert!(!back.to_string().contains("Untrue"), "nor does it tell of the owner's album: {back}");
    w.ok(&w.guest, "DELETE", &link, None).await;
    assert_eq!(listen().await["song"]["kind"], "unknown");
}

/// What a guest takes away holds their playlists, loves and history, nothing of the owner's, and comes back in.
#[tokio::test]
async fn a_guest_takes_their_data_along() {
    let w = world().await;
    let song = w.open(&w.guest, "Karma Police").await;
    let lists = [(&w.guest, "Night bus"), (&w.owner, "Not theirs")];
    for (who, name) in lists {
        let list = w.ok(who, "POST", "/api/playlists", Some(json!({"name": name}))).await;
        let entries = format!("/api/playlists/{}/entries", id(&list["id"]));
        w.ok(who, "POST", &entries, Some(json!({"recordings": [song["recording"]]}))).await;
        let shared = json!({"user": if who == &w.owner { "friend" } else { "owner" }, "role": "viewer"});
        w.ok(who, "PUT", &format!("/api/playlists/{}/members", id(&list["id"])), Some(shared)).await;
    }
    w.ok(&w.guest, "PUT", &format!("/api/likes/{}", id(&song["recording"])), Some(json!({"feeling": "love"}))).await;
    chorus_auth::register_device(&w.store, w.guest_id, "pano", DeviceKind::Scrobbler).await.unwrap();
    let client = w.store.devices().await.unwrap().into_iter().find(|d| d.name == "pano").unwrap().id;
    let mut tx = w.store.write().await.unwrap();
    for (at, title) in [(1_600_000_000_000, "Archangel"), (1_700_000_000_000, "Endorphin")] {
        let text = ListenText::new("Burial", title, None).unwrap();
        let origin = ListenOrigin::External { client };
        let heard = NewListen { user: w.guest_id, at: UnixMs(at), text, origin, recording: None };
        tx.insert_listen(&heard, None, None).await.unwrap();
    }
    tx.commit().await.unwrap();

    let taken = w.file(&w.guest, "/api/data").await;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&taken)).unwrap();
    let mut holds = std::collections::BTreeMap::new();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut file, &mut text).unwrap();
        holds.insert(file.name().unwrap().into_owned(), text);
    }
    let names: Vec<_> = holds.keys().map(String::as_str).collect();
    let expected = [
        "README.txt",
        "listens/2020.jsonl",
        "listens/2023.jsonl",
        "loved-albums.csv",
        "loved-artists.csv",
        "loved-songs.csv",
        "playlists/Night bus.csv",
        "playlists/Night bus.xspf",
    ];
    assert_eq!(names, expected);
    assert!(holds["loved-songs.csv"].contains("Karma Police,Radiohead"), "{}", holds["loved-songs.csv"]);
    let heard = json_of(&holds["listens/2020.jsonl"]);
    assert_eq!(
        (&heard["listened_at"], &heard["track_metadata"]["track_name"]),
        (&json!(1_600_000_000), &json!("Archangel"))
    );

    let found = w.upload(&w.owner, "/api/playlists/exports", &[("chorus-data.zip", &taken)]).await;
    assert_eq!(found["history"], "listenbrainz", "{found}");
    let mut names: Vec<_> = found["playlists"].as_array().unwrap().iter().map(|p| id(&p["name"])).collect();
    names.sort_unstable();
    assert_eq!(names, ["Night bus", "loved-songs"], "each once: {found}");
}

/// The refusals say why, and none asks for a sign-in that wouldn't help.
#[tokio::test]
async fn a_guest_is_told_why_nothing_is_saved_on_the_server() {
    let w = world().await;
    let song = w.open(&w.guest, "Karma Police").await;
    let ask = json!({"recordings": [song["recording"]]});
    let (status, why) = w.ask(&w.guest, "POST", "/api/downloads", Some(ask)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(id(&why["error"]).contains("your account can't save music on the server"), "{why}");
    for (kind, wanted) in [("subsonic_app", StatusCode::FORBIDDEN), ("scrobbler", StatusCode::CREATED)] {
        let (status, why) = w.ask(&w.guest, "POST", "/api/devices", Some(json!({"name": kind, "kind": kind}))).await;
        assert_eq!(status, wanted, "{kind}: {why}");
    }
}

/// What is asked for by its name, not by an id, is answered as for a song that is nowhere.
#[tokio::test]
async fn a_name_leads_to_nothing_of_another_library() {
    let t = Two::new().await;
    let named = |who: &str| json!({"rules": [{"about": "artist", "how": "contains", "text": who}], "order": "title"});
    let (at, title) = (format!("name:{BY}"), format!("{HERS} LP"));
    let asks = [
        ("GET", format!("/api/search?q={BY}"), None),
        ("GET", "/api/library/shuffled".to_owned(), None),
        ("GET", "/api/library/random-tracks".to_owned(), None),
        ("GET", format!("/api/discover/artist?at={at}"), None),
        ("GET", format!("/api/discover/artist/songs?at={at}"), None),
        ("GET", format!("/api/discover/artist/info?at={at}"), None),
        ("GET", "/api/listens/recap?year=2026".to_owned(), None),
        ("POST", "/api/playlists/preview".to_owned(), Some(named("wex"))),
    ];
    // What the asker wrote comes back; what only the library knows doesn't.
    let hers_to_say = |text: &str| text.replace(&at, "").replace(&title, "");
    for (method, uri, body) in asks {
        for who in [&t.bens, &t.cats] {
            let (_, text) = t.ask(who, method, &uri, body.clone()).await;
            let said = hers_to_say(&text);
            assert!(!said.contains(HERS), "{uri} names what only Ann has: {text}");
        }
    }
    let (status, text) = t.ask(&t.cats, "POST", "/api/playlists/preview", Some(named("wex"))).await;
    assert_eq!((status, &json_of(&text)["songs"]), (StatusCode::OK, &json!(0)), "{text}");
    silent("a smart playlist's preview", &text);
    let (_, text) = t.ask(&t.anns, "POST", "/api/playlists/preview", Some(named("wex"))).await;
    assert_eq!(json_of(&text)["songs"], 1, "Ann has it, or this shows nothing: {text}");
}

/// A guest chooses playlists out of an export: they are theirs, and what they name streams, a bare video too.
#[tokio::test]
async fn a_guest_brings_playlists_from_an_export() {
    let w = world().await;
    let lists = r#"{"playlists":[
        {"name":"Night bus","items":[{"track":{"trackName":"Karma Police","artistName":"Radiohead","albumName":"OK Computer","trackUri":null},"addedDate":"2021-03-04"},
            {"track":{"trackName":"Ghost Hardware","artistName":"Burial","albumName":"Untrue","trackUri":null},"addedDate":"2021-03-05"}]},
        {"name":"Not this one","items":[{"track":{"trackName":"Archangel","artistName":"Burial","albumName":"Untrue","trackUri":null},"addedDate":"2021-03-04"}]}]}"#;
    let videos = "Video ID,Added\n1lyu1KKwC74,2021-03-04T05:06:07+00:00\n";
    let heard = r#"[{"endTime":"2026-01-31 18:05","artistName":"Burial","trackName":"Archangel","msPlayed":237000}]"#;
    let files = [
        ("Playlist1.json", lists),
        ("Clips-videos.csv", videos),
        ("notes.txt", "nothing"),
        ("StreamingHistory_music_0.json", heard),
    ];
    let found = w.upload(&w.guest, "/api/playlists/exports", &files).await;
    let names: Vec<_> =
        found["playlists"].as_array().unwrap().iter().map(|p| (id(&p["name"]), p["songs"].clone())).collect();
    assert_eq!(names, [("Night bus", json!(2)), ("Not this one", json!(1)), ("Clips", json!(1))]);
    assert_eq!(w.ok(&w.guest, "GET", "/api/playlists", None).await["playlists"], json!([]), "nothing came yet");

    assert_eq!(found["history"], "spotify", "what they heard can come too: {found}");

    let bring = format!("/api/playlists/exports/{}", id(&found["id"]));
    let night = w.ok(&w.guest, "POST", &bring, Some(json!({"playlist": 0}))).await;
    let clips = w.ok(&w.guest, "POST", &bring, Some(json!({"playlist": 2}))).await;
    assert_eq!(
        (&night["name"], &night["entries"], &night["owner"]),
        (&json!("Night bus"), &json!(2), &json!("friend"))
    );
    assert_eq!(w.ask(&w.owner, "POST", &bring, Some(json!({"playlist": 1}))).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.ask(&w.guest, "POST", &bring, Some(json!({"playlist": 9}))).await.0, StatusCode::NOT_FOUND);

    for (list, songs) in [(&night, vec!["Karma Police", "Ghost Hardware"]), (&clips, vec!["Karma Police"])] {
        let at = format!("/api/playlists/{}", id(&list["id"]));
        for (i, title) in songs.iter().enumerate() {
            let entry = w.ok(&w.guest, "GET", &at, None).await["entries"][i].clone();
            if entry["track"].is_null() {
                let find = json!({"entry": entry["id"]});
                let found = w.ok(&w.guest, "POST", &format!("{at}/entries/find"), Some(find)).await;
                assert_eq!(found["outcome"], "found", "{title}: {found}");
            }
            let entry = w.ok(&w.guest, "GET", &at, None).await["entries"][i].clone();
            assert_eq!(
                (&entry["track"]["title"], &entry["track"]["streamed"]),
                (&json!(title), &json!("ytmusic")),
                "{entry}"
            );
        }
    }
    let again = w.upload(&w.guest, "/api/playlists/exports", &files[..1]).await;
    assert_eq!((&again["playlists"][0]["there"], &again["playlists"][1]["there"]), (&json!(true), &json!(false)));
    assert_eq!(again.get("history"), None, "no history in these");

    // Google's: the playlist by its name, and the history beside it.
    let row = r#"[{"header":"YouTube Music","title":"Watched Archangel","titleUrl":"https://music.youtube.com/watch?v=4IJI6soiQhI",
        "subtitles":[{"name":"Burial - Topic"}],"time":"2026-01-31T18:05:00Z"}]"#;
    let google = [("Watch later videos.csv", videos), ("watch-history.json", row)];
    let found = w.upload(&w.guest, "/api/playlists/exports", &google).await;
    assert_eq!(
        (&found["playlists"][0]["name"], &found["history"]),
        (&json!("Watch later"), &json!("youtube_music")),
        "{found}"
    );
}

/// One playlist at YouTube comes by its address alone, and every song of it streams at once: nothing is looked for.
#[tokio::test]
async fn a_guest_brings_a_playlist_of_youtube_by_its_link() {
    let w = world().await;
    let look =
        async |link: &str| w.ask(&w.guest, "POST", "/api/playlists/exports/link", Some(json!({"link": link}))).await;
    assert_eq!(look("https://music.youtube.com/playlist?list=LM").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(look("https://www.youtube.com/playlist?list=PLnobodys").await.0, StatusCode::NOT_FOUND);
    let (status, found) = look("https://www.youtube.com/watch?v=1lyu1KKwC74&list=PLsomebodys").await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["playlists"], json!([{"name": "Somebody's evening", "songs": 3, "there": false}]));

    let bring = format!("/api/playlists/exports/{}", id(&found["id"]));
    let made = w.ok(&w.guest, "POST", &bring, Some(json!({"playlist": 0}))).await;
    assert_eq!(
        (&made["name"], &made["entries"], &made["unresolved"]),
        (&found["playlists"][0]["name"], &json!(3), &json!(0))
    );
    let list = w.ok(&w.guest, "GET", &format!("/api/playlists/{}", id(&made["id"])), None).await;
    for (entry, title) in
        list["entries"].as_array().unwrap().iter().zip(["Archangel", "Ghost Hardware", "Karma Police"])
    {
        assert_eq!(
            (&entry["track"]["title"], &entry["track"]["streamed"]),
            (&json!(title), &json!("ytmusic")),
            "{entry}"
        );
    }
}
