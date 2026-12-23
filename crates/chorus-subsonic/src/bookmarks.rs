//! `getBookmarks`, `createBookmark`, `deleteBookmark` [G-030]: a place in a song, one a song and user.

use axum::response::Response;
use chorus_services::Services;
use chorus_services::model::{DeviceRow, Personal};
use serde::Serialize;

use crate::ids;
use crate::payload::{self, Child, iso8601};
use crate::response::{ErrorCode, Format, SubsonicError, ok, to_value};
use crate::{Params, internal};

/// Characters of a comment kept.
const COMMENT: usize = 1000;

#[derive(Debug, Serialize)]
struct Bookmarks {
    bookmark: Vec<Bookmark>,
}

#[derive(Debug, Serialize)]
struct Bookmark {
    position: u32,
    username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<String>,
    created: String,
    changed: String,
    entry: Child,
}

/// `createBookmark`: `id`, `position` (ms) and maybe `comment`.
pub(crate) async fn put(svc: Services<'_>, p: &Params, device: &DeviceRow) -> Result<(), SubsonicError> {
    let track = ids::song(svc, p.require("id")?).await?;
    let raw = p.require("position")?;
    let position = raw
        .parse()
        .map_err(|_| SubsonicError::new(ErrorCode::Generic, format!("position must be milliseconds, not `{raw}`")))?;
    let comment: Option<String> = p.get("comment").filter(|c| !c.is_empty()).map(|c| c.chars().take(COMMENT).collect());
    let user = device.user.id;
    svc.per_user().put_bookmark(user, track, position, comment.as_deref()).await.map_err(|e| internal(&e))
}

/// `deleteBookmark`: one that isn't there is as good as deleted.
pub(crate) async fn remove(svc: Services<'_>, p: &Params, device: &DeviceRow) -> Result<(), SubsonicError> {
    let track = ids::song(svc, p.require("id")?).await?;
    svc.per_user().delete_bookmark(device.user.id, track).await.map(drop).map_err(|e| internal(&e))
}

/// `getBookmarks`.
pub(crate) async fn list(
    svc: Services<'_>,
    f: Format,
    device: &DeviceRow,
    st: &Personal,
) -> Result<Response, SubsonicError> {
    let mut bookmark = Vec::new();
    for b in svc.per_user().bookmarks(device.user.id).await.map_err(|e| internal(&e))? {
        // A song without a playable file is left out, and its bookmark waits.
        let Some(row) = svc.library().track(b.track).await.map_err(|e| internal(&e))? else { continue };
        bookmark.push(Bookmark {
            position: b.position_ms,
            username: device.user.name.clone(),
            comment: b.comment,
            created: iso8601(b.created.0),
            changed: iso8601(b.changed.0),
            entry: payload::child(&row, st),
        });
    }
    Ok(ok(f, Some("bookmarks"), Some(to_value(&Bookmarks { bookmark })?)))
}
