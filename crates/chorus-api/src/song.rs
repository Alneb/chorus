//! Rows that name a song, answered as one [`SongIs`]: the one
//! place that turns "linked to this recording", "this guess was kept" and "this is how the last
//! lookup ended" into what every list shows. Listens, likes and playlist entries all go through it.

use std::collections::HashMap;

use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, RecordingUid};
use chorus_domain::link::StreamLookup;
use chorus_domain::time::UnixMs;
use chorus_services::discover::hits::kept_hits;
use chorus_services::model::KeptGuess;
use chorus_wire::library::TrackDto;
use chorus_wire::song::SongIs;

use crate::discover::hit_dto;
use crate::found::uid_map;
use crate::library::track_dto;
use crate::media::Urls;
use crate::service_call::service_err;
use crate::{ApiError, ApiState};

/// What a page of rows needs to answer each: the tracks that play the recordings it names (linked
/// or guessed), and the public ids of those that nothing plays.
pub(crate) struct Songs<'a> {
    state: &'a ApiState,
    tracks: HashMap<Id<Recording>, TrackDto>,
    uids: HashMap<Id<Recording>, RecordingUid>,
    now: UnixMs,
}

/// The track each of `recordings` plays as. One that plays nothing is absent.
pub(crate) async fn tracks_for(
    state: &ApiState,
    urls: &Urls,
    recordings: &[Id<Recording>],
) -> Result<HashMap<Id<Recording>, TrackDto>, ApiError> {
    let rows = state.svc().playlists().playable_tracks(recordings).await.map_err(service_err)?;
    Ok(rows.into_iter().map(|(r, t)| (r, track_dto(state, urls, &t))).collect())
}

/// The same for songs this person loves or lists: one that only another library has a file of plays too. Not for a song
/// chorus matched to a text by itself, as a listen's: that would tell of the other library's album.
pub(crate) async fn kept_tracks_for(
    state: &ApiState,
    urls: &Urls,
    recordings: &[Id<Recording>],
) -> Result<HashMap<Id<Recording>, TrackDto>, ApiError> {
    let rows = state.svc().playlists().kept_tracks(recordings).await.map_err(service_err)?;
    Ok(rows.into_iter().map(|(r, t)| (r, track_dto(state, urls, &t))).collect())
}

impl<'a> Songs<'a> {
    /// Read the tracks of every recording these rows name, in two requests.
    pub(crate) async fn of(
        state: &'a ApiState,
        urls: &Urls,
        recordings: impl IntoIterator<Item = Id<Recording>>,
    ) -> Result<Self, ApiError> {
        let mut named: Vec<Id<Recording>> = recordings.into_iter().collect();
        named.sort_unstable();
        named.dedup();
        let tracks = tracks_for(state, urls, &named).await?;
        Self::with(state, named, tracks).await
    }

    /// [`Self::of`] for rows of `kept` songs ([`kept_tracks_for`]), with the `guessed` ones beside them.
    pub(crate) async fn of_kept(
        state: &'a ApiState,
        urls: &Urls,
        kept: &[Id<Recording>],
        guessed: impl IntoIterator<Item = Id<Recording>>,
    ) -> Result<Self, ApiError> {
        let mut named: Vec<Id<Recording>> = guessed.into_iter().collect();
        let mut tracks = tracks_for(state, urls, &named).await?;
        tracks.extend(kept_tracks_for(state, urls, kept).await?);
        named.extend(kept);
        named.sort_unstable();
        named.dedup();
        Self::with(state, named, tracks).await
    }

    async fn with(
        state: &'a ApiState,
        named: Vec<Id<Recording>>,
        tracks: HashMap<Id<Recording>, TrackDto>,
    ) -> Result<Self, ApiError> {
        let silent: Vec<_> = named.iter().copied().filter(|r| !tracks.contains_key(r)).collect();
        let uids = uid_map(state, &silent).await?;
        Ok(Self { state, tracks, uids, now: UnixMs(crate::now_ms()) })
    }

    /// The track that plays `recording`, if one does.
    pub(crate) fn track(&self, recording: Id<Recording>) -> Option<&TrackDto> {
        self.tracks.get(&recording)
    }

    /// One row's answer. A link wins over a guess; a guess whose song can't play any more is no
    /// answer, and the row is as unknown as it was before the guess.
    pub(crate) fn is(
        &self,
        linked: Option<Id<Recording>>,
        guess: Option<&KeptGuess>,
        lookup: Option<StreamLookup>,
    ) -> SongIs {
        if let Some(t) = linked.and_then(|r| self.tracks.get(&r)) {
            return SongIs::Sure { track: Box::new(t.clone()) };
        }
        // Where only another library has a file, the song is one still to be looked for, and nothing says why.
        if let Some(r) = linked.filter(|_| !self.state.svc().keeps_apart()) {
            // No id: gone meanwhile (a merge redirects, a delete doesn't), nothing to show of it.
            return self.uids.get(&r).map_or(SongIs::Unknown { lookup }, |uid| SongIs::Silent { recording: *uid });
        }
        if let Some(g) = guess
            && let Some(t) = self.tracks.get(&g.recording)
        {
            let others = kept_hits(&g.others).iter().map(|h| hit_dto(h, &self.state.key, self.now)).collect();
            return SongIs::Guess { track: Box::new(t.clone()), others };
        }
        SongIs::Unknown { lookup }
    }
}
