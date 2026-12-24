//! Where the library's files belong (docs/design/TAGS-AND-RENAMER.md §Path templates): rules a person
//! writes, read from the top, where the first that fits a file says what becomes of it.
//!
//! ```text
//! characters keep
//! when downloaded:
//!   as downloads
//! when root in ["Spotify", "YTMusic"]:
//!   path {root}/Tracks/{filed_under}/[\[{year}\] ]{album}/{album} - [{track:02} - ]{title}
//! when always:
//!   keep
//! ```
//!
//! A path is a [`NamePattern`], the one language for file names. A condition is `always`,
//! `root in ["A", "B"]`, `type is album`, `codec is flac`, `path has "text"`, `compilation` or
//! `multi_disc`, `downloaded`, with `not`, `and` and `or` (`and` binds closer). A file no rule fits stays.
//!
//! `as downloads` puts a file where a download of it would go now, by the download settings: the default
//! rules say so of what chorus downloaded, so a fresh download is never one to move.
//!
//! `characters keep` (the default) leaves a name alone that differs only in capitals or in characters not
//! every disk takes ([`crate::name::says_the_same`]); `characters change` makes every name safe on them.

use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization as _;

use crate::naming::{Facts, Field, NamePattern, PatternError, Placed};
use crate::release::{PrimaryType, SecondaryType};

/// The longest rules accepted, in characters.
const MOST_CHARS: usize = 8_000;

/// The rules until the person writes their own: only downloads, chorus' and older ones, are put in order.
pub const DEFAULT_RULES: &str = r#"# The first rule that fits a file says where it goes. A file no rule fits stays.
# "characters keep": a name that differs only in capitals, or in characters some disks refuse, stays.
characters keep
when downloaded:
  as downloads
when root in ["Spotify", "YTMusic"]:
  path {root}/Tracks/{filed_under}/[\[{year}\] ]{album}/{album} - {filed_under} - [{track} - ]{title}
when always:
  keep
"#;

