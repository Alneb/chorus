//! What the library doesn't hold: Discover, albums and artists in full, the stream providers. Asked of the
//! server each time. A song that isn't here gets its place when somebody plays it, or wants its menu.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chorus_client_core::api::Failure;
use chorus_client_core::discover;
use chorus_client_core::format::{capital, plural, sort_key};
use chorus_client_core::whole;
use chorus_domain::id::{ArtistUid, Mbid, ReleaseUid, TrackUid};
use chorus_domain::queue::{ContextRef, QueueOp};
use chorus_domain::stream::RemoteKind;
use chorus_wire::discover::{ArtistRelation, DiscoverArtist, RemoteHitDto, SearchOutcome, Shelf as Offered};
use chorus_wire::info::InfoDto;
use chorus_wire::library::TrackDto;
use chorus_wire::whole::{AlbumCardDto, AlbumSavingDto, CreditedArtistDto, FullTrackDto, PlayWithDto};
use tokio::task::JoinSet;

use crate::app::{Chorus, recording};
use crate::live::Live;
use crate::shelf::{Shelf, length};
use crate::steer::{self, Ask};
use crate::views::{Own, Place, Song, Trouble};

/// Where a card leads.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum To {
    Here {
        place: Place,
    },
    /// For [`Chorus::far_album`].
    Album {
        at: String,
    },
    /// For [`Chorus::far_artist`].
    Artist {
        at: String,
    },
}

/// An album or an artist, here or not.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Card {
    pub to: To,
    pub title: String,
    pub note: String,
    pub cover: Option<String>,
    /// An artist suggested, for [`Chorus::dismiss`].
    pub suggested: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
#[expect(clippy::struct_field_names, reason = "a shelf of cards is its cards")]
pub struct Cards {
    pub title: String,
    pub cards: Vec<Card>,
    /// They are people.
    pub round: bool,
}

/// A song of a list, here or not.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Listed {
    pub title: String,
    pub artist: String,
    pub number: Option<u32>,
    pub duration_ms: u64,
    pub cover: Option<String>,
    /// It has its place here already.
    pub song: Option<Song>,
    /// What plays it, for [`Chorus::play_listed`] and [`Chorus::place_listed`].
    pub play: String,
}

/// An album of the library as a whole, whatever part of it is here.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WholeAlbum {
    /// Every song in its order, when some never played here; empty when the library's own list is the whole.
    pub songs: Vec<Listed>,
    /// Songs the server has as files, of all.
    pub here: u32,
    pub all: u32,
    /// `false`: nobody could say for sure which songs the album has.
    pub known: bool,
    /// Those that aren't there can be asked for: this person may, and the folders can be written.
    pub can_own: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Credited {
    pub name: String,
    pub to: To,
}

/// An album or an artist in full, wherever its parts are.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Far {
    pub at: String,
    pub title: String,
    pub by: Vec<Credited>,
    pub facts: String,
    pub cover: Option<String>,
    pub songs: Vec<Listed>,
    pub shelves: Vec<Cards>,
    /// How far this list can be trusted.
    pub foot: String,
    /// What came of saving it.
    pub saved: Option<String>,
    /// The library has it: open this instead.
    pub here: Option<Place>,
}

/// One shelf of Discover.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Suggested {
    Things { cards: Cards },
    Songs { title: String, note: String, songs: Vec<Listed> },
}

/// What the stream providers have for some words.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Streams {
    pub albums: Vec<Card>,
    pub artists: Vec<Card>,
    pub songs: Vec<Listed>,
    /// Some providers are still being asked: the same question again gets their answer.
    pub slow: bool,
    /// Who didn't answer.
    pub silent: String,
}

/// What others wrote about an album or an artist.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct About {
    pub text: String,
    /// "Wikipedia, CC BY-SA 4.0".
    pub from: String,
    pub page: Option<String>,
    pub links: Vec<Link>,
    /// Of a band the library doesn't have.
    pub members: Vec<Credited>,
    /// The bands of an artist the library doesn't have.
    pub bands: Vec<Credited>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Link {
    pub name: String,
    pub url: String,
}

