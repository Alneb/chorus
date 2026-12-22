//! Smart playlists on the phone: client-core's editor rows ([`chorus_client_core::smart_draft`]) for Kotlin,
//! which shows them and sends them back. Choices are places in the lists of [`RuleWords`].

use std::sync::Arc;

use chorus_client_core::format::plural;
use chorus_client_core::smart_draft::{self, About, Draft, Fields, HOWS, ORDERS, Row};
use chorus_domain::id::PlaylistUid;
use chorus_domain::playlist::PlaylistKind;
use chorus_domain::smart::Meets;
use chorus_wire::playlists::PlaylistPatch;

use crate::app::Chorus;
use crate::lists::changed;
use crate::views::Trouble;

/// The fields a rule about something has.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum RuleFields {
    /// `how` and `text`.
    Text,
    /// `from` and `to`; either may stay empty.
    Range,
    /// `yes`, in these words.
    Either { yes: String, no: String },
    /// The same, within `days`.
    Days { yes: String, no: String },
}

/// Something a rule can ask about.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RuleAbout {
    pub name: String,
    pub fields: RuleFields,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RuleWords {
    pub abouts: Vec<RuleAbout>,
    pub hows: Vec<String>,
    pub orders: Vec<String>,
}

/// One rule as it is edited; only the fields its `about` has count.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RuleRow {
    pub about: u32,
    pub how: u32,
    pub text: String,
    pub from: String,
    pub to: String,
    pub yes: bool,
    pub days: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RuleDraft {
    /// One rule is enough, or all of them have to be met.
    pub any: bool,
    pub rows: Vec<RuleRow>,
    pub order: u32,
    /// At most this many songs; empty: all.
    pub limit: String,
}

fn place<T: PartialEq>(all: impl IntoIterator<Item = T>, one: &T) -> u32 {
    all.into_iter().position(|x| x == *one).and_then(|i| u32::try_from(i).ok()).unwrap_or(0)
}

fn at<T: Copy>(all: &[T], place: u32) -> Option<T> {
    usize::try_from(place).ok().and_then(|i| all.get(i)).copied()
}

fn row(r: &Row) -> RuleRow {
    RuleRow {
        about: place(About::ALL, &r.about),
        how: place(HOWS.map(|(h, _)| h), &r.how),
        text: r.text.clone(),
        from: r.from.clone(),
        to: r.to.clone(),
        yes: r.yes,
        days: r.days.clone(),
    }
}

fn row_back(r: &RuleRow) -> Option<Row> {
    Some(Row {
        about: at(&About::ALL, r.about)?,
        how: at(&HOWS, r.how)?.0,
        text: r.text.clone(),
        from: r.from.clone(),
        to: r.to.clone(),
        yes: r.yes,
        days: r.days.clone(),
    })
}

fn draft(d: &Draft) -> RuleDraft {
    RuleDraft {
        any: d.meets == Meets::Any,
        rows: d.rows.iter().map(row).collect(),
        order: place(ORDERS.map(|(o, _)| o), &d.order),
        limit: d.limit.clone(),
    }
}

fn draft_back(d: &RuleDraft) -> Option<Draft> {
    Some(Draft {
        meets: if d.any { Meets::Any } else { Meets::All },
        rows: d.rows.iter().map(row_back).collect::<Option<_>>()?,
        order: at(&ORDERS, d.order)?.0,
        limit: d.limit.clone(),
    })
}

fn rules(d: &RuleDraft) -> Result<chorus_domain::smart::SmartRules, Trouble> {
    draft_back(d).and_then(|d| d.rules()).ok_or_else(|| Trouble::of("A rule or the number of songs isn’t complete."))
}

/// What there is to choose from.
#[uniffi::export]
pub fn rule_words() -> RuleWords {
    let fields = |a: About| match a.fields() {
        Fields::Text => RuleFields::Text,
        Fields::Range => RuleFields::Range,
        Fields::Either { yes, no } => RuleFields::Either { yes: yes.to_owned(), no: no.to_owned() },
        Fields::Days { yes, no } => RuleFields::Days { yes: yes.to_owned(), no: no.to_owned() },
    };
    RuleWords {
        abouts: About::ALL.iter().map(|a| RuleAbout { name: a.name().to_owned(), fields: fields(*a) }).collect(),
        hows: HOWS.iter().map(|(_, w)| (*w).to_owned()).collect(),
        orders: ORDERS.iter().map(|(_, w)| (*w).to_owned()).collect(),
    }
}

