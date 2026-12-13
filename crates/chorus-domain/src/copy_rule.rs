//! Which copy of a track plays for a user (design/COPY-RULES.md): a song pin, else rules by
//! format, source or "stream" at four levels (edition, album, artist, everything) and per
//! network, else the default pick. [`resolve`] is the whole decision, pure, so it is tested here
//! and shared by every place a copy is chosen (the streams, play recording, copy lists).

use crate::asset::Provenance;
use crate::audio::{AudioClass, Codec};
use crate::entity::{Artist, Release, ReleaseGroup};
use crate::id::Id;

crate::wire_enum! {
    /// The network a client is on when it asks for a stream. `any`: it didn't say (Subsonic
    /// apps, the web), and only rules for every network apply.
    #[derive(Default)]
    pub enum Network {
        #[default]
        Any = "any",
        Wifi = "wifi",
        Mobile = "mobile",
    }
}

crate::wire_enum! {
    /// How wide a copy rule reaches. Narrower wins: edition, then album, then artist, then all.
    pub enum RuleLevel {
        Edition = "edition",
        Album = "album",
        Artist = "artist",
        All = "all",
    }
}

/// What a rule reaches: one edition, an album (every edition), an artist, or everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleTarget {
    Edition(Id<Release>),
    Album(Id<ReleaseGroup>),
    Artist(Id<Artist>),
    All,
}

impl RuleTarget {
    pub const fn level(self) -> RuleLevel {
        match self {
            Self::Edition(_) => RuleLevel::Edition,
            Self::Album(_) => RuleLevel::Album,
            Self::Artist(_) => RuleLevel::Artist,
            Self::All => RuleLevel::All,
        }
    }
}

/// What a rule prefers among a track's copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prefer {
    /// Copies in this codec.
    Codec(Codec),
    /// Lossless copies.
    Lossless,
    /// The smallest copy (the lowest bitrate), whatever its format.
    Smallest,
    /// Copies that came this way (a rip, a download…). This, never a folder, is how a rule says
    /// "my CD rips first": a copy's origin survives the library's reorganisation (owner, session 009).
    Provenance(Provenance),
    /// A streamed or cached copy over an owned file ("stream, don't use mine"; M8).
    Stream,
}

/// Where a copy is held (`copy.kind`), as far as the rules care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    Owned,
    Streamed,
}

/// A copy of the track that can play, as the resolver sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: i64,
    pub codec: Codec,
    pub bitrate_kbps: Option<u32>,
    pub provenance: Provenance,
    pub held: Held,
    /// `copy.pick_rank`: the default order, higher first.
    pub rank: i64,
}

/// One of the user's rules that reaches this track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub level: RuleLevel,
    pub network: Network,
    pub prefer: Prefer,
}

impl Prefer {
    fn matches(&self, c: &Candidate) -> bool {
        match self {
            Self::Codec(k) => c.codec == *k,
            Self::Lossless => c.codec.class() == AudioClass::Lossless,
            Self::Smallest => true,
            Self::Provenance(p) => c.provenance == *p,
            Self::Stream => c.held == Held::Streamed,
        }
    }

    /// The copy this rule picks among `copies`, if it matches any.
    fn pick(&self, copies: &[Candidate]) -> Option<i64> {
        let matching = copies.iter().filter(|c| self.matches(c));
        let best = if *self == Self::Smallest {
            // Unknown bitrates count as large: a "smallest" rule must not pick a FLAC without a tag.
            matching.min_by_key(|c| (c.bitrate_kbps.unwrap_or(u32::MAX), std::cmp::Reverse(c.rank), c.id))
        } else {
            matching.max_by_key(|c| (c.rank, std::cmp::Reverse(c.id)))
        };
        best.map(|c| c.id)
    }
}

const fn level_order(l: RuleLevel) -> u8 {
    match l {
        RuleLevel::Edition => 0,
        RuleLevel::Album => 1,
        RuleLevel::Artist => 2,
        RuleLevel::All => 3,
    }
}

