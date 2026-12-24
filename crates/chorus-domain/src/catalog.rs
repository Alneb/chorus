//! The library model as clients read it (docs/design/API-LIBRARY-MODEL.md): artist kinds and
//! relations, "who did what" roles, which hidden rows a read returns, and the **default
//! edition** rule with the reason it picked what it picked.
//!
//! The default edition is stored (`release_group.default_release_id`, kept by the scan's settle
//! step in SQL); [`explain_default`] is the same rule in Rust, used on read to say *why*. A store
//! test checks the two agree on real rows, so they can't drift apart silently.

use std::cmp::Ordering;

crate::wire_enum! {
    /// What an artist is (`artist.kind`, MusicBrainz's artist types).
    pub enum ArtistKind {
        Person = "person",
        Group = "group",
        Orchestra = "orchestra",
        Choir = "choir",
        Character = "character",
        Other = "other",
    }
}

crate::wire_enum! {
    /// How one artist relates to another (`artist_relation.kind`), read from `from` to `to`:
    /// "Thom Yorke `member_of` Radiohead". Families are computed from shared members, never stored.
    pub enum ArtistRelationKind {
        MemberOf = "member_of",
        SubgroupOf = "subgroup_of",
        RenamedTo = "renamed_to",
        FounderOf = "founder_of",
        SupportingMusicianOf = "supporting_musician_of",
        TributeTo = "tribute_to",
        Collaboration = "collaboration",
        /// A performance name of a person ("Burial" `is_person` William Bevan).
        IsPerson = "is_person",
        SpinOff = "spin_off",
    }
}

crate::wire_enum! {
    /// What one recording made of another (`recording_relation.kind`), read from `from` to `to`:
    /// "this one `samples` that one". Versions of a song and medleys are kept there too, and told apart.
    pub enum SongTie {
        EditOf = "edit_of",
        RemixOf = "remix_of",
        InstrumentalOf = "instrumental_of",
        ACappellaOf = "a_cappella_of",
        KaraokeOf = "karaoke_of",
        Samples = "samples",
        DjMixOf = "dj_mix_of",
        MashupOf = "mashup_of",
    }
}

impl SongTie {
    /// What stands before the other song on a song's page. `outgoing`: the page is of the one that took from it.
    pub const fn said(self, outgoing: bool) -> &'static str {
        let (to, from) = match self {
            Self::EditOf => ("Edit of", "Edits"),
            Self::RemixOf => ("Remix of", "Remixes"),
            Self::InstrumentalOf => ("Instrumental of", "Instrumentals"),
            Self::ACappellaOf => ("A cappella of", "A cappella"),
            Self::KaraokeOf => ("Karaoke of", "Karaoke"),
            Self::Samples => ("Samples", "Sampled by"),
            Self::DjMixOf => ("Mixed from", "In DJ mixes"),
            Self::MashupOf => ("Mashup of", "Mashups"),
        };
        if outgoing { to } else { from }
    }
}

crate::wire_enum! {
    /// Where a curated fact (a relation, a role) came from (`artist_relation.source`,
    /// `credit_role.source`).
    pub enum FactSource {
        User = "user",
        MusicBrainz = "musicbrainz",
        FileTag = "file_tag",
        Provider = "provider",
    }
}

crate::wire_enum! {
    /// "Who did what" on a recording, track, release or work (`credit_role.role`). The display
    /// credit (`artist_credit`) is separate: it is what the cover prints.
    pub enum CreditRole {
        Composer = "composer",
        Lyricist = "lyricist",
        /// Music and words, not told apart (Discogs' "Written-By").
        Writer = "writer",
        Librettist = "librettist",
        Arranger = "arranger",
        Orchestrator = "orchestrator",
        Producer = "producer",
        Engineer = "engineer",
        Mixer = "mixer",
        Mastering = "mastering",
        Remixer = "remixer",
        Conductor = "conductor",
        Performer = "performer",
        Orchestra = "orchestra",
        Choir = "choir",
        Featured = "featured",
        DjMixer = "dj_mixer",
        /// Who chose the tracks of a compilation.
        Compiler = "compiler",
        Other = "other",
    }
}

