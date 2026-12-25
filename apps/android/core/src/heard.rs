//! What was played: the home screen, from memory and what was kept of the server's last answer; the history,
//! one page at a time; and what it adds up to.

use std::sync::Arc;

use chorus_client_core::library::Hit;
use chorus_client_core::now;
use chorus_domain::id::{ArtistUid, ReleaseUid, TrackUid};
use chorus_domain::listen::EndReason;
use chorus_domain::outbox::{DeliveryState, Sink};
use chorus_domain::time::UnixMs;
use chorus_wire::playlists::EntryLookup;
use chorus_wire::plays::{HeardAlbum, HeardArtist, HeardSong, ListenDelivery, ListenDto, ListenRecap, StatsStep};
use chorus_wire::song::SongIs;

use crate::app::{Chorus, recording};
use crate::live::{Live, unix_now};
use crate::shelf::{self, Shelf};
use crate::steer::{self, Ask};
use crate::views::{
    Album, Alert, Button, Counted, Day, Home, Listen, Often, Place, Ranked, Recap, Since, Sounding, Statistics,
    Trouble, Week, unanswered,
};

/// Albums on one shelf.
const SHELF: usize = 24;
/// Of the month's songs, on the home screen.
const FEW: usize = 5;
/// Listens on one page of the history.
const PAGE: u32 = 100;
/// The most played, of each kind.
const TOP: u32 = 10;
/// As many of an artist's songs stand on their page.
const MOST_OF: u32 = 5;

/// How often something was played, first and last (0 when never).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct PlayedTimes {
    pub plays: u32,
    pub first_ms: i64,
    pub last_ms: i64,
}

#[uniffi::export]
impl Chorus {
    /// The first screen as it is known now. `seed`: which albums are picked by chance.
    pub fn home(&self, seed: u64, utc_offset_minutes: i32) -> Home {
        self.signed_in().map(|live| home(&live.shelf(), seed, unix_now(), utc_offset_minutes)).unwrap_or_default()
    }

