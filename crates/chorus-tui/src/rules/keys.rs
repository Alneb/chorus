//! The keys of the rules popup: what each does to [`Rules`], and what is asked of the server for it.

use chorus_client_core::smart_draft::{self, Draft};
use chorus_domain::id::PlaylistUid;
use chorus_domain::smart::{Meets, SmartRules};

use super::{Asked, Line, News, Pick, Rules};
use crate::action::Action;
use crate::app::{App, Overlay};

impl App {
    pub(crate) fn rule_key(&mut self, action: Action) {
        match action {
            Action::NewSmart => self.new_rules(),
            Action::RuleRemove => self.remove_rule(),
            _ => self.open_rules(),
        }
    }

    /// `b`: the rules that fill the open (or selected) playlist.
    fn open_rules(&mut self) {
        let open = self.playlist_page().map(|p| p.id);
        let listed = || self.playlist_list.selected().and_then(|i| self.library.playlists.get(i)).map(|p| p.id);
        let Some(p) = open.or_else(listed).and_then(|id| self.library.playlist(id)) else { return };
        let (id, name) = (p.id, p.name.clone());
        if !p.smart() {
            return self.say(format!("no rules fill {name}: its songs are put in by hand"));
        }
        if !p.mine {
            return self.say(format!("only the owner of {name} changes its rules"));
        }
        self.rules = Rules { playlist: Some((id, name)), ..Rules::default() };
        self.overlay = Some(Overlay::Rules);
        self.services().load_rules(id);
    }

    /// `B`: a new smart playlist; it is made when it is saved.
    fn new_rules(&mut self) {
        self.rules = Rules { draft: Some(Ok(Draft::of(&smart_draft::first()))), ..Rules::default() };
        self.rules.rows.select(Some(0));
        self.overlay = Some(Overlay::Rules);
        self.count_rules();
    }

    pub(crate) fn rules_news(&mut self, news: News) {
        match news {
            News::Are(id, got) => self.rules_arrived(id, got),
            News::Hold(of, holds) => self.rules_counted(&of, holds),
        }
    }

    /// Enter in the two popups that open one list from another.
    pub(crate) fn activate_browse(&mut self) {
        if self.overlay == Some(Overlay::Rules) { self.activate_rule() } else { self.activate_genre() }
    }

    fn rules_arrived(&mut self, id: PlaylistUid, got: Result<SmartRules, String>) {
        if self.rules.playlist.as_ref().is_none_or(|(p, _)| *p != id) {
            return;
        }
        self.rules.draft = Some(got.map(|r| Draft::of(&r)));
        self.rules.rows.select(Some(0));
        self.count_rules();
    }

    /// What some rules hold; an answer about rules changed since is dropped.
    fn rules_counted(&mut self, of: &SmartRules, holds: String) {
        if self.rules.rules().as_ref() == Some(of) {
            self.rules.holds = Some(holds);
        }
    }

    fn count_rules(&mut self) {
        self.rules.holds = None;
        if let Some(rules) = self.rules.rules() {
            self.services().count_rules(rules);
        }
    }

    /// Enter on a line, or on a choice.
    fn activate_rule(&mut self) {
        if let Some(pick) = self.rules.pick {
            if self.rules.choose(pick) {
                self.count_rules();
            }
            return;
        }
        let Some(line) = self.rules.selected() else { return };
        match line {
            Line::Meets => {
                if let Some(d) = self.rules.draft_mut() {
                    d.meets = if d.meets == Meets::All { Meets::Any } else { Meets::All };
                }
                self.count_rules();
            }
            Line::Rule(i) => {
                let row = self.rules.draft_mut().and_then(|d| d.rows.get(i).cloned());
                if let Some(row) = row {
                    self.rules.write(Some(i), row);
                }
            }
            Line::Add => self.rules.open_pick(Pick::About),
            Line::Order => self.rules.open_pick(Pick::Order),
            Line::Limit => {
                let now = self.rules.draft_mut().map(|d| d.limit.clone()).unwrap_or_default();
                self.rules.asked = Some((Asked::Limit, now));
            }
            Line::Save => self.save_rules(),
        }
    }

    fn remove_rule(&mut self) {
        if self.rules.remove() {
            self.count_rules();
        }
    }

    fn save_rules(&mut self) {
        let Some(rules) = self.rules.rules() else {
            return self.say("a smart playlist needs at least one rule".into());
        };
        let Some((id, name)) = self.rules.playlist.clone() else {
            self.rules.asked = Some((Asked::Name, String::new()));
            return;
        };
        self.overlay = None;
        self.say(format!("filling {name}…"));
        self.services().save_rules(id, name, rules);
    }

    /// Enter in the popup's box.
    pub(crate) fn answer_rule(&mut self) {
        if let Some((Asked::Name, name)) = &self.rules.asked {
            let name = name.trim().to_owned();
            let Some(rules) = self.rules.rules().filter(|_| !name.is_empty()) else {
                return self.say("the playlist needs a name".into());
            };
            self.overlay = None;
            self.say(format!("making {name}…"));
            return self.services().make_smart(name, rules);
        }
        match self.rules.answer() {
            Ok(true) => self.count_rules(),
            Ok(false) => {}
            Err(why) => self.say(why.into()),
        }
    }
}
