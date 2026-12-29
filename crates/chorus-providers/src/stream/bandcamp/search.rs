//! The rows of Bandcamp's search.

use chorus_domain::stream::{AlbumRef, ArtistRef, BandcampBandUrl, BandcampItemUrl, RemoteRef, StreamRef, TrackKind};
use chorus_domain::title::{RecordingVersion, Title};
use serde::Deserialize;

use super::{PageError, picture};
use crate::stream::{Kinds, RemoteHit};

/// What is asked for, as its search calls it; empty: everything.
pub(super) const fn filter(kinds: Kinds) -> &'static str {
    match (kinds.tracks, kinds.albums, kinds.artists) {
        (true, false, false) => "t",
        (false, true, false) => "a",
        (false, false, true) => "b",
        _ => "",
    }
}

/// One autocomplete row (only what chorus uses).
#[derive(Debug, Clone, Deserialize)]
pub(super) struct SearchRow {
    #[serde(rename = "type")]
    kind: String,
    name: Option<String>,
    band_name: Option<String>,
    album_name: Option<String>,
    item_url_root: Option<String>,
    item_url_path: Option<String>,
    /// The album's picture. `img` names it by an address that doesn't exist; a band's is right.
    art_id: Option<u64>,
    img: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SearchAnswer {
    auto: SearchAuto,
}

#[derive(Debug, Deserialize)]
struct SearchAuto {
    results: Vec<serde_json::Value>,
}

pub(super) fn parse_search(text: &str) -> Result<Vec<SearchRow>, PageError> {
    let a: SearchAnswer = serde_json::from_str(text).map_err(|e| PageError::Shape(format!("search: {e}")))?;
    // Row by row: one odd row is dropped, not the answer.
    Ok(a.auto.results.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// A search row as a hit; `None` for kinds chorus doesn't show (fans) or ids that don't validate.
pub(super) fn hit(row: &SearchRow) -> Option<RemoteHit> {
    let title = row.name.as_deref().map(str::trim).filter(|t| !t.is_empty())?.to_owned();
    let path = row.item_url_path.as_deref().unwrap_or_default();
    let (target, artists, album, album_type) = match row.kind.as_str() {
        "t" => (
            RemoteRef::Track {
                stream: StreamRef::Bandcamp(BandcampItemUrl::parse_track(path).ok()?),
                kind: TrackKind::Upload,
            },
            row.band_name.iter().cloned().collect(),
            row.album_name.clone(),
            None,
        ),
        "a" => (
            RemoteRef::Album(AlbumRef::Bandcamp(BandcampItemUrl::parse_album(path).ok()?)),
            row.band_name.iter().cloned().collect(),
            None,
            Some("Album".to_owned()),
        ),
        "b" => {
            let root = row.item_url_root.as_deref().unwrap_or(path);
            (RemoteRef::Artist(ArtistRef::Bandcamp(BandcampBandUrl::parse(root).ok()?)), Vec::new(), None, None)
        }
        _ => return None,
    };
    let version = match (&target, Title::parse(&title).version()) {
        // A bare upload title says nothing about its version.
        (RemoteRef::Track { .. }, RecordingVersion::Original) => RecordingVersion::Unknown,
        (_, v) => v,
    };
    Some(RemoteHit {
        target,
        title,
        artists,
        album,
        duration_ms: None,
        year: None,
        thumbnail: row.art_id.map(picture).or_else(|| row.img.clone()),
        explicit: false,
        isrc: None,
        version,
        album_type,
        plays: None,
        pages: Vec::new(),
        album_page: None,
    })
}
