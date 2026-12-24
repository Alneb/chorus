//! What ListenBrainz has and a personal server doesn't: followers, pins, a timeline, statistics of
//! everybody. Where LB has an answer for "nothing yet" that is true here, chorus gives it; everything
//! else says 501 and why. Nothing is made up, and other people here are never told of.
//!
//! The table of every documented endpoint is in docs/design/SCROBBLES.md.

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, any, get, post};
use chorus_domain::entity::Recording;
use chorus_domain::id::Mbid;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::LbState;
use crate::listenbrainz::{LbError, MAX_COUNT, Own, Scrobbler, number};

pub(crate) fn router() -> Router<Arc<LbState>> {
    let mut router = empty().merge(popularity());
    for (path, why) in NOT_OFFERED {
        router = router.route(path, not_offered(why));
    }
    router
}

const NO_PINS: &str = "chorus has no pins.";
const NO_FOLLOWING: &str = "Nobody follows anybody in chorus.";
const NO_TIMELINE: &str = "chorus has no timeline.";
const NO_SETTINGS: &str = "chorus has its own settings.";
const NO_TAGS: &str = "chorus's playlists have no tags.";
const NO_SERVICES: &str = "Playlists are brought in and out in chorus itself.";
const NO_RADIO: &str = "chorus's radios are in chorus itself.";
const NO_RATINGS: &str = "chorus makes no recommendations of ListenBrainz's kind to rate.";

/// Asked for in vain, whatever the method, and why.
const NOT_OFFERED: &[(&str, &str)] = &[
    ("/1/pin", NO_PINS),
    ("/1/user/{user}/follow", NO_FOLLOWING),
    ("/1/user/{user}/unfollow", NO_FOLLOWING),
    ("/1/user/{user}/feed/events/delete", NO_TIMELINE),
    ("/1/user/{user}/feed/events/hide", NO_TIMELINE),
    ("/1/user/{user}/feed/events/unhide", NO_TIMELINE),
    ("/1/user/{user}/timeline-event/create/{kind}", NO_TIMELINE),
    ("/1/settings/{*setting}", NO_SETTINGS),
    ("/1/feedback/import", "Loves are brought in by chorus's own import."),
    ("/1/recommendation/feedback/submit", NO_RATINGS),
    ("/1/recommendation/feedback/delete", NO_RATINGS),
    ("/1/playlist/{playlist}/tags", NO_TAGS),
    ("/1/playlist/{playlist}/tags/{*tag}", NO_TAGS),
    ("/1/playlist/{playlist}/export/{service}", NO_SERVICES),
    ("/1/playlist/export-jspf/{service}", NO_SERVICES),
    ("/1/playlist/import/{service}", NO_SERVICES),
    ("/1/playlist/import/musicbrainz/collections", NO_SERVICES),
    ("/1/playlist/spotify/{playlist}/tracks", NO_SERVICES),
    ("/1/playlist/apple_music/{playlist}/tracks", NO_SERVICES),
    ("/1/playlist/soundcloud/{playlist}/tracks", NO_SERVICES),
    ("/1/explore/lb-radio", NO_RADIO),
    ("/1/lb-radio/tags", NO_RADIO),
    ("/1/lb-radio/artist/{artist}", NO_RADIO),
    ("/1/explore/color/{color}", "chorus doesn't sort covers by colour."),
    ("/1/explore/fresh-releases", "chorus keeps only the new releases of a user's own artists."),
    ("/1/explore/fresh-releases/", "chorus keeps only the new releases of a user's own artists."),
    ("/1/art/{*picture}", "chorus draws no pictures of statistics."),
    ("/1/donors/{*list}", "chorus has no donors."),
    ("/1/stats/user/{user}/year-in-music/legacy/{year}", "Ask for the year without `legacy`."),
];

fn not_offered(why: &'static str) -> MethodRouter<Arc<LbState>> {
    any(move || async move { LbError::not_offered(why) })
}

/// LB's own answers for "there is nothing".
fn empty() -> Router<Arc<LbState>> {
    let mut router = Router::new()
        .route("/1/user/{user}/similar-users", get(similar_users))
        .route("/1/user/{user}/similar-to/{other}", get(not_calculated))
        .route("/1/cf/recommendation/user/{user}/recording", get(not_calculated))
        .route("/1/user/{user}/feed/events", get(events))
        .route("/1/user/{user}/feed/events/{event}", get(no_event))
        .route("/1/user/{user}/feed/events/listens/following", get(events))
        .route("/1/user/{user}/feed/events/listens/similar", get(events))
        .route("/1/{user}/pins", get(pins))
        .route("/1/{user}/pins/following", get(pins_of_followed))
        .route("/1/{user}/pins/current", get(no_current_pin))
        .route("/1/pin/{row}", get(no_pin))
        .route("/1/pin/unpin", post(no_pin))
        .route("/1/pin/delete/{row}", post(no_pin))
        .route("/1/pin/update/{row}", post(no_pin))
        .route("/1/recommendation/feedback/user/{user}", get(ratings))
        .route("/1/recommendation/feedback/user/{user}/recordings", get(ratings_of))
        .route("/1/status/get-dump-info", get(no_dump))
        // Told of everybody's listens, these would tell of the few other people here.
        .route("/1/stats/artist/{id}/listeners", get(unknown))
        .route("/1/stats/release-group/{id}/listeners", get(unknown));
    for of in SITEWIDE {
        router = router.route(&format!("/1/stats/sitewide/{of}"), get(unknown));
    }
    router
}

