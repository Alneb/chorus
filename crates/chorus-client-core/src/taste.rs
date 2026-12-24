//! What a shuffle made on this device knows of its songs [G-152]: whose they are, and what the person said of them,
//! from the mirror, with what they heard as the server last told it (docs/design/SHUFFLE.md §Without the server).

use std::collections::HashMap;

use chorus_domain::id::{ArtistUid, RecordingUid, ReleaseGroupUid, TrackUid};
use chorus_domain::like::Feeling;
use chorus_domain::queue::{Facts, NoFacts, TrackFacts};
use chorus_domain::shuffle::Taste;
use chorus_domain::time::UnixMs;
use chorus_wire::per_user::TargetRef;
use chorus_wire::plays::SongPlays;
use serde::{Deserialize, Serialize};

use crate::library::{self, Marks};
use crate::mirror::{Mirror, MirrorError};

/// The facts of some songs; one that isn't among them is on its own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Known(HashMap<TrackUid, TrackFacts>);

impl Facts for Known {
    fn facts(&self, track: TrackUid) -> TrackFacts {
        self.0.get(&track).copied().unwrap_or_else(|| NoFacts.facts(track))
    }
}

impl FromIterator<(TrackUid, TrackFacts)> for Known {
    fn from_iter<I: IntoIterator<Item = (TrackUid, TrackFacts)>>(all: I) -> Self {
        Self(all.into_iter().collect())
    }
}

impl Known {
    /// This and `newer`, which counts where both tell of a song.
    #[must_use]
    pub fn and(&self, newer: Self) -> Self {
        let mut both = self.0.clone();
        both.extend(newer.0);
        Self(both)
    }
}

/// What the mirror says of `tracks`.
pub async fn known(mirror: &Mirror, tracks: &[TrackUid]) -> Result<Known, MirrorError> {
    let editions = mirror.editions_of(tracks).await?;
    let history = mirror.play_history().await?;
    let heard: HashMap<RecordingUid, SongPlays> = history.into_iter().map(|h| (h.recording, h)).collect();
    let now = crate::writes::now();
    let (likes, marks) = (library::likes(mirror).await?, library::marks(mirror).await?);
    let facts = tracks.iter().filter_map(|id| {
        let page = editions.get(id)?;
        let t = page.media.iter().flat_map(|m| &m.tracks).find(|t| t.id == *id)?;
        let artist = t.credit.first().map(|c| c.artist);
        let marked = facts_of(&marks, likes.get(&t.recording).copied(), (t.recording, page.edition.group, artist));
        let taste = heard.get(&t.recording).map_or(marked.taste, |h| with_plays(marked.taste, h, now));
        Some((*id, TrackFacts { taste, ..marked }))
    });
    Ok(facts.collect())
}

/// `taste` with what was heard of the song.
fn with_plays(taste: Taste, h: &SongPlays, now: UnixMs) -> Taste {
    let ago = |last: UnixMs| u64::try_from(now.0.saturating_sub(last.0)).unwrap_or(0);
    Taste { heard_ago_ms: h.last_at.map(ago), skips: h.skips, heard: h.plays, fond: h.lately, ..taste }
}

fn facts_of(
    marks: &Marks,
    feeling: Option<Feeling>,
    (song, album, artist): (RecordingUid, ReleaseGroupUid, Option<ArtistUid>),
) -> TrackFacts {
    let (song, group, by) = (TargetRef::Recording(song), TargetRef::ReleaseGroup(album), artist.map(TargetRef::Artist));
    let stars = |target: &TargetRef| marks.ratings.get(target).map(|s| s.get());
    let taste = Taste {
        loved: feeling == Some(Feeling::Love),
        hated: feeling == Some(Feeling::Hate),
        stars: stars(&song),
        album_stars: stars(&group),
        artist_stars: by.as_ref().and_then(stars),
        starred: marks.stars.contains(&group) || by.is_some_and(|by| marks.stars.contains(&by)),
        ..Taste::default()
    };
    let excluded = [Some(song), Some(group), by].into_iter().flatten().any(|t| marks.hidden.contains(&t));
    TrackFacts { artist, album: Some(album), taste, excluded }
}