/// Whether a read returns hidden rows: a recording a person hid, a release whose every recording
/// is, an artist whose every release is (DISCOVERY.md §Reachable, owned, hidden).
///
/// Every library read takes one, from the caller's "show hidden songs" setting. With
/// [`Self::Exclude`] a hidden row reads as deleted (404), as the sync log presents it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HiddenRows {
    #[default]
    Exclude,
    Include,
}

impl HiddenRows {
    /// Whether a row with this `hidden` flag is returned.
    pub const fn shows(self, hidden: bool) -> bool {
        matches!(self, Self::Include) || !hidden
    }

    /// For SQL: `(?N OR x.hidden = 0)`.
    pub const fn include(self) -> bool {
        matches!(self, Self::Include)
    }
}

/// The facts the default-edition rule ranks one edition (release) on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditionRank<K> {
    /// The release; editions are given oldest first (by row id), the rule's last tie-break.
    pub key: K,
    pub hidden: bool,
    /// A file of one of its tracks is here.
    pub owned: bool,
    /// At least one present local lossless copy on one of its tracks.
    pub owned_lossless: bool,
    /// Present copies (any kind) found on its tracks.
    pub present_copies: u32,
    /// Its tracks, visible or not.
    pub tracks: u32,
}

crate::wire_enum! {
    /// Why a release group shows the edition it shows by default.
    pub enum DefaultReason {
        /// The owner picked it.
        Pinned = "pinned",
        /// The group has one edition.
        OnlyEdition = "only_edition",
        /// A person hid the others.
        Visible = "visible",
        /// A file of it is here, and none of the others.
        Owned = "owned",
        /// It has an owned lossless copy and the others don't.
        OwnedLossless = "owned_lossless",
        /// It has the most present copies.
        MostPresentCopies = "most_present_copies",
        /// It has the most tracks.
        MostTracks = "most_tracks",
        /// Every rule tied; it was added first.
        FirstAdded = "first_added",
        /// The stored default is not what the rule picks today (a scan since hasn't settled
        /// yet, or the stored edition went away); the rule's pick is given alongside.
        Stale = "stale",
    }
}

/// What [`explain_default`] says about a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DefaultChoice<K> {
    pub reason: DefaultReason,
    /// What the rule picks today (the pinned edition when pinned).
    pub pick: K,
}

/// The rule's order: visible first, then owned, owned lossless, most present copies, most tracks, and
/// the oldest (the editions' given order) last. `Less` = better.
fn rank<K>(a: &EditionRank<K>, b: &EditionRank<K>) -> Ordering {
    a.hidden
        .cmp(&b.hidden)
        .then(b.owned.cmp(&a.owned))
        .then(b.owned_lossless.cmp(&a.owned_lossless))
        .then(b.present_copies.cmp(&a.present_copies))
        .then(b.tracks.cmp(&a.tracks))
}

/// The step of the rule that separates the winner from the runner-up.
fn deciding_step<K>(w: &EditionRank<K>, r: &EditionRank<K>) -> DefaultReason {
    if w.hidden != r.hidden {
        DefaultReason::Visible
    } else if w.owned != r.owned {
        DefaultReason::Owned
    } else if w.owned_lossless != r.owned_lossless {
        DefaultReason::OwnedLossless
    } else if w.present_copies != r.present_copies {
        DefaultReason::MostPresentCopies
    } else if w.tracks != r.tracks {
        DefaultReason::MostTracks
    } else {
        DefaultReason::FirstAdded
    }
}

