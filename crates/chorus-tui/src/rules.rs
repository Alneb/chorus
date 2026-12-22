//! The rules of a smart playlist [G-117] (`b` on one, `B` for a new one): client-core's editor rows
//! ([`chorus_client_core::smart_draft`]), one line each. Enter on a line opens its choices or its box; a
//! rule goes into the list only once it is complete, so what is shown can always be saved.

use chorus_client_core::smart_draft::{About, Draft, Fields, HOWS, ORDERS, Row};
use chorus_domain::id::PlaylistUid;
use chorus_domain::smart::SmartRules;
use ratatui::widgets::ListState;

mod keys;

/// What the server answered.
#[derive(Debug)]
pub enum News {
    Are(PlaylistUid, Result<SmartRules, String>),
    /// The songs these rules hold now.
    Hold(SmartRules, String),
}

/// A line of the popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Meets,
    Rule(usize),
    Add,
    Order,
    Limit,
    Save,
}

/// A list of choices open in place of the lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    About,
    How,
    /// The two answers of a yes-or-no rule.
    Which,
    Order,
}

/// What the open box is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Text,
    Range,
    Days,
    Limit,
    Name,
}

impl Asked {
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Text => "Enter: done. Case and accents don't count. Esc: leave it.",
            Self::Range => "From - to, both counted in: 1990-1999, 4- (or more), -3 (at most), 5. Esc: leave it.",
            Self::Days => "How many days. Esc: leave it.",
            Self::Limit => "How many songs at most; empty: all of them. Esc: leave it.",
            Self::Name => "The new playlist's name. Enter makes it. Esc: back to the rules.",
        }
    }
}

/// A rule being written: its place in the list (`None`: a new one) and what it says so far.
type Written = (Option<usize>, Row);

#[derive(Debug, Default)]
pub struct Rules {
    /// Whose rules; `None`: a playlist still to be made.
    pub playlist: Option<(PlaylistUid, String)>,
    /// `None` while reading.
    pub draft: Option<Result<Draft, String>>,
    pub pick: Option<Pick>,
    pub asked: Option<(Asked, String)>,
    written: Option<Written>,
    /// "12 songs: Archangel, Near Dark, Homeless…", or why there is no answer.
    pub holds: Option<String>,
    /// The selection: of the choices while [`Rules::pick`] is open, else of the lines.
    pub rows: ListState,
    /// The line to come back to from the choices.
    line: usize,
}

impl Rules {
    pub fn lines(&self) -> Vec<Line> {
        let Some(Ok(draft)) = &self.draft else { return Vec::new() };
        let rules = (0..draft.rows.len()).map(Line::Rule);
        [Line::Meets].into_iter().chain(rules).chain([Line::Add, Line::Order, Line::Limit, Line::Save]).collect()
    }

    /// The open choices, in words, and which is the one now.
    pub fn choices(&self) -> (Vec<&'static str>, Option<usize>) {
        let Some(pick) = self.pick else { return (Vec::new(), None) };
        let row = self.written.as_ref().map(|(_, r)| r);
        match pick {
            Pick::About => (About::ALL.iter().map(|a| a.name()).collect(), None),
            Pick::How => {
                (HOWS.iter().map(|(_, w)| *w).collect(), row.and_then(|r| HOWS.iter().position(|(h, _)| *h == r.how)))
            }
            Pick::Which => {
                let Some(row) = row else { return (Vec::new(), None) };
                match row.about.fields() {
                    Fields::Either { yes, no } | Fields::Days { yes, no } => {
                        (vec![yes, no], Some(usize::from(!row.yes)))
                    }
                    Fields::Text | Fields::Range => (Vec::new(), None),
                }
            }
            Pick::Order => {
                let now = self.draft.as_ref().and_then(|d| d.as_ref().ok()).map(|d| d.order);
                (ORDERS.iter().map(|(_, w)| *w).collect(), ORDERS.iter().position(|(o, _)| Some(*o) == now))
            }
        }
    }

    /// The rows the selection moves over, and how many.
    pub fn moving(&mut self) -> (&mut ListState, usize) {
        let n = if self.pick.is_some() { self.choices().0.len() } else { self.lines().len() };
        (&mut self.rows, n)
    }

    /// The rules as they stand; `None` while reading, or with no rule left.
    pub fn rules(&self) -> Option<SmartRules> {
        self.draft.as_ref()?.as_ref().ok()?.rules()
    }