/// The copy that plays: the pin when it can play, else the first rule (narrowest level; at a
/// level, this network's rule before an "any" one) that matches a copy, else the default pick.
/// While the track has an owned copy, only a `Stream` rule (or a pin) plays a stream: "prefer Opus"
/// chooses among the user's files, not against them.
/// `copies` are the track's playable copies; `None` when there are none.
pub fn resolve(copies: &[Candidate], pin: Option<i64>, rules: &[Rule], network: Network) -> Option<i64> {
    if let Some(p) = pin.filter(|p| copies.iter().any(|c| c.id == *p)) {
        return Some(p);
    }
    let mut own: Vec<Candidate> = copies.iter().filter(|c| c.held == Held::Owned).cloned().collect();
    if own.is_empty() {
        own = copies.to_vec();
    }
    let mut applicable: Vec<&Rule> = rules
        .iter()
        .filter(|r| r.network == Network::Any || (r.network == network && network != Network::Any))
        .collect();
    applicable.sort_by_key(|r| (level_order(r.level), r.network == Network::Any));
    applicable
        .iter()
        .find_map(|r| r.prefer.pick(if r.prefer == Prefer::Stream { copies } else { &own }))
        .or_else(|| own.iter().max_by_key(|c| (c.rank, std::cmp::Reverse(c.id))).map(|c| c.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(id: i64, codec: Codec, kbps: Option<u32>, provenance: Provenance) -> Candidate {
        let rank = i64::from(codec.class() == AudioClass::Lossless) << 50 | i64::from(kbps.unwrap_or(0));
        Candidate { id, codec, bitrate_kbps: kbps, provenance, held: Held::Owned, rank }
    }

    fn rule(level: RuleLevel, network: Network, prefer: Prefer) -> Rule {
        Rule { level, network, prefer }
    }

    fn copies() -> Vec<Candidate> {
        vec![
            copy(1, Codec::Opus, Some(160), Provenance::Download),
            copy(2, Codec::Flac, None, Provenance::Rip),
            copy(3, Codec::Mp3, Some(320), Provenance::Purchase),
        ]
    }

    #[test]
    fn a_stream_plays_only_when_asked_for_or_alone() {
        let stream = Candidate { held: Held::Streamed, ..copy(9, Codec::Opus, Some(900), Provenance::Stream) };
        let flac = copy(2, Codec::Flac, None, Provenance::Rip);
        let both = [stream.clone(), flac];
        let all = |prefer| [rule(RuleLevel::All, Network::Any, prefer)];
        assert_eq!(resolve(&both, None, &[], Network::Any), Some(2));
        assert_eq!(resolve(&both, None, &all(Prefer::Codec(Codec::Opus)), Network::Any), Some(2));
        assert_eq!(resolve(&both, None, &all(Prefer::Smallest), Network::Any), Some(2));
        assert_eq!(resolve(&both, None, &all(Prefer::Stream), Network::Any), Some(9));
        assert_eq!(resolve(&both, Some(9), &[], Network::Any), Some(9));
        assert_eq!(resolve(&[stream], None, &[], Network::Any), Some(9));
    }

    #[test]
    fn no_rules_play_the_default_pick_and_a_pin_beats_everything() {
        let c = copies();
        assert_eq!(resolve(&c, None, &[], Network::Any), Some(2), "lossless first");
        let all_opus = [rule(RuleLevel::Edition, Network::Any, Prefer::Codec(Codec::Opus))];
        assert_eq!(resolve(&c, Some(3), &all_opus, Network::Any), Some(3), "the pin");
        assert_eq!(resolve(&c, Some(99), &[], Network::Any), Some(2), "a pin that can't play is skipped");
        assert_eq!(resolve(&[], None, &[], Network::Any), None);
    }

    #[test]
    fn the_narrowest_matching_rule_wins_and_a_rule_matching_nothing_falls_through() {
        let c = copies();
        let rules = [
            rule(RuleLevel::All, Network::Any, Prefer::Smallest),
            rule(RuleLevel::Artist, Network::Any, Prefer::Codec(Codec::Mp3)),
            rule(RuleLevel::Album, Network::Any, Prefer::Codec(Codec::Wav)), // matches nothing
            rule(RuleLevel::Edition, Network::Any, Prefer::Provenance(Provenance::Rip)),
        ];
        assert_eq!(resolve(&c, None, &rules, Network::Any), Some(2), "the edition rule: my rips first");
        assert_eq!(resolve(&c, None, &rules[..3], Network::Any), Some(3), "the album rule falls through to the artist");
        assert_eq!(
            resolve(&c, None, &rules[..1], Network::Any),
            Some(1),
            "smallest: 160 kbps; an untagged FLAC isn't small"
        );
        let prov = [rule(RuleLevel::All, Network::Any, Prefer::Provenance(Provenance::Purchase))];
        assert_eq!(resolve(&c, None, &prov, Network::Any), Some(3));
        let stream = [rule(RuleLevel::All, Network::Any, Prefer::Stream)];
        assert_eq!(resolve(&c, None, &stream, Network::Any), Some(2), "nothing streamed yet: the default");
    }

    #[test]
    fn a_network_rule_applies_on_its_network_only_and_beats_an_any_rule_at_its_level() {
        let c = copies();
        let rules = [
            rule(RuleLevel::All, Network::Mobile, Prefer::Smallest),
            rule(RuleLevel::All, Network::Any, Prefer::Lossless),
        ];
        assert_eq!(resolve(&c, None, &rules, Network::Mobile), Some(1));
        assert_eq!(resolve(&c, None, &rules, Network::Wifi), Some(2));
        assert_eq!(resolve(&c, None, &rules, Network::Any), Some(2), "a client that doesn't say: 'any' rules only");
        // A narrower "any" rule still beats a wider network rule.
        let narrower = [rules[0].clone(), rule(RuleLevel::Album, Network::Any, Prefer::Codec(Codec::Mp3))];
        assert_eq!(resolve(&c, None, &narrower, Network::Mobile), Some(3));
    }
}
