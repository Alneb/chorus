//! The rules: one judge, many purposes (METADATA.md §6.2–§6.3).
//!
//! * [`Purpose`]: what a judgement is for (merging two owned recordings, linking to a source,
//!   picking a stream…), each with its [`LengthProfile`];
//! * [`LengthProfile`]: the one table of length rules; no other code compares lengths;
//! * [`Features`]: what was compared, stored with every decision (the learned scorer's input);
//! * [`Judgement`]: a verdict that can't be built without its evidence, `Why` and rule set.
//!
//! **Facade until C-day:** the owned-library judges (`judge_recordings`, `judge_groups`,
//! `best_match`) still live in `chorus-domain::identity` and are re-exported here unchanged; the
//! listen scorer (`chorus-domain::matching`) and discovery's stream scorer become policies over
//! one [`Features`] when the files move (G-306), with their constants unchanged.

mod length;
pub mod recording;
pub mod release;

use chorus_domain::why::{Why, WhySource};
use serde::{Deserialize, Serialize};

pub use chorus_domain::identity::{
    AlbumSays, Evidence, GroupFacts, HeardOn, Placement, RecordingFacts, SCORER as RULE_SET, Verdict, best_match,
    judge_groups, judge_recordings,
};
pub use length::{LengthFit, LengthProfile};

use crate::model::Source;

/// What a judgement is for; each purpose has one policy and one length profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "purpose", content = "source", rename_all = "snake_case")]
pub enum Purpose {
    /// Two library recordings: one or two?
    MergeOwned,
    /// Two library releases: editions of one album?
    GroupEditions,
    /// A library entity and a source's record (MusicBrainz, the catalogue…).
    LinkSource(Source),
    /// A listen's text and a recording.
    LinkListen,
    /// A stream row to play.
    PickStream,
    /// A stream row to download and own.
    PickOwn,
    /// A playlist entry and a recording.
    MatchPlaylistEntry,
    /// A tagless file and a fingerprint match (MD5).
    IdentifyAudio,
}

impl Purpose {
    /// The length profile this purpose compares lengths with.
    pub const fn profile(self) -> LengthProfile {
        match self {
            // The library's automatic merge rule stays "within 2 s" (owner, session 006).
            Self::MergeOwned | Self::GroupEditions => LengthProfile::Merge,
            // Owning-side links to outside sources: max(3 s, 1 %) (owner, sessions 015/016).
            Self::LinkSource(_) | Self::PickOwn | Self::IdentifyAudio => LengthProfile::Own,
            Self::PickStream => LengthProfile::Stream,
            Self::LinkListen | Self::MatchPlaylistEntry => LengthProfile::Listen,
        }
    }
}

chorus_domain::wire_enum! {
    /// How two artist credits relate.
    pub enum ArtistAgreement {
        /// The same artists.
        Same = "same",
        /// The same through the alias book (another spelling).
        Alias = "alias",
        /// The library's artists are a subset of the source's, and every extra artist is a member
        /// of the library's band per MusicBrainz membership (owner, session 016: agreement).
        BandMembers = "band_members",
        /// Any other subset (owner, session 016: review, never automatic).
        Subset = "subset",
        None = "none",
    }
}

chorus_domain::wire_enum! {
    /// How two versions relate (live vs studio, a remix…).
    pub enum VersionAgreement {
        Equal = "equal",
        /// One side doesn't say (no decoration is not a conflict).
        Compatible = "compatible",
        Conflicting = "conflicting",
    }
}

/// What was compared for one pair, every field optional (METADATA.md §6.2). Stored as JSON with
/// the decision (`event.features`, `review_item.features`, `match_label.features`) and versioned
/// by [`RULE_SET`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Features {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_core_equal: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<VersionAgreement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artists: Option<ArtistAgreement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length_delta_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length_fit: Option<LengthFit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album_core_equal: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_position_equal: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_mbid: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_isrc: Option<bool>,
    /// Both sides carry ISRCs and none is shared (the owner's remaster rule's trigger).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isrcs_differ: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaster_word: Option<bool>,
    /// Release alignment: tracks compared, and how many agree (title core and length).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracks_compared: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracks_agreeing: Option<u32>,
}

/// A decision with everything that explains it: no judgement without a `Why` and its evidence.
/// The store keeps its parts in their own columns (evidence, features, scorer, confidence).
#[derive(Debug, Clone, PartialEq)]
pub struct Judgement {
    pub purpose: Purpose,
    pub verdict: Verdict,
    pub evidence: Vec<Evidence>,
    pub features: Features,
    pub why: Why,
    pub rule_set: &'static str,
}