    /// Ask the server what was played; [`Self::home`] and [`Place::Month`] say it from then on.
    pub async fn read_heard(self: Arc<Self>) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { Box::pin(live.read_heard()).await.map_err(Trouble::of) }).await
    }

    /// The songs played before `before_ms` (`None`: up to now), newest first; with `words`, those whose title,
    /// artist or album has every one of them.
    pub async fn history(self: Arc<Self>, words: String, before_ms: Option<i64>) -> Result<Vec<Listen>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let listens = live.session.client.api().listens_with(&words, before_ms, Some(PAGE)).await;
            let listens = listens.map_err(Trouble::of)?;
            live.know(listens.iter().filter_map(|l| l.song.track().cloned()));
            let shelf = live.shelf();
            let here = live.session.device.clone();
            Ok(listens.into_iter().map(|l| listen(&shelf, l, &here)).collect())
        })
        .await
    }

    /// How often this person played a song or an artist's songs.
    pub async fn played(self: Arc<Self>, place: Place) -> Result<PlayedTimes, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            let said = match place {
                Place::Song { id } => {
                    let song = recording(&live, id.parse().map_err(Trouble::of)?);
                    api.song_played(song.ok_or_else(|| Trouble::of("This song isn’t known here yet."))?).await
                }
                Place::Artist { id } => api.artist_played(id.parse().map_err(Trouble::of)?).await,
                _ => return Err(Trouble::of("Plays are counted by song and artist.")),
            };
            let said = said.map_err(Trouble::of)?;
            let ms = |at: Option<UnixMs>| at.map_or(0, |at| at.0);
            Ok(PlayedTimes { plays: said.plays, first_ms: ms(said.first_at), last_ms: ms(said.last_at) })
        })
        .await
    }

    /// What the server wants this person to know; empty when it can't be asked.
    pub async fn alerts(self: Arc<Self>) -> Vec<Alert> {
        let Ok(live) = self.signed_in() else { return Vec::new() };
        let asked = self.on_core(async move { live.session.client.api().alerts().await.map_err(Trouble::of) }).await;
        let all = asked.map(|a| a.alerts).unwrap_or_default();
        all.iter().map(|a| Alert { key: a.key(), says: a.line() }).collect()
    }

    /// What plays now, on any device.
    pub async fn sounding(self: Arc<Self>) -> Result<Option<Sounding>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let here = live.session.device.clone();
            let now = live.session.client.api().playing_now().await.map_err(Trouble::of)?.playing;
            Ok(now.map(|p| {
                let song = p.song.track().map(|track| {
                    live.know([track.clone()]);
                    live.shelf().named(track)
                });
                Sounding {
                    title: p.title,
                    artist: p.artist,
                    on: p.device.filter(|d| *d != here),
                    song,
                    since_ms: p.since.0,
                }
            }))
        })
        .await
    }

    /// Press a button of an app of another API that plays now ([`crate::views::Beside`]).
    pub async fn steer_app(self: Arc<Self>, device: String, button: Button) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let device = device.parse().map_err(Trouble::of)?;
        self.on_core(
            async move { live.session.client.api().steer_app(device, button.into()).await.map_err(Trouble::of) },
        )
        .await
    }

    /// The queue goes on in an app of another API, and what plays here is paused.
    pub async fn hand_app(self: Arc<Self>, device: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let device = device.parse().map_err(Trouble::of)?;
        self.on_core(async move { live.session.client.api().hand_app(device).await.map_err(Trouble::of) }).await
    }

    /// What an app of another API plays goes on in chorus, and the app is paused.
    pub async fn take_app(self: Arc<Self>, device: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let device = device.parse().map_err(Trouble::of)?;
        let start = live.starts.begin();
        self.on_core(async move {
            let taken = live.session.client.api().take_app(device).await.map_err(Trouble::of)?;
            if !start.is_last() {
                return Ok(());
            }
            let queue = live.snapshots.borrow().queue.clone();
            let away = now::elsewhere(&live.snapshots.borrow(), &live.connect.borrow());
            let at = usize::try_from(taken.start).ok();
            live.ask(Ask::Edit(steer::start(&queue, taken.source, taken.tracks, at, None)));
            // Another device hears of the song later than of a place in it: there it begins at its start.
            if !away {
                live.ask(Ask::Seek(taken.position_ms));
            }
            Ok(())
        })
        .await
    }

    /// Take a listen out of the history, here and at the services it was sent to.
    pub async fn forget_listen(self: Arc<Self>, id: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id = id.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            live.session.client.api().delete_listen(id).await.map_err(Trouble::of)?;
            Ok(())
        })
        .await
    }

    /// Find the song of a listen known by name only, at the streaming services: a song for
    /// [`Self::play`], the best guess when none is sure; `None` when nobody has it.
    pub async fn find_listen(self: Arc<Self>, key: String) -> Result<Option<Listened>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            let found = api.find_listen(&key).await.map_err(Trouble::of)?;
            let sure = found.track.is_some();
            let track = match (found.track, found.offers.first().and_then(|o| o.hit.as_deref())) {
                (Some(track), _) => track,
                (None, Some(hit)) => api.materialise(hit).await.map_err(Trouble::of)?.track,
                (None, None) if found.outcome == EntryLookup::NoProvider => {
                    return Err(Trouble::of(unanswered(found.why)));
                }
                (None, None) => return Ok(None),
            };
            live.know([track.clone()]);
            Ok(Some(Listened { song: track.id.to_string(), title: track.title, artist: track.artist, sure }))
        })
        .await
    }

    /// What the last `days` add up to, or all time. `families`: bands with the same members stand together.
    pub async fn statistics(
        self: Arc<Self>,
        days: Option<u32>,
        utc_offset_minutes: i32,
        families: bool,
    ) -> Result<Statistics, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { Box::pin(statistics(&live, days, utc_offset_minutes, families)).await }).await
    }

    /// The songs of an artist one played most; none when they are too few to say anything.
    pub async fn most_of(self: Arc<Self>, artist: String) -> Result<Vec<Ranked>, Trouble> {
        let live = self.signed_in()?;
        let artist: ArtistUid = artist.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let songs = live.session.client.api().heard_songs_of(artist, MOST_OF).await.map_err(Trouble::of)?;
            if songs.len() < 3 {
                return Ok(Vec::new());
            }
            live.know(songs.iter().map(|h| h.track.clone()));
            let shelf = live.shelf();
            Ok(songs.into_iter().map(|h| song(&shelf, h)).collect())
        })
        .await
    }

    /// A year, or a month of it (1 to 12), told back.
    pub async fn recap(
        self: Arc<Self>,
        year: u16,
        month: Option<u8>,
        utc_offset_minutes: i32,
        families: bool,
    ) -> Result<Recap, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { Box::pin(recap(&live, year, month, utc_offset_minutes, families)).await }).await
    }
}

