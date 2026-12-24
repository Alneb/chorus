//! What a shuffle made on this device knows of its songs [G-152]: whose they are, and what the person said of them,
//! from the mirror. The server knows what was heard, too (docs/design/SHUFFLE.md §Without the server).

use std::collections::HashMap;

use chorus_domain::id::{ArtistUid, RecordingUid, ReleaseGroupUid, TrackUid};
use chorus_domain::like::Feeling;
use chorus_domain::queue::{Facts, NoFacts, TrackFacts};
use chorus_domain::shuffle::Taste;
use chorus_wire::per_user::TargetRef;

use crate::library::{self, Marks};
use crate::mirror::{Mirror, MirrorError};

/// The facts of some songs; one that isn't among them is on its own.
#[derive(Debug, Clone, Default, PartialEq)]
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

/// What the mirror says of `tracks`.
pub async fn known(mirror: &Mirror, tracks: &[TrackUid]) -> Result<Known, MirrorError> {
    let editions = mirror.editions_of(tracks).await?;
    let (likes, marks) = (library::likes(mirror).await?, library::marks(mirror).await?);
    let facts = tracks.iter().filter_map(|id| {
        let page = editions.get(id)?;
        let t = page.media.iter().flat_map(|m| &m.tracks).find(|t| t.id == *id)?;
        let artist = t.credit.first().map(|c| c.artist);
        Some((*id, facts_of(&marks, likes.get(&t.recording).copied(), (t.recording, page.edition.group, artist))))
    });
    Ok(facts.collect())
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
