//! Where a piece of metadata came from: one enum for every source (METADATA.md §5.2, G-300).
//!
//! Before it, eight narrow vocabularies said the same thing in different words (`AliasSource`,
//! `FactSource`, `LyricsSource`, `StreamProvider`, `Provider`, and SQL CHECK lists), and the
//! generic `provider` value could not say *which* provider. [`Source`] names every source; each
//! narrow enum maps onto it with an exhaustive `From` (so a new narrow value must be placed) and
//! back with `TryFrom` (a column that allows a subset keeps its CHECK). [`Source::kind`] groups
//! the sources for the consensus rules (METADATA.md §5.4), with a reliability prior per group
//! until MD6/MD7 learn per-source priors from the owner's choices.
//!
//! It lives here, not in `chorus-metadata`, because it is a stored and wire value: the store's
//! CHECK lists, `chorus-wire` and the clients' mirror need it, and they must not depend on the
//! brain's logic.

use crate::asset::StreamProvider;
use crate::catalog::FactSource;
use crate::credit::AliasSource;
use crate::lyrics::LyricsSource;
use crate::provider::Provider;
use crate::stream::ProviderId;

crate::wire_enum! {
    /// One source of metadata. Stored names are the CHECK values of `claim.source` and
    /// `source_record.source`.
    #[derive(PartialOrd, Ord)]
    pub enum Source {
        /// A person (the owner's correction, a review decision): always wins.
        User = "user",
        /// The file's tags.
        FileTag = "file_tag",
        /// Inferred from the file's folder and name.
        FilePath = "file_path",
        /// A file next to the audio: a folder image, a `.lrc`.
        Sidecar = "sidecar",
        /// Measured from the audio itself (duration, fingerprint).
        Audio = "audio",
        /// A disc in a drive (its table of contents, CD-Text).
        Cd = "cd",
        MusicBrainz = "musicbrainz",
        Discogs = "discogs",
        Wikidata = "wikidata",
        /// The prepared Spotify dataset (CATALOGUE.md), read from the local file.
        Catalogue = "catalogue",
        /// A Spotify id from an account-data export or a pasted link (no API; the dataset is
        /// [`Source::Catalogue`]).
        Spotify = "spotify",
        Deezer = "deezer",
        ITunes = "itunes",
        /// Bandcamp album pages as metadata (labels, credits, tags).
        Bandcamp = "bandcamp",
        AcoustId = "acoustid",
        SongRec = "songrec",
        ListenBrainz = "listenbrainz",
        LastFm = "lastfm",
        /// A submitted listen's text (ours or imported).
        Scrobble = "scrobble",
        YouTubeMusic = "ytmusic",
        YouTube = "youtube",
        SoundCloud = "soundcloud",
        /// Bandcamp as a stream (evidence only, unlike [`Source::Bandcamp`]).
        BandcampStream = "bandcamp_stream",
        Mixcloud = "mixcloud",
        Soulseek = "soulseek",
        /// Another chorus server (a friend's song).
        ChorusPeer = "chorus_peer",
        Lrclib = "lrclib",
        Musixmatch = "musixmatch",
        Genius = "genius",
        Netease = "netease",
        Qq = "qq",
        CoverArtArchive = "coverart_archive",
        Fanart = "fanart",
        /// An outside service a stored row did not name (the old generic `provider` value).
        /// Never written for new data: every new source gets its own variant.
        Unnamed = "provider",
        /// A rule's guess (a name from a folder, an album artist from the track artists).
        Inferred = "inferred",
        /// A rule's decision (an automatic link or merge).
        Auto = "auto",
    }
}

crate::wire_enum! {
    /// The groups of [`Source`] the consensus rules reason about (METADATA.md §5.2 table).
    pub enum SourceKind {
        Person = "person",
        File = "file",
        /// Curated, community-edited databases (MusicBrainz, Discogs, Wikidata).
        Curated = "curated",
        /// Commercial catalogues: medium trust, good coverage.
        Commercial = "commercial",
        /// Audio identification: evidence for identity, few fields.
        AudioId = "audio_id",
        /// Listening services: low for facts, good for spellings.
        Listening = "listening",
        /// Streams: evidence only (versions, lengths, availability).
        Stream = "stream",
        /// Lyrics and art providers: their own field only.
        LyricsArt = "lyrics_art",
        /// An unnamed outside service (legacy rows).
        Unnamed = "unnamed",
        /// Chorus's own rules.
        Chorus = "chorus",
    }
}

impl Source {
    /// The group this source belongs to.
    pub const fn kind(self) -> SourceKind {
        match self {
            Self::User => SourceKind::Person,
            Self::FileTag | Self::FilePath | Self::Sidecar | Self::Audio | Self::Cd => SourceKind::File,
            Self::MusicBrainz | Self::Discogs | Self::Wikidata => SourceKind::Curated,
            Self::Catalogue | Self::Spotify | Self::Deezer | Self::ITunes | Self::Bandcamp => SourceKind::Commercial,
            Self::AcoustId | Self::SongRec => SourceKind::AudioId,
            Self::ListenBrainz | Self::LastFm | Self::Scrobble => SourceKind::Listening,
            Self::YouTubeMusic
            | Self::YouTube
            | Self::SoundCloud
            | Self::BandcampStream
            | Self::Mixcloud
            | Self::Soulseek
            | Self::ChorusPeer => SourceKind::Stream,
            Self::Lrclib
            | Self::Musixmatch
            | Self::Genius
            | Self::Netease
            | Self::Qq
            | Self::CoverArtArchive
            | Self::Fanart => SourceKind::LyricsArt,
            Self::Unnamed => SourceKind::Unnamed,
            Self::Inferred | Self::Auto => SourceKind::Chorus,
        }
    }

