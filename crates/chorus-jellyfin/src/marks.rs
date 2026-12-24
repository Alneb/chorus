//! Hearts: `POST`/`DELETE /UserFavoriteItems/{id}`. A song's is a love (mirrored to ListenBrainz
//! and Last.fm like any), an album's or artist's a star. "Mark as played"
//! (`/UserPlayedItems/{id}`) is not here: a listen is something that was heard.

use axum::Json;
use axum::response::{IntoResponse, Response};
use chorus_services::model::{DeviceRow, Named};

use crate::request::{Call, Refused, named};
use crate::{JellyfinState, found, items};

pub(crate) async fn answer(
    app: &JellyfinState,
    call: &Call,
    device: &DeviceRow,
    path: &[&str],
) -> Result<Response, Refused> {
    match *path {
        // Nothing is left half-played here for "continue listening".
        ["useritems", "resume"] => Ok(Json(crate::dto::page(Vec::new(), 0, 0)).into_response()),
        ["userfavoriteitems", id] if call.is("POST") || call.is("DELETE") => {
            let (on, user) = (call.is("POST"), device.user.id);
            // Loving a song uses it; taking the love off one that was only shown finds nothing.
            let item = if on { found::used(app, device, id).await? } else { named(app, id).await? };
            match item {
                Named::Track(t) => drop(app.scrobbles.star_track(user, t, on).await?),
                Named::Album(a) => drop(app.scrobbles.star_album(user, a, on).await?),
                Named::Artist(a) => drop(app.scrobbles.star_artist(user, a, on).await?),
                Named::Playlist(_) | Named::Genre(_) => {
                    return Err(Refused::Bad("only songs, albums and artists have hearts".to_owned()));
                }
            }
            let shown = found::as_asked(items::one(app, call, device, item).await?, id);
            Ok(Json(shown["UserData"].clone()).into_response())
        }
        _ => Err(Refused::NotFound("this part of Jellyfin's API is not here")),
    }
}
