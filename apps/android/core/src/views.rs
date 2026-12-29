//! What the screens draw. Ids are the server's, as text: Kotlin only hands them back.

use chorus_client_core::api::{Admission, Failure};
use chorus_client_core::now;
use chorus_wire::connect::Remote;

use crate::beyond::Card;
use crate::browse::Sorting;

/// A song in a list.
#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// `None` for one the library doesn't hold: [`Self::far_album`] then.
    pub album_id: Option<String>,
    /// For [`crate::app::Chorus::cover`].
    pub cover: Option<String>,
    pub number: Option<String>,
    /// "Disc 2", on an album of several.
    pub disc: Option<String>,
    pub duration_ms: u64,
    pub loved: bool,
    /// It plays without the server.
    pub here: bool,
    /// The service it streams from ("YouTube Music"); `None` when the server has a file of it.
    pub streams: Option<String>,
    /// The service that has it too, when the server has a file of it.
    pub also_streams: Option<String>,
    /// What plays is marked as explicit.
    pub explicit: bool,
    /// Whether the server may be asked for its file.
    pub own: Own,
    /// It is kept on this phone by itself, not with an album or a playlist.
    pub pinned: bool,
    /// What it is kept on this phone with: the name of an album, an artist or a playlist.
    pub kept_with: Option<String>,
    pub hated: bool,
    /// Given by the person, 0 for none.
    pub stars: u8,
    /// Never played unless picked: out of shuffles, radios and mixes.
    pub hidden: bool,
    /// As [`Album::letter`].
    pub letter: String,
    /// It was to come to this phone and couldn't: "Try again" stands on the Downloads page.
    pub missed: bool,
    /// Its album at the server, for [`crate::app::Chorus::far_album`], when the library doesn't hold it.
    pub far_album: Option<String>,
    /// Its main artist at the server, for [`crate::app::Chorus::far_artist`]: also one the library has no page of.
    pub far_artist: Option<String>,
}

/// Somebody credited on a song, for its menu.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SongBy {
    pub id: String,
    pub name: String,
    /// The first named, by whom the song counts as theirs: turned away, it goes with them.
    pub main: bool,
    /// The person never wants to hear them unasked.
    pub away: bool,
}

/// Which part of the library a list shows (chorus-client-core `where_is`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Enum)]
pub enum Where {
    #[default]
    All,
    /// The server has a file of it.
    Server,
    /// It plays on this phone without the server.
    Phone,
}

impl From<Where> for chorus_client_core::where_is::Where {
    fn from(at: Where) -> Self {
        match at {
            Where::All => Self::All,
            Where::Server => Self::Server,
            Where::Phone => Self::Device,
        }
    }
}

/// A streamed song's way into the library's files on the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Enum)]
pub enum Own {
    /// Nothing to ask for: a file is there already, or this person may not download there.
    #[default]
    No,
    Can,
    /// Its download waits or runs.
    Coming,
    /// Its last download failed; it can be asked for again.
    Failed,
}

impl Own {
    /// The server can be asked for its file.
    pub const fn asks(self) -> bool {
        matches!(self, Self::Can | Self::Failed)
    }
}

/// What downloading some places would come to, before anybody is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Record)]
pub struct Weight {
    pub songs: u32,
    /// Songs the server would download.
    pub to_server: u32,
    /// Songs this phone would download.
    pub to_phone: u32,
}

/// What a song says.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Words {
    /// There is nothing to sing.
    pub instrumental: bool,
    pub lines: Vec<Sung>,
    /// Each line in Latin letters by the song's own romanised version; empty when it has none.
    pub latin: Vec<Option<String>>,
    /// The versions there are, the one shown first.
    pub versions: Vec<Version>,
}

