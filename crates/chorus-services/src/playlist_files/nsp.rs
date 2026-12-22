//! Navidrome's smart playlist files (`.nsp`, <https://www.navidrome.org/docs/usage/features/smart-playlists/>)
//! read as [`SmartRules`]. Written from that page, not from Navidrome's code.
//!
//! Strict: a file that asks for something our rules can't say is refused, naming it. A list that
//! quietly holds other songs than its file says would be worse than none.

use chorus_domain::smart::{BadRules, MOST, Meets, Rule, SmartOrder, SmartRules, Text};
use serde_json::{Map, Value};

/// What a file says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nsp {
    pub name: Option<String>,
    pub rules: SmartRules,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BadNsp {
    #[error("not a smart playlist file: {0}")]
    Unreadable(String),
    #[error("chorus has no rule for {0}")]
    Unsaid(String),
    #[error(transparent)]
    Rules(#[from] BadRules),
}

fn unsaid<T>(what: impl Into<String>) -> Result<T, BadNsp> {
    Err(BadNsp::Unsaid(what.into()))
}

fn unreadable<T>(what: impl Into<String>) -> Result<T, BadNsp> {
    Err(BadNsp::Unreadable(what.into()))
}

/// Read a file's text.
pub fn read(text: &str) -> Result<Nsp, BadNsp> {
    let root: Value = serde_json::from_str(&uncommented(text)).or_else(|e| unreadable(e.to_string()))?;
    let Value::Object(root) = root else { return unreadable("it holds no object") };
    let root = lower(root);
    let mut rules = Vec::new();
    let meets = match (root.get("all"), root.get("any")) {
        (Some(_), Some(_)) => return unreadable("both \"all\" and \"any\" at the top"),
        (Some(of), None) => group(Meets::All, of, &mut rules).map(|()| Meets::All)?,
        (None, Some(of)) => group(Meets::Any, of, &mut rules).map(|()| Meets::Any)?,
        (None, None) => return unreadable("neither \"all\" nor \"any\""),
    };
    let limit = limit(&root)?;
    let said = |key: &str| root.get(key).and_then(Value::as_str).unwrap_or_default();
    let order = match order(said("sort"), said("order").eq_ignore_ascii_case("desc")) {
        Ok(o) => o,
        // Without a limit the order decides no song, only its place.
        Err(_) if limit.is_none() => SmartOrder::default(),
        Err(e) => return Err(e),
    };
    let rules = SmartRules { meets, rules, order, limit };
    rules.check()?;
    let name = Some(said("name").trim()).filter(|n| !n.is_empty()).map(str::to_owned);
    Ok(Nsp { name, rules })
}

fn limit(root: &Map<String, Value>) -> Result<Option<u32>, BadNsp> {
    if root.contains_key("limitpercent") {
        return unsaid("a limit in percent");
    }
    match root.get("limit") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_u64() {
            Some(0) => Ok(None),
            Some(n) => Ok(Some(u32::try_from(n).unwrap_or(MOST).min(MOST))),
            None => unreadable("a limit that is no number"),
        },
    }
}

/// Names of keys count in any letter case, as in Navidrome.
fn lower(of: Map<String, Value>) -> Map<String, Value> {
    of.into_iter().map(|(k, v)| (k.to_ascii_lowercase(), v)).collect()
}

/// The rules of an `all` or `any`. Ours hold no groups in groups, so one inside is taken apart where
/// that changes nothing: it asks the same way, or holds a single rule.
fn group(meets: Meets, of: &Value, into: &mut Vec<Rule>) -> Result<(), BadNsp> {
    let Some(of) = of.as_array() else { return unreadable("a group that is no list") };
    for one in of {
        let Value::Object(one) = one else { return unreadable("a rule that is no object") };
        let mut keys = lower(one.clone()).into_iter();
        let (Some((how, what)), None) = (keys.next(), keys.next()) else {
            return unreadable("a rule that isn't one operator");
        };
        let inner = match how.as_str() {
            "all" => Meets::All,
            "any" => Meets::Any,
            _ => {
                into.push(rule(&how, &what)?);
                continue;
            }
        };
        let mut held = Vec::new();
        group(inner, &what, &mut held)?;
        if inner != meets && held.len() != 1 {
            return unsaid("\"any\" inside \"all\", or \"all\" inside \"any\"");
        }
        into.append(&mut held);
    }
    Ok(())
}