    fn draft_mut(&mut self) -> Option<&mut Draft> {
        self.draft.as_mut()?.as_mut().ok()
    }

    fn selected(&self) -> Option<Line> {
        self.lines().get(self.rows.selected()?).copied()
    }

    /// What the line about the rule being written is called ("Year", "Artist is not").
    pub fn title(&self) -> String {
        let about = self.written.as_ref().map(|(_, r)| r.about.name());
        match (self.pick, &self.asked, about) {
            (Some(Pick::About), ..) => "Songs by their…".to_owned(),
            (Some(Pick::Order), ..) => "Sorted by".to_owned(),
            (_, Some((Asked::Limit, _)), _) => "At most this many songs".to_owned(),
            (None, None, _) | (_, _, None) => match &self.playlist {
                Some((_, name)) => format!("The rules of {name}"),
                None => "A new smart playlist".to_owned(),
            },
            (_, _, Some(name)) => name.to_owned(),
        }
    }

    fn open_pick(&mut self, pick: Pick) {
        if self.pick.is_none() {
            self.line = self.rows.selected().unwrap_or(0);
        }
        self.pick = Some(pick);
        self.rows.select(Some(self.choices().1.unwrap_or(0)));
    }

    /// Back to the lines, on the one left; `false`: they were showing.
    pub fn back(&mut self) -> bool {
        let boxed = self.asked.take().is_some();
        let picking = self.pick.take().is_some();
        if picking {
            self.rows.select(Some(self.line));
        }
        self.written = None;
        boxed || picking
    }

    /// Ask for what a rule needs, the first thing first.
    fn write(&mut self, at: Option<usize>, row: Row) {
        let fields = row.about.fields();
        let range = match (row.from.trim(), row.to.trim()) {
            ("", "") => String::new(),
            (from, to) if from == to => from.to_owned(),
            (from, to) => format!("{from}-{to}"),
        };
        self.written = Some((at, row));
        match fields {
            Fields::Text => self.open_pick(Pick::How),
            Fields::Range => self.asked = Some((Asked::Range, range)),
            Fields::Either { .. } | Fields::Days { .. } => self.open_pick(Pick::Which),
        }
    }

    /// The rule written goes into the list, when it is complete.
    fn keep(&mut self) -> bool {
        let Some((at, row)) = self.written.clone() else { return false };
        if row.rule().is_none() {
            return false;
        }
        let Some(draft) = self.draft_mut() else { return false };
        let i = at.unwrap_or(draft.rows.len());
        match draft.rows.get_mut(i) {
            Some(old) => *old = row,
            None => draft.rows.push(row),
        }
        self.back();
        self.rows.select(Some(i + 1));
        true
    }

    /// Enter on a choice; `true`: the rules changed.
    fn choose(&mut self, pick: Pick) -> bool {
        let Some(i) = self.rows.selected() else { return false };
        match pick {
            Pick::About => {
                self.back();
                if let Some(about) = About::ALL.get(i) {
                    self.write(None, Row::blank(*about));
                }
                false
            }
            Pick::Order => {
                let (Some((order, _)), Some(draft)) = (ORDERS.get(i), self.draft_mut()) else { return false };
                draft.order = *order;
                self.back()
            }
            Pick::How => {
                let Some((_, row)) = &mut self.written else { return false };
                row.how = HOWS.get(i).map_or(row.how, |(h, _)| *h);
                self.asked = Some((Asked::Text, row.text.clone()));
                false
            }
            Pick::Which => {
                let Some((_, row)) = &mut self.written else { return false };
                row.yes = i == 0;
                if matches!(row.about.fields(), Fields::Days { .. }) {
                    self.asked = Some((Asked::Days, row.days.clone()));
                    return false;
                }
                self.keep()
            }
        }
    }

