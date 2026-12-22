//! What a source says of how artists, recordings and works belong together [G-018] [G-019], in its own ids. The store
//! keeps what is between things that are here (`relations.rs` there).

/// What one record says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Relations {
    /// Between the record's artist and others.
    pub artists: Vec<ArtistTie>,
    /// The recordings the record speaks for, whether or not anything is said of them.
    pub recordings: Vec<String>,
    pub ties: Vec<RecordingTie>,
    pub performances: Vec<Performance>,
}

/// One artist's relation to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistTie {
    pub other: String,
    /// `artist_relation.kind`.
    pub kind: &'static str,
    /// It reads from the record's artist to the other.
    pub outgoing: bool,
    /// Partial dates: a year, a month or a day.
    pub begin: Option<String>,
    pub end: Option<String>,
    /// Instruments and marks such as "original", as the source writes them.
    pub attributes: Vec<String>,
}

/// One recording's relation to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingTie {
    pub from: String,
    pub to: String,
    /// `recording_relation.kind`.
    pub kind: &'static str,
}

/// A recording of a work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Performance {
    pub recording: String,
    pub work: String,
    pub title: String,
    /// `work.kind`.
    pub work_kind: Option<String>,
    /// `recording_work.kind`: `performance`, `partial` or `medley`.
    pub kind: &'static str,
    pub live: bool,
    pub cover: bool,
    pub instrumental: bool,
}
