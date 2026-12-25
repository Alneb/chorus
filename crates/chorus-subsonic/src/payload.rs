//! Subsonic payload shapes (ID3 browsing model), built from the services' read models (`chorus_services::model`).
//! Field names follow the Subsonic/OpenSubsonic schema exactly (camelCase); durations are seconds.
//!
//! Every builder takes the calling user's [`Personal`] set: `starred` (the date it was starred) is
//! per user, and Symfonium/Feishin read it on every song, album and artist they list.

use chorus_domain::audio::Codec;
use chorus_domain::stream::ProviderId;
use chorus_domain::time::UnixMs;
use chorus_services::discover::beyond::{FoundAlbum, FoundArtist, FoundSong, OpenArtist};
use chorus_services::model::{AlbumRow, ArtistRow, Personal, PlaylistRow, RowSource, TrackRow};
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
        Extension { name: "transcoding", versions: vec![1] },
        Extension { name: "songLyrics", versions: vec![1, 2] },
        Extension { name: "indexBasedQueue", versions: vec![1] },
        Extension { name: "playbackReport", versions: vec![1] },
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
    /// Their own id, when there is a portrait to ask `getCoverArt` for.
    #[serde(skip_serializing_if = "Option::is_none")]
    cover_art: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    starred: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_rating: Option<u8>,
}

fn starred(at: Option<&UnixMs>) -> Option<String> {
    at.map(|t| iso8601(t.0))
}

