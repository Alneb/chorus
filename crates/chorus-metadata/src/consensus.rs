//! Who wins, per field (METADATA.md §5.4; owner, session 016: per-field policies as proposed,
//! disagreements a badge, a review only when identity is affected).
//!
//! Every [`FieldId`] has one [`FieldPolicy`] ([`policy`], an exhaustive match). [`consensus`]
//! picks the shown value from a field's current claims by that policy and flags a disagreement.
//! The owner's `user_override` is applied after this, by the store, as today: it always wins.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{
    ArtistField, Claim, FieldId, RecordingField, ReleaseField, ReleaseGroupField, SourceKind, TrackField,
};

chorus_domain::wire_enum! {
    /// How a field's shown value is chosen from its claims.
    pub enum FieldPolicy {
        /// The file's value wins (what the release printed); other sources are shown, never applied.
        Printed = "printed",
        /// user > a curated database (MusicBrainz) > a catalogue > the file > a guess.
        Canonical = "canonical",
        /// user > the file > a curated database > a catalogue > a stream's row > a guess (the owner's source of
        /// truth: "originally the files").
        FileFirst = "file_first",
        /// Every value kept, each with its sources.
        Union = "union",
        /// What we measured on the audio wins; sources are compared to it.
        Measured = "measured",
        /// Never shown as a value; the rules use it.
        Evidence = "evidence",
    }
}

/// The policy of a field (the table of METADATA.md §5.4).
pub const fn policy(field: FieldId) -> FieldPolicy {
    match field {
        FieldId::Artist(f) => artist_policy(f),
        FieldId::ReleaseGroup(f) => group_policy(f),
        FieldId::Release(f) => release_policy(f),
        FieldId::Recording(f) => recording_policy(f),
        FieldId::Track(f) => track_policy(f),
    }
}

/// The artist's main name is MusicBrainz's unless the owner set one (owner, session 005).
const fn artist_policy(f: ArtistField) -> FieldPolicy {
    match f {
        ArtistField::Name
        | ArtistField::SortName
        | ArtistField::Kind
        | ArtistField::Disambiguation
        | ArtistField::Mbid
        | ArtistField::Biography => FieldPolicy::Canonical,
        ArtistField::Alias | ArtistField::Genre | ArtistField::Link => FieldPolicy::Union,
    }
}

const fn group_policy(f: ReleaseGroupField) -> FieldPolicy {
    match f {
        ReleaseGroupField::Title => FieldPolicy::Printed,
        ReleaseGroupField::PrimaryType | ReleaseGroupField::FirstDate | ReleaseGroupField::Mbid => {
            FieldPolicy::FileFirst
        }
        ReleaseGroupField::Description => FieldPolicy::Canonical,
        ReleaseGroupField::SecondaryType
        | ReleaseGroupField::Genre
        | ReleaseGroupField::Link
        | ReleaseGroupField::Series => FieldPolicy::Union,
    }
}

const fn release_policy(f: ReleaseField) -> FieldPolicy {
    match f {
        ReleaseField::Title | ReleaseField::Credit => FieldPolicy::Printed,
        ReleaseField::Date
        | ReleaseField::Country
        | ReleaseField::Status
        | ReleaseField::Barcode
        | ReleaseField::Label
        | ReleaseField::CatalogueNumber
        | ReleaseField::MediumFormat
        | ReleaseField::Mbid => FieldPolicy::FileFirst,
    }
}

const fn recording_policy(f: RecordingField) -> FieldPolicy {
    match f {
        RecordingField::Title | RecordingField::Credit => FieldPolicy::Printed,
        RecordingField::Length | RecordingField::Version | RecordingField::Mbid => FieldPolicy::FileFirst,
        RecordingField::Duration => FieldPolicy::Measured,
        RecordingField::Isrc | RecordingField::ExternalId | RecordingField::Genre => FieldPolicy::Union,
    }
}

const fn track_policy(f: TrackField) -> FieldPolicy {
    match f {
        TrackField::Title | TrackField::Credit | TrackField::Position | TrackField::Disc => FieldPolicy::Printed,
        TrackField::StreamLength => FieldPolicy::Evidence,
    }
}

