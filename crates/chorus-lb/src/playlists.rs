//! ListenBrainz's playlists API over chorus's playlists: those the caller owns and those shared with
//! them, as JSPF with MusicBrainz's extensions. A key needs the `playlists` scope.
//!
//! A playlist's `playlist_mbid` is its public id in chorus. Here every playlist is private: `public`
//! is always false, and who else sees one is chosen in chorus. Every edit is in the playlist's
//! history and can be undone there, and a deleted playlist can be brought back.

use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{FromRequestParts, Path, State};
use axum::http::header;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use chorus_domain::entity::Playlist;
use chorus_domain::id::{PlaylistId, RecordingId, Uid, UserId};
use chorus_domain::playlist::{Access, EntryHints, PlaylistKind};
use chorus_domain::time::UnixMs;
use chorus_services::ServiceError;
use chorus_services::model::{EntryRow, NewEntry, Place, PlaylistRow, SongIds};
use chorus_services::playlist_files::{self, Doc, DocEntry, Format};
use chrono::{DateTime, SecondsFormat};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::LbState;
use crate::listenbrainz::{
    Ask, DEFAULT_COUNT, LbError, MAX_COUNT, OwnPlaylists, PlaylistsKey, failed, json_body, known_songs, named, number,
};

/// LB's `MAX_RECORDINGS_PER_ADD`.
const MAX_PER_ADD: usize = 100;
/// The shortest text a search takes.
const MIN_QUERY: usize = 3;
const PLAYLIST_EXT: &str = "https://musicbrainz.org/doc/jspf#playlist";
const TRACK_EXT: &str = "https://musicbrainz.org/doc/jspf#track";

pub(crate) fn router() -> Router<Arc<LbState>> {
    Router::new()
        .route("/1/user/{user}/playlists", get(own))
        .route("/1/user/{user}/playlists/createdfor", get(created_for))
        .route("/1/user/{user}/playlists/recommendations", get(created_for))
        .route("/1/user/{user}/playlists/collaborator", get(shared))
        .route("/1/user/{user}/playlists/search", get(search_own))
        .route("/1/user/{user}/playlists/tags", get(tags))
        .route("/1/playlist/search", get(search))
        .route("/1/playlist/create", post(create))
        .route("/1/playlist/edit/{playlist}", post(edit))
        .route("/1/playlist/{playlist}", get(one))
        .route("/1/playlist/{playlist}/xspf", get(xspf))
        .route("/1/playlist/{playlist}/item/add", post(add))
        .route("/1/playlist/{playlist}/item/add/{offset}", post(add_at))
        .route("/1/playlist/{playlist}/item/move", post(move_items))
        .route("/1/playlist/{playlist}/item/delete", post(delete_items))
        .route("/1/playlist/{playlist}/delete", post(delete))
        .route("/1/playlist/{playlist}/copy", post(copy))
}

/// What a playlist use case refused, as LB says it.
fn refused(e: &ServiceError) -> LbError {
    match e {
        ServiceError::NotFound(what) => LbError::none(format!("Cannot find {what}.")),
        ServiceError::Forbidden(why) => LbError::forbidden(*why),
        ServiceError::Refused(why) | ServiceError::Conflict(why) => LbError::bad(why.clone()),
        e @ ServiceError::Store(_) if e.is_unique_violation() => {
            LbError::bad("You have a playlist with this name already.")
        }
        e @ ServiceError::Store(_) => failed(e),
    }
}

fn done() -> Response {
    axum::Json(json!({ "status": "ok" })).into_response()
}

fn date(at: UnixMs) -> Option<String> {
    Some(DateTime::from_timestamp_millis(at.0)?.to_rfc3339_opts(SecondsFormat::Millis, true))
}

/// The `{playlist}` of an address, which the caller must see.
struct Seen {
    state: Arc<LbState>,
    user: UserId,
    playlist: PlaylistRow,
}

impl FromRequestParts<Arc<LbState>> for Seen {
    type Rejection = LbError;