/// One version of a song's words.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Version {
    pub id: String,
    /// "Original, from LRCLIB".
    pub name: String,
    /// How much sooner the person has its lines come (negative: later).
    pub moved_ms: i64,
    /// The person chose it.
    pub chosen: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Sung {
    pub text: String,
    /// It is the one being sung from here on; `None` for words without times.
    pub from_ms: Option<u64>,
    /// Where to go to hear it.
    pub seek_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Album {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub year: Option<i32>,
    pub cover: Option<String>,
    pub songs: u32,
    /// How many of them the server has as files.
    pub files: u32,
    /// How many of them play without the server.
    pub here: u32,
    pub loved: bool,
    /// What it stands under in a list sorted by a name; empty in any other.
    pub letter: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Artist {
    pub id: String,
    pub name: String,
    pub albums: u32,
    pub cover: Option<String>,
    /// How many of their songs play without the server.
    pub here: u32,
    pub loved: bool,
    /// As [`Album::letter`].
    pub letter: String,
}

/// What adding songs to a playlist came to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Added {
    pub playlist: String,
    /// The new entries, to take them out again.
    pub entries: Vec<String>,
    /// Songs left out: neither this phone nor the server could say which they are.
    pub unknown: u32,
}

/// A playlist songs can be added to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Taker {
    pub playlist: Playlist,
    /// It has all of them already.
    pub has: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub songs: u32,
    /// The covers of its first albums, at most four.
    pub covers: Vec<String>,
    /// Songs may be added to it.
    pub editable: bool,
    /// The person's own folder it is in.
    pub folder: Option<String>,
    /// A service or the server made it for the person.
    pub made: bool,
    /// They pinned it: it stands first in every order.
    pub pinned: bool,
    /// How many of its songs the server has as files.
    pub files: u32,
    /// How many of its songs play without the server.
    pub here: u32,
    /// As [`Album::letter`].
    pub letter: String,
}

/// The ListenBrainz playlist that one here follows.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Follows {
    /// Its page.
    pub address: String,
    /// Who made it there.
    pub by: Option<String>,
    /// It is no longer there, or no longer public: the songs stay as they were.
    pub gone: bool,
}

/// A song of a playlist that nobody could tell: only its name is known.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Gap {
    /// `None` where the person may not change the playlist.
    pub entry: Option<String>,
    pub title: String,
    pub artist: String,
    /// How many of [`Page::songs`] stand before it.
    pub at: u32,
    /// Why it isn't found, in words. Empty: its stream is looked for when it is played, and nothing is wrong.
    pub why: String,
}

/// Something with songs, opened.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct Page {
    pub title: String,
    /// Under the title: the artist of an album, the owner of a playlist.
    pub by: String,
    /// The artist's page, where `by` is one that has one; a composer's own.
    pub by_id: Option<String>,
    /// "2007 · 13 songs · 52 min".
    pub facts: String,
    pub covers: Vec<String>,
    /// An artist's records.
    pub albums: Vec<Album>,
    /// The labels an album came out on.
    pub labels: Vec<String>,
    pub songs: Vec<Song>,
    /// Kept on this phone in full (a pin), and how many of its songs are here.
    pub kept: bool,
    pub here: u32,
    /// A playlist's: each song's entry, for taking it out; empty where that isn't allowed.
    pub entries: Vec<String>,
    /// A playlist's: which of `songs` are only the best guess, by their place ([`crate::app::Chorus::guess_offers`]).
    pub guesses: Vec<u32>,
    /// A playlist's: the songs nothing plays, in order.
    pub gaps: Vec<Gap>,
    /// A playlist's: the order it is shown and played in ([`crate::app::Chorus::playlist_ways`]).
    pub order: Option<Sorting>,
    /// A playlist of the person's own, to rename or delete.
    pub mine: bool,
    /// A playlist the person pinned to the top.
    pub pinned: bool,
    /// A playlist that rules fill.
    pub smart: bool,
    /// A playlist that follows one at ListenBrainz: nobody changes its songs here.
    pub follows: Option<Follows>,
    /// An album's or an artist's marks.
    pub starred: bool,
    pub stars: u8,
    pub hidden: bool,
    /// An artist the person never wants to hear unasked.
    pub refused: bool,
}

/// Where songs are played from: the queue says so, and goes on through it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum Place {
    Album {
        id: String,
    },
    Artist {
        id: String,
    },
    Playlist {
        id: String,
    },
    Songs,
    /// What plays without the server.
    Here,
    Loved,
    /// The songs played most in the last 30 days.
    Month,
    /// One song by itself.
    Song {
        id: String,
    },
    /// Songs a person picked, in that order.
    Picked {
        ids: Vec<String>,
    },
    /// Known after [`crate::app::Chorus::gather`].
    Genre {
        id: String,
    },
    /// Known after [`crate::app::Chorus::gather`].
    Composer {
        id: String,
    },
    Decade {
        from: i32,
    },
    /// A record label, by its name.
    Label {
        name: String,
    },
    /// A series of albums, by its MusicBrainz id. Known after [`crate::app::Chorus::gather`].
    Series {
        id: String,
    },
    /// Another edition of an album than the one shown first. Known after [`crate::app::Chorus::gather`].
    Edition {
        album: String,
        id: String,
    },
}