/// The rank of a source kind under a policy: lower wins; `None` never supplies the value.
const fn rank(policy: FieldPolicy, kind: SourceKind) -> Option<usize> {
    use SourceKind as K;
    let order: &[K] = match policy {
        FieldPolicy::Printed | FieldPolicy::Measured => &[K::File],
        FieldPolicy::Canonical => &[K::Person, K::Curated, K::Commercial, K::File, K::Chorus],
        FieldPolicy::FileFirst => &[K::Person, K::File, K::Curated, K::Commercial, K::Stream, K::Chorus],
        FieldPolicy::Union | FieldPolicy::Evidence => &[],
    };
    let mut i = 0;
    while i < order.len() {
        // `==` isn't const for enums; their discriminants are.
        if order[i] as u8 == kind as u8 {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// The consensus of one field.
#[derive(Debug, Clone, PartialEq)]
pub struct Consensus<'a> {
    pub policy: FieldPolicy,
    /// The shown values: one for a single-valued field, every distinct value for `Union`, none
    /// for `Evidence` or when no source may supply the value.
    pub shown: Vec<&'a Claim>,
    /// Two sources state different values for a `Canonical` or `FileFirst` field (a badge on the
    /// field; a review item only when the caller finds identity affected). A stream's row doesn't count: it only
    /// fills what nobody else says, and tells a year where others tell the day.
    pub disagreement: bool,
}

/// The shown value(s) of one field from its claims (superseded claims are ignored).
pub fn consensus(field: FieldId, claims: &[Claim]) -> Consensus<'_> {
    let policy = policy(field);
    let current: Vec<&Claim> = claims.iter().filter(|c| c.field == field && c.is_current()).collect();
    let shown = match policy {
        FieldPolicy::Evidence => Vec::new(),
        FieldPolicy::Union => distinct_values(&current),
        FieldPolicy::Printed | FieldPolicy::Canonical | FieldPolicy::FileFirst | FieldPolicy::Measured => {
            winner(policy, &current).into_iter().collect()
        }
    };
    let disagreement = matches!(policy, FieldPolicy::Canonical | FieldPolicy::FileFirst)
        && current
            .iter()
            .filter(|c| c.source.kind() != SourceKind::Stream)
            .map(|c| c.value.as_str())
            .collect::<BTreeSet<_>>()
            .len()
            > 1;
    Consensus { policy, shown, disagreement }
}

/// The best claim by the policy's source order, then the source's own prior, then the value most
/// claims of that source state (an album's files vote; G-020's quorum), then confidence, then the
/// newest; the value itself last, so equal claims always give the same answer.
fn winner<'a>(policy: FieldPolicy, claims: &[&'a Claim]) -> Option<&'a Claim> {
    let mut votes: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for c in claims {
        *votes.entry((c.source.as_str(), c.value.as_str())).or_default() += 1;
    }
    let support = |c: &Claim| votes.get(&(c.source.as_str(), c.value.as_str())).copied().unwrap_or_default();
    claims
        .iter()
        .copied()
        .filter_map(|c| rank(policy, c.source.kind()).map(|r| (r, c)))
        .min_by(|(ra, a), (rb, b)| {
            ra.cmp(rb)
                .then(b.source.prior().total_cmp(&a.source.prior()))
                .then(support(b).cmp(&support(a)))
                .then(b.confidence.get().total_cmp(&a.confidence.get()))
                .then(b.observed_at.cmp(&a.observed_at))
                .then(a.value.cmp(&b.value))
        })
        .map(|(_, c)| c)
}