    async fn from_request_parts(parts: &mut Parts, state: &Arc<LbState>) -> Result<Self, LbError> {
        let PlaylistsKey(d) = PlaylistsKey::from_request_parts(parts, state).await?;
        let uid = named(parts, state, "playlist").await?;
        let none = || LbError::none(format!("Cannot find playlist: {uid}"));
        let known: Uid<Playlist> = uid.parse().map_err(|_| LbError::bad("Provided playlist ID is invalid."))?;
        let id: PlaylistId = state.svc().ids().live(known).await.map_err(|e| refused(&e))?.ok_or_else(none)?;
        let playlist = match state.svc().playlists().playlist(d.user.id, id).await {
            Err(ServiceError::NotFound(_)) => return Err(none()),
            row => row.map_err(|e| refused(&e))?,
        };
        Ok(Self { state: Arc::clone(state), user: d.user.id, playlist })
    }
}

/// A playlist as JSPF, with `tracks`.
fn jspf(p: &PlaylistRow, tracks: &[Value]) -> Value {
    json!({ "playlist": {
        "creator": p.owner_name,
        "date": date(p.created_at),
        "identifier": format!("https://listenbrainz.org/playlist/{}", p.uid),
        "title": p.name,
        "track": tracks,
        "extension": { PLAYLIST_EXT: {
            "creator": p.owner_name,
            "public": false,
            "last_modified_at": date(p.updated_at),
        } },
    } })
}

/// `tag` may come more than once.
#[derive(Debug, Default, Deserialize)]
#[serde(from = "Vec<(String, String)>")]
struct ListQuery {
    count: Option<String>,
    offset: Option<String>,
    tag: Option<String>,
    query: Option<String>,
    /// The old name of `query`.
    name: Option<String>,
    /// `type`.
    of: Option<String>,
}

impl From<Vec<(String, String)>> for ListQuery {
    fn from(params: Vec<(String, String)>) -> Self {
        let mut q = Self::default();
        for (name, value) in params {
            match name.as_str() {
                "count" => q.count = Some(value),
                "offset" => q.offset = Some(value),
                "tag" => q.tag = Some(value),
                "query" => q.query = Some(value),
                "name" => q.name = Some(value),
                "type" => q.of = Some(value),
                _ => {}
            }
        }
        q
    }
}

impl ListQuery {
    /// The words to search for.
    fn words(&self) -> Result<String, LbError> {
        let words = self.query.as_deref().or(self.name.as_deref()).unwrap_or_default().trim().to_lowercase();
        if words.chars().count() < MIN_QUERY {
            return Err(LbError::bad(format!("The query must be at least {MIN_QUERY} characters long.")));
        }
        Ok(words)
    }
}

/// The caller's playlists that `which` takes, without their songs.
async fn list(
    state: &LbState,
    user: UserId,
    q: &ListQuery,
    which: impl Fn(&PlaylistRow) -> bool + Send,
) -> Result<Response, LbError> {
    let count = number(q.count.as_deref(), "count")?.unwrap_or(i64::from(DEFAULT_COUNT)).clamp(0, i64::from(MAX_COUNT));
    let offset = number(q.offset.as_deref(), "offset")?.unwrap_or(0).max(0);
    let all = state.svc().playlists().playlists(user).await.map_err(|e| refused(&e))?;
    // chorus's playlists have no tags, so none has the one asked for.
    let found: Vec<&PlaylistRow> = all.iter().filter(|p| q.tag.is_none() && which(p)).collect();
    let page = found.iter().skip(usize::try_from(offset).unwrap_or(usize::MAX));
    let page: Vec<Value> = page.take(usize::try_from(count).unwrap_or(0)).map(|p| jspf(p, &[])).collect();
    let body = json!({ "count": count, "offset": offset, "playlist_count": found.len(), "playlists": page });
    Ok(axum::Json(body).into_response())
}

/// Made by a person, not for them.
fn by_hand(p: &PlaylistRow) -> bool {
    matches!(p.kind, PlaylistKind::Static | PlaylistKind::Smart)
}

/// `GET /1/user/{user}/playlists`: those the caller made.
async fn own(Ask { state, d, q, .. }: Ask<ListQuery, OwnPlaylists>) -> Result<Response, LbError> {
    list(&state, d.user.id, &q, |p| p.access == Access::Owner && by_hand(p)).await
}

