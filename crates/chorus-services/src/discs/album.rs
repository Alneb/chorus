//! What the disc's songs are called, and their files: named, tagged and put into the library.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chorus_domain::naming::{Facts as Named, NamePattern, Placed};
use chorus_metadata::lookup::Record;
use chorus_metadata::model::{Facts, FieldId, ReleaseField};
use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::tag::{ItemKey, Tag, TagExt, TagType};

use super::Stop;
use crate::downloads::{put, read};

/// The top folder of the copies.
const FOLDER: &str = "CDs";
const NOBODY: &str = "Unknown Artist";

/// The album a disc is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Album {
    pub(super) title: String,
    pub(super) artist: String,
    pub(super) mbid: Option<String>,
    group: Option<String>,
    date: Option<String>,
    barcode: Option<String>,
    genre: Option<String>,
    disc: u32,
    discs: u32,
    songs: BTreeMap<u32, Song>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Song {
    title: String,
    artist: String,
    mbid: Option<String>,
    isrc: Option<String>,
}

fn text(s: Option<&String>) -> Option<String> {
    s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

impl Album {
    /// `disc` of the album MusicBrainz says it is.
    pub(super) fn of(record: &Record, disc: u32, barcode: Option<String>) -> Self {
        let artist = text(record.facts.credit.as_ref()).unwrap_or_else(|| NOBODY.to_owned());
        let song = |t: &Facts| {
            let title = text(t.title.as_ref())?;
            let artist = text(t.credit.as_ref()).unwrap_or_else(|| artist.clone());
            Some((t.track_position?, Song { title, artist, mbid: t.mbid.clone(), isrc: t.isrcs.first().cloned() }))
        };
        let here = record.tracks.iter().filter(|t| t.disc.unwrap_or(1) == disc);
        Self {
            songs: here.filter_map(song).collect(),
            title: text(record.facts.title.as_ref()).unwrap_or_else(|| "Audio CD".to_owned()),
            mbid: Some(record.reference.external_id().to_owned()),
            group: record.group().map(|g| g.reference.external_id().to_owned()),
            date: record.values(FieldId::Release(ReleaseField::Date)).next().map(str::to_owned),
            barcode: text(record.facts.barcode.as_ref()).or(barcode),
            genre: record.facts.genres.iter().max_by_key(|(_, share)| *share).map(|(name, _)| name.clone()),
            disc,
            discs: record.tracks.iter().filter_map(|t| t.disc).max().unwrap_or(1),
            artist,
        }
    }

    /// One MusicBrainz doesn't know.
    pub(super) fn unknown(title: String, barcode: Option<String>) -> Self {
        Self { title, barcode, artist: NOBODY.to_owned(), disc: 1, discs: 1, ..Self::default() }
    }

    fn song(&self, track: u32) -> Song {
        let none = || Song { title: format!("Track {track}"), artist: self.artist.clone(), ..Song::default() };
        self.songs.get(&track).cloned().unwrap_or_else(none)
    }

    /// Where its song goes.
    pub(super) fn place(&self, pattern: &NamePattern, track: u32) -> Placed {
        let song = self.song(track);
        pattern.place(&Named {
            source: FOLDER,
            album_artist: &self.artist,
            artist: &song.artist,
            album: &self.title,
            title: &song.title,
            year: self.date.as_deref().and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()),
            disc: Some(self.disc),
            discs: Some(self.discs),
            track: Some(track),
            genre: self.genre.as_deref(),
            media: Some("CD"),
            codec: Some("FLAC"),
            ..Named::default()
        })
    }

    /// Write what the song is into its new file.
    pub(super) fn tag(&self, file: &Path, track: u32, tracks: u32) -> Result<(), Stop> {
        let tag = self.tags(track, tracks, read(file)?.primary_tag_type());
        tag.save_to_path(file, WriteOptions::default()).map_err(Stop::failed)
    }

    /// What the song is, under the names Picard uses. `tracks`: how many the disc has.
    pub(super) fn tags(&self, track: u32, tracks: u32, kind: TagType) -> Tag {
        let song = self.song(track);
        let mut tag = Tag::new(kind);
        let facts = [
            (ItemKey::TrackTitle, Some(song.title)),
            (ItemKey::TrackArtist, Some(song.artist)),
            (ItemKey::AlbumTitle, Some(self.title.clone())),
            (ItemKey::AlbumArtist, Some(self.artist.clone())),
            (ItemKey::RecordingDate, self.date.clone()),
            (ItemKey::TrackNumber, Some(track.to_string())),
            (ItemKey::TrackTotal, Some(tracks.to_string())),
            (ItemKey::DiscNumber, Some(self.disc.to_string())),
            (ItemKey::DiscTotal, Some(self.discs.to_string())),
            (ItemKey::Genre, self.genre.clone()),
            (ItemKey::Isrc, song.isrc),
            (ItemKey::Barcode, self.barcode.clone()),
            (ItemKey::OriginalMediaType, Some("CD".to_owned())),
            (ItemKey::MusicBrainzRecordingId, song.mbid),
            (ItemKey::MusicBrainzReleaseId, self.mbid.clone()),
            (ItemKey::MusicBrainzReleaseGroupId, self.group.clone()),
        ];
        put(&mut tag, facts);
        tag
    }
}