/// One claim per distinct value (the first source to state it; the sources view lists the rest).
fn distinct_values<'a>(claims: &[&'a Claim]) -> Vec<&'a Claim> {
    let mut seen = BTreeSet::new();
    claims.iter().copied().filter(|c| seen.insert(c.value.as_str())).collect()
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::UnixMs;
    use chorus_domain::why::Confidence;

    use super::*;
    use crate::model::{EntityKind, Source};

    fn claim(field: FieldId, value: &str, source: Source) -> Claim {
        Claim {
            entity: field.entity(),
            entity_id: 1,
            field,
            value: value.into(),
            source,
            record: None,
            confidence: Confidence::new(0.9).unwrap(),
            observed_at: UnixMs(1),
            superseded_at: None,
        }
    }

    /// The design's promise (MD1.2 "done when"): every field has a policy; the match is
    /// exhaustive, so this checks the table's spot values and that entities line up.
    #[test]
    fn every_field_has_a_policy_and_its_entity() {
        let mut n = 0;
        for f in FieldId::all() {
            let _ = policy(f);
            assert_eq!(FieldId::parse(f.entity(), f.name()), Some(f), "{f:?}");
            n += 1;
        }
        assert!(n >= 30, "only {n} fields");
        assert_eq!(policy(FieldId::Track(TrackField::Title)), FieldPolicy::Printed);
        assert_eq!(policy(FieldId::Artist(ArtistField::Name)), FieldPolicy::Canonical);
        assert_eq!(policy(FieldId::Release(ReleaseField::Date)), FieldPolicy::FileFirst);
        assert_eq!(policy(FieldId::Recording(RecordingField::Isrc)), FieldPolicy::Union);
        assert_eq!(FieldId::parse(EntityKind::Track, "date"), None);
    }

    #[test]
    fn files_first_for_dates_musicbrainz_first_for_artist_names() {
        let date = FieldId::Release(ReleaseField::Date);
        let claims = [claim(date, "1985", Source::MusicBrainz), claim(date, "1985-09-16", Source::FileTag)];
        let c = consensus(date, &claims);
        assert_eq!(c.shown[0].source, Source::FileTag);
        assert!(c.disagreement, "two values: a badge");

        // A stream's row fills a gap and contradicts nobody.
        let streamed = claim(date, "2012", Source::BandcampStream);
        assert_eq!(consensus(date, std::slice::from_ref(&streamed)).shown[0].value, "2012");
        let c = [claim(date, "1985", Source::Catalogue), streamed];
        let c = consensus(date, &c);
        assert_eq!((c.shown[0].value.as_str(), c.disagreement), ("1985", false));

        let name = FieldId::Artist(ArtistField::Name);
        let claims = [claim(name, "Bush, Kate", Source::FileTag), claim(name, "Kate Bush", Source::MusicBrainz)];
        assert_eq!(consensus(name, &claims).shown[0].value, "Kate Bush");
        let with_user = [claims[0].clone(), claims[1].clone(), claim(name, "KATE", Source::User)];
        assert_eq!(consensus(name, &with_user).shown[0].source, Source::User);
    }

    /// One file of ten with a mistyped year doesn't date the album, however late it was read.
    #[test]
    fn an_albums_files_vote() {
        let date = FieldId::Release(ReleaseField::Date);
        let mut odd = claim(date, "1958", Source::FileTag);
        odd.observed_at = UnixMs(9);
        let claims = [claim(date, "1985", Source::FileTag), odd, claim(date, "1985", Source::FileTag)];
        let c = consensus(date, &claims);
        assert_eq!(c.shown[0].value, "1985");
        assert!(c.disagreement);
    }

    #[test]
    fn printed_fields_never_take_another_sources_value() {
        let title = FieldId::Track(TrackField::Title);
        let only_mb = [claim(title, "Tubular Bells, Part One", Source::MusicBrainz)];
        let c = consensus(title, &only_mb);
        assert_eq!(c.shown, Vec::<&Claim>::new());
        assert!(!c.disagreement, "printed fields show differences in the sources view, not as a badge");
    }

    #[test]
    fn unions_keep_every_value_and_superseded_claims_are_ignored() {
        let isrc = FieldId::Recording(RecordingField::Isrc);
        let mut old = claim(isrc, "GBAYE0601498", Source::Catalogue);
        old.superseded_at = Some(UnixMs(2));
        let claims =
            [claim(isrc, "GBAYE0601477", Source::FileTag), claim(isrc, "GBAYE0601477", Source::MusicBrainz), old];
        let c = consensus(isrc, &claims);
        assert_eq!(c.shown.len(), 1);
        assert!(!c.disagreement);
        let stream = FieldId::Track(TrackField::StreamLength);
        let evidence = [claim(stream, "200000", Source::YouTube)];
        assert_eq!(consensus(stream, &evidence).shown, Vec::<&Claim>::new());
    }
}
