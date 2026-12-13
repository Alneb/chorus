//! Genres over Subsonic [G-245]: `getGenres` and `getSongsByGenre`, and the genre a request names
//! (`byGenre` album lists, `getRandomSongs`). Apps name genres by text, so any spelling of one is
//! accepted; a genre the library doesn't have has no songs, which is an empty answer, not an error.

use axum::response::Response;
use chorus_domain::entity::Genre;
use chorus_domain::id::Id;
use chorus_services::Services;
use chorus_services::model::{AlbumRow, Personal};
use serde_json::json;

use crate::response::{Format, SubsonicError, ok, to_value};
use crate::{Params, internal, payload};

/// `getGenres`: every genre with its song and album counts.
pub(crate) async fn list(svc: Services<'_>, f: Format) -> Result<Response, SubsonicError> {
    let genres: Vec<_> = svc
        .genres()
        .genres()
        .await
        .map_err(|e| internal(&e))?
        .into_iter()
        .map(|g| json!({ "songCount": g.songs, "albumCount": g.albums, "value": g.name }))
        .collect();
    Ok(ok(f, Some("genres"), Some(json!({ "genre": genres }))))
}

/// `getSongsByGenre`: `genre`, `count` (default 10, at most 500), `offset`.
pub(crate) async fn songs(svc: Services<'_>, p: &Params, f: Format, st: &Personal) -> Result<Response, SubsonicError> {
    let rows = match named(svc, p.require("genre")?).await? {
        Some(genre) => svc
            .genres()
            .genre_tracks(genre, p.number("count", 10, 500), p.number("offset", 0, u32::MAX))
            .await
            .map_err(|e| internal(&e))?,
        None => Vec::new(),
    };
    Ok(ok(f, Some("songsByGenre"), Some(json!({ "song": to_value(&payload::songs(&rows, st))? }))))
}

/// `getAlbumList(2)?type=byGenre`.
pub(crate) async fn albums(
    svc: Services<'_>,
    p: &Params,
    offset: u32,
    size: u32,
) -> Result<Vec<AlbumRow>, SubsonicError> {
    match named(svc, p.require("genre")?).await? {
        Some(genre) => svc.genres().genre_albums(genre, size, offset).await.map_err(|e| internal(&e)),
        None => Ok(Vec::new()),
    }
}

pub(crate) async fn named(svc: Services<'_>, name: &str) -> Result<Option<Id<Genre>>, SubsonicError> {
    svc.genres().genre_named(name).await.map_err(|e| internal(&e))
}
