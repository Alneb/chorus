//! Playlists at ListenBrainz against a local mock server: what is asked for, in how many calls, and what a
//! missing one is.

use crate::mock::{Mock, Reply, Seen, ok};
use axum::http::StatusCode;
use chorus_domain::retry::RetryClass;
use chorus_domain::secret::Secret;
use chorus_providers::listenbrainz::{ListenBrainz, RemotePlaylist, SentPlaylist};

const ID: &str = "32eb8dad-da2e-4f70-bddf-be573556ae6c";
const JSPF: &str = "https://musicbrainz.org/doc/jspf#playlist";

fn lb(m: &Mock) -> ListenBrainz {
    ListenBrainz::new(&m.base, Secret::new("test-token-not-real".to_owned())).unwrap()
}

fn missing() -> Reply {
    (StatusCode::NOT_FOUND, Vec::new(), r#"{"code":404,"error":"Cannot find playlist"}"#.to_owned())
}

fn songs(n: std::ops::Range<usize>) -> Vec<String> {
    n.map(|i| format!("{i:08}-0000-4000-8000-000000000000")).collect()
}

fn named(s: &Seen) -> Vec<String> {
    let tracks = s.json()["playlist"]["track"].as_array().unwrap().clone();
    tracks.iter().map(|t| t["identifier"][0].as_str().unwrap().rsplit('/').next().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn a_playlist_is_made_private_or_public_as_asked() {
    let m = Mock::start(|_| ok(&format!(r#"{{"status":"ok","playlist_mbid":"{ID}"}}"#))).await;
    let songs = songs(0..2);
    let made = lb(&m).create_playlist(SentPlaylist { title: "Night", public: false, songs: &songs }).await.unwrap();
    assert_eq!(made, ID);
    let seen = m.seen();
    assert_eq!((seen.len(), seen[0].path.as_str()), (1, "/1/playlist/create"));
    assert_eq!(seen[0].header("authorization").as_deref(), Some("Token test-token-not-real"));
    assert_eq!(seen[0].json()["playlist"]["title"], "Night");
    assert_eq!(seen[0].json()["playlist"]["extension"][JSPF]["public"], false);
    assert_eq!(named(&seen[0]), songs);

    let odd = Mock::start(|_| ok(r#"{"status":"ok","playlist_mbid":"../user"}"#)).await;
    let said = lb(&odd).create_playlist(SentPlaylist { title: "Night", public: true, songs: &songs }).await;
    assert_eq!(said.unwrap_err().class, RetryClass::Transient);
}

#[tokio::test]
async fn a_change_is_one_deletion_and_additions_of_a_hundred() {
    let m = Mock::start(|_| ok(r#"{"status":"ok"}"#)).await;
    let (old, new) = (songs(0..3), songs(1..252));
    let there = RemotePlaylist {
        title: "Night".into(),
        collaborators: vec!["ann".into()],
        songs: old.into_iter().map(Some).collect(),
        ..RemotePlaylist::default()
    };
    lb(&m).change_playlist(ID, &there, SentPlaylist { title: "Night", public: false, songs: &new }).await.unwrap();
    let seen = m.seen();
    let paths: Vec<_> = seen.iter().map(|s| s.path.trim_start_matches(&format!("/1/playlist/{ID}/item/"))).collect();
    assert_eq!(paths, ["delete", "add/0", "add/100", "add/200"]);
    assert_eq!(seen[0].json(), serde_json::json!({ "index": 0, "count": 3 }));
    assert_eq!(seen[1..].iter().map(|s| named(s).len()).collect::<Vec<_>>(), [100, 100, 51]);

    // Only its name: the people it is shared with there stay.
    let m = Mock::start(|_| ok(r#"{"status":"ok"}"#)).await;
    let there = RemotePlaylist { songs: new.iter().cloned().map(Some).collect(), ..there };
    lb(&m).change_playlist(ID, &there, SentPlaylist { title: "Dusk", public: false, songs: &new }).await.unwrap();
    let seen = m.seen();
    assert_eq!((seen.len(), seen[0].path.clone()), (1, format!("/1/playlist/edit/{ID}")));
    assert_eq!(seen[0].json()["playlist"]["title"], "Dusk");
    assert_eq!(seen[0].json()["playlist"]["extension"][JSPF]["collaborators"], serde_json::json!(["ann"]));

    // Nothing to change, nothing asked.
    let m = Mock::start(|_| ok(r#"{"status":"ok"}"#)).await;
    lb(&m).change_playlist(ID, &there, SentPlaylist { title: "Night", public: false, songs: &new }).await.unwrap();
    assert_eq!(m.seen().len(), 0);
}

#[tokio::test]
async fn a_missing_playlist_is_an_answer_and_a_refusal_is_not() {
    let m = Mock::start(|_| missing()).await;
    assert_eq!(lb(&m).playlist_there(ID).await.unwrap(), None);
    assert_eq!(m.seen()[0].query, "fetch_metadata=false");
    assert!(lb(&m).playlist_with_names(ID).await.unwrap().is_none());
    assert!(!lb(&m).delete_playlist(ID).await.unwrap(), "gone already");

    let m = Mock::start(|_| (StatusCode::UNAUTHORIZED, Vec::new(), r#"{"error":"Invalid token"}"#.to_owned())).await;
    let e = lb(&m).delete_playlist(ID).await.unwrap_err();
    assert_eq!((e.class, e.status), (RetryClass::Auth, Some(401)));

    // A public one is read without an account: no token is sent.
    let page = r#"{"playlist":{"title":"Rain","track":[{"title":"Raver","creator":"Burial"}]}}"#;
    let m = Mock::start(move |_| ok(page)).await;
    let anybody = ListenBrainz::new(&m.base, Secret::new(String::new())).unwrap();
    let (body, read) = anybody.playlist_with_names(ID).await.unwrap().unwrap();
    assert_eq!((body.as_str(), read.title.as_str(), read.songs.len()), (page, "Rain", 1));
    assert_eq!(m.seen()[0].header("authorization"), None);
}
