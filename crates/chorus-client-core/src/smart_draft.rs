//! A smart playlist's rules as an editor shows them: every rule is one row of plain fields, and becomes the
//! server's rule ([`chorus_domain::smart`]) once it is complete. The web's twin is `web/src/lib/smart.ts`.

use chorus_domain::smart::{Meets, Rule, SmartOrder, SmartRules, Text};

/// What a rule asks about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum About {
    Artist,
    Album,
    Title,
    Genre,
    Composer,
    Year,
    Loved,
    Stars,
    Plays,
    Heard,
    Added,
    Minutes,
    Owned,
    Lossless,
}

/// The fields a row of it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fields {
    /// [`Row::how`] and [`Row::text`].
    Text,
    /// [`Row::from`] and [`Row::to`]; either may stay empty.
    Range,
    /// [`Row::yes`], in these words.
    Either { yes: &'static str, no: &'static str },
    /// The same, within [`Row::days`].
    Days { yes: &'static str, no: &'static str },
}

impl About {
    pub const ALL: [Self; 14] = [
        Self::Artist,
        Self::Album,
        Self::Title,
        Self::Genre,
        Self::Composer,
        Self::Year,
        Self::Loved,
        Self::Stars,
        Self::Plays,
        Self::Heard,
        Self::Added,
        Self::Minutes,
        Self::Owned,
        Self::Lossless,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Artist => "Artist",
            Self::Album => "Album",
            Self::Title => "Title",
            Self::Genre => "Genre",
            Self::Composer => "Composer",
            Self::Year => "Year",
            Self::Loved => "Love",
            Self::Stars => "Your stars",
            Self::Plays => "Times you played it",
            Self::Heard => "Last played",
            Self::Added => "Came to chorus",
            Self::Minutes => "Minutes long",
            Self::Owned => "Where it is",
            Self::Lossless => "Quality",
        }
    }

    pub const fn fields(self) -> Fields {
        match self {
            Self::Artist | Self::Album | Self::Title | Self::Genre | Self::Composer => Fields::Text,
            Self::Year | Self::Stars | Self::Plays | Self::Minutes => Fields::Range,
            Self::Loved => Fields::Either { yes: "loved", no: "not loved" },
            Self::Owned => Fields::Either { yes: "in the library", no: "only streamed" },
            Self::Lossless => Fields::Either { yes: "lossless", no: "not lossless" },
            Self::Heard | Self::Added => Fields::Days { yes: "in the last", no: "not in the last" },
        }
    }
}

pub const HOWS: [(Text, &str); 4] =
    [(Text::Is, "is"), (Text::IsNot, "is not"), (Text::Contains, "contains"), (Text::ContainsNot, "does not contain")];

pub const ORDERS: [(SmartOrder, &str); 11] = [
    (SmartOrder::Artist, "artist"),
    (SmartOrder::Title, "title"),
    (SmartOrder::MostPlayed, "most played"),
    (SmartOrder::LeastPlayed, "least played"),
    (SmartOrder::LastHeard, "last played"),
    (SmartOrder::LongestUnheard, "longest not played"),
    (SmartOrder::NewestAdded, "newest here"),
    (SmartOrder::NewestYear, "newest year"),
    (SmartOrder::OldestYear, "oldest year"),
    (SmartOrder::BestRated, "most stars"),
    (SmartOrder::Random, "random, new each day"),
];

/// One rule in the editor. Only the fields its `about` has count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub about: About,
    pub how: Text,
    pub text: String,
    pub from: String,
    pub to: String,
    pub yes: bool,
    pub days: String,
}

fn shown(n: Option<impl ToString>) -> String {
    n.map(|n| n.to_string()).unwrap_or_default()
}

/// A whole number typed: `Ok(None)` for an empty field, `Err` for anything else.
fn whole(s: &str) -> Result<Option<u32>, ()> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    s.parse().map(Some).map_err(|_| ())
}

impl Row {
    pub fn blank(about: About) -> Self {
        Self {
            about,
            how: Text::Is,
            text: String::new(),
            from: String::new(),
            to: String::new(),
            yes: true,
            days: "30".to_owned(),
        }
    }

