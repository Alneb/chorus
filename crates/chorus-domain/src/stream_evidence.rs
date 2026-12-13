//! Discovery's half of the two-way contract with metadata (DISCOVERY.md §21, METADATA.md §8).
//!
//! **Consumed** through [`MatchKnowledge`]: the names book ([`NameEvidence`]), other readings of
//! a wanted song (the catalogue's spelling for its ISRC), and whether the song is video-origin.
//! **Produced** as [`StreamObservation`]s handed to an [`EvidenceSink`]: what a provider row said
//! and how the matcher decided on it. Stream evidence never creates or merges an identity on its
//! own; channel names never become aliases (owner, session 016). The metadata crate implements
//! both ports later; until then the eval implements them over its private files.

use crate::provider::ProviderRef;
use crate::stream::{ProviderId, StreamRef, TrackKind};
use crate::stream_match::{ArtistBasis, MatchProfile, NameEvidence, Pick, SongOrigin, StreamScore};
use crate::title::RecordingVersion;

/// Another reading of the wanted song, owned (the catalogue's title, credit, album and length).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: Option<u64>,
}

/// What discovery asks metadata about one wanted song. Implemented by the metadata crate later
/// (METADATA.md §8.1); today by the eval over its files.
pub trait MatchKnowledge {
    /// Every name relation known (MusicBrainz, the catalogue, the library, listens; never
    /// YouTube channel names).
    fn names(&self) -> &dyn NameEvidence;
    /// Other readings of the song with this ISRC (none when unknown).
    fn readings(&self, isrc: &str) -> Vec<Reading>;
    /// Where the song was first published.
    fn origin(&self, title: &str, artist: &str) -> SongOrigin;
}

/// Whether a stream can be played, as last seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Playable,
    /// The provider refuses it here (a region block).
    Blocked,
    /// Taken down or private.
    Gone,
}

/// What one provider row said, and how the matcher decided on it: the stream evidence discovery
/// gives metadata (METADATA.md §8.2 `StreamObservation`).
#[derive(Debug, Clone, PartialEq)]
pub struct StreamObservation {
    pub stream: StreamRef,
    pub kind: TrackKind,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub length_ms: Option<u64>,
    pub version: RecordingVersion,
    pub availability: Availability,
    /// The purpose it was judged for, the decision, and why the artist counted.
    pub profile: MatchProfile,
    pub pick: Pick,
    pub basis: ArtistBasis,
}

/// A provider row as the observation needs it.
#[derive(Debug, Clone, Copy)]
pub struct ObservedRow<'a> {
    pub stream: &'a StreamRef,
    pub kind: TrackKind,
    pub title: &'a str,
    pub artists: &'a [String],
    pub album: Option<&'a str>,
    pub length_ms: Option<u64>,
    pub version: RecordingVersion,
}

impl StreamObservation {
    /// The observation of `row`, scored `score`, judged for `profile`.
    pub fn of_match(row: ObservedRow<'_>, score: &StreamScore, profile: MatchProfile) -> Self {
        Self {
            stream: row.stream.clone(),
            kind: row.kind,
            title: row.title.to_owned(),
            artists: row.artists.to_vec(),
            album: row.album.map(str::to_owned),
            length_ms: row.length_ms,
            version: row.version,
            availability: Availability::Playable,
            profile,
            pick: score.pick(profile),
            basis: score.basis,
        }
    }

    pub const fn provider(&self) -> ProviderId {
        self.stream.provider()
    }

    /// The stream as the general outside-service id (`external_id` for a sure match).
    pub fn external_ref(&self) -> ProviderRef {
        self.stream.to_provider_ref()
    }
}

/// Where discovery hands its observations. Metadata's intake implements it later; never a
/// direct write to metadata tables.
pub trait EvidenceSink {
    fn observe(&mut self, o: StreamObservation);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::VideoId;
    use crate::stream_match::{Offer, OfferKind, Wanted, score};

    #[test]
    fn a_sure_match_becomes_an_observation_with_its_decision_and_external_id() {
        let stream = StreamRef::YtMusic(VideoId::parse("4IJI6soiQhI").unwrap());
        let artists = vec!["Kite".to_owned()];
        let w = Wanted {
            title: "Night Forest",
            artist: "Kite",
            album: None,
            duration_ms: Some(200_000),
            origin: SongOrigin::Release,
        };
        let o = Offer {
            title: "Night Forest",
            artists: &artists,
            album: None,
            duration_ms: Some(200_000),
            version: RecordingVersion::Original,
            kind: OfferKind::Song,
            plays: None,
        };
        let row = ObservedRow {
            stream: &stream,
            kind: TrackKind::Song,
            title: o.title,
            artists: &artists,
            album: None,
            length_ms: o.duration_ms,
            version: o.version,
        };
        let obs = StreamObservation::of_match(row, &score(&w, &o), MatchProfile::Stream);
        assert_eq!((obs.pick, obs.basis, obs.provider()), (Pick::Take, ArtistBasis::Credited, ProviderId::YtMusic));
        assert!(obs.external_ref().is_playable());
    }
}
