//! The radio the queue is playing, its controls, and what it has learned (docs/design/RADIO.md).

use std::sync::Arc;

use chorus_client_core::library::Hit;
use chorus_client_core::playing::play_radio;
use chorus_domain::id::ArtistUid;
use chorus_domain::radio::{Controls, Known, Reason};
use chorus_wire::edits::ArtistEdit;
use chorus_wire::radio::{HiddenDto, RadioState};
use uuid::Uuid;

use crate::app::Chorus;
use crate::steer::Ask;
use crate::views::{Place, Trouble};

/// The radio in the queue. Its three controls go from 0 to 100.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Radio {
    /// What it is around.
    pub name: String,
    /// 0 stays close to the start, 100 wanders off.
    pub wander: u8,
    /// 0 plays what the person knows, 100 what is new to them.
    pub fresh: u8,
    /// 0 any language, 100 the start's.
    pub language: u8,
    /// Its songs to come.
    pub songs: Vec<RadioSong>,
}

/// A song the radio placed in the queue.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RadioSong {
    pub entry: u64,
    /// Why it comes, to stand after its artist: "near Wren".
    pub why: String,
    /// The person never heard it, nor its artist.
    pub new: bool,
    /// It comes whatever is skipped before it.
    pub fixed: bool,
}

/// An artist or a genre the radio plays more or less.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Learned {
    /// An artist's; `None` for a genre.
    pub id: Option<String>,
    pub name: String,
    pub cover: Option<String>,
    /// How much more (up to 2) or less (down to -3) of it the radio plays.
    pub lean: f32,
    pub heard: u32,
    pub skipped: u32,
    /// Set by hand: 1 more, -1 less, 0 as the plays say.
    pub say: i8,
}

#[expect(clippy::cast_possible_truncation, reason = "it is drawn")]
const fn leaning(lean: f64) -> f32 {
    lean as f32
}

/// Something never played unasked: `place` is for [`Chorus::hide`], an artist's for [`Chorus::refuse`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HiddenThing {
    pub id: String,
    pub artist: bool,
    pub title: String,
    pub under: String,
}

/// Everything the radio has learned of the person.
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct Taste {
    pub artists: Vec<Learned>,
    pub genres: Vec<Learned>,
    pub hidden: Vec<HiddenThing>,
}

fn radio(s: RadioState) -> Option<Radio> {
    let r = s.radio?;
    let Controls { wander, fresh, language } = r.controls;
    let songs = r.songs.into_iter().map(|s| RadioSong {
        entry: crate::steer::number(s.entry),
        why: match s.why {
            Reason::Back { .. } => "back again".to_owned(),
            Reason::Near { from, .. } => format!("near {from}"),
        },
        new: s.known == Known::New,
        fixed: s.fixed,
    });
    Some(Radio { name: r.of.name, wander, fresh, language, songs: songs.collect() })
}

fn item(place: &Place) -> Option<Uuid> {
    let (Place::Song { id }
    | Place::Album { id }
    | Place::Artist { id }
    | Place::Playlist { id }
    | Place::Genre { id }) = place
    else {
        return None;
    };
    Uuid::parse_str(id).ok()
}

fn artist(id: &str) -> Result<ArtistUid, Trouble> {
    ArtistUid::parse(id).map_err(|_| Trouble::of("There is no such artist."))
}

const NOTHING_NEAR: &str = "No radio: no other music like it was found.";
const NO_START: &str = "A radio starts from a song, an album, an artist, a playlist or a genre.";

/// What a radio is begun around.
enum Around {
    Item(Uuid),
    Artists(Vec<ArtistUid>),
    /// Every side of the listener's taste.
    Taste,
}

impl Chorus {
    /// Plan the radio and play it. What to tell the person, unless something else was started meanwhile.
    async fn begin(&self, around: Around) -> Result<Option<String>, Trouble> {
        let live = self.signed_in()?;
        let (start, player) = (live.starts.begin(), live.clone());
        let plan = self.on_core(async move {
            let api = live.session.client.api();
            let plan = match around {
                Around::Item(item) => api.start_radio(Some(item)).await,
                Around::Artists(artists) => api.start_radio_among(artists).await,
                Around::Taste => api.start_radio(None).await,
            };
            match plan {
                Ok(plan) => Ok(Some(plan)),
                Err(e) if e.is_not_found() => Ok(None),
                Err(e) => Err(Trouble::of(e)),
            }
        });
        let plan = plan.await?;
        if !start.is_last() {
            return Ok(None);
        }
        let Some(plan) = plan.filter(|p| !p.tracks.is_empty()) else { return Ok(Some(NOTHING_NEAR.to_owned())) };
        player.ask(Ask::Edit(play_radio(plan.tracks)));
        Ok(Some(format!("Radio: {}", plan.of.name)))
    }
}

#[uniffi::export]
impl Chorus {
    /// Play a radio of new music, from every side of the listener's taste. As [`Self::start_radio`].
    pub async fn something_new(self: Arc<Self>) -> Result<Option<String>, Trouble> {
        self.begin(Around::Taste).await
    }

