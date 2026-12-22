//! Which file plays when a song has several: for everything, or only for an album or an artist.

use std::sync::Arc;

use chorus_client_core::copy_rules::{prefer_label, rule_for, set};
use chorus_client_core::format::capital;
use chorus_domain::copy_rule::Network;
use chorus_wire::per_user::{CopyRuleDto, PreferDto, RuleTargetDto};

use crate::app::Chorus;
use crate::live::Live;
use crate::shelf::Shelf;
use crate::views::{Place, Trouble};

/// What a phone offers. A rule of another kind, made elsewhere, is added to them while it stands.
const OFFERED: [Option<PreferDto>; 4] =
    [None, Some(PreferDto::Lossless), Some(PreferDto::Smallest), Some(PreferDto::Stream)];

/// The choices for one thing, or for everything.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CopyRules {
    pub choices: Vec<String>,
    /// A place in `choices`.
    pub now: u32,
    /// Asked about everything: the rules that hold for less, and win there.
    pub narrower: Vec<CopyRule>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CopyRule {
    pub id: String,
    /// The album or the artist it is for.
    pub name: String,
    pub note: String,
}

#[uniffi::export]
impl Chorus {
    /// `place`: an album, an edition or an artist; `None`: everything.
    pub async fn copy_rules(self: Arc<Self>, place: Option<Place>) -> Result<CopyRules, Trouble> {
        let live = self.signed_in()?;
        let target = target(place.as_ref())?;
        self.on_core(async move { Ok(seen(&live.shelf(), &rules(&live).await?, target)) }).await
    }

    /// Choose one of the choices; what they are then.
    pub async fn set_copy_rule(self: Arc<Self>, place: Option<Place>, choice: u32) -> Result<CopyRules, Trouble> {
        let live = self.signed_in()?;
        let target = target(place.as_ref())?;
        self.on_core(async move {
            // The one past the offered ones is the rule that stands already.
            let Some(prefer) = OFFERED.get(choice as usize) else {
                return Ok(seen(&live.shelf(), &rules(&live).await?, target));
            };
            let now = set(&live.session.client, target, prefer.clone()).await.map_err(Trouble::of)?;
            Ok(seen(&live.shelf(), &now, target))
        })
        .await
    }

    /// Take a narrower rule away.
    pub async fn drop_copy_rule(self: Arc<Self>, rule: String) -> Result<CopyRules, Trouble> {
        let live = self.signed_in()?;
        let id = rule.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            live.session.client.api().delete_copy_rule(id).await.map_err(Trouble::of)?;
            Ok(seen(&live.shelf(), &rules(&live).await?, RuleTargetDto::All))
        })
        .await
    }
}

async fn rules(live: &Live) -> Result<Vec<CopyRuleDto>, Trouble> {
    live.session.client.api().copy_rules().await.map_err(Trouble::of)
}

fn target(place: Option<&Place>) -> Result<RuleTargetDto, Trouble> {
    match place {
        None => Ok(RuleTargetDto::All),
        Some(Place::Album { id }) => Ok(RuleTargetDto::Album { album: id.parse().map_err(Trouble::of)? }),
        Some(Place::Artist { id }) => Ok(RuleTargetDto::Artist { artist: id.parse().map_err(Trouble::of)? }),
        Some(Place::Edition { id, .. }) => Ok(RuleTargetDto::Edition { edition: id.parse().map_err(Trouble::of)? }),
        Some(_) => Err(Trouble::of("only an album or an artist has files of its own to choose")),
    }
}

fn seen(shelf: &Shelf, rules: &[CopyRuleDto], target: RuleTargetDto) -> CopyRules {
    let standing = rule_for(rules, target).map(|r| r.prefer.clone());
    let mut choices: Vec<_> = OFFERED.iter().map(|p| p.as_ref().map_or("The best one".to_owned(), wish)).collect();
    let now = OFFERED.iter().position(|p| *p == standing).unwrap_or_else(|| {
        choices.extend(standing.as_ref().map(wish));
        OFFERED.len()
    });
    let narrower = |r: &&CopyRuleDto| target == RuleTargetDto::All && rule_for(rules, target) != Some(*r);
    CopyRules {
        choices,
        now: u32::try_from(now).unwrap_or(0),
        narrower: rules.iter().filter(narrower).map(|r| rule(shelf, r)).collect(),
    }
}

fn wish(prefer: &PreferDto) -> String {
    format!("{} first", capital(&prefer_label(prefer)))
}

fn rule(shelf: &Shelf, r: &CopyRuleDto) -> CopyRule {
    let library = &shelf.library;
    let album = |id| library.album(id).map(|a| a.title.clone());
    let name = match r.target {
        RuleTargetDto::All => Some("Everything".to_owned()),
        RuleTargetDto::Album { album: id } => album(id),
        RuleTargetDto::Edition { edition } => library.by_edition.get(&edition).and_then(|a| album(*a)),
        RuleTargetDto::Artist { artist } => {
            library.artists.iter().chain(&library.elsewhere).find(|a| a.id == artist).map(|a| a.name.clone())
        }
    };
    let place = match r.network {
        Network::Any => "",
        Network::Wifi => ", on Wi-Fi",
        Network::Mobile => ", on mobile data",
    };
    CopyRule {
        id: r.id.to_string(),
        name: name.unwrap_or_else(|| "No longer in the library".to_owned()),
        note: format!("{}{place}", wish(&r.prefer)),
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::id::Uid;

    use super::*;

    fn rule(target: RuleTargetDto, network: Network, prefer: PreferDto) -> CopyRuleDto {
        CopyRuleDto { id: Uid::from_u128(1), target, network, prefer }
    }

    #[test]
    fn a_rule_made_elsewhere_is_shown_and_the_narrower_ones_are_listed() {
        let artist = RuleTargetDto::Artist { artist: Uid::from_u128(9) };
        let rules = [
            rule(RuleTargetDto::All, Network::Any, PreferDto::Codec { codec: Codec::Opus }),
            rule(RuleTargetDto::All, Network::Mobile, PreferDto::Smallest),
            rule(artist, Network::Any, PreferDto::Lossless),
        ];
        let all = seen(&Shelf::default(), &rules, RuleTargetDto::All);
        assert_eq!((all.now, all.choices.last().map(String::as_str)), (4, Some("OPUS first")));
        let notes: Vec<_> = all.narrower.iter().map(|r| r.note.as_str()).collect();
        assert_eq!(notes, ["The smallest first, on mobile data", "Lossless first"]);
        let one = seen(&Shelf::default(), &rules, artist);
        assert_eq!((one.now, one.choices.len(), one.narrower.len()), (1, 4, 0));
        assert_eq!(seen(&Shelf::default(), &[], RuleTargetDto::All).now, 0);
    }

    #[test]
    fn a_playlist_has_no_files_of_its_own() {
        assert!(target(Some(&Place::Loved)).is_err());
    }
}