/// Why rules are refused, and at which line (from 1).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("line {line}: {what}")]
pub struct RuleError {
    pub line: u32,
    pub what: RuleTrouble,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuleTrouble {
    #[error("the rules are longer than {MOST_CHARS} characters")]
    TooLong,
    #[error("there is no rule: start one with `when`")]
    Empty,
    #[error("a rule starts with `when`, a condition and `:`")]
    NotARule,
    #[error("after `when …:` comes `keep`, `as downloads`, or `path` and where the file goes")]
    NoAction,
    #[error("this rule has its action already")]
    TwoActions,
    #[error("no rule after `when always:` is ever read")]
    NeverRead,
    #[error("`{0}` is no condition; use always, root, type, codec, path, compilation, multi_disc or downloaded")]
    UnknownCondition(String),
    #[error("a condition is missing here")]
    MissingCondition,
    #[error("expected `{0}`")]
    Expected(&'static str),
    #[error("a text goes between `\"` and `\"`")]
    NotAText,
    #[error("`{0}` is no type; use album, single, ep, broadcast, other, or live, soundtrack and the like")]
    UnknownType(String),
    #[error("`characters` comes before the rules, once, and is `keep` or `change`")]
    Characters,
    #[error("{0}")]
    Pattern(PatternError),
}

/// What the rules ask about a file besides its names.
#[derive(Debug, Clone, Copy, Default)]
pub struct Traits<'a> {
    /// In its library directory, `/` between the folders.
    pub path: &'a str,
    pub primary: Option<PrimaryType>,
    pub secondary: &'a [SecondaryType],
    pub discs: Option<u32>,
    /// chorus downloaded it, and it lies where downloads go.
    pub downloaded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Condition {
    Always,
    Root(Vec<String>),
    Codec(String),
    PathHas(String),
    Primary(PrimaryType),
    Secondary(SecondaryType),
    MultiDisc,
    Downloaded,
    Not(Box<Condition>),
    And(Box<Condition>, Box<Condition>),
    Or(Box<Condition>, Box<Condition>),
}

/// What a file's path alone says of it: enough for most rules, without reading the library.
#[derive(Debug, Clone, Copy)]
pub struct ByPath<'a> {
    pub root: Option<&'a str>,
    pub codec: Option<&'a str>,
    pub path: &'a str,
    /// As in [`Traits`]: known without the library's tags too.
    pub downloaded: bool,
}

fn alike(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Condition {
    /// `None`: `more` is needed to tell.
    fn holds(&self, by: ByPath<'_>, more: Option<&Traits<'_>>) -> Option<bool> {
        match self {
            Self::Always => Some(true),
            Self::Downloaded => Some(by.downloaded),
            Self::Root(names) => Some(by.root.is_some_and(|r| names.iter().any(|n| alike(n, r)))),
            Self::Codec(c) => Some(by.codec.is_some_and(|x| alike(x, c))),
            Self::PathHas(t) => Some(by.path.to_lowercase().contains(&t.to_lowercase())),
            Self::Primary(p) => more.map(|m| m.primary == Some(*p)),
            Self::Secondary(s) => more.map(|m| m.secondary.contains(s)),
            Self::MultiDisc => more.map(|m| m.discs.is_some_and(|n| n > 1)),
            Self::Not(c) => c.holds(by, more).map(|b| !b),
            Self::And(a, b) => decided(false, a.holds(by, more), b.holds(by, more)),
            Self::Or(a, b) => decided(true, a.holds(by, more), b.holds(by, more)),
        }
    }
}

/// Two conditions as one, which either of them decides alone by being `by_one` ("and": false, "or": true).
fn decided(by_one: bool, a: Option<bool>, b: Option<bool>) -> Option<bool> {
    if a == Some(by_one) || b == Some(by_one) { Some(by_one) } else { a.and(b) }
}

/// What a rule does with a file.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Action {
    Keep,
    AsDownloads,
    Path(NamePattern),
}

impl Action {
    /// `None`: these words are no action.
    fn read(said: &str) -> Result<Option<Self>, RuleTrouble> {
        Ok(match (said, word(said, "as"), word(said, "path")) {
            ("keep", ..) => Some(Self::Keep),
            (_, Some("downloads"), _) => Some(Self::AsDownloads),
            (.., Some(pattern)) => Some(Self::Path(NamePattern::parse(pattern).map_err(RuleTrouble::Pattern)?)),
            _ => None,
        })
    }
}

/// What becomes of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Stay,
    Go {
        /// Its folders and its name, without the ending.
        at: Placed,
        /// The same before they were made safe for every disk.
        said: Vec<String>,
    },
    /// Where a download of it would go.
    AsDownloads,
    /// The rule needs this fact, and the library has none.
    Missing(Field),
}

/// Checked rules. Made only by [`PathRules::parse`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathRules {
    text: String,
    keep_characters: bool,
    rules: Vec<(Condition, Action)>,
}

impl Default for PathRules {
    fn default() -> Self {
        Self::parse(DEFAULT_RULES).unwrap_or_else(|e| unreachable!("the default rules are checked by a test: {e}"))
    }
}

impl fmt::Display for PathRules {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl PathRules {
    /// Check and take rules.
    ///
    /// # Errors
    /// What is wrong, and at which line.
    pub fn parse(text: &str) -> Result<Self, RuleError> {
        if text.chars().count() > MOST_CHARS {
            return Err(RuleError { line: 1, what: RuleTrouble::TooLong });
        }
        let mut rules: Vec<(Condition, Action)> = Vec::new();
        let mut characters: Option<bool> = None;
        // A `when` whose action is still to come, and where it stands.
        let mut open: Option<(u32, Condition)> = None;
        for (line, raw) in (1_u32..).zip(text.lines()) {
            let at = |what| RuleError { line, what };
            let said = raw.trim();
            if said.is_empty() || said.starts_with('#') {
                continue;
            }
            if let Some(what) = word(said, "characters") {
                let first = matches!((rules.as_slice(), &open, characters), ([], None, None));
                characters = Some(keeps(what).filter(|_| first).ok_or_else(|| at(RuleTrouble::Characters))?);
                continue;
            }
            let action = if let Some(rest) = word(said, "when") {
                if let Some((line, _)) = open {
                    return Err(RuleError { line, what: RuleTrouble::NoAction });
                }
                if rules.last().is_some_and(|(c, _)| *c == Condition::Always) {
                    return Err(at(RuleTrouble::NeverRead));
                }
                let mut words = Words::read(rest).map_err(at)?;
                let condition = words.any().map_err(at)?;
                let after = words.end().map_err(at)?;
                open = Some((line, condition));
                after
            } else {
                said.to_owned()
            };
            if action.is_empty() {
                continue;
            }
            let nothing = || at(if open.is_some() { RuleTrouble::NoAction } else { RuleTrouble::NotARule });
            let does = Action::read(&action).map_err(at)?.ok_or_else(nothing)?;
            let trouble = if rules.is_empty() { RuleTrouble::NotARule } else { RuleTrouble::TwoActions };
            let (_, condition) = open.take().ok_or_else(|| at(trouble))?;
            rules.push((condition, does));
        }
        if let Some((line, _)) = open {
            return Err(RuleError { line, what: RuleTrouble::NoAction });
        }
        if rules.is_empty() {
            return Err(RuleError { line: 1, what: RuleTrouble::Empty });
        }
        Ok(Self { text: text.to_owned(), keep_characters: characters.unwrap_or(true), rules })
    }

