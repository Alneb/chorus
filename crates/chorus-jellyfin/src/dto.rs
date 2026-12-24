//! Jellyfin's `BaseItemDto` for songs, albums, artists, genres, playlists and the one library.
//! Built as JSON: the type has some 150 fields, all optional but the id, and apps read the ones
//! here.

use std::collections::HashMap;

use chorus_domain::audio::{AudioClass, Codec};
use chorus_domain::entity::Genre;
use chorus_domain::id::{Id, Uid};
use chorus_domain::key::{KeyKind, sort_key};
use chorus_domain::rating::Stars;
use chorus_domain::time::UnixMs;
use chorus_services::discover::beyond::{FoundAlbum, FoundArtist, FoundSong};
use chorus_services::listing::Marks;
use chorus_services::model::{AlbumRow, ArtistRow, GenreRow, PlaylistRow, RowSource, TrackRow};
use chorus_services::romanise::reading;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::request::guid;

/// The id of the one library a user sees, "Music". The same on every server; nothing else can have
/// it (a public id is never made by hand).
pub(crate) const LIBRARY: Uuid = Uuid::from_u128(0x6368_6f72_7573_4d75_8000_7369_6300_0001);

/// Jellyfin counts time in 100 ns ticks.
pub(crate) const fn ticks(ms: u64) -> u64 {
    ms.saturating_mul(10_000)
}

/// Ticks from an app, which may be negative or missing.
pub(crate) fn from_ticks(v: Option<&Value>) -> u64 {
    v.and_then(|v| v.as_f64().map(|_| v.as_i64().unwrap_or(0))).and_then(|t| u64::try_from(t).ok()).unwrap_or(0)
        / 10_000
}

/// A page of a list.
pub(crate) fn page(items: Vec<Value>, total: usize, start: usize) -> Value {
    let mut out = json!({ "TotalRecordCount": total, "StartIndex": start });
    // Moved in, not copied: a list without a limit is the whole library.
    out["Items"] = Value::Array(items);
    out
}

/// The library, as a "view".
pub(crate) fn library(server: &str) -> Value {
    json!({
        "Name": "Music", "ServerId": server, "Id": guid(LIBRARY), "Type": "CollectionFolder", "CollectionType": "music",
        "IsFolder": true, "SortName": "music", "UserData": user_data(&guid(LIBRARY), false, None, None),
    })
}

fn user_data(id: &str, loved: bool, stars: Option<Stars>, plays: Option<&(u32, UnixMs)>) -> Value {
    let mut out = json!({
        "PlaybackPositionTicks": 0, "PlayCount": plays.map_or(0, |p| p.0), "IsFavorite": loved,
        "Played": plays.is_some_and(|p| p.0 > 0), "Key": id, "ItemId": id,
    });
    if let Some((_, last)) = plays {
        out["LastPlayedDate"] = json!(last.iso8601());
    }
    if let Some(stars) = stars {
        // Out of ten there.
        out["Rating"] = json!(stars.get() * 2);
    }
    out
}

/// What items are described with, beyond their own row.
pub(crate) struct Look<'a> {
    pub server: &'a str,
    pub marks: &'a Marks,
    pub genres: &'a HashMap<String, Uid<Genre>>,
    /// The songs' albums, for their artist.
    pub albums: &'a HashMap<i64, AlbumRow>,
    /// Describe the file too (`Fields=MediaSources`).
    pub sources: bool,
}

/// An artist as songs and albums name them. The credit is one text ("A feat. B"), linked to the
/// first of them.
fn credited(name: &str, id: Option<Uuid>) -> Value {
    id.map_or_else(|| json!([]), |id| json!([{ "Name": name, "Id": guid(id) }]))
}

fn premiere(out: &mut Value, year: Option<i32>) {
    if let Some(y) = year {
        out["ProductionYear"] = json!(y);
        out["PremiereDate"] = json!(format!("{y:04}-01-01T00:00:00.000Z"));
    }
}