/// `GET /1/user/{user}/playlists/createdfor` and `…/recommendations`: those chorus, or a service it
/// mirrors, makes for the caller.
async fn created_for(Ask { state, d, q, .. }: Ask<ListQuery, OwnPlaylists>) -> Result<Response, LbError> {
    list(&state, d.user.id, &q, |p| p.access == Access::Owner && !by_hand(p)).await
}

/// `GET /1/user/{user}/playlists/collaborator`: those others shared with the caller to edit.
async fn shared(Ask { state, d, q, .. }: Ask<ListQuery, OwnPlaylists>) -> Result<Response, LbError> {
    list(&state, d.user.id, &q, |p| p.access == Access::Editor).await
}

/// `GET /1/user/{user}/playlists/search`.
async fn search_own(Ask { state, d, q, .. }: Ask<ListQuery, OwnPlaylists>) -> Result<Response, LbError> {
    let words = q.words()?;
    let of: fn(Access) -> bool = match q.of.as_deref() {
        None | Some("") => |_| true,
        Some("owned") => |access| access == Access::Owner,
        Some("collaborative") => |access| access == Access::Editor,
        Some(other) => return Err(LbError::bad(format!("Invalid type: {other}"))),
    };
    list(&state, d.user.id, &q, move |p| of(p.access) && p.name.to_lowercase().contains(&words)).await
}

/// `GET /1/playlist/search`: of all the caller sees; chorus has no public playlists.
async fn search(Ask { state, d, q, .. }: Ask<ListQuery, PlaylistsKey>) -> Result<Response, LbError> {
    let words = q.words()?;
    list(&state, d.user.id, &q, move |p| p.name.to_lowercase().contains(&words)).await
}

/// `GET /1/user/{user}/playlists/tags`: chorus's playlists have none.
async fn tags(OwnPlaylists(_): OwnPlaylists) -> Response {
    axum::Json(json!({ "tags": [] })).into_response()
}

/// A song of a playlist: its words, and what the library knows of it.
fn described(e: &EntryRow, known: Option<&SongIds>) -> EntryHints {
    let mut hints = e.hints.clone();
    hints.location = None;
    if let Some(song) = known {
        hints.title = song.title.clone().or(hints.title);
        hints.recording_mbid = song.recording.map(|m| m.to_string()).or(hints.recording_mbid);
        hints.duration_ms = song.length.map(|d| d.0).or(hints.duration_ms);
    }
    hints
}

async fn entries(state: &LbState, user: UserId, playlist: PlaylistId) -> Result<Vec<EntryRow>, LbError> {
    state.svc().playlists().playlist_entries(user, playlist).await.map_err(|e| refused(&e))
}

/// `GET /1/playlist/{playlist}`.
async fn one(Seen { state, user, playlist }: Seen) -> Result<Response, LbError> {
    let rows = entries(&state, user, playlist.id).await?;
    let known = known_songs(&state, songs(&rows)).await?;
    let track = |e: &EntryRow| {
        let song = e.matched.recording().and_then(|r| known.get(&r));
        let hints = described(e, song);
        let ids: Vec<String> =
            hints.recording_mbid.iter().map(|m| format!("https://musicbrainz.org/recording/{m}")).collect();
        let artists = song.map(|s| s.artists.as_slice()).unwrap_or_default();
        let artists: Vec<String> = artists.iter().map(|m| format!("https://musicbrainz.org/artist/{m}")).collect();
        let mut track = json!({
            "identifier": ids,
            "title": hints.title,
            "creator": hints.artist,
            "extension": { TRACK_EXT: { "added_at": date(e.added_at), "artist_identifiers": artists } },
        });
        if let Some(album) = hints.album {
            track["album"] = json!(album);
        }
        if let Some(ms) = hints.duration_ms {
            track["duration"] = json!(ms);
        }
        track
    };
    let tracks: Vec<Value> = rows.iter().map(track).collect();
    Ok(axum::Json(jspf(&playlist, &tracks)).into_response())
}

fn songs(rows: &[EntryRow]) -> Vec<RecordingId> {
    rows.iter().filter_map(|e| e.matched.recording()).collect()
}

