//! Subsonic payload shapes (ID3 browsing model), built from the services' read models (`chorus_services::model`).
//! Field names follow the Subsonic/OpenSubsonic schema exactly (camelCase); durations are seconds.
//!
//! Every builder takes the calling user's [`Personal`] set: `starred` (the date it was starred) is
//! per user, and Symfonium/Feishin read it on every song, album and artist they list.

use chorus_domain::audio::Codec;
use chorus_domain::time::UnixMs;
use chorus_services::model::{AlbumRow, ArtistRow, Personal, PlaylistRow, TrackRow};
use serde::Serialize;

use crate::ids;

#[derive(Debug, Serialize)]
pub struct Extension {
    name: &'static str,
    versions: Vec<u32>,
}

/// The OpenSubsonic extensions chorus implements.
pub fn extensions() -> Vec<Extension> {
    vec![
        Extension { name: "apiKeyAuthentication", versions: vec![1] },
        Extension { name: "transcodeOffset", versions: vec![1] },
        Extension { name: "songLyrics", versions: vec![1] },
    ]
}

/// Articles ignored when indexing artists by letter ("The Beatles" under B).
const IGNORED_ARTICLES: &[&str] = &["The", "El", "La", "Los", "Las", "Le", "Les", "Il", "Die"];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistId3 {
    id: String,
    name: String,
    album_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    starred: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_rating: Option<u8>,
}

fn starred(at: Option<&UnixMs>) -> Option<String> {
    at.map(|t| iso8601(t.0))
}

fn artist(a: &ArtistRow, st: &Personal) -> ArtistId3 {
    ArtistId3 {
        id: ids::artist(a.uid),
        name: a.name.clone(),
        album_count: a.album_count,
        starred: starred(st.artists.get(&a.id)),
        user_rating: st.artist_ratings.get(&a.id).map(|s| s.get()),
    }
}

pub fn artists(rows: &[ArtistRow], st: &Personal) -> Vec<ArtistId3> {
    rows.iter().map(|a| artist(a, st)).collect()
}

