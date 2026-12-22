//! What was played: the home screen, from memory and what was kept of the server's last answer; the history,
//! one page at a time; and what it adds up to.

use std::sync::Arc;

use chorus_client_core::library::Hit;
use chorus_domain::id::{ReleaseUid, TrackUid};
use chorus_domain::listen::EndReason;
use chorus_domain::outbox::{DeliveryState, Sink};
use chorus_domain::time::UnixMs;
use chorus_wire::plays::{HeardAlbum, ListenDelivery, ListenDto, StatsStep};
use chorus_wire::song::SongIs;

use crate::app::Chorus;
use crate::browse::Sorting;
use crate::live::{Live, unix_now};
use crate::shelf::{self, Shelf};
use crate::views::{
    Album, Alert, Button, Counted, Day, Home, Listen, Often, Place, Ranked, Since, Sounding, Statistics, Trouble, Week,
    Where,
};

/// Albums on one shelf.
const SHELF: usize = 24;
/// Of the month's songs, on the home screen.
const FEW: usize = 5;
/// Listens on one page of the history.
const PAGE: u32 = 100;
/// The most played, of each kind.
const TOP: u32 = 10;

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

    /// The songs played before `before_ms` (`None`: up to now), newest first.
    pub async fn history(self: Arc<Self>, before_ms: Option<i64>) -> Result<Vec<Listen>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let listens = live.session.client.api().listens(before_ms, Some(PAGE)).await.map_err(Trouble::of)?;
            live.know(listens.iter().filter_map(|l| l.song.track().cloned()));
            let shelf = live.shelf();
            let here = live.session.device.clone();
            Ok(listens.into_iter().map(|l| listen(&shelf, l, &here)).collect())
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
            let now = live.session.client.api().playing_now().await.map_err(Trouble::of)?.playing;
            Ok(now.map(|p| {
                let song = p.song.track().map(|track| {
                    live.know([track.clone()]);
                    live.shelf().named(track)
                });
                Sounding { title: p.title, artist: p.artist, on: p.device, song, since_ms: p.since.0 }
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
    /// [`Self::play`], the best guess when none is sure; `None` when nothing was found.
    pub async fn find_listen(self: Arc<Self>, key: String) -> Result<Option<Listened>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let api = live.session.client.api();
            let found = api.find_listen(&key).await.map_err(Trouble::of)?;
            let sure = found.track.is_some();
            let track = match (found.track, found.offers.first().and_then(|o| o.hit.as_deref())) {
                (Some(track), _) => track,
                (None, Some(hit)) => api.materialise(hit).await.map_err(Trouble::of)?.track,
                (None, None) => return Ok(None),
            };
            live.know([track.clone()]);
            Ok(Some(Listened { song: track.id.to_string(), title: track.title, artist: track.artist, sure }))
        })
        .await
    }

    /// What the last `days` add up to, or all time.
    pub async fn statistics(
        self: Arc<Self>,
        days: Option<u32>,
        utc_offset_minutes: i32,
    ) -> Result<Statistics, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { Box::pin(statistics(&live, days, utc_offset_minutes)).await }).await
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
    let mut newest = shelf.albums(&Sorting::default(), Where::All);
    newest.truncate(SHELF);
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
        newest,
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
    let all: Vec<_> = skipped.into_iter().chain(on).collect();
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

async fn statistics(live: &Live, days: Option<u32>, utc_offset_minutes: i32) -> Result<Statistics, Trouble> {
    let api = live.session.client.api();
    let (sum, artists, albums, songs, skips) = tokio::try_join!(
        api.listen_stats(days, utc_offset_minutes),
        api.heard_artists(true, days, TOP),
        api.heard_albums(true, days, TOP),
        api.heard_songs(true, days, TOP),
        api.skipped_songs(days, TOP),
    )
    .map_err(Trouble::of)?;
    live.know(songs.iter().chain(&skips).map(|h| h.track.clone()));
    let shelf = live.shelf();
    let artist = |h: chorus_wire::plays::HeardArtist| Ranked {
        place: shelf.library.artist(h.artist.id).map(|a| Place::Artist { id: a.id.to_string() }),
        cover: shelf.cover(Hit::Artist(h.artist.id)),
        name: h.artist.name,
        by: String::new(),
        plays: h.plays,
    };
    let album = |h: HeardAlbum| {
        let held = edition(&shelf, h.album.id);
        Ranked {
            cover: Some(h.album.id.to_string()),
            place: held.map(|a| Place::Album { id: a.id }),
            name: h.album.name,
            by: h.album.artist,
            plays: h.plays,
        }
    };
    let song = |h: chorus_wire::plays::HeardSong| {
        let id: TrackUid = h.track.id;
        let song = shelf.named(&h.track);
        Ranked {
            place: Some(Place::Song { id: id.to_string() }),
            name: song.title,
            by: song.artist,
            cover: song.cover,
            plays: h.plays,
        }
    };
    Ok(Statistics {
        listens: sum.listens,
        songs: sum.songs,
        artists: sum.artists,
        heard: shelf::length(u64::try_from(sum.heard_ms).unwrap_or(0) / 1000),
        monthly: sum.step == StatsStep::Month,
        over_time: sum.over_time.into_iter().map(|p| Since { start: p.start, listens: p.listens }).collect(),
        by_hour: sum.by_hour,
        top_artists: artists.into_iter().map(artist).collect(),
        top_albums: albums.into_iter().map(album).collect(),
        top_songs: songs.into_iter().map(song).collect(),
        skipped: sum.skipped,
        most_skipped: skips.into_iter().map(song).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
