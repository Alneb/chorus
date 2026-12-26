//! What the library doesn't hold: Discover, albums and artists in full, the stream providers. Asked of the
//! server each time. Its songs are played by [`crate::listed`].

use std::sync::Arc;

use chorus_client_core::api::Failure;
use chorus_client_core::discover;
use chorus_client_core::format::{capital, plural, sort_key};
use chorus_domain::id::{ArtistUid, Mbid, ReleaseUid};
use chorus_domain::stream::{RemoteKind, is_link};
use chorus_wire::catalog::RelationDto;
use chorus_wire::discover::{ArtistRelation, DiscoverArtist, NoSongs, RemoteHitDto, SearchOutcome, Shelf as Offered};
use chorus_wire::info::{InfoDto, SeriesPlaceDto, WebLinkDto};
use chorus_wire::library::TrackDto;
use chorus_wire::whole::{AlbumSavingDto, CreditedArtistDto, FullTrackDto, PlayWithDto};

use crate::app::{Chorus, recording, recording_of};
use crate::discography::{self, KnownAlbum, Tie};
use crate::listed::How;
use crate::live::Live;
use crate::shelf::{Shelf, length};
use crate::views::{Place, Song, Trouble};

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
    /// Its service marks it as explicit.
    pub explicit: bool,
    /// It has its place here already.
    pub song: Option<Song>,
    /// What plays it, for [`Chorus::play_listed`] and [`Chorus::place_listed`].
    pub play: String,
    /// Why it is proposed, in a list of songs to try.
    pub why: Option<String>,
}

/// An album of the library as a whole, whatever part of it is here.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WholeAlbum {
    /// Every song in its order, when some never played here; empty when the library's own list is the whole.
    pub songs: Vec<Listed>,
    /// Songs the server has as files, of all.
    pub here: u32,
    pub all: u32,
    /// "2007 · 13 songs · 52 min", of all of them.
    pub facts: String,
    /// The server looks for the songs that have no stream yet.
    pub looking: bool,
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
    /// Of an artist: for [`Chorus::discography`].
    pub albums: Vec<KnownAlbum>,
    /// Artists of the library near this one.
    pub near: Vec<Card>,
    /// How far this list can be trusted.
    pub foot: String,
    /// What came of saving it.
    pub saved: Option<String>,
    /// The library has it: open this instead.
    pub here: Option<Place>,
}

/// What came of asking the server to download an album.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Asked {
    /// Songs it downloads now, and those it still looks for.
    pub songs: u32,
    pub left: u32,
    /// None of its songs was found, and none is looked for.
    pub nothing: bool,
}

/// One shelf of Discover. One of songs may have none: its note says why.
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
    /// How many of them have answered, whatever they said.
    pub answered: u32,
    /// Which services gave nothing, and why.
    pub silent: String,
    /// There was a service to ask: a server may have none.
    pub asked: bool,
}

/// What others wrote about an album or an artist.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct About {
    pub text: String,
    /// "Wikipedia, CC BY-SA 4.0".
    pub from: String,
    pub page: Option<String>,
    /// By what one goes there for: to read, to listen, to follow.
    pub links: Vec<Links>,
    /// Its page for [`Chorus::discogs`]; `search`: nobody says which it is. `None`: the server doesn't show Discogs.
    pub discogs: Option<String>,
    /// Who an artist belongs with.
    pub ties: Vec<Tie>,
    /// The series an album of the library is in.
    pub series: Vec<InSeries>,
}

/// "The Bootleg Series 5", which opens [`crate::views::Place::Series`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct InSeries {
    pub id: String,
    pub name: String,
}

