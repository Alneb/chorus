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
async fn the_map_shows_them_too(
    store: &Store,
    (user, client): (UserId, chorus_domain::id::DeviceId),
    because: &Value,
    get: impl AsyncFn() -> Value,
) {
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

    // Played today: this year is counted when the map is shown, the years before are kept with it.
    let since = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis();
    let now = UnixMs(i64::try_from(since).unwrap());
    let mut text = ListenText::new("Burial", "Another song", None).unwrap();
    text.artist_mbids = vec![chorus_domain::id::Mbid::parse(BURIAL).unwrap()];
    let l = NewListen { user, at: now, text, origin: ListenOrigin::External { client }, recording: None };
    let mut tx = store.write().await.unwrap();
    tx.insert_listen(&l, None, None).await.unwrap();
    tx.commit().await.unwrap();
    let year: i32 = now.date()[..4].parse().unwrap();
    let both = json!([{"year": 2020, "plays": 12}, {"year": year, "plays": 1}]);
    assert_eq!(get().await["places"][0]["years"], both);

    // Shown in January, a map made in December has December's plays from after it was made too.
    let january = UnixMs(now.0 + 366 * 86_400_000);
    let later = recommend.taste_map(None, user, january).await.unwrap();
    assert_eq!(later.places[0].years, [(2020, 12), (year, 1)]);

    // A map from before the years were kept has them all the same, and gets them when it is made again.
    let (_, kept) = store.taste_map(user).await.unwrap().unwrap();
    let mut old: Value = serde_json::from_str(&kept).unwrap();
    assert!(old["places"][0].as_object_mut().unwrap().remove("years").is_some());
    old["plays"] = json!(13);
    let mut tx = store.write().await.unwrap();
    tx.put_taste_map(user, &old.to_string()).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(get().await["places"][0]["years"], both);
    assert!(recommend.make_taste_map(None, user).await.unwrap(), "for the years");
    assert_eq!(get().await["places"][0]["years"], both);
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

    the_map_shows_them_too(&store, (user, client), because, async || get(key, "/api/discover/map").await).await;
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
    assert_eq!(
        get(theirs.expose(), "/api/discover/home").await,
        json!({"shelves": [], "no_songs": "no_source", "reviewers": home["reviewers"]})
    );
}

/// Whoever chooses a magazine sees what it praises, with its articles [G-184]; nobody else does.
#[tokio::test]
async fn a_chosen_magazine_makes_a_shelf_of_what_it_praises() {
    use chorus_domain::review::Reviewer;
    use chorus_store::{PraiseRow, ReviewerAsked};
    let (store, dir) = store().await;
    let mut tx = store.write().await.unwrap();
    let me = tx.create_user(&UserName::parse("me").unwrap(), false).await.unwrap();
    let other = tx.create_user(&UserName::parse("other").unwrap(), false).await.unwrap();
    let now = chorus_services::scrobble::now();
    let url = "https://example.org/untrue";
    let row = PraiseRow {
        by: Reviewer::Quietus,
        url: url.into(),
        artist: "Burial".into(),
        album: "Untrue".into(),
        genre: None,
        published: now,
        found: None,
    };
    tx.put_reviews(std::slice::from_ref(&row)).await.unwrap();
    let found = json!({"album": {"at": "musicbrainz:x", "title": "Untrue", "artist": "Burial", "date": "2007"}, "artist": BURIAL});
    tx.found_review(&row, Some(&found.to_string()), now).await.unwrap();
    let away = ReviewerAsked { at: now, trouble: Some("The Quietus doesn't answer".into()) };
    tx.note_reviewer(Reviewer::Quietus, &away).await.unwrap();
    tx.commit().await.unwrap();
    let mine = register_device(&store, me, "phone", DeviceKind::ChorusApp).await.unwrap().api_key;
    let theirs = register_device(&store, other, "phone", DeviceKind::ChorusApp).await.unwrap().api_key;
    let state = Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false));
    let app = router(state.clone());
    let ask = async |method: &str, uri: &str, key: &str, body: Option<&Value>| -> Value {
        let (status, body) = common::call(&app, req(method, uri, key, body)).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body}");
        serde_json::from_str(&body).unwrap()
    };
    let quietus =
        |home: &Value| home["reviewers"].as_array().unwrap().iter().find(|r| r["id"] == "quietus").unwrap().clone();

    let home = ask("GET", "/api/discover/home", mine.expose(), None).await;
    assert_eq!(home["shelves"], json!([]));
    assert_eq!((&quietus(&home)["chosen"], quietus(&home).get("trouble")), (&json!(false), None));

    let choice = json!({"reviewers": ["quietus"]});
    let set = ask("PATCH", "/api/me/settings", mine.expose(), Some(&choice)).await;
    assert_eq!(set["reviewers"], json!(["quietus"]));
    let home = ask("GET", "/api/discover/home", mine.expose(), None).await;
    let shelf = &home["shelves"][0];
    assert_eq!((&shelf["kind"], &shelf["albums"][0]["title"]), (&json!("praised"), &json!("Untrue")), "{home}");
    assert_eq!(shelf["albums"][0]["praise"], json!([{"by": "The Quietus", "url": url}]));
    assert_eq!(quietus(&home)["trouble"], "The Quietus doesn't answer");

    let home = ask("GET", "/api/discover/home", theirs.expose(), None).await;
    assert_eq!(home["shelves"], json!([]), "a choice is one person's own");
    // An administrator turns them off: nothing is offered, and a choice is refused in words.
    state.server_settings.send_modify(|s| s.magazine_lookup = false);
    let home = ask("GET", "/api/discover/home", mine.expose(), None).await;
    assert_eq!((&home["shelves"], home.get("reviewers")), (&json!([]), None));
    let (status, why) = common::call(&app, req("PATCH", "/api/me/settings", mine.expose(), Some(&choice))).await;
    assert!(status == StatusCode::BAD_REQUEST && why.contains("turned music magazines off"), "{why}");
    state.server_settings.send_modify(|s| s.magazine_lookup = true);

    let no = json!({"mbid": BURIAL, "dismissed": true});
    common::call(&app, req("POST", "/api/discover/dismiss", mine.expose(), Some(&no))).await;
    assert_eq!(
        ask("GET", "/api/discover/home", mine.expose(), None).await["shelves"],
        json!([]),
        "whom they turned away"
    );
}