/// `GET /1/playlist/{playlist}/xspf`.
async fn xspf(Seen { state, user, playlist }: Seen) -> Result<Response, LbError> {
    let rows = entries(&state, user, playlist.id).await?;
    let known = known_songs(&state, songs(&rows)).await?;
    let entry = |e: &EntryRow| DocEntry {
        hints: described(e, e.matched.recording().and_then(|r| known.get(&r))),
        ..DocEntry::default()
    };
    let doc = Doc {
        title: Some(playlist.name),
        identifier: None,
        made_at: Some(playlist.created_at),
        entries: rows.iter().map(entry).collect(),
    };
    let body = playlist_files::write(Format::Xspf, &doc);
    Ok(([(header::CONTENT_TYPE, "application/xspf+xml; charset=utf-8")], body).into_response())
}

/// A JSPF a client sent: its title and songs. What chorus can't do with one is refused, not dropped.
fn sent(body: &[u8]) -> Result<Doc, LbError> {
    let raw: Value = json_body(body)?;
    let extension = &raw["playlist"]["extension"][PLAYLIST_EXT];
    let given = |v: &Value| !v.is_null() && *v != json!("") && *v != json!([]);
    if given(&extension["created_for"]) {
        return Err(LbError::forbidden("Playlists can't be created for other users."));
    }
    if given(&extension["collaborators"]) {
        return Err(LbError::bad("Share a playlist in chorus: collaborators can't be named here."));
    }
    playlist_files::read(Format::Jspf, body).ok_or_else(|| LbError::bad("JSPF playlist is not valid."))
}

fn title(doc: &Doc) -> Option<&str> {
    doc.title.as_deref().map(str::trim).filter(|t| !t.is_empty())
}

async fn new_entries(state: &LbState, doc: Doc) -> Result<Vec<NewEntry>, LbError> {
    let songs = doc.entries.into_iter().map(|e| e.hints).collect();
    state.svc().playlists().entries_described(songs).await.map_err(|e| refused(&e))
}

/// `POST /1/playlist/create`.
async fn create(
    State(state): State<Arc<LbState>>,
    PlaylistsKey(d): PlaylistsKey,
    body: Bytes,
) -> Result<Response, LbError> {
    let doc = sent(&body)?;
    let name = title(&doc).ok_or_else(|| LbError::bad("JSPF playlist must contain a title element."))?.to_owned();
    let entries = new_entries(&state, doc).await?;
    let made = state.svc().playlists().create_with_entries(d.user.id, &name, &entries).await;
    made_new(&state, d.user.id, made.map_err(|e| refused(&e))?).await
}

/// LB's answer about a playlist just made.
async fn made_new(state: &LbState, user: UserId, playlist: PlaylistId) -> Result<Response, LbError> {
    let row = state.svc().playlists().playlist(user, playlist).await.map_err(|e| refused(&e))?;
    Ok(axum::Json(json!({ "status": "ok", "playlist_mbid": row.uid.to_string() })).into_response())
}

/// `POST /1/playlist/edit/{playlist}`: its name, by its owner.
async fn edit(Seen { state, user, playlist }: Seen, body: Bytes) -> Result<Response, LbError> {
    let doc = sent(&body)?;
    let name = title(&doc).ok_or_else(|| LbError::bad("JSPF playlist must contain a title element."))?;
    let edited = state.svc().playlists().update_playlist(user, playlist.id, Some(name), None).await;
    edited.map_err(|e| refused(&e))?;
    Ok(done())
}

/// `POST /1/playlist/{playlist}/item/add`: at the end.
async fn add(seen: Seen, body: Bytes) -> Result<Response, LbError> {
    put(seen, None, &body).await
}

/// `POST /1/playlist/{playlist}/item/add/{offset}`: before the song now there.
async fn add_at(seen: Seen, Path((_, offset)): Path<(String, String)>, body: Bytes) -> Result<Response, LbError> {
    let offset = offset.parse().map_err(|_| LbError::bad("offset must be a whole number."))?;
    put(seen, Some(offset), &body).await
}

