//! The radio in the caller's queue and what it has learned of them (docs/design/RADIO.md).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use axum::extract::State;
use axum::http::StatusCode;
use chorus_domain::id::{ArtistUid, Id, UserId};
use chorus_domain::radio::Controls;
use chorus_domain::scope::PlaylistsScope;
use chorus_domain::time::UnixMs;
use chorus_services::ServiceError;
use chorus_services::model::{HiddenThing, StoredQueue};
use chorus_services::playlists::Finder;
use chorus_services::radio::{GoesOn, Look, Map, RadioOf};
use chorus_wire::radio::{
    HiddenDto, RadioDto, RadioOfDto, RadioPlan, RadioSongDto, RadioStart, RadioState, SayGenreIn, SayIn, TasteArtist,
    TasteDto, TasteGenre,
};
use uuid::Uuid;

use crate::extract::{Json, Path};
use crate::found::{live, uid_map};
use crate::media::{SignedKind, Urls};
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// Artists a radio may be begun among: more than the map has places.
const AREA: usize = 500;

/// What the radio needs beside the database.
#[derive(Debug, Default)]
pub struct Desk {
    /// The map of music, when this server has one.
    pub map: Option<Map>,
    turns: Mutex<HashMap<UserId, Arc<Turns>>>,
}

/// What of a user's radio happens one after another. Looking for music asks services and may take a minute, so
/// whoever turns a control or stops the radio doesn't wait for it.
#[derive(Debug, Default)]
struct Turns {
    /// Choosing songs: the last one sees everything that happened.
    choose: tokio::sync::Mutex<()>,
    /// Planning one to play.
    plan: tokio::sync::Mutex<()>,
    /// Looking for new music: nothing is looked for twice.
    look: tokio::sync::Mutex<()>,
}

impl Desk {
    pub fn new(map: Option<Map>) -> Self {
        Self { map, turns: Mutex::default() }
    }

    fn turns(&self, user: UserId) -> Arc<Turns> {
        self.turns.lock().unwrap_or_else(PoisonError::into_inner).entry(user).or_default().clone()
    }
}

/// Why there is no radio of new music yet.
const NO_TASTE: &str = "Chorus doesn't know your taste well enough yet. Play or love a few songs first.";

fn now() -> UnixMs {
    UnixMs(crate::now_ms())
}

fn finder(state: &ApiState) -> Finder<'_> {
    Finder { discover: &state.discover, key: &state.key, art: &state.art, now: now() }
}

fn of(o: RadioOf) -> RadioOfDto {
    RadioOfDto { kind: o.kind, item: o.item, name: o.name }
}

/// Something happened that a radio cares about (a song ended, the queue was edited, somebody was hidden): see to its
/// later songs, as `look` says, or go on when the queue is at its end. The whole library, shuffled, gets its next songs. In the
/// background; every device hears of the new queue like of any other edit.
pub fn follow(state: &Arc<ApiState>, user: UserId, look: Look) {
    let state = state.clone();
    tokio::spawn(async move {
        let went = state.svc().as_seen_by(user, Box::pin(followed(&state, user, look))).await;
        if let Err(e) = went.and_then(|r| r) {
            tracing::warn!(error = %e, "the radio could not go on");
        }
    });
}

/// The user turned a song, an album or an artist away: they leave the shuffle that plays at once. A radio chooses its
/// own songs again ([`follow`]), and knows which of them the user put there.
pub async fn turn_away(state: &Arc<ApiState>, user: UserId) -> Result<(), ApiError> {
    if state.svc().radio().now(user).await.map_err(service_err)?.is_none() {
        let left = state.svc().queue().turn_away(user).await.map_err(service_err)?;
        told(state, user, left);
    }
    Ok(())
}

async fn followed(state: &Arc<ApiState>, user: UserId, look: Look) -> Result<(), ServiceError> {
    let desk = &state.ports.radio;
    let (map, turns) = (desk.map.as_ref(), desk.turns(user));
    let radio = state.svc().radio();
    {
        let _mine = turns.choose.lock().await;
        if let Some(q) = state.svc().queue().deal(user).await? {
            crate::queue::told(state, user, &q);
        }
    }
    let choose = async |looked: bool, look: Look| -> Result<bool, ServiceError> {
        let _mine = turns.choose.lock().await;
        let changed = match radio.steer(map, user, look, now()).await? {
            Some(q) => q,
            None => match radio.go_on(map, user, looked, now()).await? {
                GoesOn::With(q) => *q,
                GoesOn::No => return Ok(false),
                GoesOn::Short => return Ok(true),
            },
        };
        crate::queue::told(state, user, &changed);
        Ok(false)
    };
    if choose(false, look).await? {
        {
            let _mine = turns.look.lock().await;
            radio.gather(map, user, finder(state)).await?;
        }
        choose(true, look).await?;
    }
    // New music comes in while the songs before it play; most of all when what is known there runs out.
    let found = {
        let _mine = turns.look.lock().await;
        radio.stock(map, user, finder(state)).await?
    };
    if found {
        choose(true, Look::Found).await?;
    }
    Ok(())
}

