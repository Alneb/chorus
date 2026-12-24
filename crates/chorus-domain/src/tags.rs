//! The tags chorus can write into a file, and where each one lives in each tag format
//! (docs/design/TAGS-AND-RENAMER.md §The mapping). Picard's names throughout, so other programs
//! read them back. One exhaustive table: a field can't be added without saying where it goes.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::catalog::CreditRole;
use crate::id::Isrc;
use crate::release::PartialDate;

/// The tag formats chorus writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TagFormat {
    /// `ID3v2`, always written as 2.4 (MP3, WAV, AIFF).
    Id3,
    /// Vorbis comments (FLAC, Ogg Vorbis, Opus).
    Vorbis,
    /// iTunes atoms (MP4, M4A).
    Mp4,
    /// `APEv2` items (Monkey's Audio, WavPack, Musepack).
    Ape,
}

crate::wire_enum! {
    /// One field of a file's tags.
    pub enum TagField {
        Title = "title",
        TitleSort = "title_sort",
        /// The credit as printed.
        Artist = "artist",
        /// The credited names, one value each.
        Artists = "artists",
        ArtistSort = "artist_sort",
        Album = "album",
        AlbumSort = "album_sort",
        AlbumArtist = "album_artist",
        AlbumArtistSort = "album_artist_sort",
        TrackNumber = "track_number",
        TrackTotal = "track_total",
        DiscNumber = "disc_number",
        DiscTotal = "disc_total",
        DiscSubtitle = "disc_subtitle",
        Date = "date",
        OriginalDate = "original_date",
        OriginalYear = "original_year",
        ReleaseType = "release_type",
        ReleaseStatus = "release_status",
        ReleaseCountry = "release_country",
        Media = "media",
        Label = "label",
        CatalogNumber = "catalog_number",
        Barcode = "barcode",
        Isrc = "isrc",
        Script = "script",
        Language = "language",
        Composer = "composer",
        Lyricist = "lyricist",
        Conductor = "conductor",
        Remixer = "remixer",
        Producer = "producer",
        Arranger = "arranger",
        Engineer = "engineer",
        Mixer = "mixer",
        DjMixer = "dj_mixer",
        Grouping = "grouping",
        Genre = "genre",
        Mood = "mood",
        Bpm = "bpm",
        Key = "key",
        Compilation = "compilation",
        Comment = "comment",
        Copyright = "copyright",
        EncodedBy = "encoded_by",
        /// What a player turns this song by, to `ReplayGain` 2's reference ("-6.53 dB").
        TrackGain = "track_gain",
        /// Its highest sample, 1 at full scale.
        TrackPeak = "track_peak",
        AlbumGain = "album_gain",
        AlbumPeak = "album_peak",
        RecordingMbid = "recording_mbid",
        TrackMbid = "track_mbid",
        ReleaseMbid = "release_mbid",
        ReleaseGroupMbid = "release_group_mbid",
        ArtistMbids = "artist_mbids",
        AlbumArtistMbids = "album_artist_mbids",
        WorkMbids = "work_mbids",
        /// chorus's own id of the song, so a file moved outside chorus is followed by it.
        ChorusRecording = "chorus_recording",
        /// The pictures in the file, by hash. Only a file without one is given its album's cover; it can't be typed.
        Cover = "cover",
    }
}

/// What a field's values look like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagKind {
    Text,
    /// Several values.
    Texts,
    Number,
    Date,
    Year,
    Uuid,
    Uuids,
    Isrcs,
    Flag,
    /// A picture, named by the blake3 hash of its bytes.
    Picture,
}

/// The two counted places a track has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Track,
    Disc,
}

/// A number, or of how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Number,
    Total,
}