/// What a listen known by name was found to be.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Listened {
    pub song: String,
    pub title: String,
    pub artist: String,
    pub sure: bool,
}

fn home(shelf: &Shelf, seed: u64, now: UnixMs, utc_offset_minutes: i32) -> Home {
    let heard = &shelf.heard;
    let counted = |all: &[HeardAlbum]| {
        let counted =
            |h: &HeardAlbum| Some(Counted { album: edition(shelf, h.album.id)?, plays: h.plays, last_ms: h.last_at.0 });
        all.iter().filter_map(counted).collect::<Vec<_>>()
    };
    Home {
        recent: counted(&heard.recent).into_iter().map(|c| c.album).collect(),
        week: heard.week(now, utc_offset_minutes).map(|w| Week {
            days: w.days.into_iter().map(|d| Day { name: d.name, songs: d.songs }).collect(),
            songs: w.songs,
            mostly: w.mostly,
            more: w.more,
        }),
        songs: heard.songs.iter().take(FEW).map(|h| Often { song: shelf.named(&h.track), plays: h.plays }).collect(),
        month: counted(&heard.month),
        missed: counted(&heard.missed),
        newest: shelf.newest(SHELF),
        random: shelf.some_albums(seed, SHELF),
    }
}

/// The library's album with this edition; `None` for one it doesn't hold.
fn edition(shelf: &Shelf, id: ReleaseUid) -> Option<Album> {
    shelf.album(*shelf.library.by_edition.get(&id)?)
}

fn listen(shelf: &Shelf, l: ListenDto, here: &str) -> Listen {
    let how = how(&l, here);
    let song = l.song.track().map(|t| shelf.named(t));
    Listen {
        id: l.id.to_string(),
        at_ms: l.at.0,
        title: l.title,
        artist: l.artist,
        album: l.release.or_else(|| song.as_ref().map(|s| s.album.clone())).unwrap_or_default(),
        song,
        guess: matches!(l.song, SongIs::Guess { .. }),
        key: l.key,
        late: late(&l.deliveries),
        how,
    }
}

/// How it was heard, as far as that isn't the usual: skipped, or on another device than this one.
fn how(l: &ListenDto, here: &str) -> Option<String> {
    let skipped = (l.ended == Some(EndReason::Skipped)).then(|| "skipped".to_owned());
    let on = l.device.as_deref().filter(|d| *d != here).map(|d| format!("on {d}"));
    // What sounded then, where the song plays from something else today.
    let today = l.song.track().map(|t| t.streamed);
    let from =
        l.played_from.map(|f| f.streamed).filter(|then| today.is_some_and(|now| now.is_some() != then.is_some()));
    let from =
        from.map(|then| then.map_or("from a file".to_owned(), |p| format!("streamed from {}", shelf::service(p))));
    let all: Vec<_> = skipped.into_iter().chain(on).chain(from).collect();
    (!all.is_empty()).then(|| all.join(" · "))
}

/// The services that haven't got a listen yet, and why.
fn late(deliveries: &[ListenDelivery]) -> Option<String> {
    let says = |d: &ListenDelivery| {
        let state = match d.state {
            DeliveryState::Sent => return None,
            DeliveryState::Pending => "waits to be sent",
            DeliveryState::Held => "is held until you sign in again",
            DeliveryState::Failed => "refused it",
        };
        let service = match d.service {
            Sink::ListenBrainz => "ListenBrainz",
            Sink::LastFm => "Last.fm",
        };
        let why = d.reason.as_ref().map(|r| format!(" ({r})")).unwrap_or_default();
        Some(format!("{service} {state}{why}"))
    };
    let all: Vec<_> = deliveries.iter().filter_map(says).collect();
    (!all.is_empty()).then(|| all.join("; "))
}