impl Judgement {
    /// A judgement whose `Why` is written from its evidence (an exact id when one is the evidence).
    pub fn new(purpose: Purpose, verdict: Verdict, evidence: Vec<Evidence>, features: Features) -> Self {
        let why = explain(verdict, &evidence);
        Self { purpose, verdict, evidence, features, why, rule_set: RULE_SET }
    }

    /// The verdict's confidence (`Distinct` is a sure "no": 0).
    pub const fn confidence(&self) -> f64 {
        match self.verdict {
            Verdict::Merge { confidence } | Verdict::Review { confidence } => confidence,
            Verdict::Distinct => 0.0,
        }
    }
}

/// The human sentence for a verdict and its evidence.
fn explain(verdict: Verdict, evidence: &[Evidence]) -> Why {
    let exact =
        evidence.iter().any(|e| matches!(e, Evidence::Mbid { .. } | Evidence::Isrc { .. } | Evidence::Barcode { .. }));
    let source = if exact { WhySource::ExactId } else { WhySource::TagMatch };
    let head = match verdict {
        Verdict::Merge { .. } => "the same",
        Verdict::Review { .. } => "possibly the same, needs a look",
        Verdict::Distinct => "different",
    };
    let parts: Vec<String> = evidence.iter().map(describe).collect();
    let text = if parts.is_empty() { head.to_owned() } else { format!("{head}: {}", parts.join(", ")) };
    // `text` starts with a non-blank head, so this can't fail.
    Why::new(source, text).unwrap_or_else(|_| unreachable!())
}

fn describe(e: &Evidence) -> String {
    match e {
        Evidence::Mbid { value } => format!("MusicBrainz id {value}"),
        Evidence::Isrc { value } => format!("ISRC {value}"),
        Evidence::Text { core } => format!("same artists and title \u{201c}{core}\u{201d}"),
        Evidence::Duration { delta_ms } => {
            format!("lengths {:.1} s apart", std::time::Duration::from_millis(*delta_ms).as_secs_f64())
        }
        Evidence::SharedRecordings { count } => format!("{count} shared recordings"),
        Evidence::EditionWord => "an edition word".to_owned(),
        Evidence::SameFolder { folder } => format!("same folder \u{201c}{folder}\u{201d}"),
        Evidence::Tracks { agreeing, of } => format!("{agreeing} of {of} tracks agree"),
        Evidence::SameAlbum => "one album, one of them without a track number".to_owned(),
        Evidence::Compilation => "one of them is from a compilation".to_owned(),
        Evidence::Barcode { value } => format!("barcode {value}"),
        Evidence::User => "a person decided".to_owned(),
        Evidence::Download => "the file was made from its stream".to_owned(),
        Evidence::Claim { source, value } => format!("{source}'s value \u{201c}{value}\u{201d}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_judgement_explains_itself_from_its_evidence() {
        let j = Judgement::new(
            Purpose::LinkSource(Source::MusicBrainz),
            Verdict::Merge { confidence: 1.0 },
            vec![Evidence::Mbid { value: "abc".into() }],
            Features::default(),
        );
        assert_eq!(j.why.source, WhySource::ExactId);
        assert!(j.why.text().contains("MusicBrainz id abc"), "{}", j.why);
        assert_eq!(j.rule_set, "rules-v2");
        let d = Judgement::new(Purpose::MergeOwned, Verdict::Distinct, vec![], Features::default());
        assert_eq!(d.why.text(), "different");
        assert!(d.confidence().abs() < f64::EPSILON);
    }

    #[test]
    fn every_purpose_names_its_profile() {
        assert_eq!(Purpose::MergeOwned.profile(), LengthProfile::Merge);
        assert_eq!(Purpose::LinkSource(Source::Catalogue).profile(), LengthProfile::Own);
        assert_eq!(Purpose::PickStream.profile(), LengthProfile::Stream);
        assert_eq!(Purpose::LinkListen.profile(), LengthProfile::Listen);
    }

    #[test]
    fn features_store_only_what_was_compared() {
        let f = Features { shared_isrc: Some(true), ..Features::default() };
        assert_eq!(serde_json::to_string(&f).unwrap(), r#"{"shared_isrc":true}"#);
    }
}