/// Give `new` the tags of `old`, which it replaces: somebody may have set them right.
pub(super) fn same_tags(old: &Path, new: &Path) -> Result<(), Stop> {
    match read(old)?.primary_tag() {
        Some(tag) => tag.save_to_path(new, WriteOptions::default()).map_err(Stop::failed),
        None => Ok(()),
    }
}

/// `new` beside `target`, when they are on two disks, so that it can take its name in one step.
pub(super) fn beside(new: &Path, target: &Path) -> Result<PathBuf, Stop> {
    use std::os::unix::fs::MetadataExt;
    let disk = |p: &Path| std::fs::metadata(p).map(|m| m.dev()).ok();
    if disk(new) == disk(target) {
        return Ok(new.to_owned());
    }
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let near = target.with_file_name(format!(".{name}.part"));
    std::fs::copy(new, &near).map_err(Stop::failed)?;
    Ok(near)
}

#[cfg(test)]
mod tests {
    use chorus_metadata::model::{RecordKind, RecordRef, Source};

    use super::*;

    fn song(disc: u32, n: u32, title: &str) -> Facts {
        let title = Some(title.to_owned());
        Facts { title, disc: Some(disc), track_position: Some(n), isrcs: vec!["X1".into()], ..Facts::default() }
    }

    #[test]
    fn the_second_disc_gets_the_second_discs_songs() {
        let id = "11111111-1111-4111-8111-111111111111";
        let record = Record {
            reference: RecordRef::new(Source::MusicBrainz, RecordKind::Release, id).unwrap(),
            facts: Facts { title: Some("Aerial".into()), credit: Some("Kate Bush".into()), ..Facts::default() },
            tracks: vec![song(1, 1, "King of the Mountain"), song(2, 1, "Prelude")],
            stated: Vec::new(),
            related: Vec::new(),
            payload: String::new(),
        };
        let pattern = NamePattern::parse(chorus_domain::download::DEFAULT_PATTERN).unwrap();
        let album = Album::of(&record, 2, None);
        assert_eq!(album.place(&pattern, 1).display("flac"), "CDs/Kate Bush/Aerial/2-01 Prelude.flac");
        assert_eq!(album.song(1).isrc.as_deref(), Some("X1"));
        assert_eq!(album.song(2).title, "Track 2", "MusicBrainz's list is shorter");
        let unknown = Album::unknown("Audio CD 2026-12-24".into(), None);
        let at = unknown.place(&pattern, 3).display("flac");
        assert_eq!(at, "CDs/Unknown Artist/Audio CD 2026-12-24/03 Track 3.flac");
    }
}
