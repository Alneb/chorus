//! `/api/discover/home`, related artists and "not interested".

use crate::common;
use std::sync::Arc;

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::UserId;
use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
use chorus_domain::time::UnixMs;
use chorus_domain::user::UserName;
use chorus_metadata::lookup::{Record, Related, RelatedRecord};
use chorus_metadata::model::{Facts, RecordKind, RecordRef, Share, Source};
use chorus_store::testutil::{add_file, file, store};
use chorus_store::{Store, Suggestion, SuggestionKind};
use common::req;
use serde_json::{Value, json};

const BURIAL: &str = "11111111-1111-4111-8111-111111111111";
const KODE9: &str = "22222222-2222-4222-8222-222222222222";
const SPACEAPE: &str = "33333333-3333-4333-8333-333333333333";

fn similar(to: &str, name: &str, share: Share) -> RelatedRecord {
    RelatedRecord {
        relation: Related::Similar,
        reference: RecordRef::new(Source::MusicBrainz, RecordKind::Artist, to).unwrap(),
        name: name.into(),
        credited_as: None,
        share,
    }
}

/// The same as a map: nothing until it is made, then the place and who is suggested beside it.
async fn the_map_shows_them_too(store: &Store, user: UserId, because: &Value, get: impl AsyncFn() -> Value) {
    assert_eq!(get().await["made_at"], Value::Null);
    let recommend = chorus_services::Services::new(store).recommend();
    assert!(recommend.make_taste_map(None, user).await.unwrap());
    assert!(!recommend.make_taste_map(None, user).await.unwrap(), "nothing was played since");
    let map = get().await;
    assert_eq!(map["places"][0]["artist"], *because);
    assert_eq!(map["places"][0]["years"], json!([{"year": 2020, "plays": 12}]));
    assert_eq!(map["areas"], json!([{"genre": null, "artists": ["Burial"]}]));
    let fresh: Vec<&Value> = map["fresh"].as_array().unwrap().iter().map(|f| &f["artist"]["name"]).collect();
    assert_eq!(fresh, ["Kode9", "The Spaceape"]);
    assert_eq!(map["fresh"][0]["because"], json!([BURIAL]));
}

