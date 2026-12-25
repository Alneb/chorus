//! What sources say, before and after a decision (METADATA.md §5): [`Observation`] (one source
//! about one thing, identity unknown), [`Claim`] (one field's value as one source states it about
//! one of our entities), [`FieldId`] (every field a claim can be about, typed per entity), and
//! [`RecordRef`] (where to open a source's own record).

use chorus_domain::release::PartialDate;
use chorus_domain::time::UnixMs;
use chorus_domain::why::Confidence;
use serde::{Deserialize, Serialize};

pub use chorus_domain::identity::Evidence;
pub use chorus_domain::source::{Source, SourceKind};

chorus_domain::wire_enum! {
    /// The library entities claims are about (`claim.entity`; the same names as
    /// `user_override.entity`, so an override and the claims it beats line up).
    #[derive(PartialOrd, Ord)]
    pub enum EntityKind {
        Artist = "artist",
        ReleaseGroup = "release_group",
        Release = "release",
        Recording = "recording",
        Track = "track",
    }
}

chorus_domain::wire_enum! {
    /// What kind of record a source holds (`source_record.kind`).
    pub enum RecordKind {
        Artist = "artist",
        ReleaseGroup = "release_group",
        Release = "release",
        Recording = "recording",
        Work = "work",
        /// A catalogue track (one recording on one album; Spotify's unit).
        Track = "track",
        /// A catalogue album (Spotify's unit; MusicBrainz's is a release).
        Album = "album",
        /// One stored version of a file's tags (`file_tags`).
        FileVersion = "file_version",
        /// A stream provider's search or page row.
        StreamRow = "stream_row",
    }
}

/// A source's own record: "MusicBrainz release 1a2b…", "catalogue track <spotify id>". The id is
/// the source's stable id (never a snapshot's rowid).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RecordRef {
    pub source: Source,
    pub kind: RecordKind,
    external_id: String,
}

/// A record reference without an id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a record reference needs a non-blank id")]
pub struct BlankRecordId;

impl RecordRef {
    pub fn new(source: Source, kind: RecordKind, external_id: impl Into<String>) -> Result<Self, BlankRecordId> {
        let external_id = external_id.into();
        if external_id.trim().is_empty() { Err(BlankRecordId) } else { Ok(Self { source, kind, external_id }) }
    }

    pub fn external_id(&self) -> &str {
        &self.external_id
    }

    /// The record's public web page, for sources that have one per record.
    pub fn web_url(&self) -> Option<String> {
        let id = &self.external_id;
        let mb = |entity| format!("https://musicbrainz.org/{entity}/{id}");
        let spotify = |entity| format!("https://open.spotify.com/{entity}/{id}");
        match (self.source, self.kind) {
            (Source::MusicBrainz, RecordKind::Release) => Some(mb("release")),
            (Source::MusicBrainz, RecordKind::ReleaseGroup) => Some(mb("release-group")),
            (Source::MusicBrainz, RecordKind::Recording) => Some(mb("recording")),
            (Source::MusicBrainz, RecordKind::Artist) => Some(mb("artist")),
            (Source::MusicBrainz, RecordKind::Work) => Some(mb("work")),
            (Source::Wikidata, _) => Some(format!("https://www.wikidata.org/wiki/{id}")),
            (Source::Catalogue | Source::Spotify, RecordKind::Track | RecordKind::Recording) => Some(spotify("track")),
            (Source::Catalogue | Source::Spotify, RecordKind::Album | RecordKind::Release) => Some(spotify("album")),
            (Source::Catalogue | Source::Spotify, RecordKind::Artist) => Some(spotify("artist")),
            (Source::Discogs, RecordKind::Release) => Some(format!("https://www.discogs.com/release/{id}")),
            (Source::Discogs, RecordKind::ReleaseGroup) => Some(format!("https://www.discogs.com/master/{id}")),
            (Source::Discogs, RecordKind::Artist) => Some(format!("https://www.discogs.com/artist/{id}")),
            _ => None,
        }
    }
}

chorus_domain::wire_enum! {
    /// What a link between one of our entities and a source's record rests on
    /// (`source_link.method`), the strongest reason.
    pub enum LinkMethod {
        /// The source's id in our files' tags.
        TagId = "tag_id",
        Isrc = "isrc",
        Barcode = "barcode",
        /// The track lists agree in titles and lengths.
        Alignment = "alignment",
        /// Artist, title and length of one song.
        Text = "text",
        /// Another source's record, itself linked to the entity, names this one (MusicBrainz
        /// links an artist to its Wikidata item). It goes when that link goes.
        Record = "record",
        User = "user",
    }
}