/// The pages for one purpose: "Listen".
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Links {
    pub what: String,
    pub links: Vec<Link>,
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
            let praised = home.shelves.iter().any(|s| matches!(s, Offered::Praised { .. }));
            let shelves = home.shelves.into_iter().filter_map(|s| suggested(&live, s));
            let mut shown: Vec<Suggested> = shelves.collect();
            if !praised {
                shown.extend(discover::no_praise(&home.reviewers).map(without_praise));
            }
            shown.extend(home.no_songs.and_then(without_songs));
            Ok(shown)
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
    /// `wait_ms`: how long at most, until more than `answered` of them have said something (`None`: all of them); the
    /// same words later get the others' answers too.
    pub async fn search_streams(
        self: Arc<Self>,
        words: String,
        wait_ms: u32,
        answered: Option<u32>,
    ) -> Result<Streams, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            let found = api.discover_search(&words, discover::LIMIT, wait_ms, answered).await;
            let found = found.map_err(|e| Trouble::asking(&e))?;
            let late = found.providers.iter().filter(|p| p.outcome == SearchOutcome::Late).count();
            let silent = found.providers.iter().filter_map(discover::trouble).collect::<Vec<_>>().join(" ");
            let shelf = live.shelf();
            // What a link leads to is shown whether or not the library has it.
            let link = is_link(&words);
            let songs = found.hits.iter().filter(|h| link || !shelf.has(&h.title, &h.artists.join(", ")));
            Ok(Streams {
                songs: songs.filter_map(offered).collect(),
                albums: found.hits.iter().filter(|h| h.kind == RemoteKind::Album).map(album_hit).collect(),
                artists: people(&found.hits),
                slow: late > 0,
                answered: u32::try_from(found.providers.len() - late).unwrap_or(u32::MAX),
                silent,
                asked: !found.providers.is_empty(),
            })
        })
        .await
    }

    /// An album in full: every song of it, wherever it is.
    pub async fn far_album(self: Arc<Self>, at: String) -> Result<Far, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { far_album(&live, &at).await.map_err(|e| unopened(&e)) }).await
    }

    /// The songs people know an artist of [`Self::far_artist`] by; none when nobody can tell.
    pub async fn far_songs(self: Arc<Self>, at: String) -> Result<Vec<Listed>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { popular(&live, &at).await.map_err(|e| unopened(&e)) }).await
    }

    /// An artist with every album. [`Self::far_songs`] has their songs: slower, so they come after.
    pub async fn far_artist(self: Arc<Self>, at: String) -> Result<Far, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { far_artist(&live, &at).await.map_err(|e| unopened(&e)) }).await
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
            let ms: u64 = a.tracks.iter().filter_map(|t| t.duration_ms).sum();
            let year = a.date.as_deref().and_then(|d| d.get(..4)).map(str::to_owned);
            let facts = [year, Some(plural(a.tracks.len(), "song")), (ms > 0).then(|| length(ms / 1000))];
            let facts = facts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
            let looking = a.saving == Some(AlbumSavingDto::Looking);
            let songs: Vec<Listed> = a.tracks.into_iter().map(|t| listed(&live, t)).collect();
            let missing = songs.iter().any(|s| s.song.is_none());
            Ok(Some(WholeAlbum {
                songs: if missing { songs } else { Vec::new() },
                here,
                all,
                facts,
                looking,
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
            fill(&live, edition).await
        })
        .await
    }

    /// An album is kept on this phone: have the server give every song of it a place, those it still has to find too, so
    /// that each comes here by itself. It isn't loved for that, and the server keeps no files of it.
    pub async fn complete_album(self: Arc<Self>, id: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id = id.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let Some(edition) = live.shelf().library.album(id).and_then(|a| a.edition) else { return Ok(()) };
            let at = format!("chorus:{edition}");
            live.session.client.api().save_album_as(&at, false, true).await.map_err(Trouble::of)?;
            live.library_changed().await;
            Ok(())
        })
        .await
    }

    /// The songs an artist of the library is known for.
    pub async fn popular(self: Arc<Self>, artist: String) -> Result<Vec<Listed>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { popular(&live, &format!("chorus:{artist}")).await.map_err(Trouble::of) }).await
    }

    /// The whole concerts of an artist on YouTube, each as one long song. Only asked for when somebody wants them:
    /// every search counts against what YouTube lets the server ask.
    pub async fn concerts(self: Arc<Self>, name: String) -> Result<Vec<Listed>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let found = live.session.client.api().concerts(&name).await.map_err(|e| Trouble::asking(&e))?;
            Ok(found.songs.into_iter().map(|t| Listed { number: None, ..listed(&live, t) }).collect())
        })
        .await
    }

    /// The songs an artist is named on that stand on other people's albums.
    pub async fn also_on(self: Arc<Self>, artist: String) -> Result<Vec<Song>, Trouble> {
        let live = self.signed_in()?;
        let artist: ArtistUid = artist.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let songs = live.session.client.api().artist_appears_on(artist).await.map_err(Trouble::of)?;
            live.know(songs.iter().cloned());
            let shelf = live.shelf();
            Ok(songs.iter().map(|t| shelf.named(t)).collect())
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
                    _ if !r.through.is_empty() => format!("Shares {}", r.through.join(", ")),
                    Some(ArtistRelation::SharedSongs) => "On the same songs".to_owned(),
                    Some(_) | None => String::new(),
                };
                Card { suggested: None, note, ..person(&shelf, r.artist) }
            });
            Ok(cards.collect())
        })
        .await
    }

    /// What others wrote about an album, an artist or a song of the library; `None` when nobody did.
    pub async fn about(self: Arc<Self>, place: Place) -> Result<Option<About>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            let mut relations = Vec::new();
            let info = match &place {
                Place::Album { id } => api.release_group_info(id.parse().map_err(Trouble::of)?).await,
                Place::Artist { id } => {
                    let id = id.parse().map_err(Trouble::of)?;
                    // The page is worth showing without what the library says of them.
                    let (info, profile) = tokio::join!(api.artist_info(id), api.artist_profile(id));
                    relations = profile.map(|p| p.relations).unwrap_or_default();
                    info
                }
                Place::Song { id } => {
                    // The phone knows a song by its track; the story is its recording's.
                    let song = recording_of(&live, id.parse().map_err(Trouble::of)?).await?;
                    api.recording_info(song).await
                }
                _ => return Ok(None),
            };
            Ok(about(&live.shelf(), info.map_err(Trouble::of)?, relations))
        })
        .await
    }

    /// [`Self::about`] of an album (`album`) or an artist the library doesn't have, by its [`Far::at`].
    pub async fn about_far(self: Arc<Self>, at: String, album: bool) -> Result<Option<About>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            let info = if album { api.found_album_info(&at).await } else { api.found_artist_info(&at).await };
            Ok(about(&live.shelf(), info.map_err(Trouble::of)?, Vec::new()))
        })
        .await
    }

    /// Love an album that isn't here and keep its songs, as streams. Answers what came of it.
    pub async fn save_far(self: Arc<Self>, at: String) -> Result<String, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let saved = live.session.client.api().save_album(&at).await.map_err(Trouble::of)?;
            live.library_changed().await;
            let left = usize::try_from(saved.left).unwrap_or(usize::MAX);
            Ok(match (saved.album, left) {
                (Some(_), 0) => "Saved.".to_owned(),
                (Some(_), n) => format!("Saved. Looking for {} in the background.", plural(n, "more song")),
                (None, _) => "Looking for its songs. It is saved when one is found.".to_owned(),
            })
        })
        .await
    }

    /// Have the server download an album that isn't here, by its [`Far::at`]. What to tell the person.
    pub async fn own_far(self: Arc<Self>, at: String) -> Result<String, Trouble> {
        self.own_each(at).await.map(|a| asked_says(&a))
    }

    /// [`Self::own_far`] as one album of many.
    pub async fn own_each(self: Arc<Self>, at: String) -> Result<Asked, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let asked = fetch(&live, &at, None).await?;
            live.library_changed().await;
            Ok(asked)
        })
        .await
    }

    /// Own the songs of `place` that only stream: the server fetches their files. How many it will.
    pub async fn own(self: Arc<Self>, place: Place) -> Result<u32, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let shelf = live.shelf();
            let tracks = shelf.playing(&place).map(|p| p.tracks).unwrap_or_default();
            let missing = tracks.into_iter().filter(|t| shelf.song(*t).is_some_and(|s| s.own.asks()));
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
        albums: Vec::new(),
        near: Vec::new(),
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
    let whole = live.session.client.api().full_artist(at).await?;
    let shelf = live.shelf();
    let here = match far_or_here(&shelf, whole.at.clone()) {
        To::Here { place } => Some(place),
        _ => None,
    };
    Ok(Far {
        by: Vec::new(),
        facts: plural(whole.albums.len(), "album"),
        cover: whole.picture_url,
        songs: Vec::new(),
        albums: discography::all(&shelf, whole.albums, whole.complete, None).albums,
        near: whole.near.into_iter().map(|a| person(&shelf, a)).collect(),
        foot: if whole.complete { String::new() } else { "There may be more albums than these.".to_owned() },
        saved: None,
        here,
        at: whole.at,
        title: whole.name,
    })
}

