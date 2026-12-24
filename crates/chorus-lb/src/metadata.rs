//! ListenBrainz's metadata questions, answered from the library: only what it has, by MusicBrainz's
//! ids or by names. What chorus doesn't keep (an artist's country and years, relations, votes on
//! tags) is left out. A key needs the `library` scope, as everywhere the library is read.
//!
//! The manual mapping of a listen's text is chorus's link made by hand: the user can change it or take
//! it back in chorus.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get, post};
use chorus_domain::entity::{Artist, Recording, ReleaseGroup};
use chorus_domain::id::{Mbid, RecordingId, UserId};
use chorus_domain::link::LinkMethod;
use chorus_domain::listen::ListenText;
use chorus_services::model::{ArtistOfMbid, Credited, SongIds};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::LbState;
use crate::charts::failed;
use crate::listenbrainz::{LbError, LibraryKey, MAX_COUNT, Scrobbler, internal_from, key_of_msid, msid};

/// LB's `MAX_LOOKUPS_PER_POST` and `MAX_MAPPING_QUERY_LENGTH`.
const MAX_LOOKUPS: usize = 50;
const MAX_NAMES: usize = 250;

pub(crate) fn router() -> Router<Arc<LbState>> {
    let both = |router: Router<Arc<LbState>>, path: &str, to: MethodRouter<Arc<LbState>>| {
        router.route(path, to.clone()).route(&format!("{path}/"), to)
    };
    let mut router = Router::new();
    for (path, to) in [
        ("/1/metadata/recording", get(recordings).post(posted_recordings)),
        ("/1/metadata/release_group", get(albums)),
        ("/1/metadata/artist", get(artists)),
        ("/1/metadata/lookup", get(lookup).post(lookups)),
        ("/1/metadata/submit_manual_mapping", post(map)),
        ("/1/metadata/get_manual_mapping", get(mapped)),
    ] {
        router = both(router, path, to);
    }
    router
}

/// The parts of the metadata asked for beside the thing itself.
#[derive(Debug, Clone, Copy)]
struct Parts {
    artist: bool,
    release: bool,
    tag: bool,
}

impl Parts {
    fn read(inc: Option<&str>) -> Result<Self, LbError> {
        let mut parts = Self { artist: false, release: false, tag: false };
        for word in inc.unwrap_or_default().split_whitespace() {
            match word {
                "artist" => parts.artist = true,
                "release" => parts.release = true,
                "tag" => parts.tag = true,
                // LB's too, always answered here.
                "recording" | "release_group" => {}
                other => return Err(LbError::bad(format!("invalid inc argument '{other}'."))),
            }
        }
        Ok(parts)
    }
}

/// The ids asked for, each once.
fn ids<'a, T>(asked: impl Iterator<Item = &'a str>, name: &str) -> Result<Vec<Mbid<T>>, LbError> {
    let mut out: Vec<Mbid<T>> = Vec::new();
    for id in asked.map(str::trim).filter(|id| !id.is_empty()) {
        let id = Mbid::parse(id).map_err(|_| LbError::bad(format!("{name} {id} is not valid.")))?;
        if !out.contains(&id) {
            out.push(id);
        }
    }
    match out.len() {
        0 => Err(LbError::bad(format!("No {name} was given."))),
        n if n > MAX_COUNT as usize => Err(LbError::bad(format!("No more than {MAX_COUNT} ids at once."))),
        _ => Ok(out),
    }
}

/// What the library knows of the artists of these credits.
async fn artists_of(state: &LbState, credits: &[&[Credited]]) -> Result<HashMap<Mbid<Artist>, ArtistOfMbid>, LbError> {
    let ids: Vec<Mbid<Artist>> = credits.iter().copied().flatten().filter_map(|c| c.mbid).collect();
    state.svc().ids().artists_by_mbid(&ids).await.map_err(|e| failed(&e))
}

