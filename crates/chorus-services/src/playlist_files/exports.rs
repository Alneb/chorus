//! The playlists in a file somebody took from another service, for them to choose from: the archive as it came, or one
//! file out of it. What a file is, its content says, not its name: Google writes names and headings in the person's language.
//!
//! * **Exportify** (Spotify): a CSV a playlist, or the zip of all.
//! * **Spotify's "Account data":** `Playlist1.json`…, and the liked songs in `YourLibrary.json`.
//! * **Google Takeout** (YouTube): a CSV a playlist, with the videos' ids and nothing else ([`Found::nameless`]).
//! * **Converters** (TuneMyMusic, Soundiiz): a CSV with a title and an artist, and maybe the playlist of each song.
//! * **Playlist files:** M3U8, XSPF, JSPF.

use std::collections::HashSet;
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use chorus_domain::listen::ImportFormat;
use chorus_domain::playlist::EntryHints;
use chorus_domain::stream::RemoteRef;
use chorus_domain::time::UnixMs;
use chorus_providers::import::{listenbrainz, spotify, youtube_music};
use serde::Deserialize;

use super::import::name_of;
use super::{Doc, DocEntry, Format, csv, read};
use crate::discover::RemoteAlbum;

/// The most of one file inside an archive that is read: a playlist of 50,000 songs has about 10 MB.
const MOST_BYTES: u64 = 64 << 20;
/// The most songs taken from one upload.
pub const MOST_SONGS: usize = 200_000;

/// A playlist somebody can bring in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub doc: Doc,
}

impl Found {
    /// How many songs the file only gives a video's id of.
    pub fn nameless(&self) -> usize {
        self.doc.entries.iter().filter(|e| e.hints.title.is_none()).count()
    }
}

/// The listening history the file at `path` holds beside its playlists.
pub fn history_in(name: &str, path: &Path) -> Option<ImportFormat> {
    if spotify::holds_history(name, path) {
        return Some(ImportFormat::Spotify);
    }
    if listenbrainz::holds_history(path) {
        return Some(ImportFormat::ListenBrainz);
    }
    youtube_music::holds_history(path).then_some(ImportFormat::YouTubeMusic)
}

