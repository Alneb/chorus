//! ListenBrainz's feedback: the caller's loves and hates, which are chorus's likes. What other people
//! here feel about a recording is never told.

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use chorus_domain::entity::Recording;
use chorus_domain::id::{Mbid, RecordingId, UserId};
use chorus_domain::like::{Feeling, LikeTarget};
use chorus_domain::listen::{ListenText, MessyKey};
use chorus_services::model::StoredLike;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::charts::failed;
use crate::listenbrainz::{
    DEFAULT_COUNT, LbError, MAX_COUNT, Own, Scrobbler, integer, internal_from, key_of_msid, known_songs, msid, number,
    track_metadata,
};
use crate::{LbState, to_secs};

pub(crate) fn router() -> Router<Arc<LbState>> {
    Router::new()
        .route("/1/feedback/recording-feedback", post(feedback))
        .route("/1/feedback/user/{user}/get-feedback", get(of_user))
        .route("/1/feedback/user/{user}/get-feedback-for-recordings", get(asked_for).post(posted_for))
        .route("/1/feedback/recording/{recording}/get-feedback-mbid", get(of_mbid))
        .route("/1/feedback/recording/{recording}/get-feedback", get(of_msid))
}

/// So many likes are read at most.
const MOST: u32 = 100_000;

#[derive(Debug, Deserialize)]
struct FeedbackBody {
    recording_mbid: Option<String>,
    recording_msid: Option<String>,
    score: Option<Value>,
}

fn mbid(s: &str) -> Result<Mbid<Recording>, LbError> {
    Mbid::parse(s.trim()).map_err(|_| LbError::bad("recording_mbid is not a valid UUID."))
}

fn key(s: &str) -> Result<MessyKey, LbError> {
    key_of_msid(s).ok_or_else(|| LbError::bad("recording_msid is not a valid UUID."))
}

/// `POST /1/feedback/recording-feedback`: `score` 1 love, -1 hate, 0 remove, for a
/// `recording_mbid` or a `recording_msid` (one chorus gave out: a listen's or `playing_now`'s
/// key). Stored as a like and mirrored to the user's ListenBrainz and Last.fm.
async fn feedback(
    State(state): State<Arc<LbState>>,
    Scrobbler(device): Scrobbler,
    body: Bytes,
) -> Result<Response, LbError> {
    let b: FeedbackBody =
        serde_json::from_slice(&body).map_err(|_| LbError::bad("Invalid JSON document submitted."))?;
    let score = b.score.as_ref().and_then(integer).ok_or_else(|| LbError::bad("JSON document requires a score."))?;
    let wish = Feeling::from_lb_score(score).map_err(|e| LbError::bad(e.to_string()))?;
    let user = device.user.id;
    let target = if let Some(m) = b.recording_mbid.as_deref().filter(|m| !m.trim().is_empty()) {
        LikeTarget::Mbid(mbid(m)?)
    } else if let Some(m) = b.recording_msid.as_deref() {
        let text = state.scrobbles.text_for_key(user, &key(m)?).await.map_err(|e| internal_from(&e))?;
        LikeTarget::Text(Box::new(text.ok_or_else(|| {
            LbError::bad("chorus knows no listen with this recording_msid; send the recording_mbid instead.")
        })?))
    } else {
        return Err(LbError::bad("JSON document must contain either recording_msid or recording_mbid."));
    };
    state.scrobbles.set_like(user, target, wish).await.map_err(|e| internal_from(&e))?;
    Ok(axum::Json(json!({ "status": "ok" })).into_response())
}

#[derive(Debug, Deserialize)]
struct PageQuery {
    score: Option<String>,
    count: Option<String>,
    offset: Option<String>,
    /// `true`: each with its `track_metadata`.
    metadata: Option<String>,
}

async fn all_likes(state: &LbState, user: UserId) -> Result<Vec<StoredLike>, LbError> {
    state.svc().per_user().likes(user, MOST).await.map_err(|e| failed(&e))
}

/// The key of a like's words, if it has any.
fn key_of(l: &StoredLike) -> Option<MessyKey> {
    let (artist, title) = l.artist.as_deref().zip(l.title.as_deref())?;
    Some(MessyKey::of(artist, title, l.release.as_deref()))
}

