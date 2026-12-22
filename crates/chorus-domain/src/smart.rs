//! Smart playlists [G-117]: rules a playlist's owner writes and the songs that meet them.
//!
//! Pure: the store gathers [`SongFacts`] of a person's songs, [`SmartRules::pick`] says which are in and
//! in what order. The server keeps the answer as the playlist's entries, so every client, Subsonic
//! and offline play see a playlist like the others. A hated song is never in.

use std::cmp::Reverse;

use rand_pcg::Pcg64Mcg;
use rand_pcg::rand_core::{Rng, SeedableRng};
use serde::{Deserialize, Serialize};

use crate::id::RecordingId;
use crate::matching::fold;
use crate::time::UnixMs;

/// The most songs one holds.
pub const MOST: u32 = 5_000;
/// The most rules one has.
pub const RULES: usize = 30;
const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Meets {
    #[default]
    All,
    Any,
}

/// How a name is compared; case, accents and punctuation don't count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Text {
    Is,
    IsNot,
    Contains,
    ContainsNot,
}

/// One rule. A range's ends count, and an absent end is open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "about", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Rule {
    Title {
        how: Text,
        text: String,
    },
    /// Any artist the song or its album credits.
    Artist {
        how: Text,
        text: String,
    },
    /// Any album it is on.
    Album {
        how: Text,
        text: String,
    },
    Genre {
        how: Text,
        text: String,
    },
    Composer {
        how: Text,
        text: String,
    },
    /// The year of its oldest album.
    Year {
        from: Option<i32>,
        to: Option<i32>,
    },
    Loved {
        yes: bool,
    },
    /// One's own stars; 0: not rated.
    Stars {
        from: Option<u8>,
        to: Option<u8>,
    },
    Plays {
        from: Option<u32>,
        to: Option<u32>,
    },
    /// Played in the last days, or not (never counts as not).
    Heard {
        within_days: u32,
        yes: bool,
    },
    /// Came in the last days, or not.
    Added {
        within_days: u32,
        yes: bool,
    },
    Minutes {
        from: Option<u32>,
        to: Option<u32>,
    },
    /// A file of it is in the library, or it is only streamed.
    Owned {
        yes: bool,
    },
    Lossless {
        yes: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum SmartOrder {
    /// By artist, then album, then place on it.
    #[default]
    Artist,
    Title,
    MostPlayed,
    LeastPlayed,
    LastHeard,
    /// Never heard first, then the longest ago.
    LongestUnheard,
    NewestAdded,
    NewestYear,
    OldestYear,
    BestRated,
    /// Another draw each day.
    Random,
}

/// What fills a smart playlist.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SmartRules {
    /// Whether a song meets every rule or one is enough.
    #[serde(default)]
    pub meets: Meets,
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub order: SmartOrder,
    /// At most this many songs (the first in that order); absent: all, up to 5,000.
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BadRules {
    #[error("a smart playlist needs at least one rule")]
    None,
    #[error("a smart playlist has at most {RULES} rules")]
    TooMany,
    #[error("a rule about a name needs a text")]
    NoText,
    #[error("a rule with a range needs one of its ends, the first not above the second")]
    Range,
    #[error("a rule about the last days needs at least one day")]
    Days,
    #[error("a smart playlist holds 1 to {MOST} songs")]
    Limit,
}

/// What the rules can ask about a song, for one person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongFacts {
    pub recording: RecordingId,
    pub title: String,
    /// The song's credit as printed.
    pub credit: String,
    pub artists: Vec<String>,
    /// The album it sits on (an album before a single, the oldest first), then the others.
    pub albums: Vec<String>,
    /// Its place on the first: medium, then track.
    pub place: (i64, i64),
    pub genres: Vec<String>,
    pub composers: Vec<String>,
    pub year: Option<i32>,
    pub loved: bool,
    pub stars: u8,
    pub plays: u32,
    pub last_heard: Option<UnixMs>,
    pub added: UnixMs,
    pub duration_ms: Option<u32>,
    pub owned: bool,
    pub lossless: bool,
}