async fn state_of(state: &ApiState, user: UserId) -> Result<Json<RadioState>, ApiError> {
    let radio = state.svc().radio().now(user).await.map_err(service_err)?;
    Ok(Json(RadioState {
        radio: radio.map(|r| RadioDto {
            of: of(r.of),
            controls: r.controls,
            songs: r
                .songs
                .into_iter()
                .map(|s| RadioSongDto { entry: s.entry, why: s.why, known: s.known, fixed: s.fixed })
                .collect(),
        }),
    }))
}

fn told(state: &Arc<ApiState>, user: UserId, changed: Option<StoredQueue>) {
    if let Some(q) = changed {
        crate::queue::told(state, user, &q);
    }
}

/// The radio the caller's queue is playing, and why each of its songs comes.
#[utoipa::path(get, path = "/api/radio", tag = "connect", operation_id = "radio",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = RadioState), (status = 403, body = ErrorBody)))]
pub async fn get(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<RadioState>, ApiError> {
    state_of(&state, auth.principal.user().id).await
}

/// Plan a radio around something or among `artists`, or without either one of new music from every side of the caller's taste. Play its songs as a queue (`play_context` from a mix): from then on the server
/// keeps songs coming, and those after the next three follow what is heard and skipped.
#[utoipa::path(post, path = "/api/radio", tag = "connect", operation_id = "start_radio", request_body = RadioStart,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = RadioPlan), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody), (status = 409, body = ErrorBody, description = "without an `item`: too little was played or loved to know the taste")))]
pub async fn start(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<RadioStart>,
) -> Result<Json<RadioPlan>, ApiError> {
    let user = auth.principal.user().id;
    let desk = &state.ports.radio;
    let turns = desk.turns(user);
    let _mine = turns.plan.lock().await;
    if body.artists.len() > AREA {
        return Err(ApiError::BadRequest("too many artists"));
    }
    let (radio, map, among) = (state.svc().radio(), desk.map.as_ref(), !body.artists.is_empty());
    let plan = if among {
        let artists: Vec<Uuid> = body.artists.iter().map(|a| a.uuid()).collect();
        radio.plan_among(map, user, &artists, body.controls, finder(&state)).await
    } else {
        radio.plan(map, user, body.item, body.controls, finder(&state)).await
    };
    let plan = plan.map_err(service_err)?.ok_or_else(|| {
        if among || body.item.is_some() {
            ApiError::NotFound("music around it")
        } else {
            ApiError::Conflict(NO_TASTE.to_owned())
        }
    })?;
    Ok(Json(RadioPlan { of: of(plan.of), controls: plan.controls, tracks: plan.tracks }))
}

/// Turn the radio's controls. The songs after the next three follow at once.
#[utoipa::path(put, path = "/api/radio", tag = "connect", operation_id = "turn_radio", request_body = Controls,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = RadioState), (status = 403, body = ErrorBody)))]
pub async fn control(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(controls): Json<Controls>,
) -> Result<Json<RadioState>, ApiError> {
    let user = auth.principal.user().id;
    let desk = &state.ports.radio;
    let turns = desk.turns(user);
    {
        let _mine = turns.choose.lock().await;
        let changed =
            state.svc().radio().control(desk.map.as_ref(), user, controls, now()).await.map_err(service_err)?;
        told(&state, user, changed);
    }
    // More new music may be wanted now.
    follow(&state, user, Look::Asked);
    state_of(&state, user).await
}

/// End the radio: this song is its last.
#[utoipa::path(delete, path = "/api/radio", tag = "connect", operation_id = "stop_radio",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = RadioState), (status = 403, body = ErrorBody)))]
pub async fn stop(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<RadioState>, ApiError> {
    let user = auth.principal.user().id;
    let turns = state.ports.radio.turns(user);
    let _mine = turns.choose.lock().await;
    let changed = state.svc().radio().stop(user).await.map_err(service_err)?;
    told(&state, user, changed);
    state_of(&state, user).await
}

/// What the caller's plays say of their taste, what they set by hand, and what they hid.
#[utoipa::path(get, path = "/api/taste", tag = "personal", operation_id = "taste",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = TasteDto), (status = 403, body = ErrorBody)))]
pub async fn taste(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<TasteDto>, ApiError> {
    let user = auth.principal.user().id;
    let learned =
        state.svc().radio().learned(state.ports.radio.map.as_ref(), user, now()).await.map_err(service_err)?;
    let urls = Urls::for_principal(&auth.principal);
    let mut artists: Vec<Id<_>> = learned.artists.iter().map(|a| a.artist).collect();
    let mut songs = Vec::new();
    for h in &learned.hidden {
        match h {
            HiddenThing::Song { recording, .. } => songs.push(*recording),
            HiddenThing::Artist { artist, .. } => artists.push(*artist),
        }
    }
    let (artists, songs) = (uid_map(&state, &artists).await?, uid_map(&state, &songs).await?);
    let hidden = learned.hidden.into_iter().filter_map(|h| {
        Some(match h {
            HiddenThing::Song { recording, title, artist } => {
                HiddenDto::Song { id: *songs.get(&recording)?, title, artist }
            }
            HiddenThing::Artist { artist, name } => HiddenDto::Artist { id: *artists.get(&artist)?, name },
        })
    });
    let hidden = hidden.collect();
    let shown = learned.artists.into_iter().filter_map(|a| {
        let id = *artists.get(&a.artist)?;
        let picture_url = urls.signed(&state, SignedKind::ArtistImage, id);
        Some(TasteArtist {
            id,
            name: a.name,
            picture_url,
            lean: a.lean,
            heard: a.heard,
            skipped: a.skipped,
            say: a.say,
        })
    });
    let genres = learned.genres.into_iter().map(|g| TasteGenre {
        name: g.name,
        lean: g.lean,
        heard: g.heard,
        skipped: g.skipped,
        say: g.say,
    });
    Ok(Json(TasteDto { artists: shown.collect(), genres: genres.collect(), hidden }))
}

/// Hear more or less of an artist. Nobody is hidden by this: `PUT /api/exclusions/artist/…` does that.
#[utoipa::path(put, path = "/api/taste/artists/{id}", tag = "personal", operation_id = "say_artist",
    params(("id" = ArtistUid, Path)), request_body = SayIn,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn say_artist(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<ArtistUid>,
    Json(body): Json<SayIn>,
) -> Result<StatusCode, ApiError> {
    let user = auth.principal.user().id;
    let artist = live(&state, id).await?;
    state.svc().radio().say_artist(user, artist, body.say, body.recall).await.map_err(service_err)?;
    follow(&state, user, Look::Asked);
    Ok(StatusCode::NO_CONTENT)
}

/// Start again with an artist: what the plays said of them so far no longer counts. The history stays.
#[utoipa::path(delete, path = "/api/taste/artists/{id}", tag = "personal", operation_id = "forget_artist",
    params(("id" = ArtistUid, Path)),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn forget_artist(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<ArtistUid>,
) -> Result<StatusCode, ApiError> {
    let user = auth.principal.user().id;
    let artist = live(&state, id).await?;
    state.svc().radio().forget_artist(user, artist).await.map_err(service_err)?;
    follow(&state, user, Look::Asked);
    Ok(StatusCode::NO_CONTENT)
}

/// Start again with everything: what the plays said so far no longer counts, nor what was set by hand. The history
/// stays, and so does what was turned away.
#[utoipa::path(delete, path = "/api/taste", tag = "personal", operation_id = "forget_taste",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody)))]
pub async fn forget_taste(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<StatusCode, ApiError> {
    let user = auth.principal.user().id;
    state.svc().radio().forget_all(user, now()).await.map_err(service_err)?;
    follow(&state, user, Look::Asked);
    Ok(StatusCode::NO_CONTENT)
}

/// Hear more or less of a genre, in every radio.
#[utoipa::path(put, path = "/api/taste/genres", tag = "personal", operation_id = "say_genre", request_body = SayGenreIn,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn say_genre(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<SayGenreIn>,
) -> Result<StatusCode, ApiError> {
    if body.genre.trim().is_empty() {
        return Err(ApiError::BadRequest("a genre has a name"));
    }
    let user = auth.principal.user().id;
    state.svc().radio().say_genre(user, &body.genre, body.say).await.map_err(service_err)?;
    follow(&state, user, Look::Asked);
    Ok(StatusCode::NO_CONTENT)
}
