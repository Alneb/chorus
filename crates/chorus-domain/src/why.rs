//! Explanations, required by construction.
//!
//! The owner's standing rule is that every automated stage explains itself. In chorus, anything
//! generated (a radio pick, a match between a scrobble and a recording, a discovery suggestion,
//! an identification candidate) carries a [`Why`]. [`Match`] and [`Pick`] have no constructor
//! without one, so an unexplained result does not compile. Clients show the `Why` as "why is this
//! here?".

use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// What produced a result. Exhaustive, so the UI can give each source its own icon and wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhySource {
    /// Matched by an exact identifier (MBID, ISRC, disc id).
    ExactId,
    /// Matched by comparing tags, duration and artist against a candidate.
    TagMatch,
    /// Listened to together with something you play (co-listen in our own play events).
    CoListen,
    /// Sounds similar (sonic analysis: bliss vectors, embeddings).
    Sonic,
    /// An outside service says it is similar (ListenBrainz, Last.fm, Deezer).
    ExternalSimilar,
    /// Shares tags or genres.
    Tags,
    /// From a ListenBrainz "created for you" playlist.
    ListenBrainzPlaylist,
    /// A new release by an artist you follow.
    ReleaseRadar,
    /// You captured it.
    Capture,
    /// A person decided (manual edit, review).
    User,
}

/// A human-readable explanation with its source. The text is mandatory and must not be blank.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Why {
    pub source: WhySource,
    text: String,
}

#[derive(Debug, Clone, PartialEq, Error)]
pub enum WhyError {
    #[error("an explanation may not be blank")]
    Blank,
    #[error("confidence must be within 0..=1, got {0}")]
    ConfidenceRange(f64),
}

impl Why {
    pub fn new(source: WhySource, text: impl Into<String>) -> Result<Self, WhyError> {
        let text = text.into();
        if text.trim().is_empty() { Err(WhyError::Blank) } else { Ok(Self { source, text }) }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// A probability-like score in `0.0..=1.0` (never NaN).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct Confidence(f64);

impl Confidence {
    pub fn new(v: f64) -> Result<Self, WhyError> {
        if (0.0..=1.0).contains(&v) { Ok(Self(v)) } else { Err(WhyError::ConfidenceRange(v)) }
    }

    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Confidence {
    type Error = WhyError;
    fn try_from(v: f64) -> Result<Self, Self::Error> {
        Self::new(v)
    }
}
impl From<Confidence> for f64 {
    fn from(c: Confidence) -> Self {
        c.0
    }
}

/// A candidate match (scrobble to recording, file to release…), always explained.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Match<T> {
    pub target: T,
    pub confidence: Confidence,
    pub why: Why,
}

/// A generated item (radio, discovery, mix), always explained and scored.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pick<T> {
    pub item: T,
    pub score: f64,
    pub why: Why,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_explanations_and_bad_confidence_are_refused() {
        assert_eq!(Why::new(WhySource::Sonic, "  "), Err(WhyError::Blank));
        assert!(Why::new(WhySource::Sonic, "sounds like Burial – Archangel").is_ok());
        assert!(Confidence::new(1.2).is_err());
        assert!(Confidence::new(f64::NAN).is_err());
        assert!(Confidence::new(0.93).is_ok());
    }
}
