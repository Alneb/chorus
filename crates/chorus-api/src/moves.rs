//! Putting the library's files where the person's rules say (docs/design/TAGS-AND-RENAMER.md): never by
//! itself, always a preview first, always with a way back. Scope `curate`; saving the rules is a
//! server setting (`path_rules`). The work is chorus-services' `library_files::moves`.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use chorus_domain::library_op::{ItemChange, ItemState, OpKind};
use chorus_domain::path_rules::{DEFAULT_RULES, PathRules};
use chorus_domain::scope::CurateScope;
use chorus_services::library_files::ops::OpError;
use chorus_services::model::{OpItem, OpRow};
use chorus_wire::moves::{MoveApply, MoveDto, MoveFileDto, MoveIn, MovePage, MoveRules, MoveRulesChecked, MoveRulesIn};
use serde::Deserialize;
use tracing::warn;

use crate::extract::Json;
use crate::service_call::service_err;
use crate::tag_writes::scope;
use crate::{ApiError, ApiState, Authed, ErrorBody};

/// Moves listed.
const RECENT: u32 = 50;
/// Songs or albums named in one preview.
const MOST_REFS: usize = 2_000;
/// Files per page.
const PAGE: u32 = 200;

fn op_err(e: OpError) -> ApiError {
    match e {
        OpError::NotFound => ApiError::NotFound("move"),
        OpError::ReadOnly => ApiError::Conflict(
            "the library is read-only (server setting library_read_only): turn it off to move files".into(),
        ),
        OpError::Refused(why) => ApiError::Conflict(why),
        OpError::Store(e) => {
            warn!(error = %e, "moving files");
            service_err(e.into())
        }
    }
}

fn dto(op: OpRow) -> MoveDto {
    let n = op.counts;
    MoveDto {
        id: op.uuid,
        state: op.state,
        plan_hash: op.plan_hash,
        created_at: op.created_at,
        finished_at: op.finished_at,
        undoes: op.undoes,
        undone_by: op.undone_by,
        first: op.first,
        planned: n.planned,
        unchanged: n.unchanged,
        refused: n.refused,
        done: n.done,
        failed: n.failed,
    }
}

fn file(i: OpItem) -> MoveFileDto {
    let from = i.item.path.as_path().to_string_lossy().into_owned();
    let (to, beside) = match i.item.change {
        ItemChange::Move { to, beside } => (to, beside),
        ItemChange::Tags { .. } => (from.clone(), Vec::new()),
    };
    MoveFileDto { from, to, state: i.item.state, note: i.item.note, beside }
}

/// The newest moves, previews left out.
#[utoipa::path(get, path = "/api/moves", tag = "curation", operation_id = "moves",
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = [MoveDto]), (status = 403, body = ErrorBody)))]
pub async fn list(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<Vec<MoveDto>>, ApiError> {
    let ops = state.svc().moves().library_ops(OpKind::FileMove, RECENT).await.map_err(service_err)?;
    Ok(Json(ops.into_iter().map(dto).collect()))
}

/// The rules that say where files belong, the ones chorus comes with, and those kept under a name.
#[utoipa::path(get, path = "/api/moves/rules", tag = "curation", operation_id = "move_rules",
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = MoveRules), (status = 403, body = ErrorBody)))]
pub async fn rules(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
) -> Result<Json<MoveRules>, ApiError> {
    let rules = state.svc().moves().rules().await.map_err(service_err)?;
    let sets = state.svc().moves().rule_sets().await.map_err(service_err)?;
    Ok(Json(MoveRules { rules: rules.as_str().to_owned(), default: DEFAULT_RULES.to_owned(), sets }))
}

/// Whether rules can be read, and at which line they can't. For an editor, as they are typed.
#[utoipa::path(post, path = "/api/moves/rules/check", tag = "curation", operation_id = "check_move_rules",
    request_body = MoveRulesIn, security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = MoveRulesChecked), (status = 403, body = ErrorBody)))]