/// A new rule about something, to be filled in.
#[uniffi::export]
pub fn blank_rule(about: u32) -> RuleRow {
    row(&Row::blank(at(&About::ALL, about).unwrap_or(About::Artist)))
}

/// "Artist is not Burial"; `None` while the rule isn't complete.
#[uniffi::export]
pub fn rule_line(rule: &RuleRow) -> Option<String> {
    row_back(rule).filter(|r| r.rule().is_some()).map(|r| r.line())
}

#[uniffi::export]
impl Chorus {
    /// A new smart playlist, which starts with the loved songs; its id.
    pub async fn make_smart_playlist(self: Arc<Self>, name: String) -> Result<String, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            let made = api.create_smart_playlist(name.trim(), smart_draft::first()).await.map_err(Trouble::of)?;
            if made.kind != PlaylistKind::Smart {
                // A server from before smart playlists made an ordinary one: taken back.
                api.delete_playlist(made.id).await.map_err(Trouble::of)?;
                return Err(Trouble::of("This server is too old for smart playlists. They need chorus 0.0.13."));
            }
            changed(&live).await;
            Ok(made.id.to_string())
        })
        .await
    }

    /// The rules of a smart playlist, to edit.
    pub async fn playlist_rules(self: Arc<Self>, playlist: String) -> Result<RuleDraft, Trouble> {
        let live = self.signed_in()?;
        let id: PlaylistUid = playlist.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let detail = live.session.client.api().playlist(id).await.map_err(Trouble::of)?;
            let rules = detail.rules.ok_or_else(|| Trouble::of("No rules fill this playlist."))?;
            Ok(draft(&Draft::of(&rules)))
        })
        .await
    }

    /// The songs these rules would hold now: "12 songs: Archangel, Near Dark, Homeless…".
    pub async fn preview_rules(self: Arc<Self>, draft: RuleDraft) -> Result<String, Trouble> {
        let live = self.signed_in()?;
        let rules = rules(&draft)?;
        self.on_core(async move {
            let seen = live.session.client.api().preview_smart_playlist(&rules).await.map_err(Trouble::of)?;
            let first: Vec<_> = seen.first.iter().take(3).map(|t| t.title.as_str()).collect();
            let more = if seen.songs > 3 { "…" } else { "" };
            let songs = plural(usize::try_from(seen.songs).unwrap_or(usize::MAX), "song");
            Ok(if first.is_empty() { songs } else { format!("{songs}: {}{more}", first.join(", ")) })
        })
        .await
    }

    pub async fn change_rules(self: Arc<Self>, playlist: String, draft: RuleDraft) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id: PlaylistUid = playlist.parse().map_err(Trouble::of)?;
        let patch = PlaylistPatch { rules: Some(rules(&draft)?), ..PlaylistPatch::default() };
        self.on_core(async move {
            live.session.client.api().patch_playlist(id, &patch).await.map_err(Trouble::of)?;
            changed(&live).await;
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_comes_back_from_kotlin_as_it_went() {
        let mut there = draft(&Draft::of(&smart_draft::first()));
        assert_eq!(rules(&there).ok(), Some(smart_draft::first()));
        let words = rule_words();
        assert_eq!((words.abouts.len(), words.abouts[5].name.as_str()), (14, "Year"));
        let year = blank_rule(5);
        assert_eq!(rule_line(&year), None);
        there.rows.push(RuleRow { from: "1990".into(), ..year });
        assert_eq!(rule_line(&there.rows[1]).as_deref(), Some("Year: 1990 or more"));
        assert_eq!(rules(&there).map(|r| r.rules.len()).ok(), Some(2));
        there.order = 99;
        assert!(rules(&there).is_err());
    }
}
