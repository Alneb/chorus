//! `GET /api/library/recordings/{id}/lyrics` (docs/design/LYRICS.md §7): every version of a
//! recording, best first, parsed: a client follows the lines without an LRC parser of its own.

use chorus_domain::id::RecordingUid;
use chorus_domain::lyrics::{Line, Lyrics, LyricsKind, LyricsSource, Plain, Synced, Word};
use chorus_domain::time::Position;
use serde::{Deserialize, Serialize};

/// A recording's lyrics versions, best first; empty when it has none yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LyricsList {
    pub recording: RecordingUid,
    pub versions: Vec<LyricsDto>,
}

/// What `POST /api/library/recordings/{id}/lyrics/fetch` did (LYRICS.md §8, G-220).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum LyricsFetchOutcome {
    /// Asked now: lyrics came back and are in `lyrics`.
    Found,
    /// Asked now: the provider says the song has no words.
    Instrumental,
    /// Asked now: the provider has nothing for it.
    NotFound,
    /// Not asked: a synced version is already there.
    HasSynced,
    /// Not asked: the song's files say it is instrumental.
    InstrumentalFiles,
    /// Not asked: the provider answered lately (within 30 days); `lyrics` holds that answer.
    AskedRecently,
    /// Not asked: no present copy with a duration to match on.
    NotPlayable,
    /// The provider couldn't answer now (network, rate limit): try again later.
    Unavailable,
    /// Lyrics lookups are off on this server (`--lrclib false`).
    Off,
}

/// The fetch's outcome and the recording's versions after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LyricsFetchResult {
    pub outcome: LyricsFetchOutcome,
    pub lyrics: LyricsList,
}

/// One version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LyricsDto {
    /// The version's public id (a uuid).
    pub id: String,
    pub kind: LyricsKind,
    /// Which source gave the text (each can be turned off; the UI says which one it was).
    pub source: LyricsSource,
    /// A BCP 47 tag; `None` when unknown.
    pub language: Option<String>,
    /// Milliseconds to add on top of the stamps (positive = sooner); the text's own
    /// `[offset:]` is already applied to `content`.
    pub offset_ms: i64,
    /// The caller chose it, or wrote it and chose no other: it stands first, whatever its kind and source.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first: bool,
    /// The text as the caller wrote it, to go on writing; only for their own words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub content: LyricsContent,
}

/// What a person says about one version of a song's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct LyricsSayIn {
    /// The version's id.
    pub version: String,
    /// Milliseconds the lines come sooner (negative: later), a minute at most; 0 as they are.
    #[serde(default)]
    pub offset_ms: i64,
    /// Show it before the others.
    #[serde(default)]
    pub first: bool,
}

/// A person's own words for a song.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct LyricsOwnIn {
    /// Plain or LRC, 100 kB at most; left out, what they wrote before is taken back.
    #[serde(default)]
    pub text: Option<String>,
}

/// The words, by how finely they are timed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LyricsContent {
    /// Timed lines, sorted by time; an empty `text` is an instrumental break.
    Synced { lines: Vec<LyricsLineDto> },
    /// Untimed lines; an empty one is a stanza break.
    Plain { lines: Vec<String> },
    /// The source says there are no words to sing.
    Instrumental,
}

/// One timed line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LyricsLineDto {
    pub at_ms: u64,
    pub text: String,
    /// Word timing, when the source has it; empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<LyricsWordDto>,
}

/// One timed word: its text keeps the space after it (joining the words gives the line).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LyricsWordDto {
    pub at_ms: u64,
    pub text: String,
}

impl From<&Lyrics> for LyricsContent {
    fn from(l: &Lyrics) -> Self {
        match l {
            Lyrics::Synced(s) => Self::Synced {
                lines: s
                    .lines()
                    .iter()
                    .map(|l| LyricsLineDto {
                        at_ms: l.at().0,
                        text: l.text().to_owned(),
                        words: l
                            .words()
                            .iter()
                            .map(|w| LyricsWordDto { at_ms: w.at().0, text: w.text().to_owned() })
                            .collect(),
                    })
                    .collect(),
            },
            Lyrics::Plain(p) => Self::Plain { lines: p.lines().to_vec() },
            Lyrics::Instrumental => Self::Instrumental,
        }
    }
}

impl LyricsContent {
    /// Back to the domain type a player follows; the constructors re-check the invariants
    /// (sorted, non-empty), so a client never trusts the wire for them. `None` for an empty list.
    pub fn to_lyrics(&self) -> Option<Lyrics> {
        match self {
            Self::Synced { lines } => Synced::new(
                lines
                    .iter()
                    .map(|l| {
                        let words = l.words.iter().map(|w| Word::new(Position(w.at_ms), w.text.clone())).collect();
                        Line::new(Position(l.at_ms), l.text.clone(), words)
                    })
                    .collect(),
            )
            .map(Lyrics::Synced),
            Self::Plain { lines } => Plain::new(lines).map(Lyrics::Plain),
            Self::Instrumental => Some(Lyrics::Instrumental),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_is_a_tagged_union() {
        let synced = LyricsContent::Synced { lines: vec![LyricsLineDto { at_ms: 1, text: "a".into(), words: vec![] }] };
        assert_eq!(serde_json::to_string(&synced).unwrap(), r#"{"type":"synced","lines":[{"at_ms":1,"text":"a"}]}"#);
        assert_eq!(serde_json::to_string(&LyricsContent::Instrumental).unwrap(), r#"{"type":"instrumental"}"#);
    }

    #[test]
    fn content_round_trips_through_the_domain() {
        let l = chorus_domain::lyrics::parse("[00:02.00]<00:02.00>b <00:02.50>c\n[00:01.00]a\n").lyrics.unwrap();
        let wire = LyricsContent::from(&l);
        assert_eq!(wire.to_lyrics(), Some(l));
        assert_eq!(LyricsContent::Synced { lines: vec![] }.to_lyrics(), None);
    }
}