#[uniffi::export]
impl Chorus {
    /// What to hear next: artists, albums and songs, from what this person plays.
    pub async fn discover(self: Arc<Self>) -> Result<Vec<Suggested>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let home = live.session.client.api().discover_home().await.map_err(Trouble::of)?;
            Ok(home.shelves.into_iter().filter_map(|s| suggested(&live, s)).collect())
        })
        .await
    }

    /// Never suggest an artist again, or do.
    pub async fn dismiss(self: Arc<Self>, suggested: String, on: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let artist = Mbid::parse(&suggested).map_err(Trouble::of)?;
        self.on_core(async move { live.session.client.api().dismiss_artist(artist, on).await.map_err(Trouble::of) })
            .await
    }

    /// Search the stream providers. What the library has under the same name is left out.
    pub async fn search_streams(self: Arc<Self>, words: String) -> Result<Streams, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            let found = api.discover_search(&words, discover::LIMIT, discover::WAIT_MS).await.map_err(Trouble::of)?;
            let of = |wanted: fn(SearchOutcome) -> bool| {
                let names = found.providers.iter().filter(|p| wanted(p.outcome)).map(|p| p.provider.display_name());
                names.collect::<Vec<_>>().join(", ")
            };
            let slow = !of(|o| o == SearchOutcome::Late).is_empty();
            let silent = of(|o| matches!(o, SearchOutcome::Failed | SearchOutcome::Paused));
            let shelf = live.shelf();
            let songs = found.hits.iter().filter(|h| !shelf.has(&h.title, &h.artists.join(", ")));
            Ok(Streams {
                songs: songs.filter_map(offered).collect(),
                albums: found.hits.iter().filter(|h| h.kind == RemoteKind::Album).map(album_hit).collect(),
                artists: people(&found.hits),
                slow,
                silent: if silent.is_empty() { silent } else { format!("{silent} didn’t answer.") },
            })
        })
        .await
    }

    /// An album in full: every song of it, wherever it is.
    pub async fn far_album(self: Arc<Self>, at: String) -> Result<Far, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { far_album(&live, &at).await.map_err(Trouble::of) }).await
    }

    /// An artist in full: every album, and the songs people know them by.
    pub async fn far_artist(self: Arc<Self>, at: String) -> Result<Far, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { far_artist(&live, &at).await.map_err(Trouble::of) }).await
    }

    /// What is known of an album of the library as a whole; nothing when its list can't be asked for.
    pub async fn whole_album(self: Arc<Self>, id: String) -> Result<Option<WholeAlbum>, Trouble> {
        let live = self.signed_in()?;
        let id = id.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let Some(edition) = live.shelf().library.album(id).and_then(|a| a.edition) else { return Ok(None) };
            let a = live.session.client.api().full_album(&format!("chorus:{edition}")).await.map_err(Trouble::of)?;
            let file = |t: &&FullTrackDto| matches!(&t.play, PlayWithDto::Ours { track } if track.streamed.is_none());
            let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
            let (here, all, known) =
                (count(a.tracks.iter().filter(file).count()), count(a.tracks.len()), a.list_from != "ours");
            let songs: Vec<Listed> = a.tracks.into_iter().map(|t| listed(&live, t)).collect();
            let missing = songs.iter().any(|s| s.song.is_none());
            Ok(Some(WholeAlbum {
                songs: if missing { songs } else { Vec::new() },
                here,
                all,
                known,
                can_own: live.shelf().coming.is_some(),
            }))
        })
        .await
    }

    /// Have the server download every song of an album that isn't there as a file, those never heard of
    /// too. What to tell the person.
    pub async fn own_album(self: Arc<Self>, id: String) -> Result<String, Trouble> {
        let live = self.signed_in()?;
        let id = id.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let edition = live.shelf().library.album(id).and_then(|a| a.edition);
            let edition = edition.ok_or_else(|| Trouble::of("This album is no longer in the library."))?;
            let api = live.session.client.api();
            let saved = api.save_album(&format!("chorus:{edition}")).await.map_err(Trouble::of)?;
            let page = api.album(saved.album.unwrap_or(edition)).await.map_err(Trouble::of)?;
            let songs: Vec<_> = page.tracks.iter().filter(|t| t.streamed.is_some()).map(|t| t.recording).collect();
            let asked = if songs.is_empty() { 0 } else { api.ask_downloads(songs, None).await.map_err(Trouble::of)? };
            live.read_coming().await;
            let going = if asked == 0 {
                "There is nothing to download now.".to_owned()
            } else {
                format!("The server is downloading {}.", plural(usize::try_from(asked).unwrap_or(usize::MAX), "song"))
            };
            Ok(match saved.left {
                0 => going,
                n => format!(
                    "{going} It still looks for {} of it.",
                    plural(usize::try_from(n).unwrap_or(usize::MAX), "song")
                ),
            })
        })
        .await
    }

    /// The songs an artist of the library is known for.
    pub async fn popular(self: Arc<Self>, artist: String) -> Result<Vec<Listed>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { popular(&live, &format!("chorus:{artist}")).await.map_err(Trouble::of) }).await
    }

    /// The albums of an artist of the library that aren't here.
    pub async fn elsewhere(self: Arc<Self>, artist: String) -> Result<Vec<Cards>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let whole = live.session.client.api().full_artist(&format!("chorus:{artist}")).await;
            let missing = whole.map_err(Trouble::of)?.albums.into_iter().filter(|a| a.held == 0).collect();
            Ok(shelves(&live.shelf(), missing))
        })
        .await
    }

    /// Who is near an artist of the library.
    pub async fn related(self: Arc<Self>, artist: String) -> Result<Vec<Card>, Trouble> {
        let live = self.signed_in()?;
        let artist: ArtistUid = artist.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let near = live.session.client.api().related_artists(artist).await.map_err(Trouble::of)?;
            let shelf = live.shelf();
            let cards = near.into_iter().map(|r| {
                let note = match r.said.first().map(|s| s.relation) {
                    Some(ArtistRelation::Member) => "Member".to_owned(),
                    Some(ArtistRelation::MemberOf) => "Their band".to_owned(),
                    _ if !r.through.is_empty() => format!("Shares {}", r.through.join(", ")),
                    Some(ArtistRelation::SharedSongs) => "On the same songs".to_owned(),
                    Some(ArtistRelation::Similar) | None => String::new(),
                };
                Card { suggested: None, note, ..person(&shelf, r.artist) }
            });
            Ok(cards.collect())
        })
        .await
    }

    /// What others wrote about an album or an artist of the library; `None` when nobody did.
    pub async fn about(self: Arc<Self>, place: Place) -> Result<Option<About>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            let info = match &place {
                Place::Album { id } => api.release_group_info(id.parse().map_err(Trouble::of)?).await,
                Place::Artist { id } => api.artist_info(id.parse().map_err(Trouble::of)?).await,
                _ => return Ok(None),
            };
            Ok(about(&live.shelf(), info.map_err(Trouble::of)?))
        })
        .await
    }

    /// [`Self::about`] of an album (`album`) or an artist the library doesn't have, by its [`Far::at`].
    pub async fn about_far(self: Arc<Self>, at: String, album: bool) -> Result<Option<About>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            let info = if album { api.found_album_info(&at).await } else { api.found_artist_info(&at).await };
            Ok(about(&live.shelf(), info.map_err(Trouble::of)?))
        })
        .await
    }

    /// Play a list, whole, from one of its songs. Those with a known stream start at once as one list; those
    /// still to be looked for join it where the list has them, as they are found. Answers what to tell the
    /// person at the end, if anything. `place`: what the queue says it plays from.
    pub async fn play_listed(
        self: Arc<Self>,
        songs: Vec<String>,
        from: Option<u32>,
        shuffle: bool,
        place: Option<Place>,
    ) -> Result<Option<String>, Trouble> {
        let live = self.signed_in()?;
        let from = from.and_then(|f| usize::try_from(f).ok());
        self.on_core(async move { Playlisting::new(live, &songs)?.play(from, shuffle, place).await }).await
    }

    /// Give a listed song its place here, for its menu or a playlist. Not sure which one it is: the best guess.
    pub async fn place_listed(self: Arc<Self>, play: String) -> Result<Song, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let how = How::read(&play)?;
            let track =
                how.track(&live, false).await?.ok_or_else(|| Trouble::of("No streaming service has this song."))?;
            live.shelf().song(track).ok_or_else(|| Trouble::of("This song isn't known here yet."))
        })
        .await
    }

    /// Love an album that isn't here and keep its songs, as streams. Answers what came of it.
    pub async fn save_far(self: Arc<Self>, at: String) -> Result<String, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let saved = live.session.client.api().save_album(&at).await.map_err(Trouble::of)?;
            live.playlists_changed().await;
            let left = usize::try_from(saved.left).unwrap_or(usize::MAX);
            Ok(match (saved.album, left) {
                (Some(_), 0) => "Saved.".to_owned(),
                (Some(_), n) => format!("Saved. Looking for {} in the background.", plural(n, "more song")),
                (None, _) => "Looking for its songs. It is saved when one is found.".to_owned(),
            })
        })
        .await
    }

    /// Play a mix around a song, an album or an artist; `false`: nothing in the library is like it.
    pub async fn mix(self: Arc<Self>, place: Place) -> Result<bool, Trouble> {
        let live = self.signed_in()?;
        let (Place::Song { id } | Place::Album { id } | Place::Artist { id }) = place else { return Ok(false) };
        let around = self
            .on_core(async move { live.session.client.api().mix_around(&id, 100).await.map_err(Trouble::of) })
            .await?;
        let ids: Vec<String> = around.items.iter().map(|t| t.id.to_string()).collect();
        if ids.is_empty() {
            return Ok(false);
        }
        self.play(Place::Picked { ids }, None, false);
        Ok(true)
    }

    /// Own the songs of `place` that only stream: the server fetches their files. How many it will.
    pub async fn own(self: Arc<Self>, place: Place) -> Result<u32, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let shelf = live.shelf();
            let tracks = shelf.playing(&place).map(|p| p.tracks).unwrap_or_default();
            let missing = tracks.into_iter().filter(|t| shelf.song(*t).is_some_and(|s| s.own == Own::Can));
            let songs: Vec<_> = missing.filter_map(|t| recording(&live, t)).collect();
            if songs.is_empty() {
                return Ok(0);
            }
            // Shown with the press.
            live.mark(|s| s.ask_for(&songs, true));
            match live.session.client.api().ask_downloads(songs.clone(), None).await {
                Ok(asked) => {
                    live.read_coming().await;
                    Ok(asked)
                }
                Err(e) => {
                    live.mark(|s| s.ask_for(&songs, false));
                    Err(Trouble::of(e))
                }
            }
        })
        .await
    }
}