/// A playlist read at its address.
pub fn from_page(page: &RemoteAlbum) -> Found {
    let entries = page.tracks.iter().filter_map(|t| {
        let RemoteRef::Track { stream, .. } = &t.target else { return None };
        let hints = EntryHints {
            title: Some(t.title.clone()),
            artist: Some(t.artists.join(", ")).filter(|a| !a.is_empty()),
            album: t.album.clone(),
            duration_ms: t.duration_ms,
            location: Some(stream.location()),
            ..EntryHints::default()
        };
        Some(DocEntry { hints, remote: Some(stream.clone()), ..DocEntry::default() })
    });
    let doc = Doc { title: Some(page.title.clone()), entries: entries.collect(), ..Doc::default() };
    let name = if page.title.trim().is_empty() { "From YouTube".to_owned() } else { page.title.trim().to_owned() };
    Found { name, doc }
}

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("the archive can't be read: {0}")]
    Archive(#[from] zip::result::ZipError),
    #[error("the file can't be read: {0}")]
    Io(#[from] std::io::Error),
    #[error("there are more than {MOST_SONGS} songs in it: bring in fewer playlists at a time")]
    TooMany,
}

/// The playlists in the file at `path`, which was called `name`; none when it holds something else.
pub fn found(name: &str, path: &Path) -> Result<Vec<Found>, ExportError> {
    let mut file = BufReader::new(File::open(path)?);
    let mut start = [0; 4];
    let zipped = file.read(&mut start)? == 4 && start == *b"PK\x03\x04";
    file.rewind()?;
    let mut all = Vec::new();
    if zipped {
        let mut zip = zip::ZipArchive::new(file)?;
        // A list that is there in two formats (chorus's own data has each so) is one list.
        let mut told = HashSet::new();
        for i in 0..zip.len() {
            let entry = zip.by_index(i)?;
            // A name that is not valid text is not one of an export's files.
            let Ok(name) = entry.name().map(std::borrow::Cow::into_owned) else { continue };
            if entry.is_file() && may_hold_one(&name) && !told.contains(&Path::new(&name).with_extension("")) {
                let before = all.len();
                one_file(&name, entry, &mut all)?;
                if all.len() > before {
                    told.insert(Path::new(&name).with_extension(""));
                }
            }
        }
    } else {
        one_file(name, file, &mut all)?;
    }
    all.retain(|f| !f.doc.entries.is_empty());
    Ok(all)
}

fn may_hold_one(name: &str) -> bool {
    let path = Path::new(name);
    let json = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
    let hidden = path.iter().any(|part| part.to_string_lossy().starts_with(['.', '_']));
    !hidden && (json || Format::of_path(path).is_some_and(|f| f != Format::Nsp))
}

/// Whether there are far more lines or things in it than any playlists of [`MOST_SONGS`] have. Read, they would take
/// gigabytes.
fn crowded(bytes: &[u8]) -> bool {
    let (mut lines, mut things, mut tags) = (0, 0, 0);
    for byte in bytes {
        match byte {
            b'\n' => lines += 1,
            b'{' => things += 1,
            b'<' => tags += 1,
            _ => {}
        }
    }
    lines > 20 * MOST_SONGS || things > 8 * MOST_SONGS || tags > 20 * MOST_SONGS
}

fn one_file(name: &str, from: impl Read, all: &mut Vec<Found>) -> Result<(), ExportError> {
    let mut bytes = Vec::new();
    from.take(MOST_BYTES).read_to_end(&mut bytes)?;
    if crowded(&bytes) {
        return Err(ExportError::TooMany);
    }
    let path = Path::new(name);
    let named = |doc: Doc| Found { name: name_of(doc.title.as_deref(), path), doc };
    match Format::of_path(path) {
        Some(Format::Csv) => match csv::read(&bytes) {
            Some(doc) => all.push(named(doc)),
            None => match videos(&bytes) {
                Some(doc) => all.push(Found { name: of_takeout(path), doc }),
                None => all.extend(converted(&bytes, path)),
            },
        },
        Some(Format::Nsp) => {}
        Some(format) => all.extend(read(format, &bytes).map(named)),
        None => all.extend(of_spotify(&bytes)),
    }
    let songs: usize = all.iter().map(|f| f.doc.entries.len()).sum();
    if songs > MOST_SONGS { Err(ExportError::TooMany) } else { Ok(()) }
}

/// Spotify's own export. Every other file in it is JSON too, and has none of these.
#[derive(Deserialize)]
struct Spotify {
    #[serde(default)]
    playlists: Vec<SpotifyList>,
    /// The liked songs.
    #[serde(default)]
    tracks: Vec<Liked>,
}

#[derive(Deserialize)]
struct SpotifyList {
    name: String,
    #[serde(default)]
    items: Vec<SpotifyItem>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpotifyItem {
    track: Option<SpotifyTrack>,
    /// A file of the person's own, which only has an address.
    local_track: Option<LocalTrack>,
    added_date: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpotifyTrack {
    track_name: Option<String>,
    artist_name: Option<String>,
    album_name: Option<String>,
    track_uri: Option<String>,
}

#[derive(Deserialize)]
struct LocalTrack {
    uri: Option<String>,
}

#[derive(Deserialize)]
struct Liked {
    artist: Option<String>,
    album: Option<String>,
    track: Option<String>,
    uri: Option<String>,
}

fn of_spotify(bytes: &[u8]) -> Vec<Found> {
    let Ok(said) = serde_json::from_slice::<Spotify>(bytes) else { return Vec::new() };
    let entry = |t: SpotifyTrack, added: Option<&str>| {
        let hints = EntryHints {
            title: words(t.track_name),
            artist: words(t.artist_name),
            album: words(t.album_name),
            location: t.track_uri.as_deref().and_then(csv::page_of),
            ..EntryHints::default()
        };
        hints.title.is_some().then(|| DocEntry { hints, added_at: added.and_then(day), ..DocEntry::default() })
    };
    let list = |l: SpotifyList| {
        let song = |i: SpotifyItem| {
            let track = i.track.or_else(|| own_file(&i.local_track?.uri?))?;
            entry(track, i.added_date.as_deref())
        };
        let entries = l.items.into_iter().filter_map(song).collect();
        Found { name: name_of(Some(&l.name), Path::new("Spotify")), doc: Doc { entries, ..Doc::default() } }
    };
    let mut all: Vec<_> = said.playlists.into_iter().map(list).collect();
    if !said.tracks.is_empty() {
        let liked = |l: Liked| SpotifyTrack {
            track_name: l.track,
            artist_name: l.artist,
            album_name: l.album,
            track_uri: l.uri,
        };
        let entries = said.tracks.into_iter().filter_map(|l| entry(liked(l), None)).collect();
        all.push(Found { name: "Liked on Spotify".into(), doc: Doc { entries, ..Doc::default() } });
    }
    all
}

/// `spotify:local:<artist>:<album>:<title>:<seconds>`, each written as in an address.
fn own_file(uri: &str) -> Option<SpotifyTrack> {
    let mut parts = uri.strip_prefix("spotify:local:")?.split(':').map(|p| {
        let spaced = p.replace('+', " ");
        percent_encoding::percent_decode_str(&spaced).decode_utf8_lossy().into_owned()
    });
    let (artist_name, album_name, track_name) = (parts.next(), parts.next(), parts.next());
    Some(SpotifyTrack { track_name, artist_name, album_name, track_uri: None })
}

/// A playlist of Google Takeout: rows of a video's id and when it was put there, below headings in any language. The
/// older ones begin with rows about the playlist itself.
fn videos(bytes: &[u8]) -> Option<Doc> {
    let mut rows = ::csv::ReaderBuilder::new().flexible(true).has_headers(false).from_reader(bytes);
    let (mut entries, mut others) = (Vec::new(), 0);
    for row in rows.byte_records() {
        let Ok(row) = row else { break };
        let cell = |i| row.get(i).map(csv::text).unwrap_or_default();
        let (id, added) = (cell(0), moment(&cell(1)));
        if row.len() == 2 && added.is_some() && is_video(&id) {
            let location = Some(format!("https://www.youtube.com/watch?v={id}"));
            entries.push(DocEntry {
                hints: EntryHints { location, ..EntryHints::default() },
                added_at: added,
                ..DocEntry::default()
            });
        } else {
            others += 1;
        }
    }
    // The headings, and up to a few rows about the playlist; a table of something else has more.
    (!entries.is_empty() && others <= 6).then(|| Doc { entries, ..Doc::default() })
}

fn is_video(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The playlist's name from its file's: `Road trip-videos.csv` or `Road trip videos.csv`, with that word in the person's language.
fn of_takeout(file: &Path) -> String {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let ends = ["videos", "vídeos", "vidéos", "video"];
    let before = |end: &&str| stem.strip_suffix(*end)?.strip_suffix(['-', ' ']).filter(|n| !n.trim().is_empty());
    let name = ends.iter().find_map(before).unwrap_or(&stem);
    name_of(Some(name), file)
}

/// A converter's table: a playlist for each name in its column of playlists, or all of it as one.
fn converted(bytes: &[u8], file: &Path) -> Vec<Found> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let headings = bytes.split(|b| *b == b'\n').next().unwrap_or_default();
    let delimiter = if headings.contains(&b';') && !headings.contains(&b',') { b';' } else { b',' };
    let mut rows = ::csv::ReaderBuilder::new().flexible(true).delimiter(delimiter).from_reader(bytes);
    let Ok(names) = rows.byte_headers() else { return Vec::new() };
    let names: Vec<String> = names.iter().map(|h| csv::text(h).to_lowercase()).collect();
    let column = |any: &[&str]| names.iter().position(|n| any.contains(&n.as_str()));
    let title = column(&["track name", "title", "track", "song", "song title"]);
    let artist = column(&["artist name", "artist", "artists", "artist name 1"]);
    let (Some(title), Some(artist)) = (title, artist) else { return Vec::new() };
    let (album, isrc) = (column(&["album", "album name", "album title"]), column(&["isrc"]));
    let (list, kind) = (column(&["playlist name", "playlist"]), column(&["type"]));
    let mut all: Vec<Found> = Vec::new();
    for row in rows.byte_records() {
        let Ok(row) = row else { break };
        let said = |at: Option<usize>| at.and_then(|i| row.get(i)).map(csv::text).filter(|t| !t.is_empty());
        // Loved albums and artists stand in the same table.
        if said(kind).is_some_and(|k| ["album", "artist"].contains(&k.to_lowercase().as_str())) {
            continue;
        }
        let hints = EntryHints {
            title: said(Some(title)),
            artist: said(Some(artist)),
            album: said(album),
            isrc: said(isrc),
            ..EntryHints::default()
        };
        if hints.title.is_none() {
            continue;
        }
        let name = name_of(said(list).as_deref(), file);
        let at = all.iter().position(|f| f.name == name).unwrap_or_else(|| {
            all.push(Found { name, doc: Doc::default() });
            all.len() - 1
        });
        all[at].doc.entries.push(DocEntry { hints, ..DocEntry::default() });
    }
    all
}

fn words(said: Option<String>) -> Option<String> {
    said.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

/// `2021-03-04`, as Spotify dates a song of a playlist.
fn day(said: &str) -> Option<UnixMs> {
    let day = chrono::NaiveDate::parse_from_str(said.trim(), "%Y-%m-%d").ok()?;
    let at = day.and_hms_opt(12, 0, 0)?.and_utc().timestamp_millis();
    (at > 86_400_000).then_some(UnixMs(at))
}

/// Takeout's `2021-03-04T05:06:07+00:00`, or `2021-03-04 05:06:07 UTC` of before.
fn moment(said: &str) -> Option<UnixMs> {
    let written = said.trim().trim_end_matches(" UTC");
    let old = || {
        chrono::NaiveDateTime::parse_from_str(written, "%Y-%m-%d %H:%M:%S").ok().map(|t| t.and_utc().timestamp_millis())
    };
    csv::moment(written).or_else(|| old().map(UnixMs))
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    fn zipped(files: &[(&str, &str)]) -> Vec<Found> {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut zip = zip::ZipWriter::new(file.reopen().unwrap());
        for (name, holds) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(holds.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        found("export.zip", file.path()).unwrap()
    }

    fn alone(name: &str, holds: &str) -> Vec<Found> {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), holds).unwrap();
        found(name, file.path()).unwrap()
    }

    fn names(all: &[Found]) -> Vec<(&str, usize, usize)> {
        all.iter().map(|f| (f.name.as_str(), f.doc.entries.len(), f.nameless())).collect()
    }

    const EXPORTIFY: &str = "Track URI,Track Name,Artist Name(s)\nspotify:track:4uLU6hMCjMI75M1A2tKUQC,Song,Somebody\n";

    #[test]
    fn exportify_gives_one_or_all() {
        assert_eq!(names(&alone("road_trip.csv", EXPORTIFY)), [("road_trip", 1, 0)]);
        let empty = EXPORTIFY.lines().next().unwrap();
        let all = zipped(&[("a.csv", EXPORTIFY), ("none.csv", empty), ("b.csv", EXPORTIFY), ("__MACOSX/._a.csv", "x")]);
        assert_eq!(names(&all), [("a", 1, 0), ("b", 1, 0)]);
    }

    #[test]
    fn spotifys_account_data_has_lists_and_likes() {
        let lists = r#"{"playlists":[{"name":"Night/Bus","lastModifiedDate":"2024-01-02","items":[
            {"track":{"trackName":"One","artistName":"A","albumName":"X","trackUri":"spotify:track:4uLU6hMCjMI75M1A2tKUQC"},
             "episode":null,"audiobook":null,"localTrack":null,"addedDate":"2021-03-04"},
            {"track":null,"episode":{"episodeName":"Talk"},"localTrack":null,"addedDate":"2021-03-04"},
            {"track":null,"episode":null,"localTrack":{"uri":"spotify:local:Me+Too:Tape:My%20Demo:61"},"addedDate":"2021-03-05"}],
            "description":null,"numberOfFollowers":0},{"name":"Empty","items":[]}]}"#;
        let library = r#"{"tracks":[{"artist":"B","album":"Y","track":"Two","uri":"spotify:track:4uLU6hMCjMI75M1A2tKUQC"}],
            "albums":[{"artist":"B","album":"Y","uri":"spotify:album:x"}],"shows":[]}"#;
        let all = zipped(&[
            ("Spotify Account Data/Playlist1.json", lists),
            ("Spotify Account Data/YourLibrary.json", library),
            ("Spotify Account Data/Userdata.json", r#"{"username":"x"}"#),
            ("Spotify Account Data/StreamingHistory_music_0.json", r#"[{"trackName":"One"}]"#),
        ]);
        assert_eq!(names(&all), [("Night∕Bus", 2, 0), ("Liked on Spotify", 1, 0)]);
        let [one, own] = all[0].doc.entries.as_slice() else { panic!("{all:?}") };
        assert_eq!(one.hints.location.as_deref(), Some("https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC"));
        assert_eq!(one.added_at, Some(UnixMs(1_614_859_200_000)));
        assert_eq!((own.hints.title.as_deref(), own.hints.artist.as_deref()), (Some("My Demo"), Some("Me Too")));
    }

    #[test]
    fn takeout_gives_videos_in_any_language() {
        let new = "ID de vídeo,Marca de tiempo\ndQw4w9WgXcQ,2021-03-04T05:06:07+00:00\n-_4w9WgXcQa,2021-03-05T05:06:07+00:00\n";
        let old = "Playlist Id,Channel Id,Time Created,Title\nPLx,UCx,2020-01-01 00:00:00 UTC,Mix\n\nVideo Id,Time Added\ndQw4w9WgXcQ,2021-03-04 05:06:07 UTC\n";
        let all = zipped(&[
            ("Takeout/YouTube y YouTube Music/listas/Viaje-vídeos.csv", new),
            ("Takeout/YouTube y YouTube Music/listas/listas.csv", "ID,Título\nPLx,Viaje\n"),
            ("Takeout/YouTube/playlists/Mix.csv", old),
        ]);
        assert_eq!(names(&all), [("Viaje", 2, 2), ("Mix", 1, 1)]);
        let song = &all[1].doc.entries[0];
        assert_eq!(song.hints.location.as_deref(), Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));
        assert_eq!(song.added_at, Some(UnixMs(1_614_834_367_000)));
    }

    #[test]
    fn a_converters_table_is_split_by_playlist() {
        let tune = "Track name,Artist name,Album,Playlist name,Type,ISRC\nOne,A,X,Run,Playlist,GBAYE0601498\nTwo,B,,Sleep,Playlist,\n\
                    Three,C,,Run,Playlist,\n,B,Y,,Album,\n";
        assert_eq!(names(&alone("My library.csv", tune)), [("Run", 2, 0), ("Sleep", 1, 0)]);
        assert_eq!(names(&alone("Gym.csv", "title;artist;album;isrc\nOne;A;X;\n")), [("Gym", 1, 0)]);
    }

    #[test]
    fn playlist_files_come_too_and_other_files_do_not() {
        assert_eq!(names(&alone("Walk.m3u8", "#EXTM3U\n#EXTINF:61,A - One\none.mp3\n")), [("Walk", 1, 0)]);
        assert_eq!(alone("money.csv", "date,amount\n2024-01-01,3\n"), [] as [Found; 0]);
        assert_eq!(alone("notes.txt", "hello"), [] as [Found; 0]);
        assert_eq!(alone("broken.json", "{"), [] as [Found; 0]);
    }

    /// Somebody's real export at `CHORUS_EXPORT_SAMPLE` (skipped when unset): how much is read, and no names.
    #[test]
    fn a_real_export_reads() {
        let Ok(path) = std::env::var("CHORUS_EXPORT_SAMPLE") else { return };
        let start = std::time::Instant::now();
        let all = found(&path, Path::new(&path)).unwrap();
        let songs = |f: fn(&DocEntry) -> bool| all.iter().flat_map(|l| &l.doc.entries).filter(|e| f(e)).count();
        println!(
            "{} playlists, {} songs, {} with an address, {} dated, {} by nobody, in {:?}",
            all.len(),
            songs(|_| true),
            songs(|e| e.hints.location.is_some()),
            songs(|e| e.added_at.is_some()),
            songs(|e| e.hints.artist.is_none()),
            start.elapsed()
        );
        assert_ne!(all, [] as [Found; 0]);
    }

    /// Millions of nothings in a small file are refused before they are read, not after.
    #[test]
    fn a_file_of_far_too_much_is_refused_unread() {
        let nothings = format!(r#"{{"playlists":[{{"name":"x","items":[{}{{}}]}}]}}"#, "{},".repeat(8 * MOST_SONGS));
        let read = one_file("Playlist1.json", nothings.as_bytes(), &mut Vec::new());
        assert!(matches!(read, Err(ExportError::TooMany)));
        assert!(!crowded(&nothings.as_bytes()[..1000]));
    }
}