impl Look<'_> {
    fn genre_items(&self, names: &[String]) -> Value {
        let of = |n: &String| Some(json!({ "Name": n, "Id": guid(self.genres.get(n)?.uuid()) }));
        Value::Array(names.iter().filter_map(of).collect())
    }

    pub fn song(&self, t: &TrackRow) -> Value {
        let (id, album) = (guid(t.uid.uuid()), guid(t.album_uid.uuid()));
        let p = &self.marks.personal;
        let of_album = self.albums.get(&t.album_id.raw());
        let lead = of_album.map_or(t.artist.as_str(), |a| a.artist.as_str());
        let lead_id = of_album.map_or(t.artist_uid, |a| a.artist_uid);
        let marks = user_data(
            &id,
            p.tracks.contains_key(&t.id),
            p.track_ratings.get(&t.id).copied(),
            self.marks.song_plays.get(&t.id.raw()),
        );
        let mut out = Sound::of(t).item(self.server, &marks);
        out["Album"] = json!(t.album);
        out["AlbumId"] = json!(album);
        out["ParentId"] = json!(album);
        out["AlbumPrimaryImageTag"] = json!(album);
        out["AlbumArtist"] = json!(lead);
        out["AlbumArtists"] = credited(lead, lead_id.map(Uid::uuid));
        out["Artists"] = json!([t.artist]);
        out["ArtistItems"] = credited(&t.artist, t.artist_uid.map(Uid::uuid));
        out["Genres"] = json!(t.genres);
        out["GenreItems"] = self.genre_items(&t.genres);
        premiere(&mut out, t.year);
        if let Some(n) = t.number {
            out["IndexNumber"] = json!(n);
        }
        if let Some(d) = t.disc {
            out["ParentIndexNumber"] = json!(d);
        }
        if let Some(l) = t.loudness {
            // Jellyfin's reference is ReplayGain's, -18 LUFS, too.
            out["NormalizationGain"] = json!(l.track.gain_db(0.0));
        }
        if self.sources {
            with_source(&mut out, source(t, false));
        }
        out
    }

    pub fn album(&self, a: &AlbumRow) -> Value {
        let id = guid(a.uid.uuid());
        let p = &self.marks.personal;
        let artists = credited(&a.artist, a.artist_uid.map(Uid::uuid));
        let mut out = json!({
            "Name": a.name, "ServerId": self.server, "Id": id, "Type": "MusicAlbum", "IsFolder": true,
            "SortName": sort_key(&reading(&a.name, []), KeyKind::Text), "DateCreated": UnixMs(a.created_ms).iso8601(),
            "ParentId": guid(LIBRARY), "ChildCount": a.song_count, "RecursiveItemCount": a.song_count,
            "RunTimeTicks": ticks(a.duration_ms), "CumulativeRunTimeTicks": ticks(a.duration_ms),
            "AlbumArtist": a.artist, "AlbumArtists": artists, "Artists": [a.artist], "ArtistItems": artists,
            "Genres": a.genres, "GenreItems": self.genre_items(&a.genres),
            "ImageTags": { "Primary": id }, "BackdropImageTags": [],
            "UserData": user_data(&id, p.albums.contains_key(&a.id), p.album_ratings.get(&a.id).copied(),
                self.marks.album_plays.get(&a.id.raw())),
        });
        premiere(&mut out, a.year);
        out
    }

    pub fn artist(&self, a: &ArtistRow) -> Value {
        let id = guid(a.uid.uuid());
        let p = &self.marks.personal;
        let sorts_as = a.sorts_as.clone().unwrap_or_else(|| sort_key(&a.name, KeyKind::Artist));
        json!({
            "Name": a.name, "ServerId": self.server, "Id": id, "Type": "MusicArtist", "IsFolder": true,
            "SortName": sorts_as, "ParentId": guid(LIBRARY),
            "ChildCount": a.album_count, "AlbumCount": a.album_count,
            "ImageTags": if a.has_image { json!({ "Primary": id }) } else { json!({}) }, "BackdropImageTags": [],
            "UserData": user_data(&id, p.artists.contains_key(&a.id), p.artist_ratings.get(&a.id).copied(), None),
        })
    }
}

pub(crate) fn genre(server: &str, g: &GenreRow) -> Value {
    let id = guid(g.uid.uuid());
    json!({
        "Name": g.name, "ServerId": server, "Id": id, "Type": "MusicGenre", "IsFolder": true,
        "SortName": sort_key(&g.name, KeyKind::Text), "ParentId": guid(LIBRARY), "ChildCount": g.albums, "AlbumCount": g.albums,
        "SongCount": g.songs, "ImageTags": {}, "BackdropImageTags": [], "UserData": user_data(&id, false, None, None),
    })
}