fn rule(how: &str, what: &Value) -> Result<Rule, BadNsp> {
    let Value::Object(what) = what else { return unreadable(format!("\"{how}\" of no field")) };
    let mut fields = lower(what.clone()).into_iter();
    let (Some((field, v)), None) = (fields.next(), fields.next()) else {
        return unreadable(format!("\"{how}\" of not one field"));
    };
    let known = match field.as_str() {
        "title" | "album" | "artist" | "albumartist" | "genre" | "composer" => named(how, &field, &v),
        "year" => whole(how, &v, i64::MIN).map(|(from, to)| Rule::Year { from, to }),
        "rating" => whole(how, &v, 0).map(|(from, to)| Rule::Stars { from, to }),
        "playcount" => whole(how, &v, 0).map(|(from, to)| Rule::Plays { from, to }),
        "duration" => minutes(how, &v),
        "loved" => match (how, v.as_bool()) {
            ("is", Some(yes)) => Some(Rule::Loved { yes }),
            ("isnot", Some(yes)) => Some(Rule::Loved { yes: !yes }),
            _ => None,
        },
        "lastplayed" => lately(how, &v).map(|(within_days, yes)| Rule::Heard { within_days, yes }),
        "dateadded" => lately(how, &v).map(|(within_days, yes)| Rule::Added { within_days, yes }),
        _ => return unsaid(format!("\"{field}\"")),
    };
    known.ok_or_else(|| BadNsp::Unsaid(format!("\"{how}\" of \"{field}\"")))
}

fn named(how: &str, field: &str, v: &Value) -> Option<Rule> {
    let how = match how {
        "is" => Text::Is,
        "isnot" => Text::IsNot,
        "contains" => Text::Contains,
        "notcontains" => Text::ContainsNot,
        _ => return None,
    };
    let text = v.as_str()?.to_owned();
    Some(match field {
        "title" => Rule::Title { how, text },
        "album" => Rule::Album { how, text },
        "genre" => Rule::Genre { how, text },
        "composer" => Rule::Composer { how, text },
        _ => Rule::Artist { how, text },
    })
}

/// Seconds there, whole minutes here.
fn minutes(how: &str, v: &Value) -> Option<Rule> {
    let of = |v: &Value| v.as_u64().filter(|s| s % 60 == 0).and_then(|s| u32::try_from(s / 60).ok());
    let (from, to) = match (how, v.as_array().map(Vec::as_slice)) {
        ("gt", None) => (Some(of(v)?), None),
        ("lt", None) => (None, Some(of(v)?)),
        ("intherange", Some([a, b])) => (Some(of(a)?), Some(of(b)?)),
        _ => return None,
    };
    Some(Rule::Minutes { from, to })
}

/// In the last days (`true`) or not.
fn lately(how: &str, v: &Value) -> Option<(u32, bool)> {
    let days = u32::try_from(v.as_u64()?).ok()?;
    match how {
        "inthelast" => Some((days, true)),
        "notinthelast" => Some((days, false)),
        _ => None,
    }
}

/// The ends a rule about a whole number gives, both counted in; `None`: ours can't say them. One that
/// starts below `least` starts there ("more than -1 plays").
fn whole<T: TryFrom<i64>>(how: &str, v: &Value, least: i64) -> Option<(Option<T>, Option<T>)> {
    let from = |n: i64| T::try_from(n.max(least)).ok();
    let to = |n: i64| T::try_from(n).ok();
    match (how, v.as_array().map(Vec::as_slice)) {
        ("is", None) => Some((Some(to(v.as_i64()?)?), Some(to(v.as_i64()?)?))),
        ("gt", None) => Some((Some(from(v.as_i64()?.checked_add(1)?)?), None)),
        ("lt", None) => Some((None, Some(to(v.as_i64()?.checked_sub(1)?)?))),
        ("intherange", Some([a, b])) => Some((Some(from(a.as_i64()?)?), Some(to(b.as_i64()?)?))),
        _ => None,
    }
}

/// The order of the first field sorted by; among equals ours stand by artist, album and place.
/// `down`: the file turns every direction around.
fn order(sort: &str, down: bool) -> Result<SmartOrder, BadNsp> {
    let first = sort.split(',').next().unwrap_or_default().trim().to_ascii_lowercase();
    let (minus, field) = match first.strip_prefix('-') {
        Some(f) => (true, f),
        None => (false, first.strip_prefix('+').unwrap_or(&first)),
    };
    Ok(match (field, minus != down) {
        ("" | "title", false) => SmartOrder::Title,
        ("artist" | "albumartist", false) => SmartOrder::Artist,
        ("playcount", true) => SmartOrder::MostPlayed,
        ("playcount", false) => SmartOrder::LeastPlayed,
        ("lastplayed", true) => SmartOrder::LastHeard,
        ("lastplayed", false) => SmartOrder::LongestUnheard,
        ("dateadded", true) => SmartOrder::NewestAdded,
        ("year", true) => SmartOrder::NewestYear,
        ("year", false) => SmartOrder::OldestYear,
        ("rating", true) => SmartOrder::BestRated,
        ("random", _) => SmartOrder::Random,
        (f, _) => return unsaid(format!("the order \"{f}\"")),
    })
}