    /// As written.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Whether a name stays that differs only in capitals or in characters not every disk takes.
    pub const fn keeps_characters(&self) -> bool {
        self.keep_characters
    }

    /// Whether the path alone says that the file stays, so nothing else of it has to be read.
    pub fn stays_by_path(&self, by: ByPath<'_>) -> bool {
        for (condition, action) in &self.rules {
            match condition.holds(by, None) {
                Some(true) => return *action == Action::Keep,
                Some(false) => {}
                None => return false,
            }
        }
        true
    }

    /// What becomes of a file with these facts.
    pub fn verdict(&self, facts: &Facts<'_>, traits: &Traits<'_>) -> Verdict {
        let by = ByPath { root: facts.root, codec: facts.codec, path: traits.path, downloaded: traits.downloaded };
        let first = self.rules.iter().find(|(c, _)| c.holds(by, Some(traits)) == Some(true));
        match first {
            None | Some((_, Action::Keep)) => Verdict::Stay,
            Some((_, Action::AsDownloads)) => Verdict::AsDownloads,
            Some((_, Action::Path(p))) => {
                p.place_known(facts).map_or_else(Verdict::Missing, |at| Verdict::Go { at, said: p.said(facts) })
            }
        }
    }
}

/// A path as a phone's or a Mac's disk compares it, which tells no `a` from `A`.
pub fn folded(path: &str) -> String {
    path.nfc().collect::<String>().to_lowercase().nfc().collect()
}

/// What `characters` says: whether it keeps them.
fn keeps(what: &str) -> Option<bool> {
    match what {
        "keep" => Some(true),
        "change" => Some(false),
        _ => None,
    }
}

/// What follows `word` at the start of `text`.
fn word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(word)?;
    rest.starts_with(char::is_whitespace).then(|| rest.trim_start())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Word(String),
    Text(String),
    Mark(char),
}

/// A condition being read, and what follows its `:`.
struct Words {
    tokens: std::iter::Peekable<std::vec::IntoIter<Token>>,
    after: String,
}

