//! What a new version brings, told once in a small window (docs/design/NEWS.md). The words are the web's
//! (web/src/lib/news.json), and so are the rules (web/src/lib/news.ts).

use serde::Deserialize;

use crate::app::Chorus;

const ALL: &str = include_str!("../../../../web/src/lib/news.json");
/// How [`Item::on`] calls this app.
const PHONE: &str = "phone";

#[derive(Debug, Clone, Deserialize)]
struct Release {
    version: String,
    title: String,
    lead: String,
    items: Vec<Item>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    icon: String,
    title: String,
    text: String,
    who: Option<Whose>,
    on: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Whose {
    /// Who may have files on the server.
    Adds,
    Listens,
}

/// One window.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WhatsNew {
    /// To remember as told.
    pub version: String,
    pub title: String,
    pub lead: String,
    pub items: Vec<NewThing>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NewThing {
    /// The name of a sign.
    pub icon: String,
    pub title: String,
    pub text: String,
}

#[uniffi::export]
impl Chorus {
    /// What to tell somebody whose phone last told of `seen`; `adds`: they may have files on the server.
    pub fn whats_new(&self, seen: Option<String>, adds: bool) -> Option<WhatsNew> {
        told(&all(), seen.as_deref(), adds)
    }
}

/// None that can be read says nothing; a test reads it.
fn all() -> Vec<Release> {
    serde_json::from_str(ALL).unwrap_or_default()
}

fn told(all: &[Release], seen: Option<&str>, adds: bool) -> Option<WhatsNew> {
    let last = all.iter().position(|r| Some(r.version.as_str()) == seen);
    // The oldest is the welcome, for who has seen nothing.
    let told = last.map_or(&all[..all.len().min(1)], |last| &all[last + 1..]);
    let newest = told.last()?;
    let mine = |i: &&Item| {
        i.who.is_none_or(|w| (w == Whose::Adds) == adds) && i.on.as_ref().is_none_or(|on| on.iter().any(|o| o == PHONE))
    };
    // The newest first: what came with a version that was skipped is still new.
    let items: Vec<_> = told
        .iter()
        .rev()
        .flat_map(|r| r.items.iter().filter(mine))
        .map(|i| NewThing { icon: i.icon.clone(), title: i.title.clone(), text: i.text.clone() })
        .collect();
    (!items.is_empty()).then(|| WhatsNew {
        version: newest.version.clone(),
        title: newest.title.clone(),
        lead: newest.lead.clone(),
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everybody_is_welcomed_once_and_told_only_what_they_can_use() {
        let all: Vec<Release> = serde_json::from_str(ALL).unwrap();
        for adds in [true, false] {
            let news = told(&all, None, adds).unwrap();
            assert!((3..=6).contains(&news.items.len()), "{}", news.items.len());
            assert_eq!(news.version, all[0].version);
        }
        assert_ne!(told(&all, None, true), told(&all, None, false));
        assert_eq!(told(&all, all.last().map(|r| r.version.as_str()), true), None);
    }

    #[test]
    fn a_version_that_was_skipped_is_told_too() {
        let release = |version: &str| Release {
            version: version.to_owned(),
            title: String::new(),
            lead: String::new(),
            items: vec![Item {
                icon: "mix".into(),
                title: version.to_owned(),
                text: String::new(),
                who: None,
                on: None,
            }],
        };
        let news = told(&["1", "2", "3"].map(release), Some("1"), true).unwrap();
        assert_eq!(news.items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["3", "2"]);
    }
}
