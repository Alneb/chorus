//! The pictures of albums a list names that the library lacks: their record's (the Cover Art
//! Archive's, the catalogue file's), a provider's only as the fallback (COVER-ART.md §Streams).

use std::collections::HashMap;

use chorus_domain::entity::Artist;
use chorus_domain::id::Mbid;
use chorus_domain::playlist::EntryHints;
use chorus_domain::stream::{AlbumRef, RemoteRef, TrackKind};
use chorus_domain::time::UnixMs;
use chorus_metadata::model::{RecordKind, RecordRef, Source};
use chorus_metadata::normal::NameKey;
use chorus_providers::http::ProviderError;
use chorus_providers::shops::{Row, Wanted};
use chorus_providers::stream::{Kinds, RemoteHit};
use tracing::debug;

use super::{AlbumAt, PlayWith, SEARCH_WAIT, Whole};
use crate::discover::cover::Picture;
use crate::discover::hits::{Wished, keep_hits, kept_hits, sign_found};
use crate::discover::identify::Identified;
use crate::error::Result;
use crate::metadata::albums::album_key;
use crate::recommend::SuggestedArtist;
use crate::reviews::Found;
use crate::suggestions::{AlbumToTry, SongToTry};

impl Whole<'_> {
    /// Whether `picture` can be shown: a provider's own, or a record's that a picture source has
    /// (fetched now and kept, so the page shows it at once). Only for the background: it may ask
    /// the picture sources. `new`: it came out these days or is still to come, so "none" is believed briefly.
    pub(crate) async fn sight(&self, picture: Option<&Picture>, new: bool) -> Sight {
        let (record, m) = match (picture, picture.and_then(Picture::record), self.metadata) {
            (Some(Picture::Provider { .. } | Picture::Shop { .. }), _, _) => return Sight::There,
            (_, Some(record), Some(m)) => (record, m),
            _ => return Sight::Nowhere,
        };
        match if new { m.picture_of_new(&record).await } else { m.outside_picture(&record).await } {
            Ok(Some(_)) => Sight::There,
            Ok(None) => Sight::Nowhere,
            Err(e) => {
                debug!(error = %e, "whether there is a picture can't be said now");
                Sight::Unknown
            }
        }
    }

    /// Fetch the pictures of the artists a person is suggested, so the page shows them at once: those of the
    /// library have their own.
    pub async fn picture_artists(&self, artists: &[SuggestedArtist]) {
        for a in artists.iter().filter(|a| a.artist.known.is_none()) {
            let record = RecordRef::new(Source::MusicBrainz, RecordKind::Artist, a.artist.mbid.to_string());
            let picture = record.ok().as_ref().and_then(Picture::of_record);
            self.sight(picture.as_ref(), false).await;
        }
    }

    /// What makes a song to try play at once: the row that surely is it, kept as text, and its cover. One search
    /// says both. The picture its proposal names goes first: it needs no streaming service. An upload's picture is no
    /// cover, so without another its album is searched for.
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
        let named = self.sight(song.thumbnail.as_ref(), false).await;
        let of_row = sure.as_ref().filter(|h| matches!(h.target, RemoteRef::Track { kind: TrackKind::Song, .. }));
        let of_row = of_row.and_then(|h| Some(Picture::provider(h.provider(), h.thumbnail.clone()?)));
        let row = sure.map(|h| keep_hits(&[*h])).unwrap_or_default();
        let cover = match (named, of_row) {
            (Sight::There, _) | (Sight::Unknown, None) => song.thumbnail.clone(),
            (_, Some(of_row)) => Some(of_row),
            (Sight::Nowhere, None) => match self.catalogue_picture(song).await {
                Some(found) => Some(found),
                None => match &song.album {
                    Some(album) => self.album_picture(&song.artist, album).await,
                    None => match self.shop_picture(&song.artist, &song.title, Wanted::Song).await {
                        Some(found) => Some(found),
                        None => self.provider_picture(&song.artist, &song.title).await,
                    },
                },
            },
        };
        (row, cover)
    }

    /// The cover of a song's album from the catalogue file: no streaming service is asked for it.
    async fn catalogue_picture(&self, song: &SongToTry) -> Option<Picture> {
        let m = self.metadata?;
        let album = m.catalogue_album_with(&song.artist, &song.title, song.album.as_deref()).await.ok()??;
        let picture = Picture::of_record(&album)?;
        (self.sight(Some(&picture), false).await == Sight::There).then_some(picture)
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

    /// The picture of an album a source lists without one: a shop's, else a streaming service's.
    pub(crate) async fn album_picture(&self, artist: &str, title: &str) -> Option<Picture> {
        match self.shop_picture(artist, title, Wanted::Album).await {
            Some(found) => Some(found),
            None => self.provider_picture(artist, title).await,
        }
    }

    /// The cover a music shop has of a song or an album of exactly this artist and title.
    async fn shop_picture(&self, artist: &str, title: &str, wanted: Wanted) -> Option<Picture> {
        let shops = self.discover.shops()?;
        if !self.store.server_settings().await.ok()?.cover_lookup {
            return None;
        }
        let (by, called) = (NameKey::artist(artist), album_key(title));
        let ours = |rows: Vec<Row>| {
            let row = rows.into_iter().find(|r| album_key(&r.title) == called && NameKey::artist(&r.artist) == by)?;
            Some(Picture::Shop { address: row.cover.address().to_owned() })
        };
        let said = |e: &ProviderError| debug!(error = %e.message, "a shop doesn't say a cover now");
        let deezer = shops.deezer(artist, title, wanted).await.inspect_err(said).ok().and_then(ours);
        if deezer.is_some() {
            return deezer;
        }
        shops.apple(artist, title, wanted).await.inspect_err(said).ok().and_then(ours)
    }

    /// The picture a provider has for an album a source lists without one: one album search, the
    /// closest match by title and artist, its page's own picture first. Nothing is stored: the
    /// caller keeps what it found (the day's suggestions).
    pub(crate) async fn provider_picture(&self, artist: &str, title: &str) -> Option<Picture> {
        self.provider_album_named(artist, title).await?.1
    }

    /// A provider's album of this title by the artist, with its picture ([`Self::provider_picture`]).
    pub(crate) async fn provider_album_named(
        &self,
        artist: &str,
        title: &str,
    ) -> Option<((AlbumRef, RemoteHit), Option<Picture>)> {
        let kinds = Kinds { tracks: false, albums: true, artists: false };
        let answer = self.discover.search(&format!("{artist} {title}"), kinds, 5, SEARCH_WAIT).await.ok()?;
        let hit = answer.hits.into_iter().find(|h| {
            album_key(&h.title) == album_key(title)
                && h.artists.iter().any(|a| NameKey::artist(a) == NameKey::artist(artist))
        })?;
        let RemoteRef::Album(at) = hit.target.clone() else { return None };
        let stated = self.discover.album(&at).await.ok().and_then(|a| a.thumbnail);
        let address = stated.or_else(|| hit.thumbnail.clone());
        let picture = address.map(|address| Picture::provider(at.provider(), address));
        Some(((at, hit), picture))
    }

    /// The album of these names: MusicBrainz's, else a streaming service's; only one whose artist and title are the
    /// same. An error: MusicBrainz couldn't be asked.
    pub(crate) async fn album_named(&self, artist: &str, title: &str) -> Result<Option<Found>> {
        let of_record = match self.metadata {
            Some(m) => m.album_named(artist, title).await.map_err(super::unknown)?,
            None => None,
        };
        if let Some(n) = of_record {
            let picture = Picture::of_record(&n.album);
            let thumbnail = match self.sight(picture.as_ref(), true).await {
                Sight::Nowhere => self.provider_picture(&n.artist, &n.title).await,
                Sight::There | Sight::Unknown => picture,
            };
            let at = AlbumAt::Record(n.album).to_string();
            let album = AlbumToTry { at, title: n.title, artist: n.artist, date: n.date, tracks: None, thumbnail };
            return Ok(Some(Found { album, artist: n.by.as_ref().and_then(mbid_of), genres: Vec::new() }));
        }
        let Some((hit, thumbnail)) = self.provider_album_named(artist, title).await else { return Ok(None) };
        let (at, by) = (AlbumAt::Provider(hit.0).to_string(), hit.1.artists.join(", "));
        let date = hit.1.year.map(|y| y.to_string());
        let album = AlbumToTry { at, title: hit.1.title, artist: by, date, tracks: None, thumbnail };
        Ok(Some(Found { album, artist: None, genres: Vec::new() }))
    }

    /// What these artists play, by MusicBrainz id; nothing when nobody can be asked.
    pub(crate) async fn genres_of_artists(&self, ids: &[String]) -> Result<HashMap<String, Vec<String>>> {
        match self.metadata {
            Some(m) if !ids.is_empty() => Ok(m.genres_of_artists(ids).await.map_err(super::unknown)?),
            _ => Ok(HashMap::new()),
        }
    }
}

fn mbid_of(artist: &RecordRef) -> Option<Mbid<Artist>> {
    Mbid::parse(artist.external_id()).ok()
}

/// What is known of a picture before a page shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sight {
    /// It can be shown.
    There,
    /// Who may have it doesn't answer now: whoever shows the page asks again.
    Unknown,
    /// Nobody has it.
    Nowhere,
}

/// The picture of an album a source lists: a MusicBrainz release group's (the Cover Art Archive's),
/// a catalogue album's (the file's image tables); a provider is asked only where neither has one
/// ([`Whole::sight`], [`Whole::provider_picture`]).
pub(super) fn record_picture(reference: &RecordRef) -> Option<Picture> {
    Picture::of_record(reference)
}