async fn statistics(
    live: &Live,
    days: Option<u32>,
    utc_offset_minutes: i32,
    families: bool,
) -> Result<Statistics, Trouble> {
    let api = live.session.client.api();
    let (sum, artists, albums, songs, skips) = tokio::try_join!(
        api.listen_stats(days, utc_offset_minutes),
        api.heard_artists(true, days, TOP, families),
        api.heard_albums(true, days, TOP),
        api.heard_songs(true, days, TOP),
        api.skipped_songs(days, TOP),
    )
    .map_err(Trouble::of)?;
    live.know(songs.iter().chain(&skips).map(|h| h.track.clone()));
    let shelf = live.shelf();
    Ok(Statistics {
        listens: sum.listens,
        songs: sum.songs,
        artists: sum.artists,
        heard: shelf::length(u64::try_from(sum.heard_ms).unwrap_or(0) / 1000),
        monthly: sum.step == StatsStep::Month,
        over_time: sum.over_time.into_iter().map(|p| Since { start: p.start, listens: p.listens }).collect(),
        by_hour: sum.by_hour,
        top_artists: artists.into_iter().map(|h| artist(&shelf, h)).collect(),
        top_albums: albums.into_iter().map(|h| album(&shelf, h)).collect(),
        top_songs: songs.into_iter().map(|h| song(&shelf, h)).collect(),
        skipped: sum.skipped,
        most_skipped: skips.into_iter().map(|h| song(&shelf, h)).collect(),
    })
}

/// The others an artist was counted with: "with Blur, Damon Albarn".
fn together(others: &[String]) -> String {
    if others.is_empty() { String::new() } else { format!("with {}", others.join(", ")) }
}

fn artist(shelf: &Shelf, h: HeardArtist) -> Ranked {
    Ranked {
        place: shelf.library.artist(h.artist.id).map(|a| Place::Artist { id: a.id.to_string() }),
        cover: shelf.cover(Hit::Artist(h.artist.id)),
        name: h.artist.name,
        by: together(&h.with),
        plays: h.plays,
    }
}

fn album(shelf: &Shelf, h: HeardAlbum) -> Ranked {
    Ranked {
        cover: Some(h.album.id.to_string()),
        place: edition(shelf, h.album.id).map(|a| Place::Album { id: a.id }),
        name: h.album.name,
        by: h.album.artist,
        plays: h.plays,
    }
}

fn song(shelf: &Shelf, h: HeardSong) -> Ranked {
    let id: TrackUid = h.track.id;
    let song = shelf.named(&h.track);
    Ranked {
        place: Some(Place::Song { id: id.to_string() }),
        name: song.title,
        by: song.artist,
        cover: song.cover,
        plays: h.plays,
    }
}

async fn recap(
    live: &Live,
    year: u16,
    month: Option<u8>,
    utc_offset_minutes: i32,
    families: bool,
) -> Result<Recap, Trouble> {
    let r =
        live.session.client.api().listen_recap(year, month, utc_offset_minutes, families).await.map_err(Trouble::of)?;
    live.know(r.songs.iter().map(|h| h.track.clone()));
    let shelf = live.shelf();
    Ok(Recap {
        says: recap_says(&r),
        first_year: r.first_year,
        artists: r.artists.into_iter().map(|h| artist(&shelf, h)).collect(),
        albums: r.albums.into_iter().map(|h| album(&shelf, h)).collect(),
        songs: r.songs.into_iter().map(|h| song(&shelf, h)).collect(),
        met: r.met.into_iter().map(|h| artist(&shelf, h)).collect(),
    })
}

/// A recap in sentences; empty when nothing was played. The web's page says the same.
fn recap_says(r: &ListenRecap) -> Vec<String> {
    if r.stats.listens == 0 {
        return Vec::new();
    }
    let count = |n: u32, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    let heard = shelf::length(u64::try_from(r.stats.heard_ms).unwrap_or(0) / 1000);
    let mut says = vec![format!(
        "{heard} of music: {}, to {} by {}.",
        count(r.stats.listens, "listen"),
        count(r.stats.songs, "song"),
        count(r.stats.artists, "artist")
    )];
    if r.met_in_all > 0 {
        says.push(format!("You heard {} for the first time.", count(r.met_in_all, "artist")));
    }
    if let Some(day) = r.busiest.as_ref().and_then(|b| Some((day_said(&b.start)?, b.listens))) {
        says.push(format!("The most on one day was {}, on {}.", count(day.1, "listen"), day.0));
    }
    if let Some((from, days)) =
        r.streak.as_ref().filter(|s| s.days > 2).and_then(|s| Some((day_said(&s.start)?, s.days)))
    {
        says.push(format!("You played something {} in a row, from {from}.", count(days, "day")));
    }
    says
}