/// The recording a client asks about: by its ids, and the song here they mean.
#[derive(Debug, Default)]
struct Subject {
    mbid: Option<Mbid<Recording>>,
    msid: Option<MessyKey>,
    song: Option<RecordingId>,
}

impl Subject {
    fn is_of(&self, l: &StoredLike) -> bool {
        (self.song.is_some() && self.song == l.recording)
            || (self.mbid.is_some() && self.mbid == l.recording_mbid)
            || (self.msid.is_some() && self.msid == key_of(l))
    }
}

async fn by_mbids(state: &LbState, ids: &[Mbid<Recording>]) -> Result<Vec<Subject>, LbError> {
    let songs = state.svc().ids().recordings_by_mbid(ids).await.map_err(|e| failed(&e))?;
    Ok(ids.iter().map(|id| Subject { mbid: Some(*id), msid: None, song: songs.get(id).copied() }).collect())
}

async fn by_msid(state: &LbState, user: UserId, key: MessyKey) -> Result<Subject, LbError> {
    let link = state.scrobbles.link_of(user, &key).await.map_err(|e| internal_from(&e))?;
    Ok(Subject { mbid: None, msid: Some(key), song: link.map(|l| l.recording) })
}

/// `likes` as LB lists feedback.
async fn items(state: &LbState, user: &str, likes: &[&StoredLike], with_names: bool) -> Result<Vec<Value>, LbError> {
    let known = known_songs(state, likes.iter().filter_map(|l| l.recording)).await?;
    let item = |l: &&StoredLike| {
        let mbid = l.recording_mbid.or_else(|| known.get(&l.recording?)?.recording);
        let mut item = json!({
            "created": to_secs(l.updated_at),
            "recording_mbid": mbid.map(|m| m.to_string()),
            "recording_msid": key_of(l).as_ref().map(msid),
            "score": Feeling::lb_score(Some(l.feeling)),
            "user_id": user,
        });
        // LB's shape: null for one loved by its id alone, whose names nobody here knows.
        if with_names {
            let names = l.artist.as_deref().zip(l.title.as_deref());
            let text = names.and_then(|(a, t)| ListenText::new(a, t, l.release.as_deref()).ok());
            item["track_metadata"] = text.map_or(Value::Null, |mut text| {
                text.recording_mbid = mbid;
                track_metadata(&text, l.recording, &known)
            });
        }
        item
    };
    Ok(likes.iter().map(item).collect())
}

/// The page of the user's feedback `q` asks for, of one recording if `of` says so.
async fn page(
    state: &LbState,
    (user, name): (UserId, &str),
    q: &PageQuery,
    of: Option<&Subject>,
) -> Result<Response, LbError> {
    let only = number(q.score.as_deref(), "score")?
        .map(|s| Feeling::from_lb_score(s).map_err(|e| LbError::bad(e.to_string())))
        .transpose()?
        .flatten();
    let count = number(q.count.as_deref(), "count")?.unwrap_or(i64::from(DEFAULT_COUNT)).clamp(0, i64::from(MAX_COUNT));
    let count = usize::try_from(count).unwrap_or(0);
    let offset = usize::try_from(number(q.offset.as_deref(), "offset")?.unwrap_or(0).max(0)).unwrap_or(0);
    let likes = all_likes(state, user).await?;
    let wanted = |l: &&StoredLike| only.is_none_or(|f| l.feeling == f) && of.is_none_or(|s| s.is_of(l));
    let matching: Vec<&StoredLike> = likes.iter().filter(wanted).collect();
    let shown: Vec<&StoredLike> = matching.iter().copied().skip(offset).take(count).collect();
    let with_names = q.metadata.as_deref().is_some_and(|v| v.eq_ignore_ascii_case("true"));
    let page = items(state, name, &shown, with_names).await?;
    Ok(axum::Json(json!({ "feedback": page, "count": page.len(), "offset": offset, "total_count": matching.len() }))
        .into_response())
}

/// `GET /1/feedback/user/{user}/get-feedback`: the user's likes, newest first (LB's shape;
/// a key of that user only, like the listens).
async fn of_user(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<PageQuery>,
) -> Result<Response, LbError> {
    page(&state, (d.user.id, &d.user.name), &q, None).await
}