/// What plays a listed song, in the text Kotlin hands back.
#[derive(Debug, Clone, PartialEq, Eq)]
enum How {
    Track(TrackUid),
    Hit(String),
    Find(String),
}

impl How {
    fn text(play: &PlayWithDto) -> String {
        match play {
            PlayWithDto::Ours { track } => format!("track {}", track.id),
            PlayWithDto::Hit { id } => format!("hit {id}"),
            PlayWithDto::Find { id } => format!("find {id}"),
        }
    }

    fn read(text: &str) -> Result<Self, Trouble> {
        match text.split_once(' ') {
            Some(("track", id)) => Ok(Self::Track(id.parse().map_err(Trouble::of)?)),
            Some(("hit", id)) => Ok(Self::Hit(id.to_owned())),
            Some(("find", id)) => Ok(Self::Find(id.to_owned())),
            _ => Err(Trouble::of("This song can't be played.")),
        }
    }

    /// Its track, given a place when it has none; `None` when nobody has the song.
    /// `soon`: it is to play first, so its stream is looked for meanwhile.
    async fn track(&self, live: &Live, soon: bool) -> Result<Option<TrackUid>, Trouble> {
        let play = match self {
            Self::Track(id) => return Ok(Some(*id)),
            Self::Hit(id) => PlayWithDto::Hit { id: id.clone() },
            Self::Find(id) => PlayWithDto::Find { id: id.clone() },
        };
        let found = whole::best(live.session.client.api(), &play).await.map_err(Trouble::of)?;
        Ok(found.map(|(track, _)| {
            let id = track.id;
            if soon {
                live.session.look_ahead(&track);
            }
            live.know([track]);
            id
        }))
    }
}