/// "2026-01-05" as "5 January".
fn day_said(date: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let mut parts = date.split('-').skip(1).map(str::parse::<usize>);
    let (month, day) = (parts.next()?.ok()?, parts.next()?.ok()?);
    Some(format!("{day} {}", MONTHS.get(month.checked_sub(1)?)?))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_recap_is_told_in_sentences() {
        let r: ListenRecap = serde_json::from_value(serde_json::json!({
            "stats": {"listens": 40, "songs": 12, "artists": 1, "heard_ms": 7_200_000, "step": "month", "over_time": [], "by_hour": []},
            "before": 0, "songs": [], "albums": [], "artists": [], "met": [], "met_in_all": 1,
            "busiest": {"start": "2026-01-05", "listens": 9}, "streak": {"days": 2, "start": "2026-01-04"}, "first_year": 2025,
        }))
        .unwrap();
        let says = recap_says(&r);
        assert!(says[0].ends_with("of music: 40 listens, to 12 songs by 1 artist."), "{says:?}");
        assert_eq!(
            says[1..],
            ["You heard 1 artist for the first time.", "The most on one day was 9 listens, on 5 January."]
        );
        assert_eq!(day_said("2026-13-01"), None);
        let nothing = ListenRecap { stats: chorus_wire::plays::ListenStats { listens: 0, ..r.stats.clone() }, ..r };
        assert_eq!(recap_says(&nothing), Vec::<String>::new());
    }

    use super::*;

    #[test]
    fn an_artist_counted_with_others_names_them() {
        assert_eq!(together(&[]), "");
        assert_eq!(together(&["Blur".to_owned(), "Damon Albarn".to_owned()]), "with Blur, Damon Albarn");
    }

    #[test]
    fn a_listen_says_which_service_still_waits_for_it() {
        let to = |service, state, reason: Option<&str>| ListenDelivery {
            service,
            state,
            next_at: None,
            reason: reason.map(str::to_owned),
        };
        let sent = to(Sink::ListenBrainz, DeliveryState::Sent, None);
        assert_eq!(late(std::slice::from_ref(&sent)), None);
        let refused = to(Sink::LastFm, DeliveryState::Failed, Some("too old"));
        assert_eq!(late(&[sent, refused]).as_deref(), Some("Last.fm refused it (too old)"));
    }

    #[test]
    fn a_listen_says_what_sounded_where_the_song_plays_from_something_else_today() {
        let id = "00000000-0000-7000-8000-000000000001";
        let heard = |then: serde_json::Value, now: Option<&str>| {
            let l: ListenDto = serde_json::from_value(serde_json::json!({
                "id": id, "at": 0, "artist": "Burial", "title": "Archangel", "release": null, "origin": "played",
                "recording": id, "key": "k", "played_from": then,
                "song": {"kind": "sure", "track": {
                    "id": id, "recording": id, "title": "Archangel", "artist": "Burial", "artist_id": null,
                    "album": "Untrue", "album_id": id, "disc": null, "number": null, "year": null, "duration_ms": null,
                    "codec": "opus", "bitrate_kbps": null, "streamed": now,
                }},
            }))
            .unwrap();
            how(&l, "this phone")
        };
        let stream = serde_json::json!({"streamed": "youtube"});
        assert_eq!(heard(stream.clone(), None).as_deref(), Some("streamed from YouTube"));
        assert_eq!(heard(stream, Some("youtube")), None, "the row says so already");
        assert_eq!(heard(serde_json::json!({}), Some("youtube")).as_deref(), Some("from a file"));
        assert_eq!(heard(serde_json::Value::Null, None), None, "nobody knows");
    }
}