/// What an observation is about, by our id when one is known (an observation is never identity
/// on its own: the judge decides what it is about).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subject {
    pub kind: EntityKind,
    /// Our row id, when the inflow already knows it (a scanned file's recording).
    pub id: Option<i64>,
}

/// The typed facts an observation carries. Every field optional: a listen's text has a title and
/// an artist, a MusicBrainz release has nearly everything. In memory only (observations are
/// rebuilt from stored records and tags, never stored themselves).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub title: Option<String>,
    /// The credit as printed.
    pub credit: Option<String>,
    /// The credited names, split (in order).
    pub artists: Vec<String>,
    /// The MusicBrainz ids known of those artists, in no order: a name may be written otherwise there.
    pub artist_mbids: Vec<String>,
    pub release_title: Option<String>,
    pub mbid: Option<String>,
    pub isrcs: Vec<String>,
    pub barcode: Option<String>,
    pub length: Option<crate::normal::Length>,
    pub date: Option<PartialDate>,
    /// The disc (medium) it is on.
    pub disc: Option<u32>,
    pub track_position: Option<u32>,
    pub track_count: Option<u32>,
    /// A recording's genres as the source votes them (a release's tracks carry them).
    pub genres: Vec<(String, Share)>,
}

/// How strongly a source states a value, in thousandths: 1000 for a plain statement, less for one
/// of several voted on (a genre three people chose where the top one has twelve: 250). A whole
/// number, so a claim said again compares equal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Share(u16);

impl Share {
    pub const FULL: Self = Self(1000);

    /// `part` of `whole`, at least one thousandth (it was said).
    pub fn of(part: u32, whole: u32) -> Self {
        let n = u64::from(part) * 1000 / u64::from(whole.max(1));
        Self(u16::try_from(n.clamp(1, 1000)).unwrap_or(1000))
    }

    /// As stored (`claim.confidence`).
    pub fn get(self) -> f64 {
        f64::from(self.0) / 1000.0
    }

    /// A stored confidence back (rounded to a thousandth).
    pub fn from_stored(v: f64) -> Self {
        let n = (v.clamp(0.0, 1.0) * 1000.0).round();
        // Within 0..=1000 by the clamp, so the search always ends at it.
        Self((0..=1000).find(|i| f64::from(*i) >= n).unwrap_or(1000))
    }
}

/// What one source says about one thing, at one time, before any decision (METADATA.md §5.1).
#[derive(Debug, Clone, PartialEq)]
pub struct Observation {
    pub source: Source,
    /// Where to open it: a file version, a MusicBrainz release, a stream row.
    pub record: Option<RecordRef>,
    pub subject: Subject,
    pub facts: Facts,
    pub observed_at: UnixMs,
}