    pub fn of(rule: &Rule) -> Self {
        let text = |about, how: &Text, text: &String| Self { how: *how, text: text.clone(), ..Self::blank(about) };
        let either = |about, yes: &bool| Self { yes: *yes, ..Self::blank(about) };
        let days = |about, n: &u32, yes: &bool| Self { yes: *yes, days: n.to_string(), ..Self::blank(about) };
        let range = |about, from, to| Self { from, to, ..Self::blank(about) };
        match rule {
            Rule::Artist { how, text: t } => text(About::Artist, how, t),
            Rule::Album { how, text: t } => text(About::Album, how, t),
            Rule::Title { how, text: t } => text(About::Title, how, t),
            Rule::Genre { how, text: t } => text(About::Genre, how, t),
            Rule::Composer { how, text: t } => text(About::Composer, how, t),
            Rule::Year { from, to } => range(About::Year, shown(*from), shown(*to)),
            Rule::Stars { from, to } => range(About::Stars, shown(*from), shown(*to)),
            Rule::Plays { from, to } => range(About::Plays, shown(*from), shown(*to)),
            Rule::Minutes { from, to } => range(About::Minutes, shown(*from), shown(*to)),
            Rule::Loved { yes } => either(About::Loved, yes),
            Rule::Owned { yes } => either(About::Owned, yes),
            Rule::Lossless { yes } => either(About::Lossless, yes),
            Rule::Heard { within_days, yes } => days(About::Heard, within_days, yes),
            Rule::Added { within_days, yes } => days(About::Added, within_days, yes),
        }
    }

    /// The rule it says; `None` while it is not complete.
    pub fn rule(&self) -> Option<Rule> {
        let rule = match self.about.fields() {
            Fields::Text => self.text_rule()?,
            Fields::Range => self.range_rule()?,
            Fields::Either { .. } => match self.about {
                About::Loved => Rule::Loved { yes: self.yes },
                About::Owned => Rule::Owned { yes: self.yes },
                _ => Rule::Lossless { yes: self.yes },
            },
            Fields::Days { .. } => {
                let within_days = whole(&self.days).ok()??;
                match self.about {
                    About::Heard => Rule::Heard { within_days, yes: self.yes },
                    _ => Rule::Added { within_days, yes: self.yes },
                }
            }
        };
        // The server's own check, so that what is offered to be saved is what it takes.
        let alone = SmartRules { rules: vec![rule], ..SmartRules::default() };
        alone.check().ok()?;
        alone.rules.into_iter().next()
    }

    fn text_rule(&self) -> Option<Rule> {
        let (how, text) = (self.how, self.text.trim().to_owned());
        Some(match self.about {
            About::Artist => Rule::Artist { how, text },
            About::Album => Rule::Album { how, text },
            About::Title => Rule::Title { how, text },
            About::Genre => Rule::Genre { how, text },
            About::Composer => Rule::Composer { how, text },
            _ => return None,
        })
    }

    fn range_rule(&self) -> Option<Rule> {
        let (from, to) = (whole(&self.from).ok()?, whole(&self.to).ok()?);
        Some(match self.about {
            About::Year => {
                let year = |n: Option<u32>| n.map(i32::try_from).transpose().ok();
                Rule::Year { from: year(from)?, to: year(to)? }
            }
            About::Stars => {
                let stars =
                    |n: Option<u32>| n.map(|n| u8::try_from(n).ok().filter(|n| *n <= 5).ok_or(())).transpose().ok();
                Rule::Stars { from: stars(from)?, to: stars(to)? }
            }
            About::Plays => Rule::Plays { from, to },
            About::Minutes => Rule::Minutes { from, to },
            _ => return None,
        })
    }

    /// What it says, in words: "Artist is not Burial", "Year from 1990 to 1999".
    pub fn line(&self) -> String {
        let name = self.about.name();
        let either = |yes, no| if self.yes { yes } else { no };
        match self.about.fields() {
            Fields::Text => {
                let how = HOWS.iter().find(|(h, _)| *h == self.how).map_or("is", |(_, words)| words);
                format!("{name} {how} {}", self.text.trim())
            }
            Fields::Range => match (self.from.trim(), self.to.trim()) {
                (from, "") => format!("{name}: {from} or more"),
                ("", to) => format!("{name}: up to {to}"),
                (from, to) if from == to => format!("{name}: {from}"),
                (from, to) => format!("{name}: {from} to {to}"),
            },
            Fields::Either { yes, no } => format!("{name}: {}", either(yes, no)),
            Fields::Days { yes, no } => format!("{name} {} {} days", either(yes, no), self.days.trim()),
        }
    }
}