#[derive(Debug, Serialize)]
pub struct IndexId3 {
    name: String,
    artist: Vec<ArtistId3>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistsId3 {
    ignored_articles: String,
    index: Vec<IndexId3>,
}

/// The name without a leading ignored article ("The Beatles" → "Beatles").
fn sort_name(name: &str) -> &str {
    IGNORED_ARTICLES.iter().find_map(|a| name.strip_prefix(a).and_then(|r| r.strip_prefix(' '))).unwrap_or(name)
}

/// The letter an artist is indexed under: the sort name's first letter without its accent
/// (NFD, then the base character: "Ángel" under A), upper-cased; non-letters go under `#`.
fn index_letter(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    match sort_name(name).nfd().next() {
        Some(c) if c.is_alphabetic() => c.to_uppercase().collect(),
        _ => "#".to_owned(),
    }
}

pub fn artist_index(artists: &[ArtistRow], st: &Personal) -> ArtistsId3 {
    let mut index: Vec<IndexId3> = Vec::new();
    let mut sorted: Vec<(String, &ArtistRow)> = artists.iter().map(|a| (index_letter(&a.name), a)).collect();
    sorted.sort_by(|(l1, a1), (l2, a2)| {
        l1.cmp(l2).then_with(|| sort_name(&a1.name).to_lowercase().cmp(&sort_name(&a2.name).to_lowercase()))
    });
    for (letter, a) in sorted {
        match index.last_mut() {
            Some(last) if last.name == letter => last.artist.push(artist(a, st)),
            _ => index.push(IndexId3 { name: letter, artist: vec![artist(a, st)] }),
        }
    }
    ArtistsId3 { ignored_articles: IGNORED_ARTICLES.join(" "), index }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumId3 {
    id: String,
    name: String,
    artist: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    artist_id: Option<String>,
    cover_art: String,
    song_count: u32,
    duration: u64,
    created: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    year: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    starred: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_rating: Option<u8>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    song: Vec<Child>,
}

fn album(a: &AlbumRow, st: &Personal) -> AlbumId3 {
    AlbumId3 {
        id: ids::album(a.uid),
        name: a.name.clone(),
        artist: a.artist.clone(),
        artist_id: a.artist_uid.map(ids::artist),
        cover_art: ids::album(a.uid),
        song_count: a.song_count,
        duration: a.duration_ms / 1000,
        created: iso8601(a.created_ms),
        year: a.year,
        starred: starred(st.albums.get(&a.id)),
        user_rating: st.album_ratings.get(&a.id).map(|s| s.get()),
        song: Vec::new(),
    }
}

pub fn albums(rows: &[AlbumRow], st: &Personal) -> Vec<AlbumId3> {
    rows.iter().map(|a| album(a, st)).collect()
}

pub fn songs(rows: &[TrackRow], st: &Personal) -> Vec<Child> {
    rows.iter().map(|t| child(t, st)).collect()
}

pub fn album_with_songs(a: &AlbumRow, tracks: &[TrackRow], st: &Personal) -> AlbumId3 {
    AlbumId3 { song: songs(tracks, st), ..album(a, st) }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistWithAlbums {
    #[serde(flatten)]
    artist: ArtistId3,
    album: Vec<AlbumId3>,
}

pub fn artist_with_albums(a: &ArtistRow, rows: &[AlbumRow], st: &Personal) -> ArtistWithAlbums {
    ArtistWithAlbums { artist: artist(a, st), album: albums(rows, st) }
}

/// A song (`Child` in the Subsonic schema).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Child {
    id: String,
    parent: String,
    is_dir: bool,
    title: String,
    album: String,
    artist: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    track: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    disc_number: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    year: Option<i32>,
    cover_art: String,
    size: u64,
    content_type: &'static str,
    suffix: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bit_rate: Option<u32>,
    path: String,
    album_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    artist_id: Option<String>,
    #[serde(rename = "type")]
    kind: &'static str,
    media_type: &'static str,
    is_video: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    starred: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_rating: Option<u8>,
}

/// MIME type of a codec as stored (Opus and Vorbis live in Ogg containers).
const fn content_type(c: Codec) -> &'static str {
    match c {
        Codec::Flac => "audio/flac",
        Codec::Alac | Codec::Aac => "audio/mp4",
        Codec::Wav => "audio/wav",
        Codec::Aiff => "audio/aiff",
        Codec::WavPack => "audio/x-wavpack",
        Codec::Ape => "audio/x-ape",
        Codec::Tta => "audio/x-tta",
        Codec::Dsd => "audio/x-dsf",
        Codec::Wma | Codec::WmaLossless => "audio/x-ms-wma",
        Codec::Mp3 | Codec::Mp2 => "audio/mpeg",
        Codec::Mpc => "audio/x-musepack",
        Codec::Opus | Codec::Vorbis => "audio/ogg",
        Codec::Ac3 => "audio/ac3",
        Codec::Eac3 => "audio/eac3",
        Codec::Dts | Codec::DtsHdMa => "audio/vnd.dts",
        // Inside a video container (Blu-ray); a client gets them transcoded.
        Codec::Pcm | Codec::TrueHd | Codec::Other => "application/octet-stream",
    }
}

pub fn child(t: &TrackRow, st: &Personal) -> Child {
    let suffix =
        std::path::Path::new(&t.path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    Child {
        id: ids::track(t.uid),
        parent: ids::album(t.album_uid),
        is_dir: false,
        title: t.title.clone(),
        album: t.album.clone(),
        artist: t.artist.clone(),
        track: t.number,
        disc_number: t.disc,
        year: t.year,
        cover_art: ids::album(t.album_uid),
        size: t.size,
        content_type: content_type(t.codec),
        suffix,
        duration: t.duration_ms.map(|d| d / 1000),
        bit_rate: t.bitrate_kbps,
        path: t.path.clone(),
        album_id: ids::album(t.album_uid),
        artist_id: t.artist_uid.map(ids::artist),
        kind: "music",
        media_type: "song",
        is_video: false,
        starred: starred(st.tracks.get(&t.id)),
        user_rating: st.track_ratings.get(&t.id).map(|s| s.get()),
    }
}

#[derive(Debug, Serialize)]
pub struct SearchResult3 {
    artist: Vec<ArtistId3>,
    album: Vec<AlbumId3>,
    song: Vec<Child>,
}

pub fn search_result(a: &[ArtistRow], al: &[AlbumRow], s: &[TrackRow], st: &Personal) -> SearchResult3 {
    SearchResult3 { artist: artists(a, st), album: albums(al, st), song: songs(s, st) }
}

/// `getStarred2` (and `getStarred`, which chorus answers with the same ID3 shapes).
pub fn starred_lists(a: &[ArtistRow], al: &[AlbumRow], s: &[TrackRow], st: &Personal) -> SearchResult3 {
    search_result(a, al, s, st)
}

/// A playlist (`Playlist`, and `PlaylistWithSongs` when `entry` is filled). Only entries with a
/// playable track are listed, so `songCount` and `duration` count those.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistOut {
    id: String,
    name: String,
    owner: String,
    /// chorus shares by invitation only, never with every user.
    public: bool,
    song_count: usize,
    duration: u64,
    created: String,
    changed: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    cover_art: Option<String>,
    /// OpenSubsonic: the caller can't change the entries (a viewer of a shared playlist).
    readonly: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    entry: Vec<Child>,
}

/// `entries` false for `getPlaylists` (the list carries no songs).
pub fn playlist(row: &PlaylistRow, tracks: &[TrackRow], st: &Personal, entries: bool) -> PlaylistOut {
    PlaylistOut {
        id: ids::playlist(row.uid),
        name: row.name.clone(),
        owner: row.owner_name.clone(),
        public: false,
        song_count: tracks.len(),
        duration: tracks.iter().filter_map(|t| t.duration_ms).sum::<u64>() / 1000,
        created: iso8601(row.created_at.0),
        changed: iso8601(row.updated_at.0),
        cover_art: tracks.first().map(|t| ids::album(t.album_uid)),
        readonly: !row.access.edits_entries(),
        entry: if entries { songs(tracks, st) } else { Vec::new() },
    }
}

/// Unix milliseconds → `YYYY-MM-DDTHH:MM:SS.mmmZ` (UTC). Civil-from-days after Howard Hinnant's
/// public-domain algorithm, to avoid a date crate for one format.
fn iso8601(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let millis = ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{millis:03}Z", sod / 3600, sod % 3600 / 60, sod % 60)
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Id;

    use super::*;

    #[test]
    fn iso_dates() {
        assert_eq!(iso8601(0), "1970-01-01T00:00:00.000Z");
        // 2026-12-08T11:13:20.420Z, the first real scan's finish time.
        assert_eq!(iso8601(1_796_728_400_420), "2026-12-08T11:13:20.420Z");
        assert_eq!(iso8601(951_782_400_000), "2000-02-29T00:00:00.000Z"); // leap day
    }

    #[test]
    fn artists_are_indexed_by_letter_ignoring_articles() {
        let row = |id, name: &str| ArtistRow {
            id: Id::from_raw(id),
            uid: chorus_domain::id::Uid::from_u128(0x7e57_0011),
            name: name.into(),
            album_count: 1,
        };
        let idx = artist_index(
            &[row(1, "The Beatles"), row(2, "Burial"), row(3, "!!!"), row(4, "Ágnes")],
            &Personal::default(),
        );
        let names: Vec<_> = idx.index.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["#", "A", "B"]);
        assert_eq!(idx.index[2].artist.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["The Beatles", "Burial"]);
    }
}
