//! Songs around an item [G-248]: `getSimilarSongs(2)`, chorus's mix around it, and `getTopSongs`, an
//! artist's songs the user played most, then those most people play (`chorus-services` `around`).

use axum::response::Response;
use chorus_services::Services;
use chorus_services::model::{DeviceRow, Named, Personal, TrackRow};
use serde_json::json;

use crate::ids::SubsonicId;
use crate::response::{Format, SubsonicError, ok, to_value};
use crate::{Params, SubsonicState, internal, payload};

/// `getSimilarSongs` and `getSimilarSongs2`: `id` of an artist, album or song, `count` (default 50, at
/// most 500). The song itself is not in its own answer.
pub(crate) async fn songs(
    svc: Services<'_>,
    p: &Params,
    f: Format,
    element: &'static str,
    device: &DeviceRow,
    st: &Personal,
) -> Result<Response, SubsonicError> {
    let (item, itself) = match SubsonicId::find(svc, p.require("id")?).await.map_err(|e| internal(&e))? {
        Some(SubsonicId::Artist(a)) => (Named::Artist(a), None),
        Some(SubsonicId::Album(a)) => (Named::Album(a), None),
        Some(SubsonicId::Track(t)) => (Named::Track(t), Some(t)),
        Some(SubsonicId::Playlist(_)) | None => return Err(SubsonicError::not_found("song, album or artist")),
    };
    let size = p.number("count", 50, 500) as usize + usize::from(itself.is_some());
    let mix = svc.recommend().mix_around(device.user.id, item, size, None).await.map_err(|e| internal(&e))?;
    let around: Vec<TrackRow> = mix.tracks.into_iter().filter(|t| Some(t.id) != itself).collect();
    Ok(ok(f, Some(element), Some(json!({ "song": to_value(&payload::songs(&around, st))? }))))
}

/// `getTopSongs`: `artist` by name, `count` (default 50, at most 500). An artist the library doesn't have,
/// or whom neither the user nor the map of music nor ListenBrainz knows, has none.
pub(crate) async fn top(
    app: &SubsonicState,
    p: &Params,
    f: Format,
    device: &DeviceRow,
    st: &Personal,
) -> Result<Response, SubsonicError> {
    let most = p.number("count", 50, 500) as usize;
    let rows = match app.svc().artist_of_name(p.require("artist")?).await.map_err(|e| internal(&e))? {
        Some(a) => app
            .svc()
            .recommend()
            .top_songs(app.map.as_ref(), device.user.id, a, most)
            .await
            .inspect(|_| app.tops_asked.notify_one())
            .map_err(|e| internal(&e))?,
        None => Vec::new(),
    };
    Ok(ok(f, Some("topSongs"), Some(json!({ "song": to_value(&payload::songs(&rows, st))? }))))
}
