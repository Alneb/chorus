//! Copy rules (design/COPY-RULES.md): which copy plays for the caller, by format, source or
//! stream, at an edition, an album, an artist or everything, per network. A song pin
//! (`/api/copy-pins`) beats them all. Scope `playlists`, like the pins; each change syncs as a
//! `copy_rules` change (clients refetch the rules and their copy lists).

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use chorus_domain::copy_rule::{Prefer, RuleTarget};
use chorus_domain::entity::CopyRule;
use chorus_domain::id::{CopyRuleUid, Uid};
use chorus_domain::scope::PlaylistsScope;
use chorus_store::{CopyRuleRow, HasUid, Resolved};
use chorus_wire::per_user::{CopyRuleDto, CopyRuleIn, PreferDto, RuleTargetDto};

use crate::extract::Json;
use crate::found::Found;
use crate::store_call::{store_err, write};
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// The caller's copy rules, oldest first.
#[utoipa::path(get, path = "/api/copy-rules", tag = "personal", operation_id = "copy_rules",
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = [CopyRuleDto]), (status = 401, body = ErrorBody), (status = 403, body = ErrorBody)))]
pub async fn list(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<CopyRuleDto>>, ApiError> {
    let rules = state.store.copy_rules(auth.principal.user().id).await.map_err(store_err)?;
    let mut out = Vec::with_capacity(rules.len());
    for r in &rules {
        out.push(dto(&state, r).await?);
    }
    Ok(Json(out))
}

/// Set the caller's rule for a target on a network (replacing the one there); answers it.
#[utoipa::path(put, path = "/api/copy-rules", tag = "personal", operation_id = "set_copy_rule",
    request_body = CopyRuleIn,
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 200, body = CopyRuleDto), (status = 400, body = ErrorBody, description = "a folder that isn't a top folder of the library"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody, description = "no such edition, album or artist")))]
pub async fn set(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<CopyRuleIn>,
) -> Result<Json<CopyRuleDto>, ApiError> {
    let user = auth.principal.user().id;
    let target = match body.target {
        RuleTargetDto::Edition { edition } => RuleTarget::Edition(live(&state, edition, "edition").await?),
        RuleTargetDto::Album { album } => RuleTarget::Album(live(&state, album, "album").await?),
        RuleTargetDto::Artist { artist } => RuleTarget::Artist(live(&state, artist, "artist").await?),
        RuleTargetDto::All => RuleTarget::All,
    };
    let prefer = match body.prefer {
        PreferDto::Codec { codec } => Prefer::Codec(codec),
        PreferDto::Lossless => Prefer::Lossless,
        PreferDto::Smallest => Prefer::Smallest,
        PreferDto::Provenance { provenance } => Prefer::Provenance(provenance),
        PreferDto::Folder { folder } => Prefer::Root(folder),
        PreferDto::Stream => Prefer::Stream,
    };
    let network = body.network;
    let id = write(&state, async |tx| tx.set_copy_rule(user, target, network, &prefer).await).await?;
    let rules = state.store.copy_rules(user).await.map_err(store_err)?;
    let rule = rules.iter().find(|r| r.id == id).ok_or(ApiError::NotFound("copy rule"))?;
    Ok(Json(dto(&state, rule).await?))
}

/// Delete one of the caller's rules.
#[utoipa::path(delete, path = "/api/copy-rules/{id}", tag = "personal", operation_id = "delete_copy_rule",
    params(("id" = CopyRuleUid, Path)),
    security(("device_key" = ["playlists"]), ("session" = [])),
    responses((status = 204), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn delete(
    auth: Authed<PlaylistsScope>,
    State(state): State<Arc<ApiState>>,
    Found { id, .. }: Found<CopyRule>,
) -> Result<StatusCode, ApiError> {
    let user = auth.principal.user().id;
    // Someone else's rule answers 404 too: its existence is theirs.
    if write(&state, async |tx| tx.delete_copy_rule(user, id).await).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound("copy rule"))
    }
}

/// A target named by uuid, followed through merges.
async fn live<T: HasUid>(
    state: &ApiState,
    uid: Uid<T>,
    what: &'static str,
) -> Result<chorus_domain::id::Id<T>, ApiError> {
    match state.store.resolve_uid(uid).await.map_err(store_err)? {
        Resolved::Live(id) | Resolved::Moved { id, .. } => Ok(id),
        Resolved::Unknown => Err(ApiError::NotFound(what)),
    }
}

/// A rule's target's uuid (a target deleted since would have taken the rule with it).
async fn uid<T: HasUid>(state: &ApiState, id: chorus_domain::id::Id<T>) -> Result<Uid<T>, ApiError> {
    state.store.uid_of(id).await.map_err(store_err)?.ok_or(ApiError::NotFound("copy rule target"))
}

async fn dto(state: &ApiState, r: &CopyRuleRow) -> Result<CopyRuleDto, ApiError> {
    let target = match r.target {
        RuleTarget::Edition(e) => RuleTargetDto::Edition { edition: uid(state, e).await? },
        RuleTarget::Album(g) => RuleTargetDto::Album { album: uid(state, g).await? },
        RuleTarget::Artist(a) => RuleTargetDto::Artist { artist: uid(state, a).await? },
        RuleTarget::All => RuleTargetDto::All,
    };
    let prefer = match &r.prefer {
        Prefer::Codec(codec) => PreferDto::Codec { codec: *codec },
        Prefer::Lossless => PreferDto::Lossless,
        Prefer::Smallest => PreferDto::Smallest,
        Prefer::Provenance(p) => PreferDto::Provenance { provenance: *p },
        Prefer::Root(folder) => PreferDto::Folder { folder: folder.clone() },
        Prefer::Stream => PreferDto::Stream,
    };
    Ok(CopyRuleDto { id: r.uid, target, network: r.network, prefer })
}