pub(crate) fn playlist(server: &str, p: &PlaylistRow, duration_ms: u64) -> Value {
    let id = guid(p.uid.uuid());
    let songs = p.entries.saturating_sub(p.unresolved);
    json!({
        "Name": p.name, "ServerId": server, "Id": id, "Type": "Playlist", "MediaType": "Audio", "IsFolder": true,
        "SortName": sort_key(&p.name, KeyKind::Text), "DateCreated": p.created_at.iso8601(), "ParentId": guid(LIBRARY),
        "DateLastMediaAdded": p.last_added_at.unwrap_or(p.created_at).iso8601(),
        "ChildCount": songs, "RunTimeTicks": ticks(duration_ms), "CanDelete": p.access == chorus_domain::playlist::Access::Owner,
        "ImageTags": if songs == 0 { json!({}) } else { json!({ "Primary": format!("{id}-{}", p.revision) }) }, "BackdropImageTags": [], "UserData": user_data(&id, false, None, None),
    })
}

/// The file's container by its extension, or what the service packs its streams in.
pub(crate) fn container(t: &TrackRow) -> String {
    let by_name = match &t.source {
        RowSource::File { part: true, .. } => Some("flac".to_owned()),
        RowSource::File { path, .. } => path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()),
        RowSource::Stream(provider) => Some(provider.container().to_owned()),
        RowSource::Disc => None,
    };
    by_name.unwrap_or_else(|| t.codec.as_str().to_owned())
}

fn with_source(out: &mut Value, source: Value) {
    out["MediaStreams"] = source["MediaStreams"].clone();
    out["MediaSources"] = Value::Array(vec![source]);
}

/// An album that only a streaming provider has.
pub(crate) fn found_album(server: &str, id: Uuid, a: &FoundAlbum) -> Value {
    let id = guid(id);
    let mut out = json!({
        "Name": a.title, "ServerId": server, "Id": id, "Type": "MusicAlbum", "IsFolder": true,
        "SortName": sort_key(&a.title, KeyKind::Text), "ParentId": guid(LIBRARY),
        "AlbumArtist": a.artists.first(), "AlbumArtists": [], "Artists": a.artists, "ArtistItems": [],
        "Genres": [], "GenreItems": [], "ImageTags": tags(&id, a.picture.is_some()), "BackdropImageTags": [],
        "UserData": user_data(&id, false, None, None),
    });
    premiere(&mut out, a.year);
    out
}

/// An artist that only a streaming provider has.
pub(crate) fn found_artist(server: &str, id: Uuid, a: &FoundArtist) -> Value {
    let id = guid(id);
    json!({
        "Name": a.name, "ServerId": server, "Id": id, "Type": "MusicArtist", "IsFolder": true,
        "SortName": sort_key(&a.name, KeyKind::Artist), "ParentId": guid(LIBRARY),
        "ImageTags": tags(&id, a.picture.is_some()), "BackdropImageTags": [],
        "UserData": user_data(&id, false, None, None),
    })
}

fn tags(id: &str, pictured: bool) -> Value {
    if pictured { json!({ "Primary": id }) } else { json!({}) }
}

/// A song that only a streaming provider has yet, as a search showed it. It has no album or artist to open.
pub(crate) fn found(server: &str, id: Uuid, song: &FoundSong, sources: bool) -> Value {
    let id = guid(id);
    let provider = song.stream.provider();
    let sound = Sound {
        id: id.clone(),
        title: &song.title,
        container: provider.container().to_owned(),
        codec: provider.usual_codec(),
        kbps: None,
        size: None,
        duration_ms: song.duration_ms.unwrap_or(0),
    };
    let mut out = sound.item(server, &user_data(&id, false, None, None));
    out["ParentId"] = json!(guid(LIBRARY));
    out["Artists"] = json!(song.artists);
    out["AlbumArtist"] = json!(song.artists.first());
    if let Some(album) = &song.album {
        out["Album"] = json!(album);
    }
    if song.picture.is_some() {
        out["ImageTags"] = json!({ "Primary": id });
    }
    if let Some(n) = song.number {
        out["IndexNumber"] = json!(n);
    }
    premiere(&mut out, song.year);
    if sources {
        with_source(&mut out, sound.source(false));
    }
    out
}