/// The first screen, as far as it is known now.
#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
pub struct Home {
    /// The last albums played.
    pub recent: Vec<Album>,
    pub week: Option<Week>,
    /// Most played in the last 30 days: the first songs of [`Place::Month`], and the albums.
    pub songs: Vec<Often>,
    pub month: Vec<Counted>,
    /// Favourites not played for half a year.
    pub missed: Vec<Counted>,
    pub newest: Vec<Album>,
    pub random: Vec<Album>,
}

/// A song and how often it was played.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Often {
    pub song: Song,
    pub plays: u32,
}

/// An album and how often, or how long ago, it was played.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Counted {
    pub album: Album,
    pub plays: u32,
    pub last_ms: i64,
}

/// The last seven days, today last.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Week {
    pub days: Vec<Day>,
    pub songs: u32,
    /// The artist played most.
    pub mostly: Option<String>,
    /// There were more songs than were counted.
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Day {
    pub name: String,
    pub songs: u32,
}

/// What the server wants a person to know: a service that refuses an account, broken streams.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Alert {
    /// What to remember of one that was put away.
    pub key: String,
    pub says: String,
}

/// One song played, once.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Listen {
    pub id: String,
    /// Milliseconds since 1970; the next page of the history is before the last one's.
    pub at_ms: i64,
    /// As it was heard, whatever song it is taken for.
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The song it is; `None` when only its name is known.
    pub song: Option<Song>,
    /// `song` is the best guess.
    pub guess: bool,
    /// For [`crate::app::Chorus::play_listen`].
    pub key: String,
    /// The service that hasn't got it yet, and why: "ListenBrainz: waits to be sent".
    pub late: Option<String>,
    /// What is known of how it was heard, where it says something: "skipped · on Kitchen".
    pub how: Option<String>,
}

/// What plays now, on any device.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Sounding {
    pub title: String,
    pub artist: String,
    pub on: Option<String>,
    /// The song as the lists show it, when it is known.
    pub song: Option<Song>,
    pub since_ms: i64,
}

/// What the listens add up to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Statistics {
    pub listens: u32,
    pub songs: u32,
    pub artists: u32,
    /// How long it all was: "12 h 5 min".
    pub heard: String,
    /// Each of `over_time` is a month, not a day.
    pub monthly: bool,
    pub over_time: Vec<Since>,
    /// 24, from midnight.
    pub by_hour: Vec<u32>,
    pub top_artists: Vec<Ranked>,
    pub top_albums: Vec<Ranked>,
    pub top_songs: Vec<Ranked>,
    /// Begun and skipped before they counted: how many, and which the most often.
    pub skipped: u32,
    pub most_skipped: Vec<Ranked>,
}

/// A year or a month of listening told back.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Recap {
    /// What it adds up to, a sentence each; none: nothing was played.
    pub says: Vec<String>,
    /// The years there are to tell begin with this one.
    pub first_year: Option<u16>,
    pub artists: Vec<Ranked>,
    pub albums: Vec<Ranked>,
    pub songs: Vec<Ranked>,
    /// Artists heard for the first time.
    pub met: Vec<Ranked>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Since {
    /// Its first day, "2026-12-22".
    pub start: String,
    pub listens: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Ranked {
    /// `None` when the library has no page for it.
    pub place: Option<Place>,
    pub name: String,
    pub by: String,
    pub cover: Option<String>,
    pub plays: u32,
}

/// The row that was tapped. Its place is looked up again when the list has changed since.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct At {
    pub index: u32,
    pub song: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
pub struct Found {
    pub artists: Vec<FoundArtist>,
    pub albums: Vec<FoundAlbum>,
    pub playlists: Vec<Playlist>,
    pub songs: Vec<Song>,
    /// Songs with the words in their lyrics; none without the server.
    pub sung: Vec<InLyrics>,
    /// Nothing is written as the words were typed: these come close.
    pub close: bool,
}

/// Of the library, or only on the server: a card that opens it all the same.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FoundArtist {
    Here { artist: Artist },
    Far { card: Card },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FoundAlbum {
    Here { album: Album },
    Far { card: Card },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InLyrics {
    pub song: Song,
    /// The line that has the words.
    pub line: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Enum)]
pub enum Again {
    #[default]
    Off,
    All,
    One,
}

/// A device in the picker.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Device {
    pub id: u64,
    pub name: String,
    pub here: bool,
    /// It plays, or would.
    pub chosen: bool,
    /// Its connection broke; it is waited for.
    pub reconnecting: bool,
}