impl Words {
    fn read(text: &str) -> Result<Self, RuleTrouble> {
        let mut tokens = Vec::new();
        let mut chars = text.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            match c {
                ':' => {
                    let after = text[at + 1..].trim().to_owned();
                    return Ok(Self { tokens: tokens.into_iter().peekable(), after });
                }
                '"' => {
                    let mut inside = String::new();
                    loop {
                        match chars.next() {
                            Some((_, '"')) => break,
                            Some((_, c)) => inside.push(c),
                            None => return Err(RuleTrouble::NotAText),
                        }
                    }
                    tokens.push(Token::Text(inside));
                }
                '[' | ']' | ',' | '(' | ')' => tokens.push(Token::Mark(c)),
                c if c.is_whitespace() => {}
                c => {
                    let mut said = c.to_string();
                    while let Some((_, c)) = chars.next_if(|(_, c)| c.is_alphanumeric() || matches!(c, '_' | '-')) {
                        said.push(c);
                    }
                    tokens.push(Token::Word(said));
                }
            }
        }
        Err(RuleTrouble::Expected(":"))
    }

    fn end(mut self) -> Result<String, RuleTrouble> {
        if self.tokens.next().is_some() { Err(RuleTrouble::Expected(":")) } else { Ok(self.after) }
    }

    fn is_word(&mut self, word: &str) -> bool {
        self.tokens.next_if(|t| matches!(t, Token::Word(w) if w == word)).is_some()
    }

    fn mark(&mut self, mark: char) -> bool {
        self.tokens.next_if_eq(&Token::Mark(mark)).is_some()
    }

    fn any(&mut self) -> Result<Condition, RuleTrouble> {
        let mut c = self.all()?;
        while self.is_word("or") {
            c = Condition::Or(Box::new(c), Box::new(self.all()?));
        }
        Ok(c)
    }

    fn all(&mut self) -> Result<Condition, RuleTrouble> {
        let mut c = self.one()?;
        while self.is_word("and") {
            c = Condition::And(Box::new(c), Box::new(self.one()?));
        }
        Ok(c)
    }

    fn one(&mut self) -> Result<Condition, RuleTrouble> {
        if self.mark('(') {
            let c = self.any()?;
            return if self.mark(')') { Ok(c) } else { Err(RuleTrouble::Expected(")")) };
        }
        let Some(Token::Word(name)) = self.tokens.next() else { return Err(RuleTrouble::MissingCondition) };
        match name.as_str() {
            "not" => Ok(Condition::Not(Box::new(self.one()?))),
            "always" => Ok(Condition::Always),
            "compilation" => Ok(Condition::Secondary(SecondaryType::Compilation)),
            "multi_disc" => Ok(Condition::MultiDisc),
            "downloaded" => Ok(Condition::Downloaded),
            "root" if self.is_word("is") => Ok(Condition::Root(vec![self.text()?])),
            "root" => self.after("in")?.list().map(Condition::Root),
            "path" => self.after("has")?.text().map(Condition::PathHas),
            "codec" => self.after("is")?.value().map(Condition::Codec),
            "type" => self.after("is")?.kind(),
            _ => Err(RuleTrouble::UnknownCondition(name)),
        }
    }

    /// What follows `word`, which must come now.
    fn after(&mut self, word: &'static str) -> Result<&mut Self, RuleTrouble> {
        if self.is_word(word) { Ok(self) } else { Err(RuleTrouble::Expected(word)) }
    }

    /// What an album is: `album`, `live`…
    fn kind(&mut self) -> Result<Condition, RuleTrouble> {
        let kind = self.value()?.to_lowercase();
        PrimaryType::parse(&kind)
            .map(Condition::Primary)
            .or_else(|| SecondaryType::parse(&kind).map(Condition::Secondary))
            .ok_or(RuleTrouble::UnknownType(kind))
    }

    fn list(&mut self) -> Result<Vec<String>, RuleTrouble> {
        if !self.mark('[') {
            return Err(RuleTrouble::Expected("["));
        }
        let mut out = vec![self.text()?];
        while self.mark(',') {
            out.push(self.text()?);
        }
        if self.mark(']') { Ok(out) } else { Err(RuleTrouble::Expected("]")) }
    }

    fn text(&mut self) -> Result<String, RuleTrouble> {
        match self.tokens.next() {
            Some(Token::Text(t)) => Ok(t),
            _ => Err(RuleTrouble::NotAText),
        }
    }

    /// A text, with or without its `"`.
    fn value(&mut self) -> Result<String, RuleTrouble> {
        match self.tokens.next() {
            Some(Token::Text(t) | Token::Word(t)) => Ok(t),
            _ => Err(RuleTrouble::NotAText),
        }
    }
}

/// The most sets of rules kept, and the longest name of one, in characters.
const MOST_SETS: usize = 20;
const MOST_NAME: usize = 60;

/// Rules kept under a name, to be taken up again. The ones in force are the setting `path_rules`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PathRuleSet {
    pub name: String,
    pub rules: String,
}

/// Why sets of rules can't be kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuleSetError {
    #[error("at most {MOST_SETS} sets of rules are kept")]
    TooMany,
    #[error("a set of rules needs a name of 1 to {MOST_NAME} characters")]
    Name,
    #[error("two sets of rules are called \"{0}\"")]
    Twice(String),
    #[error("\"{name}\", {why}")]
    Rules { name: String, why: RuleError },
}