/// The track of a [`Listed::play`], given a place when it has none.
pub async fn had(live: &Live, play: &str) -> Result<TrackUid, Trouble> {
    How::read(play)?.track(live, false).await?.ok_or_else(|| Trouble::of("Nobody has this song."))
}

/// A list on its way to the player.
struct Playlisting {
    live: Live,
    songs: Vec<How>,
    got: Vec<Option<TrackUid>>,
    turn: u64,
}

impl Playlisting {
    fn new(live: Live, songs: &[String]) -> Result<Self, Trouble> {
        let songs = songs.iter().map(|s| How::read(s)).collect::<Result<Vec<_>, _>>()?;
        let turn = live.started.fetch_add(1, Ordering::Relaxed) + 1;
        Ok(Self { live, got: vec![None; songs.len()], songs, turn })
    }

    fn stopped(&self) -> bool {
        self.live.started.load(Ordering::Relaxed) != self.turn
    }

    async fn play(
        mut self,
        from: Option<usize>,
        shuffle: bool,
        place: Option<Place>,
    ) -> Result<Option<String>, Trouble> {
        self.known(from.unwrap_or(0)).await;
        // The song asked for begins, however long it takes to find; else the first there is.
        let mut slow: Vec<usize> = (0..self.songs.len()).filter(|i| matches!(self.songs[*i], How::Find(_))).collect();
        if let Some(from) = from.filter(|f| slow.contains(f)) {
            self.find(from).await;
            slow.retain(|i| *i != from);
        }
        while self.got.iter().all(Option::is_none) && !slow.is_empty() {
            self.find(slow.remove(0)).await;
        }
        if self.stopped() {
            return Ok(None);
        }
        let there: Vec<(usize, TrackUid)> = self.got.iter().enumerate().filter_map(|(i, t)| Some((i, (*t)?))).collect();
        if there.is_empty() {
            let away = self.live.session.client.api().line().away().is_some();
            return Err(Trouble::of(if away {
                "These songs are looked for by your server, and it can’t be reached."
            } else {
                "None of these songs could be found."
            }));
        }
        let at = from.map(|f| there.iter().position(|(i, _)| *i >= f).unwrap_or(0));
        let shelf = self.live.shelf();
        let source = place.and_then(|p| shelf.playing(&p)).map_or(ContextRef::Tracks, |p| p.source);
        let queue = self.live.snapshots.borrow().queue.clone();
        let tracks: Vec<_> = there.into_iter().map(|(_, t)| t).collect();
        let begun = steer::begin(&self.live, &tracks, at, shuffle || queue.shuffle().is_some());
        if begun.nothing {
            return Ok(begun.says);
        }
        self.live.ask(Ask::Edit(steer::start(&queue, source, tracks, begun.at, shuffle.then_some(shelf.shuffler))));
        for i in slow {
            self.find(i).await;
            if self.stopped() || !self.join(i).await {
                return Ok(begun.says);
            }
        }
        let left = self.got.iter().filter(|t| t.is_none()).count();
        Ok(begun.says.or_else(|| (left > 0).then(|| format!("{} couldn’t be found.", plural(left, "song")))))
    }