/// Why a page of somewhere else doesn't open. A service that can't answer now may the next time.
fn unopened(e: &Failure) -> Trouble {
    if e.is_conflict() { Trouble::of(e) } else { Trouble::asking(e) }
}

async fn popular(live: &Live, at: &str) -> Result<Vec<Listed>, Failure> {
    let known = live.session.client.api().artist_songs(at).await?;
    Ok(known.songs.into_iter().map(|t| Listed { number: None, ..listed(live, t) }).collect())
}

/// The shelf of songs to try when there are none: it says why.
fn without_songs(why: NoSongs) -> Option<Suggested> {
    let note = match why {
        NoSongs::NoSource => {
            "None yet. Add your ListenBrainz account in the settings, or have the server's owner add the list of songs \
             to choose from."
        }
        NoSongs::NotYet => "None yet. They are chosen once a day from the songs you play more than once.",
        NoSongs::Unknown => return None,
    };
    Some(Suggested::Songs { title: "Songs to try".into(), note: note.into(), songs: Vec::new() })
}

/// The shelf of praised albums when there are none: it says why.
fn without_praise(note: String) -> Suggested {
    Suggested::Songs { title: PRAISED.into(), note, songs: Vec::new() }
}

const PRAISED: &str = "Praised by magazines";

fn suggested(live: &Live, shelf: Offered) -> Option<Suggested> {
    let things = |title: &str, cards, round| Suggested::Things { cards: Cards { title: title.into(), cards, round } };
    let songs = |title: &str, note: &str, songs| Suggested::Songs { title: title.into(), note: note.into(), songs };
    let here = live.shelf();
    let shelf = match shelf {
        Offered::ArtistsForYou { artists } => {
            let card = |a: chorus_wire::discover::SuggestedArtistDto| {
                let note = chorus_client_core::discover::why(&a);
                Card { note, suggested: Some(a.artist.mbid.to_string()), ..person(&here, a.artist) }
            };
            things("Artists for you", artists.into_iter().map(card).collect(), true)
        }
        Offered::NewReleases { albums } => {
            let card = |a| album_to_try(a, |d| day_and_month(d).unwrap_or_else(|| d.to_owned()));
            things("New releases", albums.into_iter().map(card).collect(), false)
        }
        Offered::ComingReleases { albums } => {
            let card = |a| album_to_try(a, |d| day_and_month(d).unwrap_or_else(|| d.to_owned()));
            things("Coming soon", albums.into_iter().map(card).collect(), false)
        }
        Offered::AlbumsForYou { albums } => {
            let card = |a| album_to_try(a, |d| year(Some(d)).unwrap_or(d).to_owned());
            things("Albums you don’t have", albums.into_iter().map(card).collect(), false)
        }
        Offered::Praised { albums } => {
            let card = |a: chorus_wire::discover::SuggestedAlbumDto| {
                let note = discover::praise_line(&a);
                Card { note, ..album_to_try(a, str::to_owned) }
            };
            things(PRAISED, albums.into_iter().map(card).collect(), false)
        }
        Offered::SongsForYou { songs: all } => {
            let one = |t: FullTrackDto| {
                let why = chorus_client_core::discover::why_song(&t);
                Listed { number: None, why, ..listed(live, t) }
            };
            let all = all.into_iter().map(one).collect();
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
pub fn placed(live: &Live, track: TrackDto) -> Listed {
    let play = How::Track(track.id).text();
    live.know([track.clone()]);
    let song = live.shelf().named(&track);
    Listed {
        title: song.title.clone(),
        artist: song.artist.clone(),
        number: track.number,
        duration_ms: song.duration_ms,
        cover: song.cover.clone(),
        explicit: song.explicit,
        song: Some(song),
        play,
        why: None,
    }
}

fn listed(live: &Live, t: FullTrackDto) -> Listed {
    let play = How::of(&t.play).text();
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
        explicit: t.explicit,
        song: here.and_then(|l| l.song),
        play,
        why: None,
    }
}

/// A provider's song; albums and artists aren't.
pub fn offered(h: &RemoteHitDto) -> Option<Listed> {
    let play = How::Hit(h.hit.clone()?).text();
    Some(Listed {
        title: h.title.clone(),
        artist: h.artists.join(", "),
        number: None,
        duration_ms: h.duration_ms.unwrap_or(0),
        cover: h.cover_url.clone(),
        explicit: h.explicit,
        song: None,
        play,
        why: None,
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
pub fn far_or_here(shelf: &Shelf, at: String) -> To {
    let ours = at.strip_prefix("chorus:").and_then(|id| shelf.library.artist(id.parse().ok()?));
    match ours {
        Some(a) => To::Here { place: Place::Artist { id: a.id.to_string() } },
        None => To::Artist { at },
    }
}

/// The library's album with this edition.
pub fn here(shelf: &Shelf, edition: ReleaseUid) -> Option<Place> {
    let id = *shelf.library.by_edition.get(&edition)?;
    shelf.library.album(id).map(|a| Place::Album { id: a.id.to_string() })
}

fn year(date: Option<&str>) -> Option<&str> {
    date.and_then(|d| d.get(..4))
}

/// A name that leads to its artist's page.
pub fn credited(shelf: &Shelf, c: CreditedArtistDto) -> Credited {
    Credited { to: far_or_here(shelf, c.at.unwrap_or_else(|| format!("name:{}", c.name))), name: c.name }
}

fn about(shelf: &Shelf, mut info: InfoDto, relations: Vec<RelationDto>) -> Option<About> {
    let ties = discography::ties(shelf, relations, &mut info);
    let links = by_purpose(info.links.into_iter().filter(|l| info.discogs.is_none() || l.kind != "discogs"));
    let (text, from, page) = match info.text {
        Some(t) => {
            let from = [Some(link_name(t.source.as_str())), t.licence].into_iter().flatten().collect::<Vec<_>>();
            (t.text, from.join(", "), t.page)
        }
        None => (String::new(), String::new(), None),
    };
    let named = |s: SeriesPlaceDto| {
        let name = [Some(s.name), s.number].into_iter().flatten().collect::<Vec<_>>().join(" ");
        InSeries { id: s.id, name }
    };
    let series: Vec<InSeries> = info.series.into_iter().map(named).collect();
    let any = [text.is_empty(), links.is_empty(), ties.is_empty(), series.is_empty()];
    let any = info.discogs.is_some() || any.contains(&false);
    any.then_some(About { text, from, page, links, discogs: info.discogs, ties, series })
}

/// What one goes there for (the web's `About.svelte` has the same), an empty purpose left out.
fn by_purpose(links: impl Iterator<Item = WebLinkDto>) -> Vec<Links> {
    let mut all = ["Read", "Listen", "Follow"].map(|what| Links { what: what.to_owned(), links: Vec::new() });
    for l in links {
        let to = match l.kind.as_str() {
            "spotify" | "apple music" | "deezer" | "tidal" | "qobuz" | "amazon music" | "youtube music" | "youtube"
            | "soundcloud" | "bandcamp" | "napster" => 1,
            "official homepage" | "instagram" | "facebook" | "x" | "threads" | "bluesky" | "tiktok" | "vk"
            | "telegram" => 2,
            _ => 0,
        };
        all[to].links.push(Link { name: link_name(&l.kind), url: l.url });
    }
    all.into_iter().filter(|l| !l.links.is_empty()).collect()
}

/// "official homepage" as a person says it.
pub fn link_name(kind: &str) -> String {
    let name = match kind {
        "official homepage" => "Home page",
        "allmusic" => "AllMusic",
        "imdb" => "IMDb",
        "youtube" => "YouTube",
        "youtube music" => "YouTube Music",
        "soundcloud" => "SoundCloud",
        "lastfm" | "last.fm" => "Last.fm",
        "tiktok" => "TikTok",
        "vk" => "VK",
        "setlist.fm" => "setlist.fm",
        "apple music" => "Apple Music",
        "amazon music" => "Amazon Music",
        "rate your music" => "Rate Your Music",
        other => return capital(other),
    };
    name.to_owned()
}

impl Shelf {
    /// The library has a song of this name by them.
    fn has(&self, title: &str, artist: &str) -> bool {
        let (title, artist) = (sort_key(title), sort_key(artist));
        self.library.tracks.values().any(|t| sort_key(&t.title) == title && sort_key(&t.credit) == artist)
    }
}

/// Every song of an edition that isn't a file yet is downloaded, or looked for. What to tell the person.
pub async fn fill(live: &Live, edition: ReleaseUid) -> Result<String, Trouble> {
    fetch(live, &format!("chorus:{edition}"), Some(edition)).await.map(|a| asked_says(&a))
}

/// Save an album and have the server download every song of it, those it finds later too. `edition`: the library's.
async fn fetch(live: &Live, at: &str, edition: Option<ReleaseUid>) -> Result<Asked, Trouble> {
    let api = live.session.client.api();
    let saved = api.save_album_as(at, true, false).await.map_err(Trouble::of)?;
    live.read_coming().await;
    Ok(Asked { songs: saved.asked, left: saved.left, nothing: saved.album.or(edition).is_none() && saved.left == 0 })
}

fn asked_says(a: &Asked) -> String {
    let songs = |n: u32| plural(usize::try_from(n).unwrap_or(usize::MAX), "song");
    match (a.songs, a.left) {
        (0, 0) if a.nothing => "None of its songs was found.".to_owned(),
        (0, 0) => "All of it is there or on its way.".to_owned(),
        (0, left) => format!("The server looks for {} and downloads each one it finds.", songs(left)),
        (n, 0) => format!("The server is downloading {}.", songs(n)),
        (n, left) => {
            format!("The server is downloading {}. It looks for {} more and downloads those too.", songs(n), left)
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_shelf_without_songs_says_why() {
        for (why, says) in [(NoSongs::NoSource, "ListenBrainz account"), (NoSongs::NotYet, "None yet")] {
            let Some(Suggested::Songs { note, songs, .. }) = without_songs(why) else { panic!("{why:?} is not told") };
            assert!(note.contains(says) && songs.is_empty(), "{note}");
        }
        assert_eq!(without_songs(NoSongs::Unknown), None);
    }

    #[test]
    fn a_new_release_says_its_day() {
        assert_eq!(day_and_month("2026-12-20").as_deref(), Some("20 Dec"));
        assert_eq!(day_and_month("2026-12"), None);
        assert_eq!(day_and_month("2026-13-01"), None);
    }

    #[test]
    fn a_text_says_where_it_comes_from() {
        let info = |v| about(&Shelf::default(), serde_json::from_value(v).unwrap(), Vec::new());
        let told = info(json!({
            "mbid": null, "picture": null,
            "text": {"text": "A band.", "source": "wikidata", "page": null, "language": "en", "licence": "CC BY-SA 4.0"},
            "links": [
                {"kind": "official homepage", "url": "https://example.org"},
                {"kind": "apple music", "url": "https://example.org/a"},
                {"kind": "last.fm", "url": "https://example.org/l"},
                {"kind": "bandcamp", "url": "https://example.org/b"},
            ],
        }));
        let told = told.unwrap();
        assert_eq!(told.from, "Wikidata, CC BY-SA 4.0");
        let links = told.links.iter().map(|g| (g.what.as_str(), g.links.iter().map(|l| l.name.as_str()).collect()));
        let links: Vec<(&str, Vec<&str>)> = links.collect();
        assert_eq!(
            links,
            [("Read", vec!["Last.fm"]), ("Listen", vec!["Apple Music", "Bandcamp"]), ("Follow", vec!["Home page"])]
        );
        assert_eq!(info(json!({"mbid": null, "picture": null, "text": null, "links": []})), None);
        let album = info(json!({
            "mbid": null, "picture": null, "text": null, "links": [],
            "series": [{"id": "1", "name": "The Bootleg Series", "number": "5"}, {"id": "2", "name": "Live", "number": null}],
        }));
        let names: Vec<_> = album.unwrap().series.into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["The Bootleg Series 5", "Live"]);
    }

    #[test]
    fn what_came_of_a_download_is_said() {
        let said = |songs, left, nothing| asked_says(&Asked { songs, left, nothing });
        assert_eq!(said(9, 0, false), "The server is downloading 9 songs.");
        assert_eq!(said(1, 2, false), "The server is downloading 1 song. It looks for 2 more and downloads those too.");
        assert_eq!(said(0, 2, false), "The server looks for 2 songs and downloads each one it finds.");
        assert_eq!(said(0, 0, false), "All of it is there or on its way.");
        assert_eq!(said(0, 0, true), "None of its songs was found.");
    }
}