impl From<now::Device> for Device {
    fn from(d: now::Device) -> Self {
        Self { id: d.id.0, name: d.name, here: d.here, chosen: d.chosen, reconnecting: d.reconnecting }
    }
}

/// An app of another API (Finamp, a Subsonic app) that plays now. It plays a queue of its own.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Beside {
    pub device: String,
    /// "Finamp (Pixel 8a)".
    pub name: String,
    pub title: String,
    pub artist: String,
    /// The song as the lists show it, when it is known.
    pub song: Option<Song>,
    pub playing: bool,
    /// Where it was as this was made; `None` when it doesn't say.
    pub position_ms: Option<u64>,
    /// It takes play, pause, next, previous and seek.
    pub steers: bool,
    /// 0–100, when it takes a volume too.
    pub volume: Option<u8>,
    /// It told its queue: that can go on in chorus.
    pub offers: bool,
}

/// An app of another API that is open and plays nothing: the queue can go on there.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Ready {
    pub device: String,
    pub name: String,
}

/// A button of a [`Beside`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Button {
    Play,
    Pause,
    Next,
    Previous,
    Seek { ms: u64 },
    Volume { percent: u8 },
}

impl From<Button> for Remote {
    fn from(b: Button) -> Self {
        match b {
            Button::Play => Self::Play,
            Button::Pause => Self::Pause,
            Button::Next => Self::Next,
            Button::Previous => Self::Previous,
            Button::Seek { ms } => Self::Seek { position_ms: ms, entry: None },
            Button::Volume { percent } => Self::Volume { percent },
        }
    }
}

/// The player, whichever device it is on.
#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
pub struct Player {
    /// Nothing until it is known what plays: never a song from another day shown as the one that plays.
    pub song: Option<Song>,
    /// It only waits here from another time: shown, but not as playing.
    pub remembered: bool,
    pub playing: bool,
    pub waiting: bool,
    pub position_ms: u64,
    /// In percent: how fast it moves while playing.
    pub speed: u16,
    pub volume: u8,
    pub shuffled: bool,
    pub again: Again,
    pub devices: Vec<Device>,
    pub beside: Vec<Beside>,
    pub ready: Vec<Ready>,
    /// The device that plays, when it is another one.
    pub on: Option<String>,
    /// The device playback is on its way to.
    pub moving_to: Option<String>,
    pub connected: bool,
    /// "Next from: Geogaddi".
    pub from: String,
    /// What went wrong and still stands.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Part {
    Now,
    /// Queued by hand: plays before the rest.
    Next,
    /// The rest of what was started.
    From,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Queued {
    pub entry: u64,
    pub part: Part,
    pub song: Song,
}

/// A song that played in this queue before the one now on.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlayedBefore {
    pub entry: u64,
    pub song: Song,
}

/// A row of the queue as it stands on the screen.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Stood {
    pub entry: u64,
    pub song: String,
}

/// How the copy of the library is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Enum)]
pub enum Copying {
    #[default]
    Starting,
    Running,
    Done,
    /// The server can't be reached: what is here is shown.
    Offline,
    /// The server no longer takes this phone's key: sign in again.
    Refused,
}