    /// Play a radio among artists who belong together, an area of the map. As [`Self::start_radio`].
    pub async fn radio_among(self: Arc<Self>, artists: Vec<String>) -> Result<Option<String>, Trouble> {
        let artists: Vec<ArtistUid> = artists.iter().filter_map(|a| a.parse().ok()).collect();
        self.begin(Around::Artists(artists)).await
    }

    /// Play a radio around a song, album, artist, playlist or genre; the server keeps it going. What to
    /// tell the person; `None`: something else was started before its songs were here.
    pub async fn start_radio(self: Arc<Self>, place: Place) -> Result<Option<String>, Trouble> {
        let Some(item) = item(&place) else { return Err(Trouble::of(NO_START)) };
        self.begin(Around::Item(item)).await
    }

    /// The radio the queue is playing.
    pub async fn radio(self: Arc<Self>) -> Result<Option<Radio>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { live.session.client.api().radio().await.map(radio).map_err(Trouble::of) }).await
    }

    /// Turn its controls: the songs after the next three follow.
    pub async fn turn_radio(self: Arc<Self>, wander: u8, fresh: u8, language: u8) -> Result<Option<Radio>, Trouble> {
        let live = self.signed_in()?;
        let to = Controls { wander, fresh, language };
        self.on_core(async move { live.session.client.api().turn_radio(to).await.map(radio).map_err(Trouble::of) })
            .await
    }

    /// End it: the song that plays is its last.
    pub async fn stop_radio(self: Arc<Self>) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { live.session.client.api().stop_radio().await.map(drop).map_err(Trouble::of) }).await
    }

    pub async fn taste(self: Arc<Self>) -> Result<Taste, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let t = live.session.client.api().taste().await.map_err(Trouble::of)?;
            let shelf = live.shelf();
            let artists = t.artists.into_iter().map(|a| Learned {
                cover: shelf.cover(Hit::Artist(a.id)),
                id: Some(a.id.to_string()),
                name: a.name,
                lean: leaning(a.lean),
                heard: a.heard,
                skipped: a.skipped,
                say: a.say,
            });
            let genres = t.genres.into_iter().map(|g| Learned {
                id: None,
                name: g.name,
                cover: None,
                lean: leaning(g.lean),
                heard: g.heard,
                skipped: g.skipped,
                say: g.say,
            });
            let hidden = t.hidden.into_iter().map(|h| match h {
                HiddenDto::Song { id, title, artist } => {
                    HiddenThing { id: id.to_string(), artist: false, title, under: artist }
                }
                HiddenDto::Artist { id, name } => {
                    HiddenThing { id: id.to_string(), artist: true, title: name, under: "Artist".to_owned() }
                }
            });
            Ok(Taste { artists: artists.collect(), genres: genres.collect(), hidden: hidden.collect() })
        })
        .await
    }

    /// Hear more (1) or less (-1) of an artist, or as the plays say (0).
    pub async fn say_artist(self: Arc<Self>, id: String, say: i8) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id = artist(&id)?;
        self.on_core(async move { live.session.client.api().say_artist(id, say).await.map_err(Trouble::of) }).await
    }

    /// Start again with an artist: what was heard so far no longer counts.
    pub async fn forget_artist(self: Arc<Self>, id: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id = artist(&id)?;
        self.on_core(async move { live.session.client.api().forget_artist(id).await.map_err(Trouble::of) }).await
    }

    pub async fn say_genre(self: Arc<Self>, name: String, say: i8) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { live.session.client.api().say_genre(&name, say).await.map_err(Trouble::of) }).await
    }

    /// What an artist plays, the main genre first.
    pub async fn artist_genres(self: Arc<Self>, id: String) -> Result<Vec<String>, Trouble> {
        let live = self.signed_in()?;
        let id = artist(&id)?;
        self.on_core(async move {
            live.session.client.api().artist_profile(id).await.map(|a| a.genres).map_err(Trouble::of)
        })
        .await
    }

    /// Say what an artist plays, for everybody; nothing: what the sources say.
    pub async fn change_genres(self: Arc<Self>, id: String, genres: Vec<String>) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id = artist(&id)?;
        let edit = ArtistEdit { genres: Some(Some(genres).filter(|g| !g.is_empty())), ..Default::default() };
        self.on_core(
            async move { live.session.client.api().edit_artist(id, &edit).await.map(drop).map_err(Trouble::of) },
        )
        .await
    }

    /// Let something hidden play again.
    pub async fn bring_back(self: Arc<Self>, thing: HiddenThing) -> Result<(), Trouble> {
        if thing.artist {
            return self.refuse(thing.id, false).await;
        }
        let live = self.signed_in()?;
        let recording = thing.id.parse().map_err(|_| Trouble::of("There is no such song."))?;
        self.on_core(async move {
            let target = chorus_client_core::api::MarkOn::Recording(recording);
            let scope = chorus_domain::rating::ExclusionScope::ShuffleRadio;
            live.session.client.api().set_exclusion(target, scope, false).await.map(drop).map_err(Trouble::of)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_radio_starts_from_what_the_server_knows_by_an_id() {
        let id = "6f0c0d4e-0000-4000-8000-000000000001".to_owned();
        assert!(item(&Place::Song { id: id.clone() }).is_some());
        assert!(item(&Place::Playlist { id }).is_some());
        assert!(item(&Place::Loved).is_none(), "which is told, and not kept quiet");
    }
}
