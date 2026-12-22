//! The user's general copy preference (COPY-RULES.md): which copy plays when a track has several,
//! as a client's one-line setting. The general rule is the one over everything on any network;
//! narrower rules (an edition, an album, an artist, a network) are counted, made elsewhere.

use chorus_domain::asset::Provenance;
use chorus_domain::audio::Codec;
use chorus_domain::copy_rule::Network;
use chorus_wire::per_user::{CopyRuleDto, CopyRuleIn, PreferDto, RuleTargetDto};

use crate::api::Failure;
use crate::client::Client;

/// What the setting steps through, `None` first (the server's automatic pick: lossless first).
pub const CHOICES: [Option<PreferDto>; 7] = [
    None,
    Some(PreferDto::Lossless),
    Some(PreferDto::Smallest),
    Some(PreferDto::Codec { codec: Codec::Opus }),
    Some(PreferDto::Codec { codec: Codec::Flac }),
    Some(PreferDto::Codec { codec: Codec::Mp3 }),
    Some(PreferDto::Provenance { provenance: Provenance::Rip }),
];

/// The rule for exactly this, whatever the network.
pub fn rule_for(rules: &[CopyRuleDto], target: RuleTargetDto) -> Option<&CopyRuleDto> {
    rules.iter().find(|r| r.target == target && r.network == Network::Any)
}

/// The general rule, if the user has one.
pub fn general(rules: &[CopyRuleDto]) -> Option<&CopyRuleDto> {
    rule_for(rules, RuleTargetDto::All)
}

/// The choice after (or before) the current general preference; a preference not among
/// [`CHOICES`] (made elsewhere) steps to the first one.
pub fn step(rules: &[CopyRuleDto], forward: bool) -> Option<PreferDto> {
    let now = general(rules).map(|r| r.prefer.clone());
    let n = CHOICES.len();
    let next = match CHOICES.iter().position(|c| *c == now) {
        Some(i) if forward => (i + 1) % n,
        Some(i) => (i + n - 1) % n,
        None => 0,
    };
    CHOICES[next].clone()
}

/// "lossless", "Opus", "CD rips".
pub fn prefer_label(p: &PreferDto) -> String {
    match p {
        PreferDto::Lossless => "lossless".to_owned(),
        PreferDto::Smallest => "the smallest".to_owned(),
        PreferDto::Codec { codec } => codec.as_str().to_uppercase(),
        PreferDto::Provenance { provenance: Provenance::Rip | Provenance::RipVerified } => "CD rips".to_owned(),
        PreferDto::Provenance { provenance } => format!("{} copies", provenance.as_str()),
        PreferDto::Stream => "streams".to_owned(),
    }
}

/// The setting's value: "lossless first · 2 narrower rules".
pub fn rules_line(rules: &[CopyRuleDto]) -> String {
    let head = general(rules)
        .map_or_else(|| "automatic (lossless first)".to_owned(), |r| format!("{} first", prefer_label(&r.prefer)));
    match rules.len() - usize::from(general(rules).is_some()) {
        0 => head,
        n => format!("{head} · {}", crate::format::plural(n, "narrower rule")),
    }
}

/// Set (or, `None`, remove) the preference for `target`; answers the user's rules as they are now.
pub async fn set(
    client: &Client,
    target: RuleTargetDto,
    prefer: Option<PreferDto>,
) -> Result<Vec<CopyRuleDto>, Failure> {
    let api = client.api();
    match prefer {
        Some(prefer) => {
            api.set_copy_rule(&CopyRuleIn { target, network: Network::Any, prefer }).await?;
        }
        None => {
            if let Some(r) = rule_for(&api.copy_rules().await?, target) {
                api.delete_copy_rule(r.id).await?;
            }
        }
    }
    api.copy_rules().await
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;

    use super::*;

    fn rule(target: RuleTargetDto, prefer: PreferDto) -> CopyRuleDto {
        CopyRuleDto { id: Uid::from_u128(1), target, network: Network::Any, prefer }
    }

    #[test]
    fn the_general_preference_steps_and_reads_well() {
        assert_eq!(step(&[], true), Some(PreferDto::Lossless));
        assert_eq!(step(&[], false), Some(PreferDto::Provenance { provenance: Provenance::Rip }));
        let rules = [
            rule(RuleTargetDto::All, PreferDto::Codec { codec: Codec::Opus }),
            rule(RuleTargetDto::Album { album: Uid::from_u128(2) }, PreferDto::Lossless),
        ];
        assert_eq!(step(&rules, true), Some(PreferDto::Codec { codec: Codec::Flac }));
        assert_eq!(rules_line(&rules), "OPUS first · 1 narrower rule");
        assert_eq!(rules_line(&rules[1..]), "automatic (lossless first) · 1 narrower rule");
        // A preference made elsewhere (streams) steps to the first choice.
        assert_eq!(step(&[rule(RuleTargetDto::All, PreferDto::Stream)], true), None);
    }
}