/// Whether the server can be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Enum)]
pub enum Reached {
    /// It answers, or nothing says it doesn't.
    #[default]
    Here,
    /// Offline mode is on.
    Chosen,
    /// The phone itself has no network.
    NoNetwork,
    /// The phone is on a network, and the server doesn't answer.
    NoAnswer,
    /// A login page answers for it.
    LoginPage,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
pub struct Status {
    pub copying: Copying,
    pub reached: Reached,
    /// The first copy: how many of how many things are here.
    pub done: u32,
    pub total: u32,
    /// "120 songs · 4.1 GB".
    pub kept: String,
    /// Songs to be kept that aren't here yet, out of `wanted`.
    pub left: u32,
    pub wanted: u32,
    /// Those that couldn't be downloaded.
    pub failed: u32,
    /// Too little room is left on the phone for them.
    pub full: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum News {
    /// Albums, artists, playlists: read the lists again.
    Library,
    /// Marks changed: these rows of the list of songs are different now. `here`: and so is how much of an album,
    /// an artist or a playlist is on this phone.
    Songs {
        songs: Vec<Song>,
        here: bool,
    },
    Queue,
    /// The list of what the server downloads.
    Fetches,
    /// The music that was on the phone already ([`crate::own_music`]).
    OwnMusic,
    /// Something failed, or was undone, that nobody waits for an answer to: to be said once.
    Said {
        says: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Enum)]
pub enum State {
    /// Nothing is loaded.
    #[default]
    Stopped,
    Paused,
    Playing,
}

/// What Android's media session shows.
#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
pub struct Now {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    /// A picture file of this app.
    pub cover: Option<String>,
    pub state: State,
    /// Playing, but its sound isn't here yet: the position stands still.
    pub waiting: bool,
    pub position_ms: u64,
    /// In percent: how fast it moves while playing.
    pub speed: u16,
    /// 0 to 100.
    pub volume: u8,
    /// The device that plays, when it is another one.
    pub on: Option<String>,
}

impl From<&now::Now> for Now {
    fn from(now: &now::Now) -> Self {
        Self {
            title: now.title.clone(),
            artist: now.artist.clone(),
            album: now.album.clone(),
            duration_ms: now.duration_ms,
            cover: now.cover.as_deref().and_then(|c| c.to_str()).map(str::to_owned),
            state: match now.state {
                now::State::Stopped => State::Stopped,
                now::State::Paused => State::Paused,
                now::State::Playing => State::Playing,
            },
            waiting: now.waiting,
            position_ms: now.position_ms,
            speed: now.speed.percent(),
            volume: now.volume,
            on: now.on.clone(),
        }
    }
}

/// Told from the core's threads, never the main one.
#[uniffi::export(with_foreign)]
pub trait Listener: Send + Sync {
    fn player(&self, player: Player);
    fn status(&self, status: Status);
    fn news(&self, news: News);
    fn now(&self, now: Now);
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Account {
    pub server: String,
    pub user: String,
    pub device: String,
}

/// The ways in a server has.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Ways {
    pub password: bool,
    pub pairing: bool,
    /// The identity provider's host.
    pub idp: Option<String>,
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum Way {
    /// As whoever just signed in at the login page in front of the server.
    Here,
    Pair,
    Idp,
    Password {
        user: String,
        password: String,
    },
    Key {
        key: String,
    },
}

/// A code to approve somewhere else.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Code {
    pub page: String,
    pub code: String,
    /// The page with the code already in it.
    pub complete: Option<String>,
    pub expires_in: u64,
}

#[uniffi::export(with_foreign)]
pub trait Prompt: Send + Sync {
    fn show(&self, code: Code);
    /// The `Cookie` header this app's own browser would send to `url`, if it holds anything for it. Only the login
    /// page's addresses are asked about.
    fn cookies(&self, url: String) -> Option<String>;
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum Trouble {
    /// A login page answered instead of chorus: ask for its token.
    #[error("A login page answers in front of this server.")]
    Gated,
    #[error("{why}")]
    Failed { why: String },
    /// The server said no to this very thing: asked again, it says the same.
    #[error("{why}")]
    Refused { why: String },
}

/// Why the streaming services gave no answer: the server's words, where it has any.
pub(crate) fn unanswered(why: Option<String>) -> String {
    why.map_or_else(
        || "The streaming services didn’t answer in time. Try again later.".to_owned(),
        |why| format!("{}.", crate::shelf::capital(why.trim_end_matches('.'))),
    )
}

impl Trouble {
    pub(crate) fn of(e: impl std::fmt::Display) -> Self {
        Self::Failed { why: e.to_string() }
    }

    /// A request that failed, told apart from one that was refused.
    pub(crate) fn asking(e: &Failure) -> Self {
        match e {
            Failure::Status { .. } if e.admission() == Admission::Refused => Self::Refused { why: e.to_string() },
            _ => Self::of(e),
        }
    }
}
