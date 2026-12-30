//! A year told as a story: its screens in words and colours, for the app to draw. The web's `wrapped.ts` says the same.

use std::sync::Arc;

use chorus_client_core::writes::{Op, playlist_name};
use chorus_domain::id::RecordingUid;
use chorus_wire::wrapped::{Habits, ListeningAge, PartOfDay, Personality, Remarkable, RemarkableDay, Wrapped};

use crate::app::Chorus;
use crate::heard::day_said;
use crate::playlists;
use crate::views::Trouble;

const DARK: u32 = 0x1c_1230;
const WHITE: u32 = 0xff_ffff;
/// The five of the race, told apart by everybody on that ground (checked for colour blindness).
const RACERS: [u32; 5] = [0xc9_8500, 0x3d_8bff, 0xf0_556a, 0xa9_70ff, 0x12_a37a];

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Story {
    pub year: u16,
    /// The first year there is something to tell of.
    pub first_year: u16,
    pub minutes: String,
    /// Plays on each day from 1 January.
    pub days: Vec<u32>,
    pub screens: Vec<StoryScreen>,
    /// To guess the most played one from.
    pub guesses: Vec<Guess>,
    pub race: Vec<Racer>,
    pub habits: Vec<Habit>,
    /// The other half of the night's screen.
    pub morning: Option<StoryScreen>,
    pub age: Option<String>,
    pub personality: Option<String>,
    pub artists: Vec<String>,
    pub songs: Vec<String>,
    /// For [`Chorus::keep_top_songs`].
    pub most_played: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StoryPart {
    First,
    Minutes,
    Guess,
    Song,
    Race,
    OneArtist,
    /// Words, and nothing to draw beside them.
    Plain,
    Personality,
    Age,
    Hours,
    GotAway,
    End,
}

/// One screen; what it hasn't is left out.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StoryScreen {
    pub part: StoryPart,
    /// `RRGGBB`.
    pub ground: u32,
    pub ink: u32,
    pub over: String,
    pub title: String,
    pub big: String,
    pub text: String,
    pub picture: Option<String>,
    pub rows: Vec<StoryRow>,
    pub foot: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct StoryRow {
    pub name: String,
    pub by: String,
    pub count: String,
    pub strong: bool,
    pub dot: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Guess {
    pub title: String,
    pub artist: String,
    pub right: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Racer {
    pub colour: u32,
    /// Plays added up, month by month.
    pub months: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Habit {
    pub left: String,
    pub right: String,
    /// 0: all left.
    pub at: f32,
}

#[uniffi::export]
impl Chorus {
    /// A year's story; `None` when too little was played. The offsets are the clock's in January and in July.
    pub async fn wrapped(
        self: Arc<Self>,
        year: u16,
        january_offset_minutes: i32,
        july_offset_minutes: i32,
    ) -> Result<Option<Story>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let clock = (january_offset_minutes, july_offset_minutes);
            let told = live.session.client.api().wrapped(year, clock).await.map_err(Trouble::of)?;
            Ok(told.as_ref().map(story))
        })
        .await
    }

    /// A playlist of these songs; its id.
    pub async fn keep_top_songs(self: Arc<Self>, year: u16, songs: Vec<String>) -> Result<String, Trouble> {
        let live = self.signed_in()?;
        let songs: Vec<RecordingUid> =
            songs.iter().map(|s| s.parse()).collect::<Result<_, _>>().map_err(Trouble::of)?;
        let name = playlist_name(&format!("Your top songs {year}")).map_err(Trouble::of)?;
        let (made, op) = Op::create_playlist(name);
        self.on_core(async move {
            playlists::changed(&live, op).await?;
            Ok(playlists::add(&live, made, (songs, 0)).await?.playlist)
        })
        .await
    }
}

fn story(y: &Wrapped) -> Story {
    let top = y.songs.first();
    let mut guesses: Vec<_> = y.songs.iter().collect();
    guesses.sort_by_key(|s| s.track.recording);
    Story {
        year: y.year,
        first_year: y.years.iter().map(|x| x.year).min().unwrap_or(y.year).min(y.year),
        minutes: grouped(y.minutes),
        days: y.days.clone(),
        screens: screens(y),
        guesses: guesses
            .into_iter()
            .map(|s| Guess {
                title: s.track.title.clone(),
                artist: s.track.artist.clone(),
                right: top.is_some_and(|t| t.track.recording == s.track.recording),
            })
            .collect(),
        race: y
            .artists
            .iter()
            .zip(RACERS)
            .map(|(a, colour)| {
                let added = a.months.iter().scan(0, |sum, n| {
                    *sum += n;
                    Some(*sum)
                });
                Racer { colour, months: added.collect() }
            })
            .collect(),
        habits: y.personality.as_ref().map(|p| habits(p.is)).unwrap_or_default(),
        morning: y.morning.as_ref().map(|m| part_of_day(m, "With breakfast", "six and eleven", (0xff_b52e, 0x2a_1200))),
        age: y.age.map(|a| a.age.to_string()),
        personality: y.personality.as_ref().map(|p| p.name.clone()),
        artists: y.artists.iter().map(|a| a.artist.name.clone()).collect(),
        songs: y.songs.iter().map(|s| s.track.title.clone()).collect(),
        most_played: y.most_played.iter().map(ToString::to_string).collect(),
    }
}

fn screens(y: &Wrapped) -> Vec<StoryScreen> {
    let mut out = Vec::new();
    if let Some(f) = &y.first {
        let row =
            StoryRow { name: f.track.title.clone(), by: f.track.artist.clone(), strong: true, ..StoryRow::default() };
        out.push(StoryScreen {
            over: format!("{}, {}", day(&f.date), f.time),
            picture: f.track.cover_url.clone(),
            rows: vec![row],
            ..screen(StoryPart::First, 0xe8_361d, WHITE, format!("The first song of your {}", y.year))
        });
    }
    out.push(minutes(y));
    if let Some(top) = y.songs.first() {
        if y.songs.len() == 5 {
            out.push(StoryScreen {
                foot: format!("One of these five you played {}.", times(top.plays)),
                ..screen(StoryPart::Guess, 0x6d_3bff, WHITE, "Guess your top song")
            });
        }
        out.push(top_song(y));
    }
    if y.artists.len() > 1 {
        out.push(race(y));
    }
    out.extend(y.remarkable.iter().map(remarkable));
    if let Some(p) = &y.personality {
        out.push(StoryScreen {
            over: "Your listening personality".to_owned(),
            text: changed(p, y.year),
            ..screen(StoryPart::Personality, 0xc9_f23b, 0x17_220a, p.name.clone())
        });
    }
    out.extend(y.age.map(|a| age(y.year, a)));
    if let (Some(night), Some(_)) = (&y.night, &y.morning) {
        out.push(part_of_day(night, "After midnight", "midnight and five", (0x12_0b33, WHITE)));
    }
    out.extend(looking_back(y));
    out.push(StoryScreen {
        picture: y.artists.first().and_then(|a| a.artist.picture_url.clone()),
        ..screen(StoryPart::End, 0xe8_361d, WHITE, y.year.to_string())
    });
    out
}

fn screen(part: StoryPart, ground: u32, ink: u32, title: impl Into<String>) -> StoryScreen {
    StoryScreen {
        part,
        ground,
        ink,
        title: title.into(),
        over: String::new(),
        big: String::new(),
        text: String::new(),
        picture: None,
        rows: Vec::new(),
        foot: String::new(),
    }
}

fn minutes(y: &Wrapped) -> StoryScreen {
    let days = y.minutes / 1440;
    let rest = if days >= 2 { format!("That is {days} days without a break. ") } else { String::new() };
    let most = y.longest.as_ref().map(|l| {
        let long = if l.minutes < 120 { format!("{} minutes", l.minutes) } else { format!("{} hours", l.minutes / 60) };
        format!(" The longest listening was on {}: {long}.", day(&l.date))
    });
    let text = format!("{rest}Each line is one day of the year.{}", most.unwrap_or_default());
    StoryScreen {
        big: grouped(y.minutes),
        text,
        ..screen(StoryPart::Minutes, 0xff_d84a, DARK, "You pressed play a lot")
    }
}

fn top_song(y: &Wrapped) -> StoryScreen {
    let top = &y.songs[0];
    let theirs = y.songs.iter().filter(|s| s.track.artist == top.track.artist).count();
    let more = ["Two", "Three", "Four", "All"]
        .get(theirs.wrapping_sub(2))
        .map(|n| format!(" {n} of your five most played songs are theirs."))
        .unwrap_or_default();
    StoryScreen {
        over: "Your top song".to_owned(),
        text: format!("{}, {}.{more}", top.track.artist, times(top.plays)),
        picture: top.track.cover_url.clone(),
        ..screen(StoryPart::Song, 0x12_b886, 0x0c_1f19, top.track.title.clone())
    }
}

fn race(y: &Wrapped) -> StoryScreen {
    let (first, second) = (&y.artists[0], &y.artists[1]);
    let by = first.plays.saturating_sub(second.plays);
    let foot = if by <= first.plays / 10 {
        format!("{} won it by {}.", first.artist.name, grouped(by))
    } else {
        format!("{} won it with ease.", first.artist.name)
    };
    let row = |(a, dot): (&chorus_wire::wrapped::WrappedArtist, u32)| StoryRow {
        name: a.artist.name.clone(),
        count: grouped(a.plays),
        dot: Some(dot),
        ..StoryRow::default()
    };
    StoryScreen {
        rows: y.artists.iter().zip(RACERS).map(row).collect(),
        foot,
        ..screen(StoryPart::Race, DARK, WHITE, "The race for your top artist")
    }
}

fn remarkable(d: &RemarkableDay) -> StoryScreen {
    let told = match &d.why {
        Remarkable::OneArtist { artist, plays, of } => StoryScreen {
            text: if plays == of {
                format!("All {} songs you played that day were theirs.", grouped(*of))
            } else {
                format!("{} of the {} songs you played that day were theirs.", grouped(*plays), grouped(*of))
            },
            picture: artist.picture_url.clone(),
            ..screen(StoryPart::OneArtist, 0xff_7ab8, 0x2b_0719, format!("The day of {}", artist.name))
        },
        Remarkable::NewArtists { artists } => StoryScreen {
            big: grouped(*artists),
            text: "artists you had never heard before, all on one day.".to_owned(),
            ..screen(StoryPart::Plain, 0x00_a7b5, 0x04_191c, "You went exploring")
        },
        Remarkable::Old { year } => StoryScreen {
            big: year.to_string(),
            text: "The average year of the songs you played that day. No other day went back as far.".to_owned(),
            ..screen(StoryPart::Plain, 0x0f_5fff, WHITE, "You went back to")
        },
        Remarkable::Unusual { genres } => StoryScreen {
            text: "That day you played what you hardly ever play:".to_owned(),
            rows: genres.iter().map(|g| StoryRow { name: g.clone(), strong: true, ..StoryRow::default() }).collect(),
            ..screen(StoryPart::Plain, 0x6d_3bff, WHITE, "Not like you at all")
        },
    };
    StoryScreen { over: format!("A day to remember: {}", day(&d.date)), ..told }
}

fn age(year: u16, a: ListeningAge) -> StoryScreen {
    let was = a.was.map(|was| format!(" In {} it was {was}.", year - 1)).unwrap_or_default();
    let born = i64::from(year) - i64::from(a.age);
    StoryScreen {
        over: "Your listening age".to_owned(),
        big: a.age.to_string(),
        text: format!(
            "Half of what you played came out in {} or later. Whoever was 18 then is {} now.{was}",
            a.middle_year, a.age
        ),
        ..screen(StoryPart::Age, 0xff_9a3d, 0x2a_1200, format!("You listen like somebody born in {born}"))
    }
}

fn part_of_day(p: &PartOfDay, over: &str, between: &str, (ground, ink): (u32, u32)) -> StoryScreen {
    let theirs = if p.theirs == p.plays { "all".to_owned() } else { grouped(p.theirs) };
    StoryScreen {
        over: over.to_owned(),
        text: format!("{} plays between {between}, {theirs} of them theirs.", grouped(p.plays)),
        ..screen(StoryPart::Hours, ground, ink, p.artists.first().map(|a| a.name.clone()).unwrap_or_default())
    }
}

/// What is gone, what came back, and who ruled each year.
fn looking_back(y: &Wrapped) -> Vec<StoryScreen> {
    let mut out = Vec::new();
    if let Some(g) = &y.got_away {
        out.push(StoryScreen {
            over: "The one that got away".to_owned(),
            text: format!("{} plays until {}. Not one since.", grouped(g.plays), month(&g.date)),
            picture: g.artist.picture_url.clone(),
            ..screen(StoryPart::GotAway, 0x8b_1e3f, 0xff_e9d6, g.artist.name.clone())
        });
    }
    if !y.came_back.is_empty() {
        let row = |c: &chorus_wire::wrapped::CameBack| {
            let (since, plays) = (month(&c.silent_since), times(c.plays));
            let year = c.silent_since.get(..4).unwrap_or_default();
            StoryRow {
                name: c.track.title.clone(),
                by: format!("{}, silent since {since} {year}. Played {plays} this year.", c.track.artist),
                strong: true,
                ..StoryRow::default()
            }
        };
        out.push(StoryScreen {
            rows: y.came_back.iter().map(row).collect(),
            ..screen(StoryPart::Plain, 0xf4_b6d8, 0x2b_0719, "You came back to")
        });
    }
    if y.years.len() > 1 {
        let last = &y.years[y.years.len().saturating_sub(9)..];
        let row = |x: &chorus_wire::wrapped::YearOf| StoryRow {
            name: format!("{}  {}", x.year, x.artist.name),
            count: grouped(x.plays),
            strong: x.year == y.year,
            ..StoryRow::default()
        };
        out.push(StoryScreen {
            text: "Who ruled each year".to_owned(),
            rows: last.iter().map(row).collect(),
            ..screen(StoryPart::Plain, 0xf4_efe4, DARK, "Time machine")
        });
    }
    out
}

fn habits(h: Habits) -> Vec<Habit> {
    let habit = |left: &str, right: &str, at| Habit { left: left.to_owned(), right: right.to_owned(), at };
    vec![
        habit("Old friends", "New artists", h.new_artists),
        habit("Repeats", "Variety", h.variety),
        habit("Older music", "New releases", h.new_releases),
        habit("Song by song", "Whole albums", h.albums),
    ]
}

/// How this year's habits differ from the last one's, the greatest change first.
fn changed(p: &Personality, year: u16) -> String {
    let Some(was) = p.was else { return "This is how you listen.".to_owned() };
    let mut says: Vec<(f32, &str)> = [
        (p.is.new_artists - was.new_artists, "more new artists", "more of your old friends"),
        (p.is.variety - was.variety, "fewer repeats", "more repeats"),
        (p.is.new_releases - was.new_releases, "more new releases", "more older music"),
        (p.is.albums - was.albums, "more whole albums", "fewer whole albums"),
    ]
    .into_iter()
    .filter(|(by, ..)| by.abs() >= 0.05)
    .map(|(by, up, down)| (by.abs(), if by > 0.0 { up } else { down }))
    .collect();
    says.sort_by(|a, b| b.0.total_cmp(&a.0));
    let says: Vec<_> = says.into_iter().map(|(_, say)| say).collect();
    let before = year - 1;
    match &says[..] {
        [] => format!("You listen as you did in {before}."),
        [one] => format!("Compared with {before}: {one}."),
        [first @ .., last] => format!("Compared with {before}: {} and {last}.", first.join(", ")),
    }
}

fn day(date: &str) -> String {
    day_said(date).unwrap_or_else(|| date.to_owned())
}

fn month(date: &str) -> String {
    day(date).split_once(' ').map(|(_, month)| month.to_owned()).unwrap_or_default()
}

fn times(n: u32) -> String {
    if n == 1 { "once".to_owned() } else { format!("{} times", grouped(n)) }
}

/// "20,425".
fn grouped(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_days_read_well() {
        assert_eq!(
            [grouped(7), grouped(999), grouped(20_425), grouped(1_000_000)],
            ["7", "999", "20,425", "1,000,000"]
        );
        assert_eq!((day("2026-03-27").as_str(), month("2026-03-27").as_str()), ("27 March", "March"));
        assert_eq!((times(1).as_str(), times(44).as_str()), ("once", "44 times"));
    }

    #[test]
    fn a_personality_is_told_against_the_year_before() {
        let is = Habits { new_artists: 0.27, variety: 0.64, new_releases: 0.39, albums: 0.2 };
        let was = Habits { new_artists: 0.21, variety: 0.34, new_releases: 0.13, albums: 0.19 };
        let said = |was| changed(&Personality { name: String::new(), is, was }, 2026);
        assert_eq!(said(Some(was)), "Compared with 2025: fewer repeats, more new releases and more new artists.");
        assert_eq!(said(Some(is)), "You listen as you did in 2025.");
        assert_eq!(said(None), "This is how you listen.");
    }

    #[test]
    fn a_story_leaves_out_what_there_is_not_to_tell() {
        let y: Wrapped = serde_json::from_value(serde_json::json!({
            "year": 2026, "until": "2026-11-15", "plays": 60, "minutes": 3000, "days": [1, 0, 3],
            "longest": {"date": "2026-07-01", "minutes": 458}, "first": null, "songs": [], "artists": [],
            "remarkable": [{"date": "2026-03-27", "why": {"kind": "old", "year": 1978}}], "personality": null,
            "age": {"age": 26, "middle_year": 2018, "was": 35}, "night": null, "morning": null, "got_away": null,
            "came_back": [], "years": [], "most_played": [],
        }))
        .unwrap();
        let told = story(&y);
        let parts: Vec<_> = told.screens.iter().map(|s| s.part).collect();
        assert_eq!(parts, [StoryPart::Minutes, StoryPart::Plain, StoryPart::Age, StoryPart::End]);
        assert_eq!(
            told.screens[0].text,
            "That is 2 days without a break. Each line is one day of the year. The longest listening was on 1 July: 7 hours."
        );
        assert_eq!(
            (told.screens[1].big.as_str(), told.screens[1].over.as_str()),
            ("1978", "A day to remember: 27 March")
        );
        assert_eq!(told.first_year, 2026);
    }
}
