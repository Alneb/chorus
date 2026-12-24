//! The small endpoints of ListenBrainz's API, its empty answers, and what is not offered.

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::http::{Fixture, fixture, get, json_of, send, submit};
use crate::metadata::app_key;
use crate::pano::PEBBLE;

async fn told(f: &Fixture, key: &str, path: &str) -> Value {
    let (s, b) = send(&f.app, get(path, Some(key))).await;
    assert_eq!(s, StatusCode::OK, "{path}: {b}");
    json_of(&b)
}

#[tokio::test]
async fn small_questions_have_true_answers() {
    let f = fixture().await;
    assert_eq!(told(&f, &f.key, "/1/user/owner/services").await["services"], json!(["listenbrainz"]));
    assert_eq!(told(&f, &f.key, "/1/search/users/?search_term=own").await["users"], json!([{ "user_name": "owner" }]));
    assert_eq!(told(&f, &f.key, "/1/search/users/?search_term=other").await["users"], json!([]));
    assert_eq!(told(&f, &f.key, "/1/latest-import?user_name=owner").await["latest_import"], json!(0));
    assert_eq!(told(&f, &f.key, "/1/status/service-status").await["incoming_listen_count"], json!(0));
    assert_eq!(told(&f, &f.key, "/1/status/playlist-status").await["playlists"], json!([]));
    let fresh = "/1/user/owner/fresh_releases";
    let key = app_key(&f).await;
    assert_eq!(told(&f, &key, fresh).await["payload"]["releases"], json!([]));
    assert_eq!(send(&f.app, get(&format!("{fresh}?days=91"), Some(&key))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(send(&f.app, get(fresh, Some(&f.key))).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn what_plays_now_is_taken_back() {
    let f = fixture().await;
    let playing = json!({ "listen_type": "playing_now", "payload": [{ "track_metadata": {
        "artist_name": "The Ferns", "track_name": "Pebble",
        "additional_info": { "submission_client": "Pano", "submission_client_version": "4" } } }] });
    assert_eq!(send(&f.app, submit("/1/submit-listens", Some(&f.key), &playing)).await.0, StatusCode::OK);
    let stop = async |client: &str| {
        let body = json!({ "client": client });
        send(&f.app, submit("/1/playing-now/delete", Some(&f.key), &body)).await.0
    };
    let count = async || told(&f, &f.key, "/1/user/owner/playing-now").await["payload"]["count"].clone();
    assert_eq!((stop("Pan").await, count().await), (StatusCode::NOT_FOUND, json!(1)));
    assert_eq!((stop("Pano").await, count().await), (StatusCode::OK, json!(0)));
    // Nothing plays: nothing to refuse.
    assert_eq!(stop("Pan").await, StatusCode::OK);
}

#[tokio::test]
async fn what_chorus_lacks_is_empty_or_not_offered() {
    let f = fixture().await;
    let empty = [
        ("user/owner/similar-users", "/payload"),
        ("user/owner/feed/events", "/payload/events"),
        ("user/owner/feed/events/listens/following", "/payload/events"),
        ("user/owner/feed/events/listens/similar", "/payload/events"),
        ("owner/pins", "/pinned_recordings"),
        ("owner/pins/following", "/pinned_recordings"),
        ("recommendation/feedback/user/owner", "/feedback"),
        ("recommendation/feedback/user/owner/recordings", "/feedback"),
    ];
    for (path, list) in empty {
        let answer = told(&f, &f.key, &format!("/1/{path}")).await;
        assert_eq!(answer.pointer(list), Some(&json!([])), "{path}");
    }
    assert_eq!(told(&f, &f.key, "/1/owner/pins/current").await["pinned_recording"], Value::Null);
    let asked = json!({ "recording_mbids": [PEBBLE] });
    let (_, b) = send(&f.app, submit("/1/popularity/recording", Some(&f.key), &asked)).await;
    let unknown = json!([{ "recording_mbid": PEBBLE, "total_listen_count": null, "total_user_count": null }]);
    assert_eq!(json_of(&b), unknown);

    for (path, status) in [
        ("stats/sitewide/artists", StatusCode::NO_CONTENT),
        ("user/owner/similar-to/other", StatusCode::NO_CONTENT),
        ("cf/recommendation/user/owner/recording", StatusCode::NO_CONTENT),
        ("user/owner/feed/events/4", StatusCode::NOT_FOUND),
        ("pin/4", StatusCode::NOT_FOUND),
        ("status/get-dump-info", StatusCode::NOT_FOUND),
        ("other/pins", StatusCode::NOT_FOUND),
    ] {
        assert_eq!(send(&f.app, get(&format!("/1/{path}"), Some(&f.key))).await.0, status, "{path}");
        assert_eq!(send(&f.app, get(&format!("/1/{path}"), None)).await.0, StatusCode::UNAUTHORIZED, "{path}");
    }
    for path in ["pin", "user/other/follow", "settings/timezone", "playlist/spotify/x/tracks", "art/grid/"] {
        let (s, b) = send(&f.app, submit(&format!("/1/{path}"), Some(&f.key), &json!({}))).await;
        assert_eq!((s, &json_of(&b)["code"]), (StatusCode::NOT_IMPLEMENTED, &json!(501)), "{path}");
    }
}