/// All the rules, as they are edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub meets: Meets,
    pub rows: Vec<Row>,
    pub order: SmartOrder,
    /// At most this many songs; empty: all of them.
    pub limit: String,
}

impl Draft {
    pub fn of(rules: &SmartRules) -> Self {
        Self {
            meets: rules.meets,
            rows: rules.rules.iter().map(Row::of).collect(),
            order: rules.order,
            limit: shown(rules.limit),
        }
    }

    /// `None` while a row or the limit is not complete.
    pub fn rules(&self) -> Option<SmartRules> {
        let rules = SmartRules {
            meets: self.meets,
            rules: self.rows.iter().map(Row::rule).collect::<Option<_>>()?,
            order: self.order,
            limit: whole(&self.limit).ok()?,
        };
        rules.check().ok().map(|()| rules)
    }
}

/// What a new smart playlist starts with.
pub fn first() -> SmartRules {
    SmartRules { rules: vec![Rule::Loved { yes: true }], order: SmartOrder::NewestAdded, ..SmartRules::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_come_back_from_the_editor_as_they_went_in() {
        let mut rules = vec![
            Rule::Year { from: Some(1990), to: None },
            Rule::Stars { from: Some(4), to: Some(5) },
            Rule::Plays { from: None, to: Some(0) },
            Rule::Minutes { from: Some(2), to: Some(10) },
            Rule::Loved { yes: false },
            Rule::Owned { yes: true },
            Rule::Lossless { yes: true },
            Rule::Heard { within_days: 90, yes: false },
            Rule::Added { within_days: 7, yes: true },
        ];
        let (how, text) = (Text::ContainsNot, "x".to_owned());
        rules.push(Rule::Artist { how, text: text.clone() });
        rules.push(Rule::Album { how, text: text.clone() });
        rules.push(Rule::Title { how, text: text.clone() });
        rules.push(Rule::Genre { how, text: text.clone() });
        rules.push(Rule::Composer { how, text });
        assert_eq!(rules.len(), About::ALL.len());
        let all = SmartRules { meets: Meets::Any, rules, order: SmartOrder::Random, limit: Some(50) };
        assert_eq!(Draft::of(&all).rules(), Some(all));
        assert_eq!(Draft::of(&first()).rules(), Some(first()));
    }

    #[test]
    fn a_row_that_is_not_complete_is_no_rule() {
        let row = |about, f: fn(&mut Row)| {
            let mut row = Row::blank(about);
            f(&mut row);
            row.rule()
        };
        assert_eq!(row(About::Title, |r| r.text = "  ".into()), None);
        assert_eq!(row(About::Year, |_| ()), None);
        assert_eq!(row(About::Year, |r| (r.from, r.to) = ("2000".into(), "1990".into())), None);
        assert_eq!(row(About::Stars, |r| r.from = "6".into()), None);
        assert_eq!(row(About::Plays, |r| r.from = "many".into()), None);
        let draft = Draft { limit: "x".into(), ..Draft::of(&first()) };
        assert_eq!(draft.rules(), None);
        assert_eq!(Draft { rows: Vec::new(), ..Draft::of(&first()) }.rules(), None);
    }

    #[test]
    fn a_rule_reads_as_a_sentence() {
        let line = |r: Rule| Row::of(&r).line();
        assert_eq!(line(Rule::Artist { how: Text::IsNot, text: "Burial".into() }), "Artist is not Burial");
        assert_eq!(line(Rule::Year { from: Some(1990), to: Some(1999) }), "Year: 1990 to 1999");
        assert_eq!(line(Rule::Stars { from: Some(4), to: None }), "Your stars: 4 or more");
        assert_eq!(line(Rule::Heard { within_days: 90, yes: false }), "Last played not in the last 90 days");
        assert_eq!(line(Rule::Owned { yes: false }), "Where it is: only streamed");
    }
}