impl PathRuleSet {
    /// Check sets to keep. Names lose the space around them; case doesn't tell two apart.
    ///
    /// # Errors
    /// Too many, a name missing, too long or used twice, or rules that can't be read.
    pub fn checked(sets: Vec<Self>) -> Result<Vec<Self>, RuleSetError> {
        if sets.len() > MOST_SETS {
            return Err(RuleSetError::TooMany);
        }
        let mut names = HashSet::new();
        sets.into_iter()
            .map(|set| {
                let name = set.name.trim().to_owned();
                if !(1..=MOST_NAME).contains(&name.chars().count()) {
                    return Err(RuleSetError::Name);
                }
                if !names.insert(name.to_lowercase()) {
                    return Err(RuleSetError::Twice(name));
                }
                match PathRules::parse(&set.rules) {
                    Ok(_) => Ok(Self { name, rules: set.rules }),
                    Err(why) => Err(RuleSetError::Rules { name, why }),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_of_rules_have_a_name_each_and_can_be_read() {
        let set = |name: &str, rules: &str| PathRuleSet { name: name.into(), rules: rules.into() };
        let kept = PathRuleSet::checked(vec![set(" Rips ", DEFAULT_RULES), set("By year", DEFAULT_RULES)]).unwrap();
        assert_eq!(kept.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Rips", "By year"]);
        let refused = |sets| PathRuleSet::checked(sets).unwrap_err();
        assert_eq!(refused(vec![set("  ", DEFAULT_RULES)]), RuleSetError::Name);
        assert_eq!(refused(vec![set(&"a".repeat(61), DEFAULT_RULES)]), RuleSetError::Name);
        assert_eq!(
            refused(vec![set("Rips", DEFAULT_RULES), set("rips", DEFAULT_RULES)]),
            RuleSetError::Twice("rips".into())
        );
        let broken = refused(vec![set("Rips", "when always:\n  nowhere")]);
        assert!(matches!(&broken, RuleSetError::Rules { name, .. } if name == "Rips"), "{broken}");
        assert_eq!(refused((0..21).map(|n| set(&n.to_string(), DEFAULT_RULES)).collect()), RuleSetError::TooMany);
    }

    fn goes(rules: &str, facts: &Facts<'_>, traits: &Traits<'_>) -> String {
        match PathRules::parse(rules).unwrap().verdict(facts, traits) {
            Verdict::Go { at, .. } => at.display(facts.codec.unwrap_or("ogg")),
            other => format!("{other:?}"),
        }
    }

    /// The layout the default rules are made for, in every shape it has: their own paths come out, so
    /// nothing moves. (Real libraries are measured by hand: docs/design/TAGS-AND-RENAMER.md.)
    #[test]
    fn the_default_rules_leave_their_own_layout_alone() {
        let song = Facts {
            root: Some("Spotify"),
            source: "Spotify",
            filed_under: Some("The Testers"),
            album_artist: "The Testers",
            artist: "The Testers & Ana Sample",
            album: "First Light",
            title: "Morning",
            year: Some(2001),
            track: Some(3),
            codec: Some("ogg"),
            ..Facts::default()
        };
        let long =
            "A Song With a Title of the Kind That Goes On, and On, and a Little Further Still, to the End of the Line";
        for (facts, path) in [
            (song, "Spotify/Tracks/The Testers/[2001] First Light/First Light - The Testers - 3 - Morning.ogg"),
            (
                Facts { year: None, ..song },
                "Spotify/Tracks/The Testers/First Light/First Light - The Testers - 3 - Morning.ogg",
            ),
            (
                Facts { track: None, ..song },
                "Spotify/Tracks/The Testers/[2001] First Light/First Light - The Testers - Morning.ogg",
            ),
            (
                Facts { root: Some("YTMusic"), codec: Some("opus"), title: "Ñandú (en vivo)", ..song },
                "YTMusic/Tracks/The Testers/[2001] First Light/First Light - The Testers - 3 - Ñandú (en vivo).opus",
            ),
            // A soundtrack is filed under its composer.
            (
                Facts { filed_under: Some("Ana Sample"), ..song },
                "Spotify/Tracks/Ana Sample/[2001] First Light/First Light - Ana Sample - 3 - Morning.ogg",
            ),
            (
                Facts { title: long, ..song },
                format!("Spotify/Tracks/The Testers/[2001] First Light/First Light - The Testers - 3 - {long}.ogg")
                    .as_str(),
            ),
        ] {
            assert_eq!(goes(DEFAULT_RULES, &facts, &Traits { path, ..Traits::default() }), path);
        }
        for path in ["CDs/Ana Sample/Slow/01 Drift.flac", "OSTs/A Game/02 Theme.opus", "loose.opus"] {
            let root = path.split_once('/').map(|(r, _)| r);
            let by = ByPath { root, codec: Some("flac"), path, downloaded: false };
            assert!(PathRules::default().stays_by_path(by), "{path}");
            assert!(!PathRules::default().stays_by_path(ByPath { downloaded: true, ..by }), "{path}");
        }
    }

    #[test]
    fn the_first_rule_that_fits_counts() {
        let rules = "# comment\nwhen codec is flac and not path has \"live\": keep\n\
                     when type is soundtrack or (compilation and multi_disc):\n  path {root}/Special/{title}\n\
                     when always:\n  path {root}/{title}\n";
        let facts = Facts { root: Some("CDs"), title: "Song", codec: Some("flac"), ..Facts::default() };
        let at = |path, secondary, discs| Traits { path, primary: None, secondary, discs, downloaded: false };
        assert_eq!(goes(rules, &facts, &at("CDs/a.flac", &[], None)), "Stay");
        assert_eq!(goes(rules, &facts, &at("CDs/Live/a.flac", &[], None)), "CDs/Song.flac");
        assert_eq!(
            goes(rules, &facts, &at("CDs/Live/a.flac", &[SecondaryType::Soundtrack], None)),
            "CDs/Special/Song.flac"
        );
        let compilation = &[SecondaryType::Compilation];
        assert_eq!(goes(rules, &facts, &at("CDs/Live/a.flac", compilation, Some(2))), "CDs/Special/Song.flac");
        assert_eq!(goes(rules, &facts, &at("CDs/Live/a.flac", compilation, Some(1))), "CDs/Song.flac");
        // Without what a rule needs, a file is told apart, not put under a made-up name.
        let unnamed = "when always:\n  path {root}/{filed_under}/{title}";
        assert_eq!(goes(unnamed, &facts, &Traits::default()), "Missing(FiledUnder)");
        // No rule fits: it stays.
        assert_eq!(goes("when root is \"Rips\": path {title}", &facts, &Traits::default()), "Stay");
    }

    /// What chorus downloaded goes by the download settings, whatever folder names it shares with others.
    #[test]
    fn a_download_is_filed_as_one() {
        let facts = Facts { root: Some("YTMusic"), title: "Song", ..Facts::default() };
        let mine = Traits { path: "YTMusic/A/B/01 Song.opus", downloaded: true, ..Traits::default() };
        assert_eq!(goes(DEFAULT_RULES, &facts, &mine), "AsDownloads");
        let kept = "when root is \"YTMusic\": keep";
        assert_eq!(goes(kept, &facts, &mine), "Stay", "a person's own rules are theirs");
        assert!(PathRules::default().keeps_characters());
        assert!(PathRules::parse(kept).unwrap().keeps_characters(), "unless they say otherwise");
        assert!(!PathRules::parse(&format!("characters change\n{kept}")).unwrap().keeps_characters());
    }

    #[test]
    fn wrong_rules_name_their_line() {
        let line = |text: &str| PathRules::parse(text).unwrap_err().line;
        assert_eq!(line(""), 1);
        assert_eq!(line("when always:"), 1);
        assert_eq!(line("# x\nwhen always:\n  keep\nwhen always:\n  keep"), 4);
        assert_eq!(line("when always:\n  keep\n  keep"), 3);
        assert_eq!(line("when colour is red:\n  keep"), 1);
        assert_eq!(line("when always:\n  path {nothing}/{title}"), 2);
        assert_eq!(line("when always:\n  path ../{title}"), 2);
        assert_eq!(line("keep"), 1);
        assert_eq!(line("characters maybe\nwhen always: keep"), 1);
        assert_eq!(line("when always: keep\ncharacters keep"), 2);
        assert_eq!(line("when always:\n  as they are"), 2);
    }
}