pub fn artist(a: &ArtistRow, st: &Personal) -> ArtistId3 {
    ArtistId3 {
        id: ids::artist(a.uid),
        name: a.name.clone(),
        album_count: a.album_count,
        cover_art: a.has_image.then(|| ids::artist(a.uid)),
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
    let by = |a: &ArtistRow| a.sorts_as.as_deref().unwrap_or(&a.name).to_owned();
    let mut sorted: Vec<(String, &ArtistRow)> = artists.iter().map(|a| (index_letter(&by(a)), a)).collect();
    sorted.sort_by_cached_key(|(letter, a)| (letter.clone(), sort_name(&by(a)).to_lowercase()));
    for (letter, a) in sorted {
        match index.last_mut() {
            Some(last) if last.name == letter => last.artist.push(artist(a, st)),
            _ => index.push(IndexId3 { name: letter, artist: vec![artist(a, st)] }),
        }
    }
    ArtistsId3 { ignored_articles: IGNORED_ARTICLES.join(" "), index }
}

/// One of several genres (OpenSubsonic's `ItemGenre`; `genre` beside it is the first, for the
/// clients that know only one).
#[derive(Debug, Serialize)]
pub struct ItemGenre {
    name: String,
}

fn item_genres(names: &[String]) -> Vec<ItemGenre> {
    names.iter().map(|name| ItemGenre { name: name.clone() }).collect()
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
    genre: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    genres: Vec<ItemGenre>,
    #[serde(skip_serializing_if = "Option::is_none")]
    starred: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_rating: Option<u8>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    song: Vec<Child>,
}

pub fn album(a: &AlbumRow, st: &Personal) -> AlbumId3 {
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
        genre: a.genres.first().cloned(),
        genres: item_genres(&a.genres),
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
    /// The album, which a song that isn't in the library yet has none of.
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    genre: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    genres: Vec<ItemGenre>,
    cover_art: String,
    size: u64,
    content_type: &'static str,
    suffix: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bit_rate: Option<u32>,
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    album_id: Option<String>,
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
    /// OpenSubsonic: "explicit"; empty where nobody says so [G-307].
    explicit_status: &'static str,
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

/// The path shown for a song that has no file.
fn streamed_path(provider: ProviderId, title: &str) -> String {
    format!("{}/{title}.{}", provider.display_name(), provider.container())
}

pub fn child(t: &TrackRow, st: &Personal) -> Child {
    let (codec, bit_rate) = t.sent_as();
    let (path, size) = match &t.source {
        // Cut out of a longer file when it is asked for; how large it gets isn't known before.
        RowSource::File { path, part: true, .. } => {
            let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
            (format!("{dir}/{}.flac", t.title.replace('/', "_")), 0)
        }
        RowSource::File { path, size, .. } => (path.clone(), *size),
        // A stream has neither: apps show the path, and count an unknown size as 0.
        RowSource::Stream(provider) => (streamed_path(*provider, &t.title), 0),
        RowSource::Disc => (format!("CD/{}", t.title.replace('/', "_")), 0),
    };
    let suffix =
        std::path::Path::new(&path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    Child {
        id: ids::track(t.uid),
        parent: Some(ids::album(t.album_uid)),
        is_dir: false,
        title: t.title.clone(),
        album: t.album.clone(),
        artist: t.artist.clone(),
        track: t.number,
        disc_number: t.disc,
        year: t.year,
        genre: t.genres.first().cloned(),
        genres: item_genres(&t.genres),
        cover_art: ids::album(t.album_uid),
        size,
        content_type: match &t.source {
            RowSource::File { .. } | RowSource::Disc => content_type(codec),
            RowSource::Stream(provider) => provider.content_type(),
        },
        suffix,
        duration: t.duration_ms.map(|d| d / 1000),
        bit_rate,
        path,
        album_id: Some(ids::album(t.album_uid)),
        artist_id: t.artist_uid.map(ids::artist),
        kind: "music",
        media_type: "song",
        is_video: false,
        starred: starred(st.tracks.get(&t.id)),
        user_rating: st.track_ratings.get(&t.id).map(|s| s.get()),
        explicit_status: if t.explicit { "explicit" } else { "" },
    }
}

/// A song only a provider has yet: as [`child`] shows one that streams, without what only a row has.
pub fn found(s: &FoundSong) -> Child {
    let provider = s.stream.provider();
    let id = ids::stream(&s.stream);
    Child {
        cover_art: id.clone(),
        id,
        parent: None,
        is_dir: false,
        title: s.title.clone(),
        album: s.album.clone().unwrap_or_default(),
        artist: s.artists.join(", "),
        track: s.number,
        disc_number: None,
        year: s.year,
        genre: None,
        genres: Vec::new(),
        size: 0,
        content_type: provider.content_type(),
        suffix: provider.container().to_owned(),
        duration: s.duration_ms.map(|d| d / 1000),
        bit_rate: None,
        path: streamed_path(provider, &s.title),
        album_id: None,
        artist_id: None,
        kind: "music",
        media_type: "song",
        is_video: false,
        starred: None,
        user_rating: None,
        explicit_status: if s.explicit { "explicit" } else { "" },
    }
}

/// An album only a provider has; its songs when it is opened. `now`: these apps want to know since when it is here.
pub fn found_album(a: &FoundAlbum, songs: &[FoundSong], now: UnixMs) -> AlbumId3 {
    let id = ids::found_album(&a.at);
    AlbumId3 {
        cover_art: id.clone(),
        id,
        name: a.title.clone(),
        artist: a.artists.join(", "),
        artist_id: None,
        song_count: u32::try_from(songs.len()).unwrap_or(u32::MAX),
        duration: songs.iter().filter_map(|s| s.duration_ms).sum::<u64>() / 1000,
        created: iso8601(now.0),
        year: a.year,
        genre: None,
        genres: Vec::new(),
        starred: None,
        user_rating: None,
        song: songs.iter().map(found).collect(),
    }
}

/// An artist only a provider has.
pub fn found_artist(a: &FoundArtist) -> ArtistId3 {
    let id = ids::found_artist(&a.at);
    ArtistId3 {
        cover_art: a.picture.is_some().then(|| id.clone()),
        id,
        name: a.name.clone(),
        album_count: 0,
        starred: None,
        user_rating: None,
    }
}

/// [`found_artist`] with their albums.
pub fn found_artist_with_albums(a: &OpenArtist, now: UnixMs) -> ArtistWithAlbums {
    let album: Vec<AlbumId3> = a.albums.iter().map(|al| found_album(al, &[], now)).collect();
    let album_count = u32::try_from(album.len()).unwrap_or(u32::MAX);
    ArtistWithAlbums { artist: ArtistId3 { album_count, ..found_artist(&a.artist) }, album }
}

#[derive(Debug, Serialize)]
pub struct SearchResult3 {
    artist: Vec<ArtistId3>,
    album: Vec<AlbumId3>,
    song: Vec<Child>,
}

pub fn search_result(found: Lists) -> SearchResult3 {
    SearchResult3 { artist: found.artists, album: found.albums, song: found.songs }
}

/// What a search found.
#[derive(Debug)]
pub struct Lists {
    pub artists: Vec<ArtistId3>,
    pub albums: Vec<AlbumId3>,
    pub songs: Vec<Child>,
}

/// `getStarred2` (and `getStarred`, which chorus answers with the same ID3 shapes).
pub fn starred_lists(a: &[ArtistRow], al: &[AlbumRow], s: &[TrackRow], st: &Personal) -> SearchResult3 {
    SearchResult3 { artist: artists(a, st), album: albums(al, st), song: songs(s, st) }
}

/// An album as a directory (`Child` with `isDir`): the non-ID3 shape of `getAlbumList` and
/// `search2`, whose clients browse folders. Its parent is the album's artist, as on Navidrome.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDir {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    is_dir: bool,
    title: String,
    name: String,
    album: String,
    artist: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    artist_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    year: Option<i32>,
    cover_art: String,
    song_count: u32,
    duration: u64,
    created: String,
    media_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    starred: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_rating: Option<u8>,
}

/// [`AlbumDir`]s, built from the same fields as the ID3 album so the two forms never disagree.
pub fn album_dirs(rows: &[AlbumRow], st: &Personal) -> Vec<AlbumDir> {
    albums(rows, st).into_iter().map(album_dir).collect()
}

pub fn album_dir(id3: AlbumId3) -> AlbumDir {
    AlbumDir {
        parent: id3.artist_id.clone(),
        is_dir: true,
        title: id3.name.clone(),
        album: id3.name.clone(),
        media_type: "album",
        id: id3.id,
        name: id3.name,
        artist: id3.artist,
        artist_id: id3.artist_id,
        year: id3.year,
        cover_art: id3.cover_art,
        song_count: id3.song_count,
        duration: id3.duration,
        created: id3.created,
        starred: id3.starred,
        user_rating: id3.user_rating,
    }
}

/// `search2`: artists (the ID3 entry is a superset of the non-ID3 `Artist`), albums as
/// directories, songs.
#[derive(Debug, Serialize)]
pub struct SearchResult2 {
    artist: Vec<ArtistId3>,
    album: Vec<AlbumDir>,
    song: Vec<Child>,
}

pub fn search_result2(found: Lists) -> SearchResult2 {
    SearchResult2 { artist: found.artists, album: found.albums.into_iter().map(album_dir).collect(), song: found.songs }
}

/// `search` (Subsonic 1.0): songs only, as `match`, with the offset asked for. `totalHits` is
/// what chorus can say without counting the whole library: the offset plus this page.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult1 {
    offset: u32,
    total_hits: u64,
    #[serde(rename = "match")]
    matches: Vec<Child>,
}

pub fn search_result1(offset: u32, matches: Vec<Child>) -> SearchResult1 {
    SearchResult1 { offset, total_hits: u64::from(offset) + matches.len() as u64, matches }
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
        cover_art: (!tracks.is_empty()).then(|| ids::playlist_cover(row.uid, row.revision)),
        readonly: !row.access.edits_entries(),
        entry: if entries { songs(tracks, st) } else { Vec::new() },
    }
}

/// Unix milliseconds → `YYYY-MM-DDTHH:MM:SS.mmmZ` (UTC).
pub(crate) fn iso8601(ms: i64) -> String {
    UnixMs(ms).iso8601()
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
            sorts_as: (name == "Волна").then(|| "volna".to_owned()),
            album_count: 1,
            has_image: false,
            image_mark: None,
            cover: None,
        };
        let idx = artist_index(
            &[row(1, "The Beatles"), row(2, "Burial"), row(3, "!!!"), row(4, "Ágnes"), row(5, "Волна")],
            &Personal::default(),
        );
        let names: Vec<_> = idx.index.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["#", "A", "B", "V"]);
        assert_eq!(idx.index[2].artist.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["The Beatles", "Burial"]);
    }
}
