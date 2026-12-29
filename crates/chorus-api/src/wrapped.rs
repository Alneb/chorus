//! `GET /api/wrapped`: a year of one's own listening told as a story. Nobody else can ask for it.

use std::sync::Arc;

use axum::extract::State;
use chorus_domain::entity::Artist;
use chorus_domain::id::Id;
use chorus_domain::scope::ScrobbleScope;
use chorus_services::scrobble::now;
use chorus_services::wrapped::{Clock, Named, Part, Story, Why};
use chorus_wire::library::{ArtistDto, TrackDto};
use chorus_wire::wrapped::{
    CameBack, FirstSong, GotAway, PartOfDay, Personality, Remarkable, RemarkableDay, Wrapped, WrappedArtist,
    WrappedSong, YearOf,
};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::extract::{Json, Query};
use crate::library::{artist_dto, track_dto};
use crate::media::Urls;
use crate::service_call::service_err;
use crate::{ApiError, ApiState, Authed, ErrorBody};

#[derive(Debug, Clone, Copy, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct WrappedParams {
    pub year: u16,
    /// How far the caller's clock is ahead of UTC in January (default 0).
    #[serde(default)]
    #[param(minimum = -840, maximum = 840)]
    pub january_offset_minutes: i32,
    /// The same in July.
    #[serde(default)]
    #[param(minimum = -840, maximum = 840)]
    pub july_offset_minutes: i32,
}

/// A year of the user's listening told as a story, from 1 January to 15 November. It comes out on 1 December.
/// `null`: too little was played.
#[utoipa::path(get, path = "/api/wrapped", tag = "scrobbles", operation_id = "wrapped", params(WrappedParams),
    security(("device_key" = ["scrobble"]), ("session" = [])),
    responses((status = 200, body = Option<Wrapped>), (status = 400, body = ErrorBody), (status = 403, body = ErrorBody),
        (status = 422, body = ErrorBody, description = "it isn't out yet")))]
pub async fn wrapped(
    auth: Authed<ScrobbleScope>,
    State(state): State<Arc<ApiState>>,
    Query(p): Query<WrappedParams>,
) -> Result<Json<Option<Wrapped>>, ApiError> {
    if !(1970..=9999).contains(&p.year) {
        return Err(ApiError::Invalid("a year from 1970 on".to_owned()));
    }
    let clock = Clock {
        january_minutes: p.january_offset_minutes.clamp(-840, 840),
        july_minutes: p.july_offset_minutes.clamp(-840, 840),
    };
    let years = state.svc().wrapped();
    let user = auth.principal.user().id;
    let Some(story) = years.story(user, p.year, clock, now()).await.map_err(service_err)? else {
        return Ok(Json(None));
    };
    let names = years.named(&story).await.map_err(service_err)?;
    let urls = Urls::for_principal(&auth.principal);
    Ok(Json(Some(Namer { state: &state, urls: &urls, names: &names }.told(p.year, story))))
}

/// Puts names and pictures to a story. What was hidden meanwhile is left out.
struct Namer<'a> {
    state: &'a ApiState,
    urls: &'a Urls,
    names: &'a Named,
}

impl Namer<'_> {
    fn track(&self, id: i64) -> Option<TrackDto> {
        self.names.tracks.get(&id).map(|t| track_dto(self.state, self.urls, t))
    }

    fn artist(&self, id: Id<Artist>) -> Option<ArtistDto> {
        self.names.artists.get(&id).map(|a| artist_dto(self.state, self.urls, a))
    }

    fn part(&self, p: &Part) -> Option<PartOfDay> {
        let artists: Vec<_> = p.artists.iter().filter_map(|a| self.artist(*a)).collect();
        (!artists.is_empty()).then_some(PartOfDay { plays: p.plays, artists, theirs: p.theirs })
    }

    fn why(&self, why: Why) -> Option<Remarkable> {
        Some(match why {
            Why::OneArtist { artist, plays, of } => Remarkable::OneArtist { artist: self.artist(artist)?, plays, of },
            Why::NewArtists(artists) => Remarkable::NewArtists { artists },
            Why::Old(year) => Remarkable::Old { year },
            Why::Unusual(genres) => Remarkable::Unusual { genres },
        })
    }

    fn told(&self, year: u16, s: Story) -> Wrapped {
        let songs = s.songs.into_iter().filter_map(|(t, plays)| Some(WrappedSong { track: self.track(t)?, plays }));
        let artists = s
            .artists
            .into_iter()
            .filter_map(|(a, plays, months)| Some(WrappedArtist { artist: self.artist(a)?, plays, months }));
        let remarkable = s
            .remarkable
            .into_iter()
            .filter_map(|(date, why)| Some(RemarkableDay { date: date.to_string(), why: self.why(why)? }));
        let came_back = s.came_back.into_iter().filter_map(|(t, plays, silent)| {
            Some(CameBack { track: self.track(t)?, plays, silent_since: silent.to_string() })
        });
        let years = s.years.into_iter().filter_map(|(year, a, plays)| {
            Some(YearOf { year: u16::try_from(year).ok()?, artist: self.artist(a)?, plays })
        });
        Wrapped {
            year,
            until: s.until.to_string(),
            plays: s.plays,
            minutes: s.minutes,
            days: s.days,
            longest: s.longest,
            first: s.first.and_then(|(t, date, time)| Some(FirstSong { track: self.track(t)?, date, time })),
            songs: songs.collect(),
            artists: artists.collect(),
            remarkable: remarkable.collect(),
            personality: s.personality.map(|(name, is, was)| Personality { name: name.to_owned(), is, was }),
            age: s.age,
            night: s.night.as_ref().and_then(|p| self.part(p)),
            morning: s.morning.as_ref().and_then(|p| self.part(p)),
            got_away: s
                .got_away
                .and_then(|(a, plays, last)| Some(GotAway { artist: self.artist(a)?, plays, date: last.to_string() })),
            came_back: came_back.collect(),
            years: years.collect(),
            most_played: s
                .most_played
                .iter()
                .filter_map(|t| self.names.tracks.get(t))
                .map(|t| t.recording_uid)
                .collect(),
        }
    }
}