    /// The songs whose stream is known, all at once; song `first` begins.
    async fn known(&mut self, first: usize) {
        let mut asked = JoinSet::new();
        for (i, song) in self.songs.iter().enumerate().filter(|(_, s)| !matches!(s, How::Find(_))) {
            let (live, song) = (self.live.clone(), song.clone());
            asked.spawn(async move { (i, song.track(&live, i == first).await) });
        }
        while let Some(Ok((i, answer))) = asked.join_next().await {
            self.put(i, answer);
        }
    }

    async fn find(&mut self, i: usize) {
        let answer = self.songs[i].track(&self.live, self.got.iter().all(Option::is_none)).await;
        self.put(i, answer);
    }

    fn put(&mut self, i: usize, answer: Result<Option<TrackUid>, Trouble>) {
        match answer {
            Ok(track) => self.got[i] = track,
            Err(e) => tracing::warn!(error = %e, "a listed song couldn't be had"),
        }
    }

    /// Song `i` goes beside its nearest neighbour in the list that plays; `false` when that list is gone.
    async fn join(&self, i: usize) -> bool {
        let Some(track) = self.got[i] else { return true };
        let Some((beside, after)) = neighbour(&self.got, i) else { return false };
        // The player may not have its new list yet.
        for _ in 0..10 {
            let entry = self.live.snapshots.borrow().queue.entries().iter().find(|e| e.track == beside).map(|e| e.id);
            if let Some(beside) = entry {
                self.live.ask(Ask::Edit(vec![QueueOp::Fill { tracks: vec![track], beside, after }]));
                return true;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        false
    }
}

/// The song nearest before `i` that is there (and `i` goes after it), else the nearest one after it.
fn neighbour(got: &[Option<TrackUid>], i: usize) -> Option<(TrackUid, bool)> {
    let before = got.iter().take(i).rev().flatten().next().map(|t| (*t, true));
    before.or_else(|| got.iter().skip(i + 1).flatten().next().map(|t| (*t, false)))
}

async fn far_album(live: &Live, at: &str) -> Result<Far, Failure> {
    let a = live.session.client.api().full_album(at).await?;
    let shelf = live.shelf();
    let by = a.artists.into_iter().map(|c| credited(&shelf, c)).collect();
    let number = plural(a.tracks.len(), "song");
    let ms: u64 = a.tracks.iter().filter_map(|t| t.duration_ms).sum();
    let facts = [a.date, a.album_type, a.label, Some(number), (ms > 0).then(|| length(ms / 1000))];
    Ok(Far {
        by,
        facts: facts.into_iter().flatten().collect::<Vec<_>>().join(" · "),
        songs: a.tracks.into_iter().map(|t| listed(live, t)).collect(),
        shelves: Vec::new(),
        foot: if a.complete { String::new() } else { "There may be more songs than these.".to_owned() },
        saved: a.saving.map(|s| {
            match s {
                AlbumSavingDto::Looking => "Saved. Looking for the songs that are missing.",
                AlbumSavingDto::Nothing => "None of its songs could be found for sure, so it isn’t saved yet.",
            }
            .to_owned()
        }),
        here: a.ours.and_then(|e| here(&shelf, e)),
        at: a.at,
        title: a.title,
        cover: a.cover_url,
    })
}

async fn far_artist(live: &Live, at: &str) -> Result<Far, Failure> {
    let (whole, songs) = tokio::join!(live.session.client.api().full_artist(at), popular(live, at));
    let whole = whole?;
    let shelf = live.shelf();
    let here = match far_or_here(&shelf, whole.at.clone()) {
        To::Here { place } => Some(place),
        _ => None,
    };
    let near = Cards {
        title: "Near artists you have".into(),
        cards: whole.near.into_iter().map(|a| person(&shelf, a)).collect(),
        round: true,
    };
    let facts = plural(whole.albums.len(), "album");
    let mut shelves = shelves(&shelf, whole.albums);
    shelves.extend((!near.cards.is_empty()).then_some(near));
    Ok(Far {
        by: Vec::new(),
        facts,
        cover: whole.picture_url,
        // Nobody can tell, or nobody answers: the page is whole without them.
        songs: songs.unwrap_or_default(),
        shelves,
        foot: if whole.complete { String::new() } else { "There may be more albums than these.".to_owned() },
        saved: None,
        here,
        at: whole.at,
        title: whole.name,
    })
}

async fn popular(live: &Live, at: &str) -> Result<Vec<Listed>, Failure> {
    let known = live.session.client.api().artist_songs(at).await?;
    Ok(known.songs.into_iter().map(|t| Listed { number: None, ..listed(live, t) }).collect())
}

fn suggested(live: &Live, shelf: Offered) -> Option<Suggested> {
    let things = |title: &str, cards, round| Suggested::Things { cards: Cards { title: title.into(), cards, round } };
    let songs = |title: &str, note: &str, songs| Suggested::Songs { title: title.into(), note: note.into(), songs };
    let here = live.shelf();
    let shelf = match shelf {
        Offered::ArtistsForYou { artists } => {
            let card = |a: chorus_wire::discover::SuggestedArtistDto| {
                let why: Vec<&str> = a.because.iter().map(|b| b.name.as_str()).collect();
                let note = if why.is_empty() { String::new() } else { format!("because you play {}", why.join(", ")) };
                Card { note, suggested: Some(a.artist.mbid.to_string()), ..person(&here, a.artist) }
            };
            things("Artists for you", artists.into_iter().map(card).collect(), true)
        }
        Offered::NewReleases { albums } => {
            let card = |a| album_to_try(a, |d| day_and_month(d).unwrap_or_else(|| d.to_owned()));
            things("New releases", albums.into_iter().map(card).collect(), false)
        }
        Offered::AlbumsForYou { albums } => {
            let card = |a| album_to_try(a, |d| year(Some(d)).unwrap_or(d).to_owned());
            things("Albums you don’t have", albums.into_iter().map(card).collect(), false)
        }
        Offered::SongsForYou { songs: all } => {
            let all = all.into_iter().map(|t| Listed { number: None, ..listed(live, t) }).collect();
            songs("Songs to try", "You never played these.", all)
        }
        Offered::Rediscover { songs: all } => {
            let all = all.into_iter().map(|h| placed(live, h.track)).collect();
            songs("Not heard for a while", "You played these a lot once.", all)
        }
        Offered::Unknown => return None,
    };
    let empty = match &shelf {
        Suggested::Things { cards } => cards.cards.is_empty(),
        Suggested::Songs { songs, .. } => songs.is_empty(),
    };
    (!empty).then_some(shelf)
}

fn album_to_try(a: chorus_wire::discover::SuggestedAlbumDto, when: impl Fn(&str) -> String) -> Card {
    Card {
        to: To::Album { at: a.at },
        note: a.date.as_deref().map_or_else(|| a.artist.clone(), |d| format!("{} · {}", a.artist, when(d))),
        title: a.title,
        cover: a.cover_url,
        suggested: None,
    }
}

/// `2026-12-20` as "20 Dec"; nothing for a date without a day.
fn day_and_month(date: &str) -> Option<String> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = date.split('-').skip(1).map(|p| p.parse::<usize>().ok());
    let (month, day) = (parts.next()??, parts.next()??);
    Some(format!("{day} {}", MONTHS.get(month.checked_sub(1)?)?))
}

/// A song with its place here.
fn placed(live: &Live, track: TrackDto) -> Listed {
    let play = format!("track {}", track.id);
    live.know([track.clone()]);
    let song = live.shelf().named(&track);
    Listed {
        title: song.title.clone(),
        artist: song.artist.clone(),
        number: track.number,
        duration_ms: song.duration_ms,
        cover: song.cover.clone(),
        song: Some(song),
        play,
    }
}

fn listed(live: &Live, t: FullTrackDto) -> Listed {
    let play = How::text(&t.play);
    let here = match t.play {
        PlayWithDto::Ours { track } => Some(placed(live, *track)),
        PlayWithDto::Hit { .. } | PlayWithDto::Find { .. } => None,
    };
    Listed {
        title: t.title,
        artist: t.artists.join(", "),
        number: t.number,
        duration_ms: t.duration_ms.unwrap_or(0),
        cover: here.as_ref().and_then(|l| l.cover.clone()).or(t.cover_url),
        song: here.and_then(|l| l.song),
        play,
    }
}

/// A provider's song; albums and artists aren't.
pub fn offered(h: &RemoteHitDto) -> Option<Listed> {
    let play = How::Hit(h.hit.clone()?);
    let How::Hit(id) = &play else { return None };
    Some(Listed {
        title: h.title.clone(),
        artist: h.artists.join(", "),
        number: None,
        duration_ms: h.duration_ms.unwrap_or(0),
        cover: h.cover_url.clone(),
        song: None,
        play: format!("hit {id}"),
    })
}

fn album_hit(h: &RemoteHitDto) -> Card {
    let note = [Some(h.artists.join(", ")), h.year.map(|y| y.to_string())];
    Card {
        to: To::Album { at: format!("{}:{}", h.provider.as_str(), h.provider_ref) },
        title: h.title.clone(),
        note: note.into_iter().flatten().filter(|n| !n.is_empty()).collect::<Vec<_>>().join(" · "),
        cover: h.cover_url.clone(),
        suggested: None,
    }
}

/// Each artist once, whoever has them: their page is chorus's own, by name.
fn people(hits: &[RemoteHitDto]) -> Vec<Card> {
    let mut seen = std::collections::HashSet::new();
    let artists = hits.iter().filter(|h| h.kind == RemoteKind::Artist && seen.insert(sort_key(h.title.trim())));
    let card = |h: &RemoteHitDto| Card {
        to: To::Artist { at: format!("name:{}", h.title) },
        title: h.title.clone(),
        note: String::new(),
        cover: h.cover_url.clone(),
        suggested: None,
    };
    artists.map(card).collect()
}

fn person(shelf: &Shelf, a: DiscoverArtist) -> Card {
    let to = match a.id {
        Some(id) => far_or_here(shelf, format!("chorus:{id}")),
        None => To::Artist { at: format!("musicbrainz:{}", a.mbid) },
    };
    Card { to, title: a.name, note: String::new(), cover: a.picture_url, suggested: None }
}

/// An artist's page: the library's when it has them.
fn far_or_here(shelf: &Shelf, at: String) -> To {
    let ours = at.strip_prefix("chorus:").and_then(|id| shelf.library.artist(id.parse().ok()?));
    match ours {
        Some(a) => To::Here { place: Place::Artist { id: a.id.to_string() } },
        None => To::Artist { at },
    }
}

/// The library's album with this edition.
fn here(shelf: &Shelf, edition: ReleaseUid) -> Option<Place> {
    let id = *shelf.library.by_edition.get(&edition)?;
    shelf.library.album(id).map(|a| Place::Album { id: a.id.to_string() })
}

/// An artist's albums, those that matter most first; an empty shelf is left out.
fn shelves(shelf: &Shelf, albums: Vec<AlbumCardDto>) -> Vec<Cards> {
    let mut all = ["Albums", "Singles and EPs", "Live, compilations and more"].map(|title| Cards {
        title: title.to_owned(),
        cards: Vec::new(),
        round: false,
    });
    let [records, singles, more] = &mut all;
    for a in albums {
        let on = match a.album_type.as_deref() {
            None | Some("album") => &mut *records,
            Some("single" | "ep") => &mut *singles,
            Some(_) => &mut *more,
        };
        on.cards.push(Card {
            to: a.ours.and_then(|e| here(shelf, e)).map_or(To::Album { at: a.at }, |place| To::Here { place }),
            title: a.title,
            note: year(a.date.as_deref()).unwrap_or_default().to_owned(),
            cover: a.cover_url,
            suggested: None,
        });
    }
    all.into_iter().filter(|c| !c.cards.is_empty()).collect()
}

fn year(date: Option<&str>) -> Option<&str> {
    date.and_then(|d| d.get(..4))
}

/// A name that leads to its artist's page.
fn credited(shelf: &Shelf, c: CreditedArtistDto) -> Credited {
    Credited { to: far_or_here(shelf, c.at.unwrap_or_else(|| format!("name:{}", c.name))), name: c.name }
}

fn about(shelf: &Shelf, info: InfoDto) -> Option<About> {
    let people = |all: Vec<CreditedArtistDto>| all.into_iter().map(|c| credited(shelf, c)).collect::<Vec<_>>();
    let (members, bands) = (people(info.members), people(info.member_of));
    let links: Vec<Link> = info.links.into_iter().map(|l| Link { name: link_name(&l.kind), url: l.url }).collect();
    let (text, from, page) = match info.text {
        Some(t) => {
            let from = [Some(link_name(t.source.as_str())), t.licence].into_iter().flatten().collect::<Vec<_>>();
            (t.text, from.join(", "), t.page)
        }
        None => (String::new(), String::new(), None),
    };
    let any = !text.is_empty() || !links.is_empty() || !members.is_empty() || !bands.is_empty();
    any.then_some(About { text, from, page, links, members, bands })
}

/// "official homepage" as a person says it.
pub fn link_name(kind: &str) -> String {
    match kind {
        "official homepage" => "Home page".to_owned(),
        "allmusic" => "AllMusic".to_owned(),
        "imdb" => "IMDb".to_owned(),
        "youtube" => "YouTube".to_owned(),
        "soundcloud" => "SoundCloud".to_owned(),
        "lastfm" => "Last.fm".to_owned(),
        other => capital(other),
    }
}

impl Shelf {
    /// The library has a song of this name by them.
    fn has(&self, title: &str, artist: &str) -> bool {
        let (title, artist) = (sort_key(title), sort_key(artist));
        self.library.tracks.values().any(|t| sort_key(&t.title) == title && sort_key(&t.credit) == artist)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_new_release_says_its_day() {
        assert_eq!(day_and_month("2026-12-20").as_deref(), Some("20 Dec"));
        assert_eq!(day_and_month("2026-12"), None);
        assert_eq!(day_and_month("2026-13-01"), None);
    }

    #[test]
    fn a_listed_song_is_handed_back_as_text() {
        let track: TrackUid = Uid::from_u128(3);
        assert_eq!(How::read(&format!("track {track}")).unwrap(), How::Track(track));
        let find = PlayWithDto::Find { id: "a b".into() };
        assert_eq!(How::read(&How::text(&find)).unwrap(), How::Find("a b".into()));
        assert!(How::read("archangel").is_err());
    }

    #[test]
    fn a_song_found_late_goes_beside_its_nearest_neighbour() {
        let [a, b]: [TrackUid; 2] = [1, 2].map(Uid::from_u128);
        assert_eq!(neighbour(&[Some(a), None, None, Some(b)], 2), Some((a, true)));
        assert_eq!(neighbour(&[None, None, Some(b)], 0), Some((b, false)));
        assert_eq!(neighbour(&[None, None], 1), None);
    }

    #[test]
    fn an_artists_albums_stand_by_kind_and_empty_shelves_are_left_out() {
        let card = |title: &str, kind: Option<&str>| {
            serde_json::from_value::<AlbumCardDto>(json!({
                "at": format!("catalogue:{title}"), "title": title, "date": "2007-11-05", "album_type": kind,
                "tracks": 13, "ours": null, "held": 0, "cover_url": null,
            }))
            .unwrap()
        };
        let all = shelves(&Shelf::default(), vec![card("Live", Some("live")), card("Untrue", None)]);
        let told: Vec<_> = all.iter().map(|s| (s.title.as_str(), s.cards[0].note.as_str())).collect();
        assert_eq!(told, [("Albums", "2007"), ("Live, compilations and more", "2007")]);
        assert_eq!(all[0].cards[0].to, To::Album { at: "catalogue:Untrue".into() });
    }

    #[test]
    fn a_text_says_where_it_comes_from() {
        let info = |v| about(&Shelf::default(), serde_json::from_value(v).unwrap());
        let told = info(json!({
            "mbid": null, "picture": null,
            "text": {"text": "A band.", "source": "wikidata", "page": null, "language": "en", "licence": "CC BY-SA 4.0"},
            "links": [{"kind": "official homepage", "url": "https://example.org"}],
        }));
        let told = told.unwrap();
        assert_eq!((told.from.as_str(), told.links[0].name.as_str()), ("Wikidata, CC BY-SA 4.0", "Home page"));
        assert_eq!(info(json!({"mbid": null, "picture": null, "text": null, "links": []})), None);
        let band = info(json!({
            "mbid": null, "picture": null, "text": null, "links": [],
            "members": [{"name": "Damon Albarn", "at": "musicbrainz:1"}, {"name": "Alex James", "at": null}],
        }));
        let to: Vec<_> = band.unwrap().members.into_iter().map(|c| c.to).collect();
        assert_eq!(to, [To::Artist { at: "musicbrainz:1".into() }, To::Artist { at: "name:Alex James".into() }]);
    }
}