/// Declares one entity's field enum: wire names equal `user_override.field` where one exists.
macro_rules! fields {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $v:ident = $w:literal),+ $(,)? }) => {
        chorus_domain::wire_enum! {
            $(#[$m])*
            pub enum $name { $($(#[$vm])* $v = $w),+ }
        }
    };
}

fields!(
    /// An artist's fields.
    ArtistField {
        /// The main name (artist pages show one: MusicBrainz's unless the owner set one).
        Name = "name",
        SortName = "sort_name",
        Kind = "kind",
        Disambiguation = "disambiguation",
        Mbid = "mbid",
        /// Every spelling (one claim per alias).
        Alias = "alias",
        /// One claim per genre, each source apart.
        Genre = "genre",
        /// A few paragraphs about them, as plain text.
        Biography = "biography",
        /// One claim per page about them (`weblink::WebLink`).
        Link = "link",
    }
);

fields!(
    /// A release group's (album's) fields.
    ReleaseGroupField {
        Title = "title",
        PrimaryType = "primary_type",
        SecondaryType = "secondary_type",
        /// When its first edition came out; holds even where our edition isn't known.
        FirstDate = "first_date",
        Mbid = "mbid",
        /// One claim per genre, each source apart.
        Genre = "genre",
        /// A few paragraphs about it, as plain text.
        Description = "description",
        /// One claim per page about it (`weblink::WebLink`).
        Link = "link",
        /// One claim per series it is in, with its number (`series::SeriesPlace`).
        Series = "series",
    }
);

fields!(
    /// A release's (edition's) fields.
    ReleaseField {
        /// The title as printed on this release.
        Title = "title",
        /// The credit as printed on this release.
        Credit = "credit",
        Date = "date",
        Country = "country",
        Status = "status",
        Barcode = "barcode",
        Label = "label",
        CatalogueNumber = "catalogue_number",
        MediumFormat = "medium_format",
        Mbid = "mbid",
    }
);

fields!(
    /// A recording's fields.
    RecordingField {
        Title = "title",
        Credit = "credit",
        /// The recording's length as a source states it (a copy's measured length is `Duration`).
        Length = "length",
        /// What we measured on the audio of a copy.
        Duration = "duration",
        Version = "version",
        Mbid = "mbid",
        /// One claim per ISRC.
        Isrc = "isrc",
        /// One claim per external id (namespace:value).
        ExternalId = "external_id",
        /// One claim per genre or tag, each source apart (owner, session 005).
        Genre = "genre",
    }
);

fields!(
    /// A track's fields (a recording as printed on one release).
    TrackField {
        Title = "title",
        Credit = "credit",
        Position = "position",
        Disc = "disc",
        /// A stream row's length, kept as evidence beside ours.
        StreamLength = "stream_length",
    }
);

/// Every field a claim can be about, typed per entity: the consensus table must cover each one
/// (an exhaustive match), so a new field can't be added without a policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "entity", content = "field", rename_all = "snake_case")]
pub enum FieldId {
    Artist(ArtistField),
    ReleaseGroup(ReleaseGroupField),
    Release(ReleaseField),
    Recording(RecordingField),
    Track(TrackField),
}

impl FieldId {
    /// Every field of every entity.
    pub fn all() -> impl Iterator<Item = Self> {
        (ArtistField::ALL.iter().map(|f| Self::Artist(*f)))
            .chain(ReleaseGroupField::ALL.iter().map(|f| Self::ReleaseGroup(*f)))
            .chain(ReleaseField::ALL.iter().map(|f| Self::Release(*f)))
            .chain(RecordingField::ALL.iter().map(|f| Self::Recording(*f)))
            .chain(TrackField::ALL.iter().map(|f| Self::Track(*f)))
    }

    pub const fn entity(self) -> EntityKind {
        match self {
            Self::Artist(_) => EntityKind::Artist,
            Self::ReleaseGroup(_) => EntityKind::ReleaseGroup,
            Self::Release(_) => EntityKind::Release,
            Self::Recording(_) => EntityKind::Recording,
            Self::Track(_) => EntityKind::Track,
        }
    }

    /// The stored field name (`claim.field`), unique within its entity.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Artist(f) => f.as_str(),
            Self::ReleaseGroup(f) => f.as_str(),
            Self::Release(f) => f.as_str(),
            Self::Recording(f) => f.as_str(),
            Self::Track(f) => f.as_str(),
        }
    }

    /// The field with these stored names, if any.
    pub fn parse(entity: EntityKind, name: &str) -> Option<Self> {
        match entity {
            EntityKind::Artist => ArtistField::parse(name).map(Self::Artist),
            EntityKind::ReleaseGroup => ReleaseGroupField::parse(name).map(Self::ReleaseGroup),
            EntityKind::Release => ReleaseField::parse(name).map(Self::Release),
            EntityKind::Recording => RecordingField::parse(name).map(Self::Recording),
            EntityKind::Track => TrackField::parse(name).map(Self::Track),
        }
    }
}

/// One field's value as one source states it, about one of our entities (METADATA.md §5.3).
/// Values are stored as text in a canonical form per field (a date as `YYYY[-MM[-DD]]`, a length
/// in milliseconds, an ISRC upper-case), so two sources' claims compare as strings once the
/// adapter has normalised them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Claim {
    pub entity: EntityKind,
    pub entity_id: i64,
    pub field: FieldId,
    pub value: String,
    pub source: Source,
    pub record: Option<RecordRef>,
    pub confidence: Confidence,
    pub observed_at: UnixMs,
    /// Set when the same source later said something else (kept: "MusicBrainz said X until June").
    pub superseded_at: Option<UnixMs>,
}

impl Claim {
    /// Whether the source still says this.
    pub const fn is_current(&self) -> bool {
        self.superseded_at.is_none()
    }
}