/// Where a field lives in one format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeKey {
    /// An `ID3v2` text frame.
    Frame(&'static str),
    /// An `ID3v2` `TXXX` frame with this description.
    UserText(&'static str),
    /// An `ID3v2` `UFID` frame with this owner.
    FileId(&'static str),
    /// The people named for this in the `ID3v2` `TIPL` frame, a list of who did what.
    Involved(&'static str),
    /// The `ID3v2` `COMM` frame without a description.
    CommentFrame,
    /// A Vorbis comment.
    Vorbis(&'static str),
    /// An MP4 atom's four-character code.
    Atom([u8; 4]),
    /// An MP4 `----` item: its mean and name.
    Freeform(&'static str, &'static str),
    /// An `APEv2` item, and another name that some programs give it.
    Ape(&'static str, Option<&'static str>),
    /// A number and its total kept as one value in some formats (`TRCK` "3/12", `trkn`).
    Position(Place, Part),
}

/// The mean of the freeform atoms every tagger uses.
const ITUNES: &str = "com.apple.iTunes";
/// Who issues MusicBrainz's `UFID`.
const MB_OWNER: &str = "http://musicbrainz.org";

struct Spec(TagKind, NativeKey, &'static str, NativeKey);

/// A loudness, by the names every player reads.
const fn level(name: &'static str, mp4: &'static str) -> Spec {
    Spec(TagKind::Text, NativeKey::UserText(name), name, NativeKey::Freeform(ITUNES, mp4))
}

impl TagField {
    /// (values, ID3, Vorbis comment, MP4). A position has no Vorbis name here: see [`Place`].
    const fn spec(self) -> Spec {
        use NativeKey::{Atom, CommentFrame, Frame, Freeform, Involved, Position, UserText};
        use TagKind::{Date, Flag, Isrcs, Number, Text, Texts, Year};
        const fn free(name: &'static str) -> NativeKey {
            Freeform(ITUNES, name)
        }
        const fn at(place: Place, part: Part) -> Spec {
            Spec(Number, Position(place, part), "", Position(place, part))
        }
        match self {
            Self::Title => Spec(Text, Frame("TIT2"), "TITLE", Atom(*b"\xa9nam")),
            Self::TitleSort => Spec(Text, Frame("TSOT"), "TITLESORT", Atom(*b"sonm")),
            Self::Artist => Spec(Text, Frame("TPE1"), "ARTIST", Atom(*b"\xa9ART")),
            Self::Artists => Spec(Texts, UserText("ARTISTS"), "ARTISTS", free("ARTISTS")),
            Self::ArtistSort => Spec(Text, Frame("TSOP"), "ARTISTSORT", Atom(*b"soar")),
            Self::Album => Spec(Text, Frame("TALB"), "ALBUM", Atom(*b"\xa9alb")),
            Self::AlbumSort => Spec(Text, Frame("TSOA"), "ALBUMSORT", Atom(*b"soal")),
            Self::AlbumArtist => Spec(Text, Frame("TPE2"), "ALBUMARTIST", Atom(*b"aART")),
            Self::AlbumArtistSort => Spec(Text, Frame("TSO2"), "ALBUMARTISTSORT", Atom(*b"soaa")),
            Self::TrackNumber => at(Place::Track, Part::Number),
            Self::TrackTotal => at(Place::Track, Part::Total),
            Self::DiscNumber => at(Place::Disc, Part::Number),
            Self::DiscTotal => at(Place::Disc, Part::Total),
            Self::DiscSubtitle => Spec(Text, Frame("TSST"), "DISCSUBTITLE", free("DISCSUBTITLE")),
            Self::Date => Spec(Date, Frame("TDRC"), "DATE", Atom(*b"\xa9day")),
            Self::OriginalDate => Spec(Date, Frame("TDOR"), "ORIGINALDATE", free("ORIGINALDATE")),
            Self::OriginalYear => Spec(Year, UserText("originalyear"), "ORIGINALYEAR", free("ORIGINALYEAR")),
            Self::ReleaseType => {
                Spec(Texts, UserText("MusicBrainz Album Type"), "RELEASETYPE", free("MusicBrainz Album Type"))
            }
            Self::ReleaseStatus => {
                Spec(Text, UserText("MusicBrainz Album Status"), "RELEASESTATUS", free("MusicBrainz Album Status"))
            }
            Self::ReleaseCountry => Spec(
                Text,
                UserText("MusicBrainz Album Release Country"),
                "RELEASECOUNTRY",
                free("MusicBrainz Album Release Country"),
            ),
            Self::Media => Spec(Text, Frame("TMED"), "MEDIA", free("MEDIA")),
            Self::Label => Spec(Texts, Frame("TPUB"), "LABEL", free("LABEL")),
            Self::CatalogNumber => Spec(Texts, UserText("CATALOGNUMBER"), "CATALOGNUMBER", free("CATALOGNUMBER")),
            Self::Barcode => Spec(Text, UserText("BARCODE"), "BARCODE", free("BARCODE")),
            Self::Isrc => Spec(Isrcs, Frame("TSRC"), "ISRC", free("ISRC")),
            Self::Script => Spec(Text, UserText("SCRIPT"), "SCRIPT", free("SCRIPT")),
            Self::Language => Spec(Text, Frame("TLAN"), "LANGUAGE", free("LANGUAGE")),
            Self::Composer => Spec(Texts, Frame("TCOM"), "COMPOSER", Atom(*b"\xa9wrt")),
            Self::Lyricist => Spec(Texts, Frame("TEXT"), "LYRICIST", free("LYRICIST")),
            Self::Conductor => Spec(Texts, Frame("TPE3"), "CONDUCTOR", free("CONDUCTOR")),
            Self::Remixer => Spec(Texts, Frame("TPE4"), "REMIXER", free("REMIXER")),
            Self::Producer => Spec(Texts, Involved("producer"), "PRODUCER", free("PRODUCER")),
            Self::Arranger => Spec(Texts, Involved("arranger"), "ARRANGER", free("ARRANGER")),
            Self::Engineer => Spec(Texts, Involved("engineer"), "ENGINEER", free("ENGINEER")),
            Self::Mixer => Spec(Texts, Involved("mix"), "MIXER", free("MIXER")),
            Self::DjMixer => Spec(Texts, Involved("DJ-mix"), "DJMIXER", free("DJMIXER")),
            Self::Grouping => Spec(Text, Frame("TIT1"), "GROUPING", Atom(*b"\xa9grp")),
            Self::Genre => Spec(Texts, Frame("TCON"), "GENRE", Atom(*b"\xa9gen")),
            Self::Mood => Spec(Text, Frame("TMOO"), "MOOD", free("MOOD")),
            Self::Bpm => Spec(Number, Frame("TBPM"), "BPM", Atom(*b"tmpo")),
            Self::Key => Spec(Text, Frame("TKEY"), "KEY", free("initialkey")),
            Self::Compilation => Spec(Flag, Frame("TCMP"), "COMPILATION", Atom(*b"cpil")),
            Self::Comment => Spec(Text, CommentFrame, "COMMENT", Atom(*b"\xa9cmt")),
            Self::Copyright => Spec(Text, Frame("TCOP"), "COPYRIGHT", Atom(*b"cprt")),
            Self::EncodedBy => Spec(Text, Frame("TENC"), "ENCODEDBY", Atom(*b"\xa9too")),
            Self::TrackGain => level("REPLAYGAIN_TRACK_GAIN", "replaygain_track_gain"),
            Self::TrackPeak => level("REPLAYGAIN_TRACK_PEAK", "replaygain_track_peak"),
            Self::AlbumGain => level("REPLAYGAIN_ALBUM_GAIN", "replaygain_album_gain"),
            Self::AlbumPeak => level("REPLAYGAIN_ALBUM_PEAK", "replaygain_album_peak"),
            Self::Cover => Spec(TagKind::Picture, Frame("APIC"), "METADATA_BLOCK_PICTURE", Atom(*b"covr")),
            Self::RecordingMbid
            | Self::TrackMbid
            | Self::ReleaseMbid
            | Self::ReleaseGroupMbid
            | Self::ArtistMbids
            | Self::AlbumArtistMbids
            | Self::WorkMbids
            | Self::ChorusRecording => self.id_spec(),
        }
    }

    /// [`Self::spec`] of the fields that hold an id.
    const fn id_spec(self) -> Spec {
        use NativeKey::{FileId, Freeform, UserText};
        use TagKind::{Uuid, Uuids};
        const fn free(name: &'static str) -> NativeKey {
            Freeform(ITUNES, name)
        }
        match self {
            Self::RecordingMbid => Spec(Uuid, FileId(MB_OWNER), "MUSICBRAINZ_TRACKID", free("MusicBrainz Track Id")),
            Self::TrackMbid => Spec(
                Uuid,
                UserText("MusicBrainz Release Track Id"),
                "MUSICBRAINZ_RELEASETRACKID",
                free("MusicBrainz Release Track Id"),
            ),
            Self::ReleaseMbid => {
                Spec(Uuid, UserText("MusicBrainz Album Id"), "MUSICBRAINZ_ALBUMID", free("MusicBrainz Album Id"))
            }
            Self::ReleaseGroupMbid => Spec(
                Uuid,
                UserText("MusicBrainz Release Group Id"),
                "MUSICBRAINZ_RELEASEGROUPID",
                free("MusicBrainz Release Group Id"),
            ),
            Self::ArtistMbids => {
                Spec(Uuids, UserText("MusicBrainz Artist Id"), "MUSICBRAINZ_ARTISTID", free("MusicBrainz Artist Id"))
            }
            Self::AlbumArtistMbids => Spec(
                Uuids,
                UserText("MusicBrainz Album Artist Id"),
                "MUSICBRAINZ_ALBUMARTISTID",
                free("MusicBrainz Album Artist Id"),
            ),
            Self::WorkMbids => {
                Spec(Uuids, UserText("MusicBrainz Work Id"), "MUSICBRAINZ_WORKID", free("MusicBrainz Work Id"))
            }
            _ => Spec(
                Uuid,
                UserText("CHORUS_RECORDING_ID"),
                "CHORUS_RECORDING_ID",
                Freeform("org.chorus", "recording_id"),
            ),
        }
    }

    pub const fn kind(self) -> TagKind {
        self.spec().0
    }

    /// What the people a field names did, for a field that names people besides the artists.
    pub const fn role(self) -> Option<CreditRole> {
        Some(match self {
            Self::Composer => CreditRole::Composer,
            Self::Lyricist => CreditRole::Lyricist,
            Self::Conductor => CreditRole::Conductor,
            Self::Remixer => CreditRole::Remixer,
            Self::Producer => CreditRole::Producer,
            Self::Arranger => CreditRole::Arranger,
            Self::Engineer => CreditRole::Engineer,
            Self::Mixer => CreditRole::Mixer,
            Self::DjMixer => CreditRole::DjMixer,
            _ => return None,
        })
    }

    /// The `APEv2` item: the name the scanner reads and most programs write. Capitals don't count in it, so most
    /// fields have the Vorbis one.
    const fn ape(self, vorbis: &'static str) -> NativeKey {
        let (name, other) = match self {
            Self::Title => ("Title", None),
            Self::Artist => ("Artist", None),
            Self::Album => ("Album", None),
            Self::AlbumArtist => ("Album Artist", Some("ALBUMARTIST")),
            // A whole date too, whatever it is called.
            Self::Date => ("Year", Some("DATE")),
            Self::ReleaseType => ("MUSICBRAINZ_ALBUMTYPE", Some("RELEASETYPE")),
            Self::ReleaseStatus => ("MUSICBRAINZ_ALBUMSTATUS", Some("RELEASESTATUS")),
            Self::Composer => ("Composer", None),
            Self::Remixer => ("MixArtist", None),
            Self::Genre => ("Genre", None),
            Self::Comment => ("Comment", None),
            Self::Cover => ("Cover Art (Front)", None),
            _ => (vorbis, None),
        };
        NativeKey::Ape(name, other)
    }

    /// Where the field lives in `format`.
    pub const fn native(self, format: TagFormat) -> NativeKey {
        let Spec(_, id3, vorbis, mp4) = self.spec();
        match format {
            TagFormat::Id3 => id3,
            TagFormat::Mp4 => mp4,
            // A position is the same question in every format.
            TagFormat::Vorbis => match id3 {
                NativeKey::Position(..) => id3,
                _ => NativeKey::Vorbis(vorbis),
            },
            TagFormat::Ape => match id3 {
                NativeKey::Position(..) => id3,
                _ => self.ape(vorbis),
            },
        }
    }

    /// Values a person or the library gives, as they are written: trimmed, blanks left out (no
    /// value removes the field).
    ///
    /// # Errors
    /// A value that isn't of the field's kind, or several for a field that holds one.
    pub fn check(self, values: &[String]) -> Result<Vec<String>, BadTag> {
        let values: Vec<String> = values.iter().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()).collect();
        let bad = |why| BadTag { field: self, why };
        // A NUL separates values in ID3: one inside a value would make two.
        if values.iter().any(|v| v.contains('\0')) {
            return Err(bad("a value can't hold a NUL character"));
        }
        let many = matches!(self.kind(), TagKind::Texts | TagKind::Uuids | TagKind::Isrcs);
        if values.len() > 1 && !many {
            return Err(bad("holds one value"));
        }
        let every = |ok: fn(&str) -> bool| values.iter().all(|v| ok(v));
        let (ok, why) = match self.kind() {
            TagKind::Text | TagKind::Texts => (true, ""),
            TagKind::Number => (every(|v| v.parse::<u16>().is_ok()), "takes a number"),
            TagKind::Date => (
                every(|v| PartialDate::parse(v).is_some_and(|d| d.to_string() == v)),
                "takes YYYY, YYYY-MM or YYYY-MM-DD",
            ),
            TagKind::Year => (every(|v| v.len() == 4 && v.parse::<u16>().is_ok()), "takes a year"),
            TagKind::Uuid | TagKind::Uuids => (every(|v| uuid::Uuid::parse_str(v).is_ok()), "takes a uuid"),
            TagKind::Isrcs => (every(|v| Isrc::parse(v).is_ok()), "takes an ISRC"),
            TagKind::Flag => (every(|v| v == "1"), "takes 1, or nothing"),
            TagKind::Picture => {
                (every(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())), "takes a picture's hash")
            }
        };
        if ok { Ok(values) } else { Err(bad(why)) }
    }
}

/// A value typed for a field, to be written into many files at once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TagSet {
    pub field: TagField,
    /// Empty: the field goes.
    pub values: Vec<String>,
}

/// One field of one file: what it holds, and what it will.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TagChange {
    pub field: TagField,
    /// Empty: the field isn't there.
    pub before: Vec<String>,
    /// Empty: the field goes.
    pub after: Vec<String>,
}

/// A value a field can't take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{field} {why}")]
pub struct BadTag {
    pub field: TagField,
    pub why: &'static str,
}

impl Place {
    /// The Vorbis names: the number, the total, and the other spelling of the total.
    pub const fn vorbis(self) -> [&'static str; 3] {
        match self {
            Self::Track => ["TRACKNUMBER", "TRACKTOTAL", "TOTALTRACKS"],
            Self::Disc => ["DISCNUMBER", "DISCTOTAL", "TOTALDISCS"],
        }
    }

    pub const fn frame(self) -> &'static str {
        match self {
            Self::Track => "TRCK",
            Self::Disc => "TPOS",
        }
    }

    pub const fn atom(self) -> [u8; 4] {
        match self {
            Self::Track => *b"trkn",
            Self::Disc => *b"disk",
        }
    }

    pub const fn ape(self) -> &'static str {
        match self {
            Self::Track => "Track",
            Self::Disc => "Disc",
        }
    }

    /// Whether an item of the raw tags holds this place.
    fn is(self, format: TagFormat, key: &str) -> bool {
        match format {
            TagFormat::Id3 => key == self.frame(),
            TagFormat::Vorbis => self.vorbis().iter().any(|n| key.eq_ignore_ascii_case(n)),
            TagFormat::Mp4 => is_code(key, self.atom()),
            TagFormat::Ape => key.eq_ignore_ascii_case(self.ape()),
        }
    }
}