fn range_ok<T: PartialOrd>(from: Option<&T>, to: Option<&T>) -> bool {
    match (from, to) {
        (None, None) => false,
        (Some(a), Some(b)) => a <= b,
        _ => true,
    }
}

fn inside<T: PartialOrd>(v: &T, from: Option<&T>, to: Option<&T>) -> bool {
    from.is_none_or(|f| v >= f) && to.is_none_or(|t| v <= t)
}

impl Rule {
    fn check(&self) -> Result<(), BadRules> {
        let range = |ok: bool| if ok { Ok(()) } else { Err(BadRules::Range) };
        match self {
            Self::Title { text, .. }
            | Self::Artist { text, .. }
            | Self::Album { text, .. }
            | Self::Genre { text, .. }
            | Self::Composer { text, .. } => {
                if text.trim().is_empty() {
                    Err(BadRules::NoText)
                } else {
                    Ok(())
                }
            }
            Self::Year { from, to } => range(range_ok(from.as_ref(), to.as_ref())),
            Self::Stars { from, to } => range(range_ok(from.as_ref(), to.as_ref())),
            Self::Plays { from, to } | Self::Minutes { from, to } => range(range_ok(from.as_ref(), to.as_ref())),
            Self::Heard { within_days, .. } | Self::Added { within_days, .. } => {
                if *within_days == 0 {
                    Err(BadRules::Days)
                } else {
                    Ok(())
                }
            }
            _ => Ok(()),
        }
    }

    /// A rule about a name: how, the text, and the names of the song it asks about.
    fn names<'a>(&'a self, s: &'a SongFacts) -> Option<(Text, &'a str, &'a [String])> {
        match self {
            Self::Title { how, text } => Some((*how, text, std::slice::from_ref(&s.title))),
            Self::Artist { how, text } => Some((*how, text, &s.artists)),
            Self::Album { how, text } => Some((*how, text, &s.albums)),
            Self::Genre { how, text } => Some((*how, text, &s.genres)),
            Self::Composer { how, text } => Some((*how, text, &s.composers)),
            _ => None,
        }
    }

    fn met(&self, s: &SongFacts, now: UnixMs) -> bool {
        let recent = |at: UnixMs, days: u32| at.0 >= now.0.saturating_sub(i64::from(days) * DAY_MS);
        match self {
            Self::Year { from, to } => s.year.is_some_and(|y| inside(&y, from.as_ref(), to.as_ref())),
            Self::Loved { yes } => s.loved == *yes,
            Self::Stars { from, to } => inside(&s.stars, from.as_ref(), to.as_ref()),
            Self::Plays { from, to } => inside(&s.plays, from.as_ref(), to.as_ref()),
            Self::Heard { within_days, yes } => s.last_heard.is_some_and(|at| recent(at, *within_days)) == *yes,
            Self::Added { within_days, yes } => recent(s.added, *within_days) == *yes,
            Self::Minutes { from, to } => s.duration_ms.is_some_and(|ms| {
                let at = |m: &u32| u64::from(*m) * 60_000;
                inside(&u64::from(ms), from.as_ref().map(at).as_ref(), to.as_ref().map(at).as_ref())
            }),
            Self::Owned { yes } => s.owned == *yes,
            Self::Lossless { yes } => s.lossless == *yes,
            _ => self.names(s).is_some_and(|(how, text, names)| named(how, &fold(text), names)),
        }
    }
}

fn named(how: Text, text: &str, names: &[String]) -> bool {
    let mut names = names.iter().map(|n| fold(n));
    match how {
        Text::Is => names.any(|n| n == text),
        Text::IsNot => names.all(|n| n != text),
        Text::Contains => names.any(|n| n.contains(text)),
        Text::ContainsNot => names.all(|n| !n.contains(text)),
    }
}

impl SmartRules {
    /// Whether a rule asks about genres, and about composers.
    pub fn asks(&self) -> (bool, bool) {
        let some = |of: fn(&Rule) -> bool| self.rules.iter().any(of);
        (some(|r| matches!(r, Rule::Genre { .. })), some(|r| matches!(r, Rule::Composer { .. })))
    }