/// `GET /1/feedback/recording/{mbid}/get-feedback-mbid`: only what the caller feels about it.
async fn of_mbid(
    State(state): State<Arc<LbState>>,
    Scrobbler(d): Scrobbler,
    Path(recording): Path<String>,
    Query(q): Query<PageQuery>,
) -> Result<Response, LbError> {
    let subject = by_mbids(&state, &[mbid(&recording)?]).await?.pop();
    page(&state, (d.user.id, &d.user.name), &q, subject.as_ref()).await
}

/// `GET /1/feedback/recording/{msid}/get-feedback`: only what the caller feels about it.
async fn of_msid(
    State(state): State<Arc<LbState>>,
    Scrobbler(d): Scrobbler,
    Path(recording): Path<String>,
    Query(q): Query<PageQuery>,
) -> Result<Response, LbError> {
    let subject = by_msid(&state, d.user.id, key(&recording)?).await?;
    page(&state, (d.user.id, &d.user.name), &q, Some(&subject)).await
}

#[derive(Debug, Deserialize)]
struct RecordingsQuery {
    /// The old name of `recording_msids`.
    recordings: Option<String>,
    recording_msids: Option<String>,
    recording_mbids: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RecordingsBody {
    #[serde(default)]
    recording_msids: Vec<String>,
    #[serde(default)]
    recording_mbids: Vec<String>,
}

fn listed(s: Option<String>) -> Vec<String> {
    let s = s.unwrap_or_default();
    s.split(',').map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned).collect()
}

/// `GET /1/feedback/user/{user}/get-feedback-for-recordings`.
async fn asked_for(
    State(state): State<Arc<LbState>>,
    Own(d): Own,
    Query(q): Query<RecordingsQuery>,
) -> Result<Response, LbError> {
    let body = RecordingsBody {
        recording_msids: listed(q.recording_msids.or(q.recordings)),
        recording_mbids: listed(q.recording_mbids),
    };
    for_recordings(&state, (d.user.id, &d.user.name), &body).await
}

/// The same with the ids in the body, for many of them.
async fn posted_for(State(state): State<Arc<LbState>>, Own(d): Own, body: Bytes) -> Result<Response, LbError> {
    let body = serde_json::from_slice(&body).map_err(|_| LbError::bad("Invalid JSON document submitted."))?;
    for_recordings(&state, (d.user.id, &d.user.name), &body).await
}

/// One item for each recording asked for; `score` 0 when the user said nothing of it.
async fn for_recordings(
    state: &LbState,
    (user, name): (UserId, &str),
    asked: &RecordingsBody,
) -> Result<Response, LbError> {
    match asked.recording_msids.len() + asked.recording_mbids.len() {
        0 => return Err(LbError::bad("No valid recording msid or recording mbid found.")),
        n if n > MAX_COUNT as usize => {
            return Err(LbError::bad(format!("No more than {MAX_COUNT} recordings at once.")));
        }
        _ => {}
    }
    let ids = asked.recording_mbids.iter().map(|m| mbid(m)).collect::<Result<Vec<_>, _>>()?;
    let mut subjects = by_mbids(state, &ids).await?;
    for m in &asked.recording_msids {
        subjects.push(by_msid(state, user, key(m)?).await?);
    }
    let likes = all_likes(state, user).await?;
    let said: Vec<Option<&StoredLike>> = subjects.iter().map(|s| likes.iter().find(|l| s.is_of(l))).collect();
    let found: Vec<&StoredLike> = said.iter().copied().flatten().collect();
    let mut found = items(state, name, &found, false).await?.into_iter();
    let mut feedback = Vec::with_capacity(subjects.len());
    for (subject, like) in subjects.iter().zip(&said) {
        let mut item = like.and_then(|_| found.next()).unwrap_or_else(
            || json!({ "created": null, "recording_mbid": null, "recording_msid": null, "score": 0, "user_id": name }),
        );
        // The id it was asked by, which the client looks for.
        if let Some(m) = subject.mbid {
            item["recording_mbid"] = json!(m.to_string());
        }
        if let Some(k) = &subject.msid {
            item["recording_msid"] = json!(msid(k));
        }
        feedback.push(item);
    }
    Ok(axum::Json(json!({ "feedback": feedback })).into_response())
}
