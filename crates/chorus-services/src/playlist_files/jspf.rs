//! JSPF (XSPF as JSON), as ListenBrainz exports it: read for import, written back to the same
//! file when an imported JSPF playlist changes. Our own serde structs: fields that
//! are a string in some files and a list in others (`identifier`, `location`) take both.

use serde::{Deserialize, Serialize};

use chorus_domain::time::UnixMs;

use super::{Doc, DocEntry, mbid_from_identifier};

#[derive(Debug, Serialize, Deserialize)]
struct File {
    playlist: Playlist,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Playlist {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    identifier: Option<String>,
    /// When it was made: a day and time, or only the month.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    date: Option<String>,
    #[serde(default)]
    track: Vec<Track>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Track {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    creator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    duration: Option<u64>,
    #[serde(default, skip_serializing_if = "OneOrMany::is_empty")]
    identifier: OneOrMany,
    #[serde(default, skip_serializing_if = "OneOrMany::is_empty")]
    location: OneOrMany,
    /// Keyed by application URI; ours is [`CHORUS_EXT`].
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    extension: serde_json::Map<String, serde_json::Value>,
}

const CHORUS_EXT: &str = "https://chorus.invalid/ns/jspf";

/// `"x"` or `["x", "y"]`.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    #[default]
    None,
    One(String),
    Many(Vec<String>),
}

impl OneOrMany {
    fn is_empty(&self) -> bool {
        self.all().is_empty()
    }

    fn all(&self) -> Vec<&str> {
        match self {
            Self::None => Vec::new(),
            Self::One(s) => vec![s.as_str()],
            Self::Many(v) => v.iter().map(String::as_str).collect(),
        }
    }

    fn of(v: Option<String>) -> Self {
        v.map_or(Self::None, |s| Self::Many(vec![s]))
    }
}

/// When a song was added: our own `added_at`, or the one any application gives (MusicBrainz's
/// `jspf#track`, a Spotify export's).
fn added_at(extension: &serde_json::Map<String, serde_json::Value>) -> Option<UnixMs> {
    let said = |v: &serde_json::Value| {
        let text = v.get("added_at")?.as_str()?;
        chrono::DateTime::parse_from_rfc3339(text).ok().map(|d| UnixMs(d.timestamp_millis())).filter(|at| at.0 > 0)
    };
    extension.get(CHORUS_EXT).and_then(said).or_else(|| extension.values().find_map(said))
}

/// Render a playlist.
pub fn write(doc: &Doc) -> String {
    let track = doc
        .entries
        .iter()
        .map(|e| {
            let h = &e.hints;
            let mut ext = serde_json::Map::new();
            let remote = e.remote.as_ref().map(ToString::to_string);
            let added = e.added_at.and_then(|at| chrono::DateTime::from_timestamp_millis(at.0));
            let added = added.map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
            for (k, v) in [
                ("entry", &e.entry_uuid),
                ("recording", &e.recording_uuid),
                ("isrc", &h.isrc),
                ("remote", &remote),
                ("added_at", &added),
            ] {
                if let Some(v) = v {
                    ext.insert(k.to_owned(), v.clone().into());
                }
            }
            let mut extension = serde_json::Map::new();
            if !ext.is_empty() {
                extension.insert(CHORUS_EXT.to_owned(), ext.into());
            }
            Track {
                title: h.title.clone(),
                creator: h.artist.clone(),
                album: h.album.clone(),
                duration: h.duration_ms,
                identifier: OneOrMany::of(
                    h.recording_mbid.as_ref().map(|m| format!("https://musicbrainz.org/recording/{m}")),
                ),
                location: OneOrMany::of(h.location.clone()),
                extension,
            }
        })
        .collect();
    let date = doc.made_at.map(UnixMs::iso8601);
    let file =
        File { playlist: Playlist { title: doc.title.clone(), identifier: doc.identifier.clone(), date, track } };
    serde_json::to_string_pretty(&file).unwrap_or_default() + "\n"
}

/// Read a playlist; `None` when it isn't JSPF.
pub fn read(bytes: &[u8]) -> Option<Doc> {
    let file: File = serde_json::from_slice(bytes).ok()?;
    let entries = file
        .playlist
        .track
        .into_iter()
        .map(|t| {
            let ours = t.extension.get(CHORUS_EXT);
            let field = |k: &str| ours.and_then(|o| o.get(k)).and_then(|v| v.as_str()).map(str::to_owned);
            let mut e =
                DocEntry { entry_uuid: field("entry"), recording_uuid: field("recording"), ..DocEntry::default() };
            e.remote = field("remote").and_then(|r| r.parse().ok());
            e.added_at = added_at(&t.extension);
            e.hints.isrc = field("isrc");
            e.hints.recording_mbid = t.identifier.all().into_iter().find_map(mbid_from_identifier);
            e.hints.location = t.location.all().first().map(|s| (*s).to_owned());
            e.hints.describe(t.title, t.creator, t.album, t.duration);
            e
        })
        .collect();
    let made_at = file.playlist.date.as_deref().and_then(UnixMs::of_date);
    Some(Doc { title: file.playlist.title, identifier: file.playlist.identifier, made_at, entries })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape of a ListenBrainz export (`identifier` is a string in some files and
    /// a list in others).
    #[test]
    fn listenbrainz_exports_read_both_shapes() {
        let lb = br#"{"playlist":{"title":"Weekly Jams for owner","identifier":"https://listenbrainz.org/playlist/32eb8dad-da2e-4f70-bddf-be573556ae6c","track":[
            {"title":"Archangel","creator":"Burial","identifier":"https://musicbrainz.org/recording/3a3b1d4e-5f60-4a7b-8c9d-0e1f2a3b4c5d",
             "extension":{"https://musicbrainz.org/doc/jspf#track":{"added_by":"troi-bot","added_at":"2023-04-01T10:00:00Z"}}},
            {"title":"Raver","creator":"Burial","identifier":["https://musicbrainz.org/recording/4a3b1d4e-5f60-4a7b-8c9d-0e1f2a3b4c5d"]}
        ]}}"#;
        let doc = read(lb).unwrap();
        assert_eq!(doc.title.as_deref(), Some("Weekly Jams for owner"));
        assert_eq!(
            doc.identifier.as_deref(),
            Some("https://listenbrainz.org/playlist/32eb8dad-da2e-4f70-bddf-be573556ae6c")
        );
        let mbids: Vec<_> = doc.entries.iter().map(|e| e.hints.recording_mbid.as_deref().unwrap()).collect();
        assert_eq!(mbids, ["3a3b1d4e-5f60-4a7b-8c9d-0e1f2a3b4c5d", "4a3b1d4e-5f60-4a7b-8c9d-0e1f2a3b4c5d"]);
        let dates: Vec<_> = doc.entries.iter().map(|e| e.added_at.map(|a| a.0)).collect();
        assert_eq!(dates, [Some(1_680_343_200_000), None]);
        assert_eq!(read(&write(&doc).into_bytes()).unwrap(), doc);
        assert!(read(b"<playlist/>").is_none());
    }
}
