//! What Pano Scrobbler reads of listens, loves, charts and people.

use axum::http::StatusCode;
use chorus_domain::audio::Codec;
use chorus_domain::id::Mbid;
use chorus_store::TagArtist;
use chorus_store::testutil::{add_file, artist, file};
use serde_json::{Value, json};

use crate::http::{Fixture, TS, fixture, get, json_of, send, submit};

pub(crate) const PEBBLE: &str = "11111111-1111-4111-8111-111111111111";
pub(crate) const TIDE: &str = "22222222-2222-4222-8222-222222222222";
pub(crate) const FERNS: &str = "33333333-3333-4333-8333-333333333333";

/// A song of the library whose MusicBrainz ids are known.
pub(crate) async fn known_song(f: &Fixture) {
    let mut song = file("Sync/a.opus", "Pebble", 1, Codec::Opus);
    song.tags.album = "Tide".into();
    let ferns = TagArtist { mbid: Some(Mbid::parse(FERNS).unwrap()), ..artist("The Ferns") };
    song.tags.artists = vec![ferns.clone()];
    song.tags.album_artists = vec![ferns];
    song.tags.recording_mbid = Some(Mbid::parse(PEBBLE).unwrap());
    song.tags.release_mbid = Some(Mbid::parse(TIDE).unwrap());
    add_file(f.scrobbles.store(), &song).await;
}

/// A listen of it.
pub(crate) fn ferns(ts: i64) -> Value {
    json!({ "listen_type": "single", "payload": [{ "listened_at": ts, "track_metadata": {
        "artist_name": "The Ferns", "track_name": "Pebble", "release_name": "Tide" } }] })
}

#[tokio::test]
async fn covers_and_loves_come_with_ids() {
    let f = fixture().await;
    known_song(&f).await;
    for ts in [TS, TS + 1000] {
        assert_eq!(send(&f.app, submit("/1/submit-listens", Some(&f.key), &ferns(ts))).await.0, StatusCode::OK);
    }
    let (_, b) = send(&f.app, get("/1/user/owner/listens?count=1", Some(&f.key))).await;
    let page = json_of(&b)["payload"].clone();
    assert_eq!((&page["latest_listen_ts"], &page["oldest_listen_ts"]), (&json!(TS + 1000), &json!(TS)));
    let told = |mapping: &Value| {
        assert_eq!(mapping["recording_mbid"], json!(PEBBLE), "{mapping}");
        assert_eq!(mapping["release_mbid"], json!(TIDE), "{mapping}");
        assert_eq!(mapping["artist_mbids"], json!([FERNS]), "{mapping}");
    };
    told(&page["listens"][0]["track_metadata"]["mbid_mapping"]);
    assert!(page["listens"][0]["track_metadata"]["mbid_mapping"]["chorus_recording_id"].is_i64());

    let mut playing = ferns(TS);
    playing["listen_type"] = json!("playing_now");
    assert_eq!(send(&f.app, submit("/1/submit-listens", Some(&f.key), &playing)).await.0, StatusCode::OK);
    let (_, b) = send(&f.app, get("/1/user/owner/playing-now", Some(&f.key))).await;
    told(&json_of(&b)["payload"]["listens"][0]["track_metadata"]["mbid_mapping"]);

    let love = json!({ "recording_msid": page["listens"][0]["recording_msid"], "score": 1 });
    assert_eq!(send(&f.app, submit("/1/feedback/recording-feedback", Some(&f.key), &love)).await.0, StatusCode::OK);
    let loves = "/1/feedback/user/owner/get-feedback";
    let (_, b) = send(&f.app, get(&format!("{loves}?metadata=true"), Some(&f.key))).await;
    let item = json_of(&b)["feedback"][0].clone();
    assert_eq!(item["track_metadata"]["track_name"], json!("Pebble"));
    told(&item["track_metadata"]["mbid_mapping"]);
    let (_, b) = send(&f.app, get(loves, Some(&f.key))).await;
    assert_eq!(json_of(&b)["feedback"][0].get("track_metadata"), None, "only when asked for");
}

#[tokio::test]
async fn there_is_nobody_to_follow() {
    let f = fixture().await;
    for list in ["following", "followers"] {
        let (s, b) = send(&f.app, get(&format!("/1/user/owner/{list}"), Some(&f.key))).await;
        assert_eq!((s, json_of(&b)), (StatusCode::OK, json!({ list: [], "user": "owner" })));
        assert_eq!(send(&f.app, get(&format!("/1/user/owner/{list}"), None)).await.0, StatusCode::UNAUTHORIZED);
    }
}