pub async fn check(_auth: Authed<CurateScope>, Json(body): Json<MoveRulesIn>) -> Json<MoveRulesChecked> {
    Json(match PathRules::parse(&body.rules) {
        Ok(_) => MoveRulesChecked::default(),
        Err(e) => MoveRulesChecked { line: Some(e.line), problem: Some(e.what.to_string()) },
    })
}

/// See where the rules put these files. Nothing is moved; a preview not applied is forgotten after a
/// day. The whole library takes a while.
#[utoipa::path(post, path = "/api/moves", tag = "curation", operation_id = "preview_move",
    request_body = MoveIn, security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 201, body = MoveDto), (status = 400, body = ErrorBody, description = "rules that can't be read, or an artist"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "no files here")))]
pub async fn preview(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Json(body): Json<MoveIn>,
) -> Result<(StatusCode, Json<MoveDto>), ApiError> {
    if body.of.len() > MOST_REFS {
        return Err(ApiError::Invalid(format!("at most {MOST_REFS} songs or albums at once")));
    }
    let rules = match body.rules {
        Some(text) => PathRules::parse(&text).map_err(|e| ApiError::Invalid(e.to_string()))?,
        None => state.svc().moves().rules().await.map_err(service_err)?,
    };
    let mut scopes = Vec::with_capacity(body.of.len());
    for of in body.of {
        scopes.push(scope(&state, of).await?);
    }
    let op = state.svc().moves().plan(auth.principal.user().id, &scopes, &rules).await.map_err(op_err)?;
    Ok((StatusCode::CREATED, Json(dto(op))))
}

/// Which files of a move, and where the page starts.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct Which {
    /// Only the files in this state.
    state: Option<ItemState>,
    /// The last page's `next`.
    after: Option<u32>,
}

/// One move (or preview): how far it is, and its files, from where to where.
#[utoipa::path(get, path = "/api/moves/{id}", tag = "curation", operation_id = "file_move",
    params(("id" = String, Path), Which), security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 200, body = MovePage), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody)))]
pub async fn get(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
    Query(q): Query<Which>,
) -> Result<Json<MovePage>, ApiError> {
    let op = state.svc().moves().library_op(&id).await.map_err(service_err)?;
    let op = op.filter(|o| o.kind == OpKind::FileMove).ok_or(ApiError::NotFound("move"))?;
    let items = state.svc().moves().library_op_items(op.id, q.state, q.after, PAGE).await.map_err(service_err)?;
    let full = u32::try_from(items.len()).is_ok_and(|n| n == PAGE);
    let next = items.last().filter(|_| full).map(|i| i.seq);
    Ok(Json(MovePage { it: dto(op), files: items.into_iter().map(file).collect(), next }))
}

/// Do a preview, in the background. A file changed since, or whose new place was taken, stays.
#[utoipa::path(post, path = "/api/moves/{id}/apply", tag = "curation", operation_id = "apply_move",
    params(("id" = String, Path)), request_body = MoveApply,
    security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 202, body = MoveDto), (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "a running scan, a read-only library, or not the preview that was seen")))]
pub async fn apply(
    _auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
    Json(body): Json<MoveApply>,
) -> Result<(StatusCode, Json<MoveDto>), ApiError> {
    let op = state.scans.move_files(&id, &body.plan_hash).await.map_err(op_err)?;
    Ok((StatusCode::ACCEPTED, Json(dto(op))))
}

/// Put back what a move moved, in the background: all its files, or none when one was changed since.
#[utoipa::path(post, path = "/api/moves/{id}/undo", tag = "curation", operation_id = "undo_move",
    params(("id" = String, Path)), security(("device_key" = ["curate"]), ("session" = [])),
    responses((status = 202, body = MoveDto, description = "the move that takes it back"),
        (status = 403, body = ErrorBody), (status = 404, body = ErrorBody),
        (status = 409, body = ErrorBody, description = "changed since, taken back already, a running scan, or a read-only library")))]
pub async fn undo(
    auth: Authed<CurateScope>,
    State(state): State<Arc<ApiState>>,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<MoveDto>), ApiError> {
    let op = state.scans.take_back_moves(auth.principal.user().id, &id).await.map_err(op_err)?;
    Ok((StatusCode::ACCEPTED, Json(dto(op))))
}
