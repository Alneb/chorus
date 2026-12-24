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