const SITEWIDE: [&str; 9] = [
    "artists",
    "releases",
    "release-groups",
    "recordings",
    "listening-activity",
    "artist-activity",
    "artist-evolution-activity",
    "era-activity",
    "artist-map",
];

/// 204: statistics LB hasn't calculated.
async fn unknown(Scrobbler(_): Scrobbler) -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn not_calculated(Own(_): Own) -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn similar_users(Own(_): Own) -> Response {
    axum::Json(json!({ "payload": [] })).into_response()
}

async fn events(Own(d): Own) -> Response {
    axum::Json(json!({ "payload": { "count": 0, "events": [], "user_id": d.user.name } })).into_response()
}

async fn no_event(Own(_): Own) -> LbError {
    LbError::none("Cannot find this event.")
}

async fn no_pin(Scrobbler(_): Scrobbler) -> LbError {
    LbError::none("Cannot find a pinned recording of yours.")
}

async fn no_dump(Scrobbler(_): Scrobbler) -> LbError {
    LbError::none("chorus has no data dumps.")
}

#[derive(Debug, Deserialize)]
struct PageQuery {
    offset: Option<String>,
    count: Option<String>,
}

impl PageQuery {
    /// The offset asked for, which LB's lists repeat.
    fn offset(&self) -> Result<i64, LbError> {
        number(self.count.as_deref(), "count")?;
        Ok(number(self.offset.as_deref(), "offset")?.unwrap_or(0).max(0))
    }
}

async fn pins(Own(d): Own, Query(q): Query<PageQuery>) -> Result<Response, LbError> {
    let body = json!({
        "count": 0, "offset": q.offset()?, "pinned_recordings": [], "total_count": 0, "user_name": d.user.name,
    });
    Ok(axum::Json(body).into_response())
}

async fn pins_of_followed(Own(d): Own, Query(q): Query<PageQuery>) -> Result<Response, LbError> {
    let body = json!({ "count": 0, "offset": q.offset()?, "pinned_recordings": [], "user_name": d.user.name });
    Ok(axum::Json(body).into_response())
}

async fn no_current_pin(Own(d): Own) -> Response {
    axum::Json(json!({ "pinned_recording": null, "user_name": d.user.name })).into_response()
}

async fn ratings(Own(d): Own, Query(q): Query<PageQuery>) -> Result<Response, LbError> {
    let body = json!({ "count": 0, "feedback": [], "offset": q.offset()?, "total_count": 0, "user_name": d.user.name });
    Ok(axum::Json(body).into_response())
}

async fn ratings_of(Own(d): Own) -> Response {
    axum::Json(json!({ "feedback": [], "user_name": d.user.name })).into_response()
}

/// How popular a thing is among everybody: nobody asked everybody, so LB's null for what it has no data of.
fn popularity() -> Router<Arc<LbState>> {
    let counts = |field: &'static str| {
        post(move |caller: Scrobbler, body: Bytes| async move { no_counts(&caller, field, &body) })
    };
    Router::new()
        .route("/1/popularity/recording", counts("recording_mbid"))
        .route("/1/popularity/artist", counts("artist_mbid"))
        .route("/1/popularity/release", counts("release_mbid"))
        .route("/1/popularity/release-group", counts("release_group_mbid"))
        .route("/1/popularity/top-recordings-for-artist/{artist}", get(no_top))
        .route("/1/popularity/top-release-groups-for-artist/{artist}", get(no_top))
}

fn no_counts(_: &Scrobbler, field: &str, body: &[u8]) -> Result<Response, LbError> {
    let body: Value = serde_json::from_slice(body).map_err(|_| LbError::bad("Invalid JSON document submitted."))?;
    let list = format!("{field}s");
    let asked = body[list.as_str()].as_array().ok_or_else(|| LbError::bad(format!("{list} is required.")))?;
    if asked.len() > MAX_COUNT as usize {
        return Err(LbError::bad(format!("No more than {MAX_COUNT} ids at once.")));
    }
    let item = |id: &Value| {
        // Any kind of MusicBrainz id has this form.
        let id = id.as_str().and_then(|s| Mbid::<Recording>::parse(s.trim()).ok());
        let id = id.ok_or_else(|| LbError::bad(format!("A {field} is not valid.")))?;
        Ok(json!({ field: id.to_string(), "total_listen_count": null, "total_user_count": null }))
    };
    let items: Vec<Value> = asked.iter().map(item).collect::<Result<_, LbError>>()?;
    Ok(axum::Json(items).into_response())
}

async fn no_top(Scrobbler(_): Scrobbler) -> Response {
    axum::Json(json!([])).into_response()
}