/// MusicBrainz writes its types with a capital.
fn capital(s: &str) -> String {
    let mut letters = s.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

fn printed(credit: &[Credited]) -> String {
    credit.iter().flat_map(|c| [c.name.as_str(), c.join.as_str()]).collect()
}

fn credit_json(credit: &[Credited], known: &HashMap<Mbid<Artist>, ArtistOfMbid>) -> Value {
    let part = |c: &Credited| {
        let mut part = json!({
            "name": c.name,
            "artist_mbid": c.mbid.map(|m| m.to_string()),
            "join_phrase": c.join,
        });
        if let Some(kind) = c.mbid.and_then(|m| known.get(&m)?.kind.as_deref()) {
            part["type"] = json!(capital(kind));
        }
        part
    };
    json!({ "name": printed(credit), "artists": credit.iter().map(part).collect::<Vec<_>>() })
}

/// Genres as LB lists tags, without the votes and ids chorus doesn't have.
fn tags(genres: &[String]) -> Vec<Value> {
    genres.iter().map(|g| json!({ "tag": g })).collect()
}

fn at<K: Eq + Hash, V: Clone + Default>(of: &HashMap<K, V>, key: &K) -> V {
    of.get(key).cloned().unwrap_or_default()
}

#[derive(Debug, Deserialize)]
struct RecordingsQuery {
    recording_mbids: Option<String>,
    inc: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RecordingsBody {
    recording_mbids: Vec<String>,
    inc: Option<String>,
}

/// `GET /1/metadata/recording/`: an object by id; an id the library lacks is left out, as LB does.
async fn recordings(
    State(state): State<Arc<LbState>>,
    LibraryKey(_): LibraryKey,
    Query(q): Query<RecordingsQuery>,
) -> Result<Response, LbError> {
    let asked = ids(q.recording_mbids.as_deref().unwrap_or_default().split(','), "recording_mbid")?;
    let known = songs(&state, &asked, Parts::read(q.inc.as_deref())?).await?;
    Ok(axum::Json(known).into_response())
}

/// The same with the ids in the body, for many of them.
async fn posted_recordings(
    State(state): State<Arc<LbState>>,
    LibraryKey(_): LibraryKey,
    body: Bytes,
) -> Result<Response, LbError> {
    let b: RecordingsBody =
        serde_json::from_slice(&body).map_err(|_| LbError::bad("Invalid JSON document submitted."))?;
    let asked = ids(b.recording_mbids.iter().map(String::as_str), "recording_mbid")?;
    let known = songs(&state, &asked, Parts::read(b.inc.as_deref())?).await?;
    Ok(axum::Json(known).into_response())
}

async fn songs(state: &LbState, asked: &[Mbid<Recording>], parts: Parts) -> Result<Map<String, Value>, LbError> {
    let svc = state.svc();
    let found = svc.ids().recordings_by_mbid(asked).await.map_err(|e| failed(&e))?;
    let rows: Vec<RecordingId> = found.values().copied().collect();
    let known = svc.ids().song_ids(&rows).await.map_err(|e| failed(&e))?;
    let credits: Vec<&[Credited]> = known.values().map(|k| k.credit.as_slice()).collect();
    let artists = artists_of(state, &credits).await?;
    let genres =
        if parts.tag { svc.ids().genres_of_songs(&rows).await.map_err(|e| failed(&e))? } else { HashMap::new() };
    let mut out = Map::new();
    for id in asked {
        let Some(row) = found.get(id) else { continue };
        let Some(song) = known.get(row) else { continue };
        let mut item = json!({ "recording": { "name": song.title, "length": song.length.map(|d| d.0) } });
        if parts.artist {
            item["artist"] = credit_json(&song.credit, &artists);
        }
        if let Some(r) = song.release(None).filter(|_| parts.release) {
            item["release"] = json!({
                "mbid": r.mbid.to_string(),
                "name": r.name,
                "release_group_mbid": r.group.map(|m| m.to_string()),
                "year": r.year,
            });
        }
        if parts.tag {
            item["tag"] = json!({ "recording": tags(&at(&genres, row)) });
        }
        out.insert(id.to_string(), item);
    }
    Ok(out)
}

#[derive(Debug, Deserialize)]
struct AlbumsQuery {
    release_group_mbids: Option<String>,
    inc: Option<String>,
}

/// `GET /1/metadata/release_group/`.
async fn albums(
    State(state): State<Arc<LbState>>,
    LibraryKey(_): LibraryKey,
    Query(q): Query<AlbumsQuery>,
) -> Result<Response, LbError> {
    let asked: Vec<Mbid<ReleaseGroup>> =
        ids(q.release_group_mbids.as_deref().unwrap_or_default().split(','), "release_group_mbid")?;
    let parts = Parts::read(q.inc.as_deref())?;
    let svc = state.svc();
    let found = svc.ids().albums_by_mbid(&asked).await.map_err(|e| failed(&e))?;
    let releases: Vec<_> = found.values().map(|a| a.release).collect();
    let known = svc.ids().album_ids(&releases).await.map_err(|e| failed(&e))?;
    let credits: Vec<&[Credited]> = known.values().map(|k| k.credit.as_slice()).collect();
    let artists = artists_of(&state, &credits).await?;
    let mut out = Map::new();
    for id in &asked {
        let Some(album) = found.get(id) else { continue };
        let Some(names) = known.get(&album.release) else { continue };
        let itself = json!({
            "name": names.name,
            "date": album.date,
            "type": album.kind.as_deref().map(capital),
        });
        let mut item = json!({ "release_group": itself });
        if parts.artist {
            item["artist"] = credit_json(&names.credit, &artists);
        }
        if parts.release {
            item["release"] = itself;
        }
        if parts.tag {
            item["tag"] = json!({ "release_group": tags(&album.genres) });
        }
        out.insert(id.to_string(), item);
    }
    Ok(axum::Json(out).into_response())
}

#[derive(Debug, Deserialize)]
struct ArtistsQuery {
    artist_mbids: Option<String>,
    inc: Option<String>,
}

/// `GET /1/metadata/artist/`: a list, as LB answers here.
async fn artists(
    State(state): State<Arc<LbState>>,
    LibraryKey(_): LibraryKey,
    Query(q): Query<ArtistsQuery>,
) -> Result<Response, LbError> {
    let asked = ids(q.artist_mbids.as_deref().unwrap_or_default().split(','), "artist_mbid")?;
    Parts::read(q.inc.as_deref())?;
    let found = state.svc().ids().artists_by_mbid(&asked).await.map_err(|e| failed(&e))?;
    let item = |id: &Mbid<Artist>| {
        let artist = found.get(id)?;
        let mut item = json!({ "artist_mbid": id.to_string(), "mbid": id.to_string(), "name": artist.name });
        if let Some(kind) = &artist.kind {
            item["type"] = json!(capital(kind));
        }
        Some(item)
    };
    Ok(axum::Json(asked.iter().filter_map(item).collect::<Vec<_>>()).into_response())
}

#[derive(Debug, Deserialize)]
struct Names {
    artist_name: Option<String>,
    recording_name: Option<String>,
    release_name: Option<String>,
    metadata: Option<String>,
    inc: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LookupsBody {
    recordings: Vec<Names>,
}

/// `GET /1/metadata/lookup/`: `{}` when nothing here is surely meant, or it has no MusicBrainz id.
async fn lookup(
    State(state): State<Arc<LbState>>,
    LibraryKey(d): LibraryKey,
    Query(q): Query<Names>,
) -> Result<Response, LbError> {
    let parts = Parts::read(q.inc.as_deref())?;
    let Some((id, mut found)) = named(&state, d.user.id, &q).await? else {
        return Ok(axum::Json(json!({})).into_response());
    };
    if q.metadata.as_deref().is_some_and(|v| v.eq_ignore_ascii_case("true")) {
        let mut more = songs(&state, &[id], parts).await?;
        found["metadata"] = more.remove(&id.to_string()).unwrap_or_else(|| json!({}));
    }
    Ok(axum::Json(found).into_response())
}

/// `POST /1/metadata/lookup/`: one answer for each, in order.
async fn lookups(
    State(state): State<Arc<LbState>>,
    LibraryKey(d): LibraryKey,
    body: Bytes,
) -> Result<Response, LbError> {
    let b: LookupsBody = serde_json::from_slice(&body).map_err(|_| LbError::bad("Invalid JSON document submitted."))?;
    match b.recordings.len() {
        0 => return Err(LbError::bad("No recordings were given.")),
        n if n > MAX_LOOKUPS => return Err(LbError::bad(format!("No more than {MAX_LOOKUPS} recordings at once."))),
        _ => {}
    }
    let mut out = Vec::with_capacity(b.recordings.len());
    for names in &b.recordings {
        out.push(named(&state, d.user.id, names).await?.map_or_else(|| json!({}), |(_, found)| found));
    }
    Ok(axum::Json(out).into_response())
}

/// The recording these names mean, and LB's answer about it.
async fn named(state: &LbState, user: UserId, names: &Names) -> Result<Option<(Mbid<Recording>, Value)>, LbError> {
    let (artist, title) = (names.artist_name.as_deref(), names.recording_name.as_deref());
    let artist = artist.ok_or_else(|| LbError::bad("artist_name is required."))?;
    let title = title.ok_or_else(|| LbError::bad("recording_name is required."))?;
    let release = names.release_name.as_deref();
    if [artist, title, release.unwrap_or_default()].iter().map(|s| s.chars().count()).sum::<usize>() > MAX_NAMES {
        return Err(LbError::bad(format!("The names are longer than {MAX_NAMES} characters together.")));
    }
    let text = ListenText::new(artist, title, release).map_err(|e| LbError::bad(e.to_string()))?;
    let Some(song) = state.scrobbles.song_named(user, &text).await.map_err(|e| internal_from(&e))? else {
        return Ok(None);
    };
    let known = state.svc().ids().song_ids(&[song]).await.map_err(|e| failed(&e))?;
    let found = |song: &SongIds| {
        let id = song.recording?;
        let on = song.release(release);
        Some((
            id,
            json!({
                "artist_credit_name": printed(&song.credit),
                "artist_mbids": song.artists.iter().map(ToString::to_string).collect::<Vec<_>>(),
                "recording_mbid": id.to_string(),
                "recording_name": song.title,
                "release_mbid": on.map(|r| r.mbid.to_string()),
                "release_name": on.map(|r| r.name.as_str()),
            }),
        ))
    };
    Ok(known.get(&song).and_then(found))
}

#[derive(Debug, Deserialize)]
struct MappingBody {
    recording_msid: Option<String>,
    recording_mbid: Option<String>,
}

/// `POST /1/metadata/submit_manual_mapping/`: link the caller's listens of a text to a recording of the
/// library.
async fn map(State(state): State<Arc<LbState>>, Scrobbler(d): Scrobbler, body: Bytes) -> Result<Response, LbError> {
    let b: MappingBody = serde_json::from_slice(&body).map_err(|_| LbError::bad("Invalid JSON document submitted."))?;
    let key = b.recording_msid.as_deref().and_then(key_of_msid);
    let key = key.ok_or_else(|| LbError::bad("recording_msid is required and must be a UUID."))?;
    let mbid = b.recording_mbid.as_deref().and_then(|m| Mbid::<Recording>::parse(m.trim()).ok());
    let mbid = mbid.ok_or_else(|| LbError::bad("recording_mbid is required and must be a UUID."))?;
    let found = state.svc().ids().recordings_by_mbid(&[mbid]).await.map_err(|e| failed(&e))?;
    let Some(song) = found.get(&mbid) else {
        return Err(LbError::bad("chorus has no recording with this recording_mbid to link to."));
    };
    let linked = state.scrobbles.link_key(d.user.id, &key, *song, &d.user.name).await;
    if linked.map_err(|e| internal_from(&e))?.is_none() {
        return Err(LbError::bad("chorus knows no listen with this recording_msid."));
    }
    Ok(axum::Json(json!({ "status": "ok" })).into_response())
}

#[derive(Debug, Deserialize)]
struct MappingQuery {
    recording_msid: Option<String>,
}

/// `GET /1/metadata/get_manual_mapping/`: only a link made by hand counts.
async fn mapped(
    State(state): State<Arc<LbState>>,
    Scrobbler(d): Scrobbler,
    Query(q): Query<MappingQuery>,
) -> Result<Response, LbError> {
    let key = q.recording_msid.as_deref().and_then(key_of_msid);
    let key = key.ok_or_else(|| LbError::bad("recording_msid is required and must be a UUID."))?;
    let link = state.scrobbles.link_of(d.user.id, &key).await.map_err(|e| internal_from(&e))?;
    let none = || LbError::none("No such mapping of yours.");
    let song = link.filter(|l| l.method == LinkMethod::Manual).ok_or_else(none)?.recording;
    let known = state.svc().ids().song_ids(&[song]).await.map_err(|e| failed(&e))?;
    let mbid = known.get(&song).and_then(|s| s.recording).ok_or_else(none)?;
    let mapping = json!({
        "recording_msid": msid(&key),
        "recording_mbid": mbid.to_string(),
        "user_id": d.user.name,
    });
    Ok(axum::Json(json!({ "status": "ok", "mapping": mapping })).into_response())
}