    pub fn check(&self) -> Result<(), BadRules> {
        if self.rules.is_empty() {
            return Err(BadRules::None);
        }
        if self.rules.len() > RULES {
            return Err(BadRules::TooMany);
        }
        if self.limit.is_some_and(|n| n == 0 || n > MOST) {
            return Err(BadRules::Limit);
        }
        self.rules.iter().try_for_each(Rule::check)
    }

    /// The songs that meet the rules, in order. `seed` is the playlist's own, for a random order.
    pub fn pick(&self, songs: &[SongFacts], now: UnixMs, seed: u64) -> Vec<RecordingId> {
        let mut held: Vec<&SongFacts> = songs
            .iter()
            .filter(|s| match self.meets {
                Meets::All => self.rules.iter().all(|r| r.met(s, now)),
                Meets::Any => self.rules.iter().any(|r| r.met(s, now)),
            })
            .collect();
        // Equals stand by artist, album and place, whatever the order asked for.
        held.sort_by_cached_key(|s| {
            let album = s.albums.first().map(|a| fold(a));
            (fold(&s.credit), s.year.is_none(), s.year, album, s.place, fold(&s.title), s.recording)
        });
        match self.order {
            SmartOrder::Artist => {}
            SmartOrder::Title => held.sort_by_cached_key(|s| fold(&s.title)),
            SmartOrder::MostPlayed => held.sort_by_key(|s| Reverse(s.plays)),
            SmartOrder::LeastPlayed => held.sort_by_key(|s| s.plays),
            SmartOrder::LastHeard => held.sort_by_key(|s| Reverse(s.last_heard.map(|t| t.0))),
            SmartOrder::LongestUnheard => held.sort_by_key(|s| s.last_heard.map(|t| t.0)),
            SmartOrder::NewestAdded => held.sort_by_key(|s| Reverse(s.added.0)),
            SmartOrder::NewestYear => held.sort_by_key(|s| Reverse(s.year)),
            SmartOrder::OldestYear => held.sort_by_key(|s| (s.year.is_none(), s.year)),
            SmartOrder::BestRated => held.sort_by_key(|s| Reverse((s.stars, s.loved))),
            SmartOrder::Random => {
                // The day's own draw: a refresh later in the day gives the same order.
                let day = now.0.div_euclid(DAY_MS).unsigned_abs();
                held.sort_by_key(|s| {
                    let song = s.recording.raw().unsigned_abs();
                    Pcg64Mcg::seed_from_u64(seed ^ day.rotate_left(32) ^ song.wrapping_mul(0x9E37_79B9_7F4A_7C15))
                        .next_u64()
                });
            }
        }
        held.truncate(self.limit.unwrap_or(MOST).min(MOST) as usize);
        held.into_iter().map(|s| s.recording).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::Id;

    const NOW: UnixMs = UnixMs(1_000 * DAY_MS);

    fn song(n: i64, title: &str, artist: &str) -> SongFacts {
        SongFacts {
            recording: Id::from_raw(n),
            title: title.into(),
            credit: artist.into(),
            artists: vec![artist.into()],
            albums: vec!["Album".into()],
            place: (1, n),
            genres: vec![],
            composers: vec![],
            year: Some(2000),
            loved: false,
            stars: 0,
            plays: 0,
            last_heard: None,
            added: UnixMs(0),
            duration_ms: Some(180_000),
            owned: true,
            lossless: true,
        }
    }

    fn rules(rules: Vec<Rule>) -> SmartRules {
        SmartRules { rules, ..SmartRules::default() }
    }

    fn picked(r: &SmartRules, songs: &[SongFacts]) -> Vec<i64> {
        r.pick(songs, NOW, 7).into_iter().map(Id::raw).collect()
    }

    #[test]
    fn names_are_compared_without_case_accents_or_punctuation() {
        let songs = [song(1, "Jóga", "Björk"), song(2, "Teardrop", "Massive Attack")];
        let about = |how, text: &str| rules(vec![Rule::Artist { how, text: text.into() }]);
        assert_eq!(picked(&about(Text::Is, "bjork"), &songs), [1]);
        assert_eq!(picked(&about(Text::IsNot, "BJÖRK"), &songs), [2]);
        assert_eq!(picked(&about(Text::Contains, "attack"), &songs), [2]);
        assert_eq!(picked(&about(Text::ContainsNot, "attack"), &songs), [1]);
    }

    #[test]
    fn all_or_any_of_the_rules() {
        let mut songs = [song(1, "a", "x"), song(2, "b", "x"), song(3, "c", "x")];
        songs[0].loved = true;
        songs[1].stars = 5;
        songs[1].loved = true;
        let mut r = rules(vec![Rule::Loved { yes: true }, Rule::Stars { from: Some(4), to: None }]);
        assert_eq!(picked(&r, &songs), [2]);
        r.meets = Meets::Any;
        assert_eq!(picked(&r, &songs), [1, 2]);
    }

    #[test]
    fn never_heard_is_not_heard_lately_and_an_unknown_year_is_in_no_range() {
        let mut songs = [song(1, "a", "x"), song(2, "b", "x"), song(3, "c", "x")];
        songs[0].last_heard = Some(UnixMs(NOW.0 - DAY_MS));
        songs[1].last_heard = Some(UnixMs(NOW.0 - 90 * DAY_MS));
        songs[2].year = None;
        assert_eq!(picked(&rules(vec![Rule::Heard { within_days: 30, yes: false }]), &songs), [2, 3]);
        assert_eq!(picked(&rules(vec![Rule::Heard { within_days: 30, yes: true }]), &songs), [1]);
        assert_eq!(picked(&rules(vec![Rule::Year { from: None, to: Some(2000) }]), &songs), [1, 2]);
        let mut longest = rules(vec![Rule::Owned { yes: true }]);
        longest.order = SmartOrder::LongestUnheard;
        assert_eq!(picked(&longest, &songs), [3, 2, 1]);
    }

    #[test]
    fn the_limit_takes_the_first_of_the_order_and_a_day_keeps_its_draw() {
        let mut songs: Vec<SongFacts> = (1..=50).map(|n| song(n, &format!("{n:02}"), "x")).collect();
        songs[30].plays = 9;
        songs[20].plays = 4;
        let mut r = rules(vec![Rule::Owned { yes: true }]);
        r.order = SmartOrder::MostPlayed;
        r.limit = Some(2);
        assert_eq!(picked(&r, &songs), [31, 21]);
        r.order = SmartOrder::Random;
        r.limit = None;
        let today = r.pick(&songs, NOW, 7);
        assert_eq!(today, r.pick(&songs, UnixMs(NOW.0 + 3_600_000), 7));
        assert_ne!(today, r.pick(&songs, UnixMs(NOW.0 + DAY_MS), 7));
        assert_ne!(today, r.pick(&songs, NOW, 8), "another playlist, another draw");
    }

    #[test]
    fn rules_that_say_nothing_are_refused_and_kept_ones_read_back() {
        assert_eq!(rules(vec![]).check(), Err(BadRules::None));
        assert_eq!(rules(vec![Rule::Title { how: Text::Is, text: " ".into() }]).check(), Err(BadRules::NoText));
        assert_eq!(rules(vec![Rule::Year { from: None, to: None }]).check(), Err(BadRules::Range));
        assert_eq!(rules(vec![Rule::Plays { from: Some(3), to: Some(1) }]).check(), Err(BadRules::Range));
        let r = SmartRules { limit: Some(100), ..rules(vec![Rule::Plays { from: Some(1), to: None }]) };
        assert_eq!(r.check(), Ok(()));
        let kept = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<SmartRules>(&kept).unwrap(), r, "{kept}");
        let short: SmartRules = serde_json::from_str(r#"{"rules":[{"about":"loved","yes":true}]}"#).unwrap();
        assert_eq!((short.meets, short.order, short.limit), (Meets::All, SmartOrder::Artist, None));
    }
}