/// The text without its `//` and `/* */` comments, which Navidrome allows; one inside a string stays.
fn uncommented(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut left = text.trim_start_matches('\u{feff}');
    while let Some(at) = left.find(['"', '/']) {
        let (before, rest) = left.split_at(at);
        out.push_str(before);
        let len = if rest.starts_with('"') { quoted(rest) } else { commented(rest) };
        let (token, after) = rest.split_at(len.unwrap_or(1));
        out.push_str(if rest.starts_with('/') && len.is_some() { " " } else { token });
        left = after;
    }
    out + left
}

/// How long the string that `s` starts with is, its quotes too.
fn quoted(s: &str) -> Option<usize> {
    let mut escaped = false;
    let end = s.char_indices().skip(1).find(|&(_, c)| {
        let ends = c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        ends
    });
    end.map(|(i, _)| i + 1)
}

/// How long the comment that `s` starts with is; `None`: a slash alone.
fn commented(s: &str) -> Option<usize> {
    if s.starts_with("//") {
        return Some(s.find('\n').unwrap_or(s.len()));
    }
    s.strip_prefix("/*").map(|inside| inside.find("*/").map_or(s.len(), |i| i + 4))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(text: &str) -> SmartRules {
        read(text).unwrap().rules
    }

    #[test]
    fn a_file_with_comments_reads() {
        let got = read(
            r#"/* mine */ {
              "name": "Lately // \"much\"", "comment": "x", // http://a
              "all": [{"inTheLast": {"lastPlayed": 30}}, {"is": {"loved": true}}],
              "sort": "lastPlayed", "order": "desc", "limit": 100 }"#,
        )
        .unwrap();
        assert_eq!(got.name.as_deref(), Some("Lately // \"much\""));
        assert_eq!(
            got.rules,
            SmartRules {
                meets: Meets::All,
                rules: vec![Rule::Heard { within_days: 30, yes: true }, Rule::Loved { yes: true }],
                order: SmartOrder::LastHeard,
                limit: Some(100),
            }
        );
    }

    #[test]
    fn numbers_keep_their_ends() {
        let got = rules(
            r#"{"any": [{"gt": {"playCount": -1}}, {"gt": {"rating": 3}}, {"lt": {"year": 1990}},
                {"inTheRange": {"year": [1981, 1990]}}, {"is": {"rating": 0}}, {"gt": {"duration": 300}}]}"#,
        );
        assert_eq!(got.meets, Meets::Any);
        assert_eq!(
            got.rules,
            [
                Rule::Plays { from: Some(0), to: None },
                Rule::Stars { from: Some(4), to: None },
                Rule::Year { from: None, to: Some(1989) },
                Rule::Year { from: Some(1981), to: Some(1990) },
                Rule::Stars { from: Some(0), to: Some(0) },
                Rule::Minutes { from: Some(5), to: None },
            ]
        );
        assert_eq!((got.order, got.limit), (SmartOrder::Title, None));
    }

    #[test]
    fn a_group_inside_is_taken_apart_only_where_nothing_changes() {
        let same = r#"{"all": [{"all": [{"is": {"genre": "Jazz"}}, {"isNot": {"artist": "X"}}]}, {"any": [{"contains": {"title": "live"}}]}]}"#;
        assert_eq!(rules(same).rules.len(), 3);
        let other = r#"{"all": [{"any": [{"is": {"loved": true}}, {"gt": {"rating": 3}}]}]}"#;
        assert!(matches!(read(other), Err(BadNsp::Unsaid(_))));
    }

    #[test]
    fn what_ours_cannot_say_is_refused_by_name() {
        for (rule, named) in [
            (r#"{"startsWith": {"title": "A"}}"#, "\"startswith\" of \"title\""),
            (r#"{"is": {"library_id": 2}}"#, "\"library_id\""),
            (r#"{"inPlaylist": {"id": "x"}}"#, "\"id\""),
            (r#"{"gt": {"duration": 100}}"#, "\"gt\" of \"duration\""),
            (r#"{"lt": {"playCount": 0}}"#, "\"lt\" of \"playcount\""),
        ] {
            let e = read(&format!(r#"{{"all": [{rule}]}}"#)).unwrap_err();
            assert_eq!(e, BadNsp::Unsaid(named.into()), "{rule}");
        }
        for bad in ["[]", "{}", "nope", r#"{"all": []}"#, r#"{"all": [{}]}"#, r#"{"all": [], "any": []}"#] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_order_ours_lacks_matters_only_with_a_limit() {
        let with = |rest: &str| read(&format!(r#"{{"all": [{{"is": {{"loved": true}}}}], {rest}}}"#));
        assert_eq!(with(r#""sort": "-dateLoved""#).unwrap().rules.order, SmartOrder::Artist);
        assert!(with(r#""sort": "-dateLoved", "limit": 5"#).is_err());
        assert!(with(r#""limitPercent": 10"#).is_err());
        assert_eq!(with(r#""sort": "-year,-rating,title", "limit": 9"#).unwrap().rules.order, SmartOrder::NewestYear);
        assert_eq!(with(r#""sort": "-year", "order": "desc""#).unwrap().rules.order, SmartOrder::OldestYear);
    }
}
