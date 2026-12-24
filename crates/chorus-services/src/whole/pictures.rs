//! The pictures of albums a list names that the library lacks: their record's (the Cover Art
//! Archive's, the catalogue file's), a provider's only as the fallback (COVER-ART.md §Streams).

use chorus_domain::playlist::EntryHints;
use chorus_domain::stream::{RemoteRef, TrackKind};
use chorus_domain::time::UnixMs;
use chorus_metadata::model::RecordRef;
use chorus_metadata::normal::NameKey;
use chorus_providers::stream::Kinds;

use super::{PlayWith, SEARCH_WAIT, Whole};
use crate::discover::cover::Picture;
use crate::discover::hits::{Wished, keep_hits, kept_hits, sign_found};
use crate::discover::identify::Identified;
use crate::metadata::albums::album_key;
use crate::suggestions::SongToTry;

impl Whole<'_> {
    /// Whether `picture` can be shown: a provider's own, or a record's that a picture source has
    /// (fetched now and kept, so the page shows it at once). Only for the background: it may ask
    /// the picture sources.
    pub(crate) async fn pictured(&self, picture: Option<&Picture>) -> bool {
        match (picture, picture.and_then(Picture::record), self.metadata) {
            (Some(Picture::Provider { .. }), _, _) => true,
            (_, Some(record), Some(m)) => matches!(m.outside_picture(&record).await, Ok(Some(_))),
            _ => false,
        }
    }

    /// What makes a song to try play at once: the row that surely is it, kept as text, and its cover. One search
    /// says both; an upload's picture is no cover, so then its album is searched for.
    pub(crate) async fn ready(&self, song: &SongToTry) -> (String, Option<Picture>) {
        let hints = EntryHints {
            title: Some(song.title.clone()),
            artist: Some(song.artist.clone()),
            album: song.album.clone(),
            duration_ms: song.duration_ms,
            ..EntryHints::default()
        };
        let sure = match self.discover.identify(self.store, &hints).await {
            Ok(Identified::Sure(hit)) => Some(hit),
            _ => None,
        };
        let cover = sure.as_ref().filter(|h| matches!(h.target, RemoteRef::Track { kind: TrackKind::Song, .. }));
        let cover = cover.and_then(|h| Some(Picture::provider(h.provider(), h.thumbnail.clone()?)));
        let row = sure.map(|h| keep_hits(&[*h])).unwrap_or_default();
        match cover {
            Some(cover) => (row, Some(cover)),
            None => (row, self.provider_picture(&song.artist, song.album.as_deref().unwrap_or(&song.title)).await),
        }
    }

    /// How a song to try plays: by the row found for it, else it is looked for.
    pub fn play_to_try(&self, song: &SongToTry, now: UnixMs) -> PlayWith {
        let wanted = Wished { title: &song.title, artist: &song.artist };
        let hit = kept_hits(&song.row).first().and_then(|h| sign_found(self.key, h, wanted, now));
        hit.map_or_else(
            || PlayWith::Find(self.to_find(&song.title, &song.artist, song.album.as_deref(), song.duration_ms)),
            PlayWith::Hit,
        )
    }

    /// The picture a provider has for an album a source lists without one: one album search, the
    /// closest match by title and artist, its page's own picture first. Nothing is stored: the
    /// caller keeps what it found (the day's suggestions).
    pub(crate) async fn provider_picture(&self, artist: &str, title: &str) -> Option<Picture> {
        let kinds = Kinds { tracks: false, albums: true, artists: false };
        let answer = self.discover.search(&format!("{artist} {title}"), kinds, 5, SEARCH_WAIT).await.ok()?;
        let hit = answer.hits.into_iter().find(|h| {
            album_key(&h.title) == album_key(title)
                && h.artists.iter().any(|a| NameKey::artist(a) == NameKey::artist(artist))
        })?;
        let RemoteRef::Album(at) = &hit.target else { return None };
        let stated = self.discover.album(at).await.ok().and_then(|a| a.thumbnail);
        stated.or_else(|| hit.thumbnail.clone()).map(|address| Picture::provider(at.provider(), address))
    }
}

/// The picture of an album a source lists: a MusicBrainz release group's (the Cover Art Archive's),
/// a catalogue album's (the file's image tables); a provider is asked only where neither has one
/// ([`Whole::pictured`], [`Whole::provider_picture`]).
pub(super) fn record_picture(reference: &RecordRef) -> Option<Picture> {
    Picture::of_record(reference)
}