/// The one file of a song. Every app can play it as it is through `/Items/{id}/File`, or ask for a
/// transcode at `/Audio/{id}/…`. `lyrics`: it has some (apps ask for them only then).
pub(crate) fn source(t: &TrackRow, lyrics: bool) -> Value {
    Sound::of(t).source(lyrics)
}

/// What is said of every song, wherever it comes from.
struct Sound<'a> {
    id: String,
    title: &'a str,
    container: String,
    codec: Codec,
    kbps: Option<u32>,
    size: Option<u64>,
    duration_ms: u64,
}

impl<'a> Sound<'a> {
    fn of(t: &'a TrackRow) -> Self {
        let (codec, kbps) = t.sent_as();
        // A stream comes through this server like a file does, so it isn't "remote" to the app (which would
        // look for an address of its own); how long it is in bytes nobody knows before it is fetched, nor how long a
        // part of a file is before it is cut.
        let size = match &t.source {
            RowSource::File { size, part: false, .. } => Some(*size),
            RowSource::File { .. } | RowSource::Stream(_) | RowSource::Disc => None,
        };
        let duration_ms = t.duration_ms.unwrap_or(0);
        Self { id: guid(t.uid.uuid()), title: &t.title, container: container(t), codec, kbps, size, duration_ms }
    }

    fn item(&self, server: &str, marks: &Value) -> Value {
        json!({
            "Name": self.title, "ServerId": server, "Id": self.id, "Type": "Audio", "MediaType": "Audio", "IsFolder": false,
            "SortName": sort_key(&reading(self.title, []), KeyKind::Text), "CanDownload": true, "LocationType": "FileSystem",
            "RunTimeTicks": ticks(self.duration_ms), "Container": self.container,
            "AlbumArtists": [], "Artists": [], "ArtistItems": [], "Genres": [], "GenreItems": [],
            "ImageTags": {}, "BackdropImageTags": [], "UserData": marks,
        })
    }

    fn source(&self, lyrics: bool) -> Value {
        let bit_rate = self.kbps.map(|k| k.saturating_mul(1_000));
        let mut streams = vec![media_stream("Audio", 0)];
        streams[0]["Codec"] = json!(self.codec.as_str());
        streams[0]["DisplayTitle"] = json!(shown(self.codec, self.kbps));
        streams[0]["BitRate"] = json!(bit_rate);
        streams[0]["IsDefault"] = json!(true);
        if lyrics {
            streams.push(media_stream("Lyric", 1));
            streams[1]["Codec"] = json!("lrc");
            streams[1]["IsExternal"] = json!(true);
            streams[1]["IsTextSubtitleStream"] = json!(true);
        }
        json!({
            "Id": self.id, "Name": self.title, "Protocol": "File", "Type": "Default", "Container": self.container,
            "Size": self.size, "Bitrate": bit_rate, "RunTimeTicks": ticks(self.duration_ms), "ETag": self.id,
            "IsRemote": false, "SupportsTranscoding": true, "SupportsDirectStream": true, "SupportsDirectPlay": true,
            "IsInfiniteStream": false, "RequiresOpening": false, "RequiresClosing": false, "RequiresLooping": false,
            "SupportsProbing": true, "ReadAtNativeFramerate": false, "IgnoreDts": false, "IgnoreIndex": false,
            "GenPtsInput": false, "DefaultAudioStreamIndex": 0, "MediaStreams": streams, "MediaAttachments": [], "Formats": [],
        })
    }
}

fn media_stream(kind: &str, index: u32) -> Value {
    json!({
        "Type": kind, "Index": index, "IsInterlaced": false, "IsDefault": false, "IsForced": false, "IsExternal": false,
        "IsTextSubtitleStream": false, "SupportsExternalStream": false,
    })
}

fn shown(codec: Codec, kbps: Option<u32>) -> String {
    let name = codec.as_str().to_ascii_uppercase();
    match kbps {
        Some(k) if codec.class() == AudioClass::Lossy => format!("{name} - {k} kbps"),
        _ => name,
    }
}

/// Rows by their raw id.
pub(crate) fn by_id<T, E>(rows: Vec<T>, id: impl Fn(&T) -> Id<E>) -> HashMap<i64, T> {
    rows.into_iter().map(|r| (id(&r).raw(), r)).collect()
}
