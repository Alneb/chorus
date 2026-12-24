//! `getIndexes` and `getMusicDirectory` [G-243]: browsing for the clients that know folders only
//! (DSub, Ultrasonic in its folder mode).
//!
//! The "folders" are the library, not the disk: artists by letter, an artist's albums, an album's
//! songs, with the same ids as the ID3 calls (as Navidrome does). chorus merges the copies of a song
//! across directories, so the directories of the disk are not what the library shows
//! (docs/design/SUBSONIC.md §One music folder).

use axum::response::Response;
use chorus_domain::id::{ArtistId, ReleaseId};
use chorus_domain::stream::RemoteRef;
use chorus_domain::time::UnixMs;
use chorus_services::Services;
use chorus_services::model::{DeviceRow, Personal};
use chorus_services::scrobble::now;
use serde::Serialize;

use crate::found;
use crate::ids::{self, SubsonicId};
use crate::payload::{self, AlbumDir, ArtistsId3, Child, iso8601};
use crate::response::{Format, SubsonicError, ok, to_value};
use crate::{Opened, Params, SubsonicState, internal};

/// Subsonic's `Indexes`: the artists by letter, and when the library last changed (ms).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Indexes {
    last_modified: i64,
    #[serde(flatten)]
    artists: ArtistsId3,
}

/// Subsonic's `Directory`: an artist holding albums, or an album holding songs.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Directory {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    starred: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_rating: Option<u8>,
    child: Entries,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum Entries {
    Albums(Vec<AlbumDir>),
    Songs(Vec<Child>),
}

/// `getIndexes`: every artist by letter. With `ifModifiedSince` (ms), no letters when the library
/// hasn't changed since: the client keeps what it has.
pub async fn indexes(svc: Services<'_>, p: &Params, f: Format, st: &Personal) -> Result<Response, SubsonicError> {
    // Read before the artists: a change in between is then told again, never missed.
    let changed = svc.sync().library_changed_at().await.map_err(|e| internal(&e))?;
    let since: Option<i64> = p.get("ifModifiedSince").and_then(|v| v.parse().ok());
    let unchanged = matches!((changed, since), (Some(UnixMs(at)), Some(since)) if at <= since);
    let artists = if unchanged { Vec::new() } else { svc.library().artists().await.map_err(|e| internal(&e))? };
    let indexes = Indexes { last_modified: changed.map_or(0, |at| at.0), artists: payload::artist_index(&artists, st) };
    Ok(ok(f, Some("indexes"), Some(to_value(&indexes)?)))
}

/// `getMusicDirectory`: an artist's albums, or an album's songs.
pub async fn directory(page: &Opened<'_>) -> Result<Response, SubsonicError> {
    let (svc, st) = (page.app.svc(), page.st);
    let dir = match page.named().await? {
        Some(SubsonicId::Artist(id)) => artist(svc, id, st).await?,
        Some(SubsonicId::Album(id)) => album(svc, id, st).await?,
        _ => elsewhere(page.app, page.raw, page.device).await?,
    };
    Ok(ok(page.f, Some("directory"), Some(to_value(&dir)?)))
}

/// An album or artist that only a streaming provider has.
async fn elsewhere(app: &SubsonicState, raw: &str, device: Option<&DeviceRow>) -> Result<Directory, SubsonicError> {
    let (name, child) = match ids::page_of(raw) {
        Some(RemoteRef::Artist(_)) => {
            let open = found::artist(app, raw, device).await?;
            let dir = |a| payload::album_dir(payload::found_album(a, &[], now()));
            (open.artist.name, Entries::Albums(open.albums.iter().map(dir).collect()))
        }
        Some(RemoteRef::Album(_)) => {
            let open = found::album(app, raw, device).await?;
            (open.album.title, Entries::Songs(open.songs.iter().map(payload::found).collect()))
        }
        _ => return Err(SubsonicError::not_found("directory")),
    };
    Ok(Directory { id: raw.to_owned(), parent: None, name, starred: None, user_rating: None, child })
}

async fn artist(svc: Services<'_>, id: ArtistId, st: &Personal) -> Result<Directory, SubsonicError> {
    let row = svc.library().artist(id).await.map_err(|e| internal(&e))?;
    let row = row.ok_or_else(|| SubsonicError::not_found("directory"))?;
    let albums = svc.library().albums_that_play(id).await.map_err(|e| internal(&e))?;
    Ok(Directory {
        id: ids::artist(row.uid),
        parent: None,
        name: row.name,
        starred: st.artists.get(&id).map(|at| iso8601(at.0)),
        user_rating: st.artist_ratings.get(&id).map(|s| s.get()),
        child: Entries::Albums(payload::album_dirs(&albums, st)),
    })
}

async fn album(svc: Services<'_>, id: ReleaseId, st: &Personal) -> Result<Directory, SubsonicError> {
    let row = svc.library().album(id).await.map_err(|e| internal(&e))?;
    let row = row.ok_or_else(|| SubsonicError::not_found("directory"))?;
    let songs = svc.library().album_tracks(id).await.map_err(|e| internal(&e))?;
    Ok(Directory {
        id: ids::album(row.uid),
        parent: row.artist_uid.map(ids::artist),
        name: row.name,
        starred: st.albums.get(&id).map(|at| iso8601(at.0)),
        user_rating: st.album_ratings.get(&id).map(|s| s.get()),
        child: Entries::Songs(payload::songs(&songs, st)),
    })
}