    /// The default reliability prior (0..=1) of this source: its group's, until MD6/MD7 learn
    /// per-source priors from the owner's choices.
    pub const fn prior(self) -> f64 {
        self.kind().prior()
    }
}

impl SourceKind {
    /// The group's reliability prior (0..=1). Only the order matters to the consensus today.
    pub const fn prior(self) -> f64 {
        match self {
            Self::Person => 1.0,
            Self::File => 0.9,
            Self::Curated => 0.85,
            Self::Commercial => 0.6,
            Self::AudioId | Self::LyricsArt => 0.5,
            Self::Listening => 0.3,
            Self::Unnamed => 0.25,
            Self::Stream => 0.2,
            Self::Chorus => 0.1,
        }
    }
}

/// A [`Source`] a narrow column can't hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the source {0} has no value in this narrower vocabulary")]
pub struct NotInVocabulary(pub Source);

/// `From<Narrow> for Source` and the strict `TryFrom<Source> for Narrow`, from one pairing list,
/// so the two directions can't disagree. The `From` match is exhaustive over the narrow enum.
macro_rules! narrow {
    ($narrow:ty { $($n:ident => $s:ident),+ $(,)? }) => {
        impl From<$narrow> for Source {
            fn from(n: $narrow) -> Self {
                match n {
                    $( <$narrow>::$n => Source::$s ),+
                }
            }
        }

        impl TryFrom<Source> for $narrow {
            type Error = NotInVocabulary;
            fn try_from(s: Source) -> Result<Self, NotInVocabulary> {
                match s {
                    $( Source::$s => Ok(<$narrow>::$n), )+
                    other => Err(NotInVocabulary(other)),
                }
            }
        }
    };
}

narrow!(AliasSource {
    User => User,
    MusicBrainz => MusicBrainz,
    FileTag => FileTag,
    Provider => Unnamed,
    Scrobble => Scrobble,
    Inferred => Inferred,
});

narrow!(FactSource { User => User, MusicBrainz => MusicBrainz, FileTag => FileTag, Provider => Unnamed });

narrow!(LyricsSource {
    File => Sidecar,
    Embedded => FileTag,
    Lrclib => Lrclib,
    Musixmatch => Musixmatch,
    Bandcamp => Bandcamp,
    Genius => Genius,
    Netease => Netease,
    Qq => Qq,
    User => User,
});

narrow!(StreamProvider {
    YouTubeMusic => YouTubeMusic,
    YouTube => YouTube,
    Bandcamp => BandcampStream,
    SoundCloud => SoundCloud,
    Mixcloud => Mixcloud,
    Chorus => ChorusPeer,
    Cd => Cd,
});

narrow!(ProviderId {
    YtMusic => YouTubeMusic,
    YouTube => YouTube,
    SoundCloud => SoundCloud,
    Bandcamp => BandcampStream,
});

narrow!(Provider {
    MusicBrainz => MusicBrainz,
    ListenBrainz => ListenBrainz,
    LastFm => LastFm,
    Discogs => Discogs,
    Deezer => Deezer,
    Spotify => Spotify,
    YouTubeMusic => YouTubeMusic,
    Bandcamp => Bandcamp,
    SoundCloud => SoundCloud,
    Soulseek => Soulseek,
    ITunes => ITunes,
});

#[cfg(test)]
mod tests {
    use super::*;

    /// Every narrow value maps to a source and back to itself (the pairing is a bijection on
    /// the narrow side), and a source outside the vocabulary is refused, not squeezed in.
    fn round_trips<N>(all: &[N])
    where
        N: Copy + PartialEq + std::fmt::Debug + Into<Source> + TryFrom<Source, Error = NotInVocabulary>,
    {
        for n in all {
            let s: Source = (*n).into();
            assert_eq!(N::try_from(s), Ok(*n), "{n:?} -> {s} -> back");
        }
        let mapped: Vec<Source> = all.iter().map(|n| (*n).into()).collect();
        for s in Source::ALL.iter().filter(|s| !mapped.contains(s)) {
            assert_eq!(N::try_from(*s), Err(NotInVocabulary(*s)));
        }
    }

    #[test]
    fn narrow_vocabularies_map_both_ways() {
        round_trips(AliasSource::ALL);
        round_trips(FactSource::ALL);
        round_trips(LyricsSource::ALL);
        round_trips(StreamProvider::ALL);
        let providers = [
            Provider::MusicBrainz,
            Provider::ListenBrainz,
            Provider::LastFm,
            Provider::Discogs,
            Provider::Deezer,
            Provider::Spotify,
            Provider::YouTubeMusic,
            Provider::Bandcamp,
            Provider::SoundCloud,
            Provider::Soulseek,
            Provider::ITunes,
        ];
        round_trips(&providers);
    }

    /// The design's promise: every source has a kind (the match is exhaustive, so this checks
    /// the priors' order instead), the person wins, chorus's own guesses lose.
    #[test]
    fn every_source_has_a_kind_and_the_person_wins() {
        for s in Source::ALL {
            let p = s.prior();
            assert!((0.0..=1.0).contains(&p), "{s}: {p}");
            assert!(p <= Source::User.prior());
            assert!(p >= Source::Auto.prior());
        }
        assert!(Source::FileTag.prior() > Source::MusicBrainz.prior());
        assert!(Source::MusicBrainz.prior() > Source::Catalogue.prior());
        assert!(Source::Catalogue.prior() > Source::YouTube.prior());
    }

    #[test]
    fn the_legacy_provider_value_keeps_its_stored_name() {
        assert_eq!(Source::Unnamed.as_str(), "provider");
        assert_eq!(Source::from(AliasSource::Provider), Source::Unnamed);
    }
}