/// Whether `key` spells an MP4 atom's code, byte for character.
fn is_code(key: &str, code: [u8; 4]) -> bool {
    key.chars().eq(code.iter().map(|&b| char::from(b)))
}

impl NativeKey {
    /// Whether an item of the raw tags (`file_tags`: its key and description) is this one.
    pub fn is(self, format: TagFormat, key: &str, desc: Option<&str>) -> bool {
        let said_of = |frame: &str, d: &str| key == frame && desc.is_some_and(|x| x.eq_ignore_ascii_case(d));
        match self {
            Self::Frame(id) => key == id,
            Self::UserText(d) => said_of("TXXX", d),
            Self::FileId(owner) => key == "UFID" && desc == Some(owner),
            Self::Involved(did) => said_of("TIPL", did),
            Self::CommentFrame => key == "COMM" && desc.is_none(),
            Self::Vorbis(name) => key.eq_ignore_ascii_case(name),
            Self::Ape(name, other) => {
                key.eq_ignore_ascii_case(name) || other.is_some_and(|o| key.eq_ignore_ascii_case(o))
            }
            Self::Atom(c) => is_code(key, c),
            Self::Freeform(mean, name) => key
                .strip_prefix("----:")
                .and_then(|k| k.strip_prefix(mean))
                .and_then(|k| k.strip_prefix(':'))
                .is_some_and(|n| n.eq_ignore_ascii_case(name)),
            Self::Position(place, _) => place.is(format, key),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(field: TagField, values: &[&str]) -> Result<Vec<String>, BadTag> {
        field.check(&values.iter().map(|v| (*v).to_owned()).collect::<Vec<_>>())
    }

    /// Two fields in one place would overwrite each other.
    #[test]
    fn no_two_fields_share_a_place() {
        for format in [TagFormat::Id3, TagFormat::Vorbis, TagFormat::Mp4, TagFormat::Ape] {
            for (i, a) in TagField::ALL.iter().enumerate() {
                for b in &TagField::ALL[i + 1..] {
                    assert_ne!(a.native(format), b.native(format), "{a} and {b} in {format:?}");
                }
            }
        }
    }

    #[test]
    fn values_are_checked_by_kind() {
        assert_eq!(check(TagField::Title, &[" Archangel "]).unwrap(), ["Archangel"]);
        assert_eq!(check(TagField::Title, &["", " "]).unwrap(), Vec::<String>::new(), "nothing: the field goes");
        assert!(check(TagField::Title, &["a", "b"]).is_err());
        assert_eq!(check(TagField::Artists, &["a", "b"]).unwrap().len(), 2);
        assert!(check(TagField::Artists, &["a\0b"]).is_err());
        for (field, good, bad) in [
            (TagField::TrackNumber, "3", "3/12"),
            (TagField::Date, "2007-11-05", "5/11/2007"),
            (TagField::Date, "2007", "2007-13"),
            (TagField::OriginalYear, "2007", "07"),
            (TagField::Compilation, "1", "yes"),
            (TagField::ReleaseMbid, "5b11f4ce-a62d-471e-81fc-a69a8278c7da", "5b11"),
        ] {
            assert!(check(field, &[good]).is_ok(), "{field} {good}");
            assert!(check(field, &[bad]).is_err(), "{field} {bad}");
        }
    }

    #[test]
    fn raw_items_are_recognised() {
        let of = |f: TagField, format, key: &str, desc| f.native(format).is(format, key, desc);
        assert!(of(TagField::Title, TagFormat::Mp4, "©nam", None));
        assert!(of(TagField::Artist, TagFormat::Vorbis, "artist", None), "any spelling");
        assert!(of(TagField::Barcode, TagFormat::Id3, "TXXX", Some("barcode")));
        assert!(!of(TagField::Barcode, TagFormat::Id3, "TXXX", Some("spotifyid")));
        assert!(of(TagField::TrackTotal, TagFormat::Vorbis, "TOTALTRACKS", None));
        assert!(of(TagField::Media, TagFormat::Mp4, "----:com.apple.iTunes:MEDIA", None));
        assert!(!of(TagField::Comment, TagFormat::Id3, "COMM", Some("iTunNORM")));
        assert!(of(TagField::Mixer, TagFormat::Id3, "TIPL", Some("mix")));
        assert!(!of(TagField::Mixer, TagFormat::Id3, "TIPL", Some("DJ-mix")));
        assert!(of(TagField::Date, TagFormat::Ape, "YEAR", None) && of(TagField::Date, TagFormat::Ape, "date", None));
        assert!(of(TagField::DiscTotal, TagFormat::Ape, "disc", None));
        assert!(!of(TagField::Artist, TagFormat::Ape, "Album Artist", None));
    }
}