async fn put(Seen { state, user, playlist }: Seen, offset: Option<usize>, body: &[u8]) -> Result<Response, LbError> {
    let doc = sent(body)?;
    match doc.entries.len() {
        0 => return Err(LbError::bad("The playlist holds no recordings to add.")),
        n if n > MAX_PER_ADD => {
            return Err(LbError::bad(format!("No more than {MAX_PER_ADD} recordings may be added at once.")));
        }
        _ => {}
    }
    let place = match offset {
        None => Place::End,
        Some(n) => entries(&state, user, playlist.id).await?.get(n).map_or(Place::End, |e| Place::Before(e.id)),
    };
    let new = new_entries(&state, doc).await?;
    let added = state.svc().playlists().add_playlist_entries_as(user, playlist.id, place, &new, &[]).await;
    added.map_err(|e| refused(&e))?;
    Ok(done())
}

#[derive(Debug, Deserialize)]
struct MoveBody {
    mbid: Option<String>,
    from: usize,
    to: usize,
    count: usize,
}

#[derive(Debug, Deserialize)]
struct DeleteItems {
    mbid: Option<String>,
    index: usize,
    count: usize,
}

/// The `count` songs from `at` on. `mbid`, when given, must be the first one's: a client that counts in
/// an old copy of the playlist would touch the wrong song.
async fn picked<'a>(
    state: &LbState,
    rows: &'a [EntryRow],
    (at, count): (usize, usize),
    mbid: Option<&str>,
) -> Result<&'a [EntryRow], LbError> {
    let picked = at.checked_add(count).and_then(|end| rows.get(at..end)).filter(|p| !p.is_empty());
    let picked = picked.ok_or_else(|| LbError::bad("The playlist has no such items."))?;
    if let Some((mbid, first)) = mbid.map(str::trim).filter(|m| !m.is_empty()).zip(picked.first()) {
        let known = known_songs(state, first.matched.recording()).await?;
        let own = described(first, first.matched.recording().and_then(|r| known.get(&r))).recording_mbid;
        if own.is_some_and(|own| !own.eq_ignore_ascii_case(mbid)) {
            return Err(LbError::bad(format!("The recording {mbid} is not at this place of the playlist.")));
        }
    }
    Ok(picked)
}

/// `POST /1/playlist/{playlist}/item/move`: `to` counts without the songs moved.
async fn move_items(Seen { state, user, playlist }: Seen, body: Bytes) -> Result<Response, LbError> {
    let b: MoveBody = serde_json::from_slice(&body)
        .map_err(|_| LbError::bad("The body must be JSON with the whole numbers from, to and count."))?;
    let rows = entries(&state, user, playlist.id).await?;
    let moved: Vec<_> =
        picked(&state, &rows, (b.from, b.count), b.mbid.as_deref()).await?.iter().map(|e| e.id).collect();
    let place = rows.iter().map(|e| e.id).filter(|id| !moved.contains(id)).nth(b.to).map_or(Place::End, Place::Before);
    let moved = state.svc().playlists().move_entries(user, playlist.id, &moved, place).await;
    moved.map_err(|e| refused(&e))?;
    Ok(done())
}

/// `POST /1/playlist/{playlist}/item/delete`.
async fn delete_items(Seen { state, user, playlist }: Seen, body: Bytes) -> Result<Response, LbError> {
    let b: DeleteItems = serde_json::from_slice(&body)
        .map_err(|_| LbError::bad("The body must be JSON with the whole numbers index and count."))?;
    let rows = entries(&state, user, playlist.id).await?;
    let gone: Vec<_> =
        picked(&state, &rows, (b.index, b.count), b.mbid.as_deref()).await?.iter().map(|e| e.id).collect();
    let removed = state.svc().playlists().remove_playlist_entries(user, playlist.id, &gone).await;
    removed.map_err(|e| refused(&e))?;
    Ok(done())
}

/// `POST /1/playlist/{playlist}/delete`: by its owner, who can bring it back in chorus.
async fn delete(Seen { state, user, playlist }: Seen) -> Result<Response, LbError> {
    state.svc().playlists().delete_playlist(user, playlist.id).await.map_err(|e| refused(&e))?;
    Ok(done())
}

/// `POST /1/playlist/{playlist}/copy`.
async fn copy(Seen { state, user, playlist }: Seen) -> Result<Response, LbError> {
    let name = format!("Copy of {}", playlist.name);
    let copy = state.svc().playlists().copy_playlist(user, playlist.id, None, Some(&name)).await;
    made_new(&state, user, copy.map_err(|e| refused(&e))?).await
}