/// Why `stored` is a group's default edition, recomputing the rule over `editions` (all of the
/// group's releases, hidden ones included, oldest first). `None` when the group has no edition.
pub fn explain_default<K: Copy + PartialEq>(
    stored: Option<K>,
    pinned: bool,
    editions: &[EditionRank<K>],
) -> Option<DefaultChoice<K>> {
    if let (true, Some(p)) = (pinned, stored) {
        return Some(DefaultChoice { reason: DefaultReason::Pinned, pick: p });
    }
    // `min_by` keeps the first of equals: the oldest wins a full tie.
    let winner = editions.iter().min_by(|a, b| rank(a, b))?;
    let reason = match editions.iter().filter(|e| e.key != winner.key).min_by(|a, b| rank(a, b)) {
        None => DefaultReason::OnlyEdition,
        Some(_) if stored != Some(winner.key) => DefaultReason::Stale,
        Some(runner_up) => deciding_step(winner, runner_up),
    };
    Some(DefaultChoice { reason, pick: winner.key })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ed(key: u8, hidden: bool, owned_lossless: bool, present_copies: u32, tracks: u32) -> EditionRank<u8> {
        EditionRank { key, hidden, owned: true, owned_lossless, present_copies, tracks }
    }

    fn why(stored: Option<u8>, pinned: bool, eds: &[EditionRank<u8>]) -> Option<(DefaultReason, u8)> {
        explain_default(stored, pinned, eds).map(|c| (c.reason, c.pick))
    }

    #[test]
    fn each_step_of_the_rule_is_named_when_it_decides() {
        use DefaultReason as R;
        assert_eq!(why(Some(1), false, &[ed(1, false, false, 1, 1)]), Some((R::OnlyEdition, 1)));
        assert_eq!(why(Some(2), false, &[ed(1, true, true, 9, 9), ed(2, false, false, 1, 1)]), Some((R::Visible, 2)));
        // Lossless beats a bigger deluxe edition (the Burial "Untrue" case in the store's tests).
        assert_eq!(
            why(Some(2), false, &[ed(1, false, false, 3, 3), ed(2, false, true, 1, 1)]),
            Some((R::OwnedLossless, 2))
        );
        assert_eq!(
            why(Some(2), false, &[ed(1, false, false, 3, 9), ed(2, false, false, 4, 1)]),
            Some((R::MostPresentCopies, 2))
        );
        assert_eq!(
            why(Some(2), false, &[ed(1, false, false, 3, 3), ed(2, false, false, 3, 4)]),
            Some((R::MostTracks, 2))
        );
        assert_eq!(
            why(Some(1), false, &[ed(1, false, false, 3, 3), ed(2, false, false, 3, 3)]),
            Some((R::FirstAdded, 1))
        );
    }

    #[test]
    fn a_pin_wins_and_a_default_the_rule_disagrees_with_is_stale() {
        let eds = [ed(1, false, true, 3, 3), ed(2, false, false, 1, 1)];
        assert_eq!(why(Some(2), true, &eds), Some((DefaultReason::Pinned, 2)));
        assert_eq!(why(Some(2), false, &eds), Some((DefaultReason::Stale, 1)));
        assert_eq!(why(None, false, &eds), Some((DefaultReason::Stale, 1)), "never settled");
        assert_eq!(why(None, true, &eds), Some((DefaultReason::Stale, 1)), "a pin whose edition is gone");
        assert_eq!(why(None, false, &[]), None);
    }

    /// A streamed edition with more songs never stands for the one whose file is here.
    #[test]
    fn an_owned_edition_comes_before_a_streamed_one() {
        let streamed = EditionRank { owned: false, ..ed(1, false, false, 12, 12) };
        let eds = [streamed, ed(2, false, false, 1, 1)];
        assert_eq!(why(Some(2), false, &eds), Some((DefaultReason::Owned, 2)));
    }

    #[test]
    fn hidden_rows_are_shown_only_when_asked() {
        assert!(HiddenRows::Exclude.shows(false));
        assert!(!HiddenRows::Exclude.shows(true));
        assert!(HiddenRows::Include.shows(true));
    }
}
