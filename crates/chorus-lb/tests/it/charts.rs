//! ListenBrainz's statistics of one's own listens.

use axum::http::StatusCode;
use serde_json::json;

use crate::http::{TS, fixture, get, json_of, send, submit};
use crate::pano::{FERNS, TIDE, ferns, known_song};

#[tokio::test]
async fn charts_count_ones_own_listens() {
    let f = fixture().await;
    known_song(&f).await;
    for ts in [TS, TS + 1000] {
        assert_eq!(send(&f.app, submit("/1/submit-listens", Some(&f.key), &ferns(ts))).await.0, StatusCode::OK);
    }
    for (chart, total) in [
        ("artists", "total_artist_count"),
        ("releases", "total_release_count"),
        ("recordings", "total_recording_count"),
    ] {
        let path = format!("/1/stats/user/owner/{chart}");
        let (s, b) = send(&f.app, get(&path, Some(&f.key))).await;
        let p = json_of(&b)["payload"].clone();
        assert_eq!(
            (s, &p[total], &p["count"], &p["range"]),
            (StatusCode::OK, &json!(1), &json!(1), &json!("all_time"))
        );
        assert_eq!((&p[chart][0]["listen_count"], &p[chart][0]["artist_name"]), (&json!(2), &json!("The Ferns")));
        assert_eq!(p[chart][0]["artist_mbids"], json!([FERNS]));
        if chart != "artists" {
            assert_eq!((&p[chart][0]["release_mbid"], &p[chart][0]["release_name"]), (&json!(TIDE), &json!("Tide")));
        }
        let (_, b) = send(&f.app, get(&format!("{path}?offset=1"), Some(&f.key))).await;
        assert_eq!((&json_of(&b)["payload"][total], &json_of(&b)["payload"][chart]), (&json!(1), &json!([])));
        // Nothing this week is an empty list, not LB's 204 without a body.
        let (s, b) = send(&f.app, get(&format!("{path}?range=this_week"), Some(&f.key))).await;
        assert_eq!((s, &json_of(&b)["payload"][chart]), (StatusCode::OK, &json!([])));
        assert_eq!(send(&f.app, get(&format!("{path}?range=era"), Some(&f.key))).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(
            send(&f.app, get(&format!("/1/stats/user/other/{chart}"), Some(&f.key))).await.0,
            StatusCode::NOT_FOUND
        );
    }
}

#[tokio::test]
async fn listening_activity_goes_by_day_month_or_year() {
    let f = fixture().await;
    assert_eq!(send(&f.app, submit("/1/submit-listens", Some(&f.key), &ferns(TS))).await.0, StatusCode::OK);
    let activity = "/1/stats/user/owner/listening-activity";
    let (s, b) = send(&f.app, get(activity, Some(&f.key))).await;
    let p = json_of(&b)["payload"].clone();
    // 2023, the one year with a listen.
    let year = json!([{ "from_ts": 1_672_531_200, "to_ts": 1_704_067_199, "time_range": "2023", "listen_count": 1 }]);
    assert_eq!((s, &p["listening_activity"]), (StatusCode::OK, &year));
    for (range, bars) in [("week", 14), ("year", 24), ("half_yearly", 12)] {
        let (_, b) = send(&f.app, get(&format!("{activity}?range={range}"), Some(&f.key))).await;
        assert_eq!(json_of(&b)["payload"]["listening_activity"].as_array().unwrap().len(), bars, "{range}");
    }
    let (_, b) = send(&f.app, get(&format!("{activity}?range=quarter"), Some(&f.key))).await;
    assert!(json_of(&b)["payload"]["listening_activity"].as_array().unwrap().len() > 180, "by day");
}

#[tokio::test]
async fn activity_is_told_by_hour_year_and_artist() {
    let f = fixture().await;
    known_song(&f).await;
    for ts in [TS, TS + 1000] {
        assert_eq!(send(&f.app, submit("/1/submit-listens", Some(&f.key), &ferns(ts))).await.0, StatusCode::OK);
    }
    let stat = async |name: &str| {
        let (s, b) = send(&f.app, get(&format!("/1/stats/user/owner/{name}"), Some(&f.key))).await;
        assert_eq!(s, StatusCode::OK, "{name}: {b}");
        json_of(&b)
    };
    let groups = stat("release-groups").await["payload"].clone();
    assert_eq!((&groups["total_release_group_count"], &groups["count"]), (&json!(1), &json!(1)));
    let group = &groups["release_groups"][0];
    assert_eq!((&group["release_group_name"], &group["listen_count"]), (&json!("Tide"), &json!(2)));
    // 2023-11-14 was a Tuesday, and both were at 22 o'clock.
    let days = stat("daily-activity").await["payload"]["daily_activity"].clone();
    assert_eq!(days["Tuesday"][22], json!({ "hour": 22, "listen_count": 2 }));
    let era = stat("era-activity").await["payload"]["era_activity"].clone();
    assert_eq!(era, json!([{ "year": 2007, "listen_count": 2 }]));
    let artist = stat("artist-activity").await["payload"]["artist_activity"][0].clone();
    assert_eq!((&artist["artist_mbid"], &artist["listen_count"]), (&json!(FERNS), &json!(2)));
    assert_eq!((&artist["albums"][0]["name"], &artist["albums"][0]["listen_count"]), (&json!("Tide"), &json!(2)));
    let steps = stat("artist-evolution-activity").await["payload"]["artist_evolution_activity"].clone();
    assert_eq!((&steps[0]["time_unit"], &steps[0]["artist_name"]), (&json!("2023"), &json!("The Ferns")));
    assert_eq!(stat("genre-activity").await, json!({ "result": [] }));

    let told = stat("year-in-music/2023").await["payload"].clone();
    let year = &told["data"];
    assert_eq!((&told["year"], &year["total_listen_count"]), (&json!(2023), &json!(2)));
    assert_eq!((&year["day_of_week"], &year["most_listened_year"]), (&json!("Tuesday"), &json!({ "2007": 2 })));
    let days = year["listens_per_day"].as_array().unwrap();
    assert_eq!((days.len(), &days[0]["time_range"]), (365, &json!("01 January 2023")));
    assert_eq!((&year["top_artists"][0]["listen_count"], &year["total_release_groups_count"]), (&json!(2), &json!(1)));
    for (path, status) in [
        ("artist-map", StatusCode::NO_CONTENT),
        ("year-in-music/2001", StatusCode::NOT_FOUND),
        ("year-in-music/then", StatusCode::BAD_REQUEST),
        ("daily-activity?range=era", StatusCode::BAD_REQUEST),
    ] {
        assert_eq!(send(&f.app, get(&format!("/1/stats/user/owner/{path}"), Some(&f.key))).await.0, status, "{path}");
        let other = get(&format!("/1/stats/user/other/{path}"), Some(&f.key));
        assert_eq!(send(&f.app, other).await.0, StatusCode::NOT_FOUND, "{path}");
    }
}