#[tokio::test]
async fn the_home_suggests_with_reasons_and_takes_no_for_an_answer() {
    let (store, dir) = store().await;
    let mut f = file("Sync/a.opus", "Archangel", 1, Codec::Opus);
    let mbid = Some(chorus_domain::id::Mbid::parse(BURIAL).unwrap());
    for a in f.tags.artists.iter_mut().chain(&mut f.tags.album_artists) {
        a.mbid = mbid;
    }
    let (recording, _) = add_file(&store, &f).await;
    let mut tx = store.write().await.unwrap();
    let user = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
    let other = tx.create_user(&UserName::parse("other").unwrap(), false).await.unwrap();
    let kind = DeviceKind::Scrobbler;
    let client = tx.create_device(user, "pano", kind, kind.default_scopes(), false).await.unwrap();
    // Played a dozen times, years ago.
    for day in 0..12 {
        let mut text = ListenText::new("Burial", "Archangel", Some("Untrue")).unwrap();
        text.artist_mbids = vec![chorus_domain::id::Mbid::parse(BURIAL).unwrap()];
        let at = UnixMs(1_600_000_000_000 + day * 86_400_000);
        let l = NewListen { user, at, text, origin: ListenOrigin::External { client }, recording: Some(recording) };
        tx.insert_listen(&l, None, None).await.unwrap();
    }
    tx.put_record(&Record {
        reference: RecordRef::new(Source::ListenBrainz, RecordKind::Artist, BURIAL).unwrap(),
        facts: Facts::default(),
        tracks: vec![],
        stated: vec![],
        related: vec![similar(KODE9, "Kode9", Share::FULL), similar(SPACEAPE, "The Spaceape", Share::of(1, 2))],
        payload: "[]".into(),
    })
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let key = register_device(&store, user, "phone", DeviceKind::ChorusApp).await.unwrap().api_key;
    let theirs = register_device(&store, other, "phone", DeviceKind::ChorusApp).await.unwrap().api_key;
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));
    let get = async |key: &str, uri: &str| -> Value {
        let (status, body) = common::call(&app, req("GET", uri, key, None)).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body}");
        serde_json::from_str(&body).unwrap()
    };
    let key = key.expose();

    let home = get(key, "/api/discover/home").await;
    let (artists, songs) = (&home["shelves"][0], &home["shelves"][1]);
    assert_eq!((&artists["kind"], &songs["kind"]), (&json!("artists_for_you"), &json!("rediscover")), "{home}");
    let names = |shelf: &Value| -> Vec<String> {
        let all = shelf["artists"].as_array().unwrap();
        all.iter().map(|a| a["artist"]["name"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(names(artists), ["Kode9", "The Spaceape"]);
    assert_eq!(artists["artists"][0]["artist"]["id"], Value::Null, "not in the library");
    let because = &artists["artists"][0]["because"][0];
    assert_eq!(because["name"], "Burial");
    assert_eq!((&songs["songs"][0]["track"]["title"], &songs["songs"][0]["plays"]), (&json!("Archangel"), &json!(12)));

    the_map_shows_them_too(&store, user, because, async || get(key, "/api/discover/map").await).await;
    assert_eq!(get(theirs.expose(), "/api/discover/map").await["places"], json!([]));

    let burial = because["id"].as_str().unwrap();
    let related = get(key, &format!("/api/discover/artists/{burial}/related?limit=1")).await;
    assert_eq!(related[0]["artist"]["name"], "Kode9");
    assert_eq!(related[0]["said"], json!([{"relation": "similar", "source": "listenbrainz"}]));

    let no = |dismissed: bool| json!({"mbid": KODE9, "dismissed": dismissed});
    let dismiss =
        async |body: Value| common::call(&app, req("POST", "/api/discover/dismiss", key, Some(&body))).await.0;
    assert_eq!(dismiss(no(true)).await, StatusCode::NO_CONTENT);
    assert_eq!(names(&get(key, "/api/discover/home").await["shelves"][0]), ["The Spaceape"]);
    assert_eq!(dismiss(no(false)).await, StatusCode::NO_CONTENT);
    assert_eq!(names(&get(key, "/api/discover/home").await["shelves"][0]).len(), 2);
    for none in ["x", "00000000-0000-0000-0000-000000000000"] {
        assert_eq!(dismiss(json!({"mbid": none, "dismissed": true})).await, StatusCode::UNPROCESSABLE_ENTITY);
    }

    // What was found for today, an album that opens by its address and a song to look for.
    let mut tx = store.write().await.unwrap();
    let kept = |item: &str, shown: Value| Suggestion {
        item: item.into(),
        artist: Some(chorus_domain::id::Mbid::parse(KODE9).unwrap()),
        shown: shown.to_string(),
        sources: vec!["musicbrainz".into()],
    };
    let album = json!({"at": "musicbrainz:x", "title": "Memories of the Future", "artist": "Kode9", "date": "2006"});
    let song = json!({"mbid": "y", "title": "Samurai", "artist": "Kode9", "duration_ms": 240_000,
        "because": {"title": "Archangel", "artist": "Burial"}});
    tx.put_suggestions(user, SuggestionKind::Album, 20_000, &[kept("musicbrainz:x", album)]).await.unwrap();
    tx.put_suggestions(user, SuggestionKind::Song, 20_000, &[kept("y", song)]).await.unwrap();
    // New for some weeks only.
    let today = chorus_services::scrobble::now().date();
    let new = json!({"at": "musicbrainz:z", "title": "Escapology", "artist": "Kode9", "date": today});
    tx.put_suggestions(user, SuggestionKind::Release, 20_000, &[kept("musicbrainz:z", new)]).await.unwrap();
    tx.commit().await.unwrap();
    let home = get(key, "/api/discover/home").await;
    let kinds: Vec<_> = home["shelves"].as_array().unwrap().iter().map(|s| s["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["new_releases", "artists_for_you", "albums_for_you", "songs_for_you", "rediscover"]);
    assert_eq!(home["shelves"][0]["albums"][0]["date"], json!(today));
    assert_eq!(home["shelves"][2]["albums"][0]["at"], "musicbrainz:x");
    assert_eq!(home["shelves"][3]["songs"][0]["play"]["kind"], "find");
    assert_eq!(home["shelves"][3]["songs"][0]["because"], json!({"title": "Archangel", "artist": "Burial"}));
    assert_eq!(home.get("no_songs"), None, "there are some");
    assert_eq!(dismiss(no(true)).await, StatusCode::NO_CONTENT);
    assert_eq!(get(key, "/api/discover/home").await["shelves"].as_array().unwrap().len(), 2, "theirs left with them");

    // Somebody who played nothing gets nothing, least of all other people's taste.
    assert_eq!(get(theirs.expose(), "/api/discover/home").await, json!({"shelves": [], "no_songs": "no_source"}));
}