    /// Enter in the box: `Ok(true)` when the rules changed, `Err` says what is wrong and it stays open.
    fn answer(&mut self) -> Result<bool, &'static str> {
        let Some((asked, typed)) = self.asked.clone() else { return Ok(false) };
        let typed = typed.trim().to_owned();
        if asked == Asked::Limit {
            let Some(draft) = self.draft_mut() else { return Ok(false) };
            let before = std::mem::replace(&mut draft.limit, typed);
            if !draft.rows.is_empty() && draft.rules().is_none() {
                draft.limit = before;
                return Err("1 to 5000 songs, or nothing for all of them");
            }
            return Ok(self.back());
        }
        if let Some((_, row)) = &mut self.written {
            match asked {
                Asked::Text => row.text = typed,
                Asked::Days => row.days = typed,
                Asked::Range => {
                    let (from, to) = typed.split_once('-').unwrap_or((&typed, &typed));
                    (row.from, row.to) = (from.trim().to_owned(), to.trim().to_owned());
                }
                Asked::Limit | Asked::Name => {}
            }
        }
        if self.keep() { Ok(true) } else { Err("that isn't complete: see what the line above asks for") }
    }

    /// `x`: the selected rule goes.
    fn remove(&mut self) -> bool {
        let Some(Line::Rule(i)) = self.selected().filter(|_| self.pick.is_none()) else { return false };
        self.draft_mut().is_some_and(|d| {
            d.rows.remove(i);
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chorus_client_core::smart_draft;
    use chorus_domain::smart::{Rule, SmartOrder, Text};

    fn open() -> Rules {
        let mut r = Rules { draft: Some(Ok(Draft::of(&smart_draft::first()))), ..Rules::default() };
        r.rows.select(Some(0));
        r
    }

    fn add(r: &mut Rules, about: About) {
        r.open_pick(Pick::About);
        r.rows.select(About::ALL.iter().position(|a| *a == about));
        assert!(!r.choose(Pick::About));
    }

    fn typed(r: &mut Rules, text: &str) -> Result<bool, &'static str> {
        r.asked.as_mut().unwrap().1 = text.to_owned();
        r.answer()
    }

    #[test]
    fn each_kind_of_rule_asks_for_what_it_needs() {
        let mut r = open();
        add(&mut r, About::Artist);
        assert_eq!(r.pick, Some(Pick::How));
        r.rows.select(Some(1));
        r.choose(Pick::How);
        assert!(typed(&mut r, " ").is_err(), "a name rule needs a text");
        assert_eq!(typed(&mut r, "Burial"), Ok(true));
        add(&mut r, About::Year);
        assert!(typed(&mut r, "1999-1990").is_err());
        assert_eq!(typed(&mut r, "1990-"), Ok(true));
        add(&mut r, About::Stars);
        assert_eq!(typed(&mut r, "5"), Ok(true));
        add(&mut r, About::Heard);
        r.rows.select(Some(1));
        r.choose(Pick::Which);
        assert_eq!(typed(&mut r, "90"), Ok(true));
        add(&mut r, About::Lossless);
        r.rows.select(Some(0));
        assert!(r.choose(Pick::Which));
        assert_eq!(
            r.rules().unwrap().rules[1..],
            [
                Rule::Artist { how: Text::IsNot, text: "Burial".into() },
                Rule::Year { from: Some(1990), to: None },
                Rule::Stars { from: Some(5), to: Some(5) },
                Rule::Heard { within_days: 90, yes: false },
                Rule::Lossless { yes: true },
            ]
        );
        assert_eq!(r.selected(), Some(Line::Rule(5)), "the selection is on the new rule");
    }

    #[test]
    fn a_rule_left_half_written_changes_nothing() {
        let mut r = open();
        let before = r.rules();
        add(&mut r, About::Artist);
        r.choose(Pick::How);
        assert!(r.back());
        assert_eq!((r.rules(), r.back()), (before, false));
    }

    #[test]
    fn the_order_the_limit_and_the_last_rule() {
        let mut r = open();
        r.open_pick(Pick::Order);
        assert_eq!(r.choices().1, r.rows.selected(), "it opens on the order in effect");
        r.rows.select(ORDERS.iter().position(|(o, _)| *o == SmartOrder::Random));
        assert!(r.choose(Pick::Order));
        r.asked = Some((Asked::Limit, String::new()));
        assert!(typed(&mut r, "none").is_err());
        assert_eq!(typed(&mut r, "50"), Ok(true));
        assert_eq!(r.rules().map(|r| (r.order, r.limit)), Some((SmartOrder::Random, Some(50))));
        r.rows.select(Some(1));
        assert!(r.remove());
        assert_eq!(r.rules(), None, "no rule left: nothing to save");
        assert!(!r.remove(), "the line under it is no rule");
    }
}
