//! Parts of a stream to skip while it plays: the general model and the one rule every player
//! uses ([`skip_target`]). Where the segments come from is not this module's business: a source
//! (chorus-providers, G-256) maps its own vocabulary onto [`SkipKind`].
//! Owner (2026-12-11): skipping the non-music parts of videos "is important in general".

crate::wire_enum! {
    /// What a skipped stretch is, in chorus's own words (each source maps onto these).
    pub enum SkipKind {
        /// A non-music part of a music video: talk, a skit, a non-music intro.
        NonMusic = "non_music",
        /// A paid promotion.
        Sponsor = "sponsor",
        /// The uploader promoting their own things (merch, other channels).
        SelfPromo = "self_promo",
        /// A "like and subscribe" reminder.
        Interaction = "interaction",
        /// An intro animation or title card with no content.
        Intro = "intro",
        /// End cards and credits.
        Outro = "outro",
        /// A preview or recap of other content.
        Preview = "preview",
        /// Tangents and jokes that aren't the content: too eager to skip by default.
        Filler = "filler",
    }
}

/// The kinds skipped by default: every non-music part except [`SkipKind::Filler`], whose
/// boundaries are too loose to skip without asking.
pub const DEFAULT_SKIPS: [SkipKind; 7] = [
    SkipKind::NonMusic,
    SkipKind::Sponsor,
    SkipKind::SelfPromo,
    SkipKind::Interaction,
    SkipKind::Intro,
    SkipKind::Outro,
    SkipKind::Preview,
];

/// One stretch of a stream to skip, in milliseconds from its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkipSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub kind: SkipKind,
}

impl SkipSegment {
    /// A segment from seconds (sources often give fractional seconds); `None` unless it has a
    /// positive length.
    pub fn from_secs(start: f64, end: f64, kind: SkipKind) -> Option<Self> {
        let (start_ms, end_ms) = (secs_ms(start)?, secs_ms(end)?);
        (end_ms > start_ms).then_some(Self { start_ms, end_ms, kind })
    }
}

/// Seconds as whole milliseconds; `None` for negatives, NaN or past a day.
fn secs_ms(s: f64) -> Option<u64> {
    if !(0.0..86_400.0).contains(&s) {
        return None;
    }
    u64::try_from(std::time::Duration::try_from_secs_f64(s).ok()?.as_millis()).ok()
}

/// Segments shorter than this are not worth a seek (a jump costs more than it saves).
pub const MIN_SKIP_MS: u64 = 1_000;

/// Where playback at `pos_ms` should jump to: the end of the skip run containing it, with
/// overlapping or touching segments joined (a sponsor read straight into an outro is one jump).
/// `None` when `pos_ms` is in no segment, or the run is shorter than [`MIN_SKIP_MS`].
pub fn skip_target(segments: &[SkipSegment], pos_ms: u64) -> Option<u64> {
    let mut sorted: Vec<&SkipSegment> = segments.iter().collect();
    sorted.sort_by_key(|s| s.start_ms);
    let mut run: Option<(u64, u64)> = None;
    for s in sorted {
        run = match run {
            Some((start, end)) if s.start_ms <= end => Some((start, end.max(s.end_ms))),
            Some((start, end)) if (start..end).contains(&pos_ms) => break,
            _ => Some((s.start_ms, s.end_ms)),
        };
    }
    run.filter(|(start, end)| (*start..*end).contains(&pos_ms) && end - start >= MIN_SKIP_MS).map(|(_, end)| end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: u64, end: u64) -> SkipSegment {
        SkipSegment { start_ms: start, end_ms: end, kind: SkipKind::NonMusic }
    }

    #[test]
    fn playback_in_a_segment_jumps_to_the_end_of_its_joined_run() {
        let segs = [seg(200_000, 230_000), seg(0, 12_000), seg(225_000, 240_000)];
        assert_eq!(skip_target(&segs, 0), Some(12_000));
        assert_eq!(skip_target(&segs, 5_000), Some(12_000));
        assert_eq!(skip_target(&segs, 12_000), None, "the end is music again");
        assert_eq!(skip_target(&segs, 100_000), None);
        assert_eq!(skip_target(&segs, 210_000), Some(240_000), "overlapping segments are one jump");
        assert_eq!(skip_target(&[seg(10_000, 10_500)], 10_100), None, "too short to seek");
        assert_eq!(skip_target(&[], 0), None);
    }

    #[test]
    fn segments_from_seconds_are_checked() {
        let s = SkipSegment::from_secs(1.5, 12.25, SkipKind::Intro);
        assert_eq!(s, Some(SkipSegment { start_ms: 1_500, end_ms: 12_250, kind: SkipKind::Intro }));
        assert_eq!(SkipSegment::from_secs(5.0, 5.0, SkipKind::Intro), None);
        assert_eq!(SkipSegment::from_secs(-1.0, 5.0, SkipKind::Intro), None);
        assert_eq!(SkipSegment::from_secs(f64::NAN, 5.0, SkipKind::Intro), None);
        assert!(!DEFAULT_SKIPS.contains(&SkipKind::Filler));
    }
}
