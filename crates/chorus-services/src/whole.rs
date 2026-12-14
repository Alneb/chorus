//! Albums and artists in full (docs/REFACTOR-discovery-unified.md §7b): every track of an album and
//! every album of an artist, whatever part of them is here. A page opens one by [`AlbumAt`] or
//! [`ArtistAt`]: one of ours, a provider's page, or a source's record.
//!
//! * **The list** comes from the provider for a provider's page, so every row can be played at once;
//!   for an album of ours from the catalogue file, MusicBrainz, then a provider. When nobody knows it,
//!   our own songs are the list and `complete` is false.
//! * **Ours first:** a listed song that is here plays from here. Songs of ours the list lacks stay
//!   in it, at the end.
//! * **A song without a known stream** carries a signed description of itself. [`Whole::find`] looks
//!   for it at the providers when somebody wants to hear it, and only a sure answer is taken without
//!   asking ([`super::discover::identify`]).

mod save;

pub use chorus_store::SaveState;
pub use save::Saved;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use chorus_auth::{ServerKey, open_token, sign_token};
use chorus_domain::catalog::HiddenRows;
use chorus_domain::entity::{Artist, Recording, Release};
use chorus_domain::id::{ArtistUid, Id, Isrc, RecordingId, ReleaseUid, UserId};
use chorus_domain::playlist::EntryHints;
use chorus_domain::release::PartialDate;
use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, RemoteRef};
use chorus_domain::stream_match::{self, SongOrigin};
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::{Query, Record, Related};
use chorus_metadata::model::{Facts, FieldId, RecordKind, RecordRef, ReleaseField, ReleaseGroupField, Source};
use chorus_metadata::normal::{Length, NameKey};
use chorus_metadata::rules::release::align;
use chorus_providers::stream::{Kinds, RemoteAlbum, RemoteArtist, RemoteHit, StreamError};
use chorus_store::{AlbumRow, Editions, ReleaseFacts, Store, TrackRow};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::art::ArtCache;
use crate::discover::Discover;
use crate::discover::cover::Picture;
use crate::discover::hits::{Listing, sign_listed};
use crate::discover::identify::{Identified, Versions};
use crate::error::{Result, ServiceError};
use crate::metadata::albums::album_key;
use crate::metadata::{Metadata, MetadataError};
use crate::services::Services;

const PURPOSE: &str = "wanted-song";
/// How long a page waits for a provider's search when nobody else knows the album.
const SEARCH_WAIT: Duration = Duration::from_secs(3);
/// How long a page of ours waits for a metadata source. The question goes on after that, and its
/// answer is there the next time.
const SOURCE_WAIT: Duration = Duration::from_secs(3);
/// Albums of an artist of ours read to learn who they are in the catalogue.
const ALBUMS_READ: usize = 3;
/// Artists of one name looked at on a provider.
const NAMESAKES: usize = 3;
/// Rows asked of each provider for an artist known by name only.
const NAMED_ROWS: u8 = 20;

/// A text that names no page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not a page: chorus:<uid>, ytmusic:<id>, bandcamp:<url>, catalogue:<id> or musicbrainz:<id>")]
pub struct NotAPage;

/// A page's address, as text `chorus:<uid>`, `ytmusic:<id>`, `catalogue:<id>`, `musicbrainz:<id>`.
macro_rules! page_address {
    ($(#[$m:meta])* $name:ident, $uid:ty, $page:ty, $catalogue:ident, $musicbrainz:ident) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub enum $name {
            Ours($uid),
            Provider($page),
            Record(RecordRef),
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self {
                    Self::Ours(uid) => write!(f, "chorus:{uid}"),
                    Self::Provider(p) => write!(f, "{}:{}", p.provider(), p.key()),
                    Self::Record(r) => write!(f, "{}:{}", r.source.as_str(), r.external_id()),
                }
            }
        }

        impl FromStr for $name {
            type Err = NotAPage;

            fn from_str(s: &str) -> Result<Self, NotAPage> {
                let (place, key) = s.split_once(':').ok_or(NotAPage)?;
                if place == "chorus" {
                    return key.parse().map(Self::Ours).map_err(|_| NotAPage);
                }
                if let Some(provider) = ProviderId::parse(place) {
                    return <$page>::parse(provider, key).map(Self::Provider).map_err(|_| NotAPage);
                }
                let (source, kind) = match Source::parse(place) {
                    Some(s @ Source::Catalogue) => (s, RecordKind::$catalogue),
                    Some(s @ Source::MusicBrainz) => (s, RecordKind::$musicbrainz),
                    _ => return Err(NotAPage),
                };
                RecordRef::new(source, kind, key).map(Self::Record).map_err(|_| NotAPage)
            }
        }
    };
}

page_address!(
    /// Where an album's page is.
    AlbumAt,
    ReleaseUid,
    AlbumRef,
    Album,
    ReleaseGroup
);
page_address!(
    /// Where an artist's page is.
    ArtistAt,
    ArtistUid,
    ArtistRef,
    Artist,
    Artist
);

/// Who a list comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListFrom {
    /// Nobody knew more than what is here.
    Ours,
    Provider(ProviderId),
    Source(Source),
}

/// How a listed song plays.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayWith {
    Ours(Box<TrackRow>),
    /// A search hit's id (`discover/hits.rs`).
    Hit(String),
    /// For [`Whole::find`].
    Find(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FullTrack {
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub title: String,
    pub artists: Vec<String>,
    pub duration_ms: Option<u64>,
    pub play: PlayWith,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FullAlbum {
    pub at: AlbumAt,
    pub title: String,
    /// Each with their page, where one is known.
    pub artists: Vec<(String, Option<ArtistAt>)>,
    pub date: Option<PartialDate>,
    /// "album", "single", "ep"…
    pub kind: Option<String>,
    pub label: Option<String>,
    pub thumbnail: Option<Picture>,
    pub tracks: Vec<FullTrack>,
    pub list: ListFrom,
    /// Whether these are all its songs, as far as the list's source knows.
    pub complete: bool,
    /// The same album here, wherever the page is.
    pub ours: Option<ReleaseUid>,
}

/// An album on an artist's page.
#[derive(Debug, Clone, PartialEq)]
pub struct AlbumCard {
    pub at: AlbumAt,
    pub title: String,
    pub date: Option<PartialDate>,
    pub kind: Option<String>,
    pub tracks: Option<u32>,
    pub ours: Option<ReleaseUid>,
    /// Its songs that are here as files.
    pub held: u32,
    pub thumbnail: Option<Picture>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FullArtist {
    pub at: ArtistAt,
    pub name: String,
    /// The latest first.
    pub albums: Vec<AlbumCard>,
    pub list: ListFrom,
    pub complete: bool,
}

/// An album as its source lists it, before it meets what is here.
struct Listed {
    title: String,
    artists: Vec<(String, Option<ArtistAt>)>,
    date: Option<PartialDate>,
    kind: Option<String>,
    label: Option<String>,
    thumbnail: Option<Picture>,
    tracks: Vec<(Facts, Option<RemoteHit>)>,
    total: Option<u32>,
    from: ListFrom,
}

/// A listed song without a known stream, as its signed id says it.
#[derive(Serialize, Deserialize)]
struct Wanted {
    hints: EntryHints,
    at: Listing,
}

/// A song of an album of ours.
enum Mine {
    Plays(Box<TrackRow>),
    /// Its file is gone and no stream of it is known.
    Gone,
    /// A person hid it: it stays away from its album's page, whoever lists it.
    Hidden,
}

/// An album of ours, with its songs in the order of its facts.
struct Ours {
    id: Id<Release>,
    /// A person hid it, or every song of it: its page isn't named.
    hidden: bool,
    query: Query,
    songs: Vec<Mine>,
}

/// Listed songs that are here already, by their place in the list.
#[derive(Default)]
struct Here {
    rows: HashMap<usize, TrackRow>,
    hidden: HashSet<usize>,
}

/// Full albums and artists, over what this server has and asks.
#[derive(Debug, Clone, Copy)]
pub struct Whole<'a> {
    store: &'a Store,
    discover: &'a Discover,
    /// `None`: no metadata source is on.
    metadata: Option<&'a Metadata>,
    art: &'a ArtCache,
    key: &'a ServerKey,
}

impl<'a> Services<'a> {
    pub const fn whole(
        self,
        discover: &'a Discover,
        metadata: Option<&'a Metadata>,
        art: &'a ArtCache,
        key: &'a ServerKey,
    ) -> Whole<'a> {
        Whole { store: self.store, discover, metadata, art, key }
    }
}

impl Whole<'_> {
    /// The versions of a song the providers have, without those that are its copies already.
    pub async fn versions(&self, recording: Id<Recording>) -> Result<Versions> {
        let facts = self.store.recording_facts(recording).await?.ok_or(ServiceError::NotFound("recording"))?;
        let Some(title) = facts.names.titles.first().filter(|_| !facts.names.artist.is_empty()) else {
            return Ok(Versions::default());
        };
        let wanted = stream_match::Wanted {
            title,
            artist: &facts.names.artist,
            album: facts.names.releases.first().map(String::as_str),
            duration_ms: facts.length.map(|d| d.0),
            origin: SongOrigin::Release,
        };
        let found = self.discover.versions(&wanted).await?;
        let mut hits = Vec::with_capacity(found.hits.len());
        for hit in found.hits {
            let RemoteRef::Track { stream, .. } = &hit.target else { continue };
            if self.store.recording_of_stream(stream).await? != Some(recording) {
                hits.push(hit);
            }
        }
        Ok(Versions { hits, silent: found.silent })
    }

    /// What the search for a saved album's songs has to say to `user`. That it found nothing is old
    /// news once the album is here another way.
    pub async fn saving(&self, album: &FullAlbum, user: UserId) -> Result<Option<SaveState>> {
        let state = self.store.album_save_state(user, &album.at.to_string()).await?;
        Ok(state.filter(|s| *s == SaveState::Looking || album.ours.is_none()))
    }

    /// An album with every track.
    pub async fn album(&self, at: &AlbumAt, now: UnixMs) -> Result<FullAlbum> {
        match at {
            AlbumAt::Ours(uid) => self.album_of_ours(*uid, now).await,
            AlbumAt::Provider(p) => {
                let album = self.discover.album(p).await.map_err(unanswered)?;
                self.joined_by_name(at.clone(), Listed::provider(album), now).await
            }
            AlbumAt::Record(r) => {
                let Some(m) = self.metadata else { return Err(ServiceError::NotFound("album")) };
                let record = m.album_of_record(r).await.map_err(unknown)?.ok_or(ServiceError::NotFound("album"))?;
                self.joined_by_name(at.clone(), Listed::record(record), now).await
            }
        }
    }

    async fn album_of_ours(&self, uid: ReleaseUid, now: UnixMs) -> Result<FullAlbum> {
        let id = self.store.resolve_uid(uid).await?.id().ok_or(ServiceError::NotFound("album"))?;
        let ours = self.store.release_facts(id.raw()).await?.ok_or(ServiceError::NotFound("album"))?;
        let found = match self.metadata {
            Some(m) => {
                let (m, ours) = (m.clone(), ours.clone());
                in_time(async move { m.whole_album(&ours).await }).await?.flatten().map(Listed::record)
            }
            None => None,
        };
        let listed = match found {
            Some(l) => l,
            None => match tokio::time::timeout(SEARCH_WAIT, self.provider_album(&ours.query)).await {
                Ok(Some(l)) => l,
                Ok(None) | Err(_) => Listed::ours(&ours.query.facts),
            },
        };
        let ours = self.ours(id, ours).await?;
        self.joined(AlbumAt::Ours(uid), listed, Some(ours), now).await
    }

    async fn ours(&self, id: Id<Release>, facts: ReleaseFacts) -> Result<Ours> {
        let rows = self.store.album_tracks(id).await?;
        let mut rows: HashMap<RecordingId, TrackRow> = rows.into_iter().map(|t| (t.recording, t)).collect();
        let songs: Vec<RecordingId> = facts.recordings.iter().map(|r| Id::from_raw(*r)).collect();
        let shown = self.store.recordings_shown(&songs, HiddenRows::Exclude).await?;
        let songs = songs.into_iter().map(|r| match rows.remove(&r) {
            Some(row) => Mine::Plays(Box::new(row)),
            None if shown.contains_key(&r) => Mine::Gone,
            None => Mine::Hidden,
        });
        Ok(Ours { id, hidden: false, query: facts.query, songs: songs.collect() })
    }

    /// A page that isn't ours, joined with the album of ours that has its name and at least half its
    /// songs in the list (one artist may have two albums of one name).
    async fn joined_by_name(&self, at: AlbumAt, listed: Listed, now: UnixMs) -> Result<FullAlbum> {
        let mut ours = None;
        if let Some(artist) = listed.artists.first() {
            let title = album_key(&listed.title);
            let named = self.store.releases_of_name(&NameKey::artist(&artist.0)).await?;
            for r in named.into_iter().filter(|r| album_key(&r.title) == title) {
                let Some(facts) = self.store.release_facts(r.id.raw()).await? else { continue };
                if listed.has_half(&facts.query.tracks) {
                    ours = Some(Ours { hidden: r.hidden, ..self.ours(r.id, facts).await? });
                    break;
                }
            }
        }
        self.joined(at, listed, ours, now).await
    }

    /// A provider's album of this title and artist that has our songs.
    async fn provider_album(&self, ours: &Query) -> Option<Listed> {
        let (title, artist) = (ours.facts.title.as_deref()?, ours.facts.artists.first()?);
        let kinds = Kinds { tracks: false, albums: true, artists: false };
        let answer = self.discover.search(&format!("{artist} {title}"), kinds, 5, SEARCH_WAIT).await.ok()?;
        let same = |h: &&RemoteHit| {
            album_key(&h.title) == album_key(title)
                && h.artists.iter().any(|a| NameKey::artist(a) == NameKey::artist(artist))
        };
        let RemoteRef::Album(at) = &answer.hits.iter().find(same)?.target else { return None };
        let listed = Listed::provider(self.discover.album(at).await.ok()?);
        listed.has_half(&ours.tracks).then_some(listed)
    }

    /// The list with what is here in place. `ours` is the album here.
    async fn joined(&self, at: AlbumAt, listed: Listed, ours: Option<Ours>, now: UnixMs) -> Result<FullAlbum> {
        let mut here = self.here(&listed).await?;
        let ours_uid = match &ours {
            Some(o) if !o.hidden => self.store.uid_of(o.id).await?,
            Some(_) | None => None,
        };
        let extra = ours.map(|o| self.settle_ours(o, &listed, &mut here)).unwrap_or_default();
        let known = u32::try_from(listed.tracks.len()).unwrap_or(u32::MAX);
        let complete = listed.from != ListFrom::Ours && known > 0 && listed.total.is_none_or(|t| t <= known);
        let mut tracks = Vec::with_capacity(listed.tracks.len() + extra.len());
        for (i, (song, hit)) in listed.tracks.iter().enumerate().filter(|(i, _)| !here.hidden.contains(i)) {
            let play = match (
                here.rows.remove(&i),
                hit.as_ref().and_then(|h| sign_listed(self.key, h, &listed.place(song), now)),
            ) {
                (Some(row), _) => PlayWith::Ours(Box::new(row)),
                (None, Some(id)) => PlayWith::Hit(id),
                (None, None) => PlayWith::Find(self.wanted(song, &listed)),
            };
            tracks.push(full_track(song, &listed, play));
        }
        tracks.extend(extra);
        Ok(FullAlbum {
            at,
            title: listed.title,
            artists: listed.artists,
            date: listed.date,
            kind: listed.kind,
            label: listed.label,
            thumbnail: listed.thumbnail,
            tracks,
            list: listed.from,
            complete,
            ours: ours_uid,
        })
    }

    /// Put an album's own songs at their place in the list, and take out those a person hid. Returns
    /// the songs the list lacks.
    fn settle_ours(&self, ours: Ours, listed: &Listed, here: &mut Here) -> Vec<FullTrack> {
        let elsewhere: HashSet<RecordingId> = here.rows.values().map(|row| row.recording).collect();
        let facts = ours.query.tracks;
        let mut songs: Vec<Option<Mine>> = ours.songs.into_iter().map(Some).collect();
        for pair in align(&facts, &listed.facts()).pairs {
            match songs.get_mut(pair.ours).and_then(Option::take) {
                Some(Mine::Plays(row)) => drop(here.rows.insert(pair.theirs, *row)),
                Some(Mine::Hidden) => {
                    here.rows.remove(&pair.theirs);
                    here.hidden.insert(pair.theirs);
                }
                Some(Mine::Gone) | None => {}
            }
        }
        let left = facts.iter().zip(songs).filter_map(|(song, mine)| match mine? {
            Mine::Plays(row) if elsewhere.contains(&row.recording) => None,
            Mine::Plays(row) => Some(full_track(song, listed, PlayWith::Ours(row))),
            Mine::Gone => Some(full_track(song, listed, PlayWith::Find(self.wanted(song, listed)))),
            Mine::Hidden => None,
        });
        left.collect()
    }

    /// Listed songs that are here already, by their stream or ISRC.
    async fn here(&self, listed: &Listed) -> Result<Here> {
        let mut found: Vec<(usize, RecordingId)> = Vec::new();
        for (i, (song, hit)) in listed.tracks.iter().enumerate() {
            let stream = hit.as_ref().and_then(|h| match &h.target {
                RemoteRef::Track { stream, .. } => Some(stream),
                RemoteRef::Album(_) | RemoteRef::Artist(_) => None,
            });
            if let Some(stream) = stream {
                found.extend(self.store.recording_of_stream(stream).await?.map(|r| (i, r)));
            }
            for isrc in song.isrcs.iter().filter_map(|s| Isrc::parse(s).ok()) {
                found.extend(self.store.recordings_by_isrc(&isrc).await?.into_iter().map(|r| (i, r)));
            }
        }
        let recordings: Vec<RecordingId> = found.iter().map(|f| f.1).collect();
        let rows = self.store.playable_tracks(&recordings).await?;
        let shown = self.store.recordings_shown(&recordings, HiddenRows::Exclude).await?;
        let mut here = Here::default();
        for (i, recording) in found {
            if !shown.contains_key(&recording) {
                here.hidden.insert(i);
            } else if let Some(row) = rows.get(&recording) {
                here.rows.entry(i).or_insert_with(|| row.clone());
            }
        }
        here.hidden.retain(|i| !here.rows.contains_key(i));
        Ok(here)
    }

    /// The signed description of a song to look for.
    fn wanted(&self, song: &Facts, listed: &Listed) -> String {
        let hints = EntryHints {
            title: song.title.clone(),
            artist: song.artists.first().or_else(|| listed.artists.first().map(|a| &a.0)).cloned(),
            album: Some(listed.title.clone()),
            duration_ms: song.length.map(|l| l.ms),
            isrc: song.isrcs.first().cloned(),
            ..EntryHints::default()
        };
        self.sign_wanted(&Wanted { hints, at: listed.place(song) })
    }

    /// The id to look for a song with ([`Self::find`]) that no page listed.
    pub fn to_find(&self, title: &str, artist: &str, album: Option<&str>, duration_ms: Option<u64>) -> String {
        let hints = EntryHints {
            title: Some(title.to_owned()),
            artist: Some(artist.to_owned()),
            album: album.map(str::to_owned),
            duration_ms,
            ..EntryHints::default()
        };
        let at = Listing { album: hints.album.clone(), ..Listing::default() };
        self.sign_wanted(&Wanted { hints, at })
    }

    fn sign_wanted(&self, wanted: &Wanted) -> String {
        sign_token(self.key, PURPOSE, &serde_json::to_vec(wanted).unwrap_or_default())
    }

    /// Look for a listed song at the providers. It changes nothing: a sure row is given to play, the
    /// others to choose from. Also where it is listed, for [`sign_listed`].
    pub async fn find(&self, id: &str) -> Result<(Identified, Listing)> {
        let wanted: Wanted = open_token(self.key, PURPOSE, id)
            .and_then(|p| serde_json::from_slice(&p).ok())
            .ok_or_else(|| ServiceError::Refused("not a song this server listed".into()))?;
        Ok((self.discover.identify(&wanted.hints).await?, wanted.at))
    }

    /// An artist with every album.
    pub async fn artist(&self, at: &ArtistAt) -> Result<FullArtist> {
        self.artist_with(at, Patience::Page).await
    }

    /// [`Whole::artist`] for background work: waits for the metadata sources however long they
    /// take, and never searches the streaming providers for an artist of ours (the day's albums
    /// to try read 40 artists; with a loaded MusicBrainz each fell back to provider searches, a
    /// burst that stalled the shared extractor on the live server, 2026-12-14).
    pub async fn artist_patiently(&self, at: &ArtistAt) -> Result<FullArtist> {
        self.artist_with(at, Patience::Background).await
    }

    async fn artist_with(&self, at: &ArtistAt, patience: Patience) -> Result<FullArtist> {
        match at {
            ArtistAt::Ours(uid) => self.artist_of_ours(*uid, patience).await,
            ArtistAt::Provider(p) => {
                let a = self.discover.artist(p).await.map_err(unanswered)?;
                let (name, from) = (a.name.clone(), ListFrom::Provider(p.provider()));
                // A provider's page shows its first albums, not all of them.
                self.shelf(at.clone(), name, remote_cards(a), from, None, false).await
            }
            ArtistAt::Record(r) => {
                let Some(m) = self.metadata else { return Err(ServiceError::NotFound("artist")) };
                let albums = m.albums_of_record(r).await.map_err(unknown)?;
                let name = albums.iter().find_map(|a| a.facts.artists.first().cloned());
                let name = match name {
                    Some(n) => Some(n),
                    // The catalogue knows an artist by their albums only.
                    None if r.source == Source::Catalogue => None,
                    None => m.record(r).await.map_err(unknown)?.and_then(|a| a.facts.title),
                };
                let name = name.ok_or(ServiceError::NotFound("artist"))?;
                let cards = albums.into_iter().filter_map(record_card).collect();
                self.shelf(at.clone(), name, cards, ListFrom::Source(r.source), None, true).await
            }
        }
    }

    /// The one page of the artist of this name, whoever named them: ours when the library knows the
    /// name, else everything the providers have to it, each album once (owner, 2026-12-14: an
    /// artist's page is chorus's, never a provider's).
    pub async fn artist_named(&self, name: &str) -> Result<FullArtist> {
        let key = NameKey::artist(name);
        if let Some(uid) = self.store.artist_of_name(&key).await? {
            return self.artist_of_ours(uid, Patience::Page).await;
        }
        let kinds = Kinds { tracks: false, albums: true, artists: true };
        let answer = self.discover.search(name, kinds, NAMED_ROWS, SEARCH_WAIT).await?;
        let mut at = None;
        let mut cards: Vec<AlbumCard> = Vec::new();
        for hit in answer.hits {
            match &hit.target {
                RemoteRef::Artist(page) if NameKey::artist(&hit.title) == key => {
                    at = at.or_else(|| Some(page.clone()));
                    // Bandcamp and SoundCloud have no artist pages to read: their albums come as rows.
                    if let Ok(page) = self.discover.artist(page).await {
                        cards.extend(remote_cards(page));
                    }
                }
                RemoteRef::Album(_) if hit.artists.iter().any(|a| NameKey::artist(a) == key) => {
                    cards.extend(album_card(hit, "album"));
                }
                _ => {}
            }
        }
        let at = at.ok_or(ServiceError::NotFound("artist"))?;
        let mut seen = std::collections::HashSet::new();
        cards.retain(|c| seen.insert(album_key(&c.title)));
        let from = ListFrom::Provider(at.provider());
        self.shelf(ArtistAt::Provider(at), name.to_owned(), cards, from, None, false).await
    }

    async fn artist_of_ours(&self, uid: ArtistUid, patience: Patience) -> Result<FullArtist> {
        let id = self.store.resolve_uid(uid).await?.id().ok_or(ServiceError::NotFound("artist"))?;
        let row = self.store.artist(id).await?.ok_or(ServiceError::NotFound("artist"))?;
        let ours = self.store.albums_by_artist(id, Editions::Front).await?;
        let mut list = (Vec::new(), ListFrom::Ours);
        if let Some(m) = self.metadata {
            let (store, m) = (self.store.clone(), m.clone());
            let albums: Vec<Id<Release>> = ours.iter().take(ALBUMS_READ).map(|a| a.id).collect();
            let asked = async move {
                let Some(record) = record_of_artist(&store, &m, id, &albums).await? else { return Ok(None) };
                Ok::<_, MetadataError>(Some((m.albums_of_record(&record).await?, record.source)))
            };
            let answer = match patience {
                Patience::Page => in_time(asked).await?.flatten(),
                Patience::Background => quietly(asked.await)?.flatten(),
            };
            if let Some((albums, source)) = answer {
                list = (albums.into_iter().filter_map(record_card).collect(), ListFrom::Source(source));
            }
        }
        let complete = list.1 != ListFrom::Ours;
        // Nobody who lists everything knows them (yet): a provider's page has at least the main albums.
        let searches = patience == Patience::Page;
        if !complete && searches && let Some((from, cards)) = self.provider_artist(&row.name, &ours).await {
            list = (cards, ListFrom::Provider(from));
        }
        self.shelf(ArtistAt::Ours(uid), row.name, list.0, list.1, Some(ours), complete).await
    }

    /// The albums on a provider's page of the artist of this name. Names are shared, so the page must
    /// have an album of ours too.
    async fn provider_artist(&self, name: &str, ours: &[AlbumRow]) -> Option<(ProviderId, Vec<AlbumCard>)> {
        let kinds = Kinds { tracks: false, albums: false, artists: true };
        let answer = self.discover.search(name, kinds, 5, SEARCH_WAIT).await.ok()?;
        let titles: Vec<_> = ours.iter().map(|a| album_key(&a.name)).collect();
        for hit in answer.hits.iter().filter(|h| NameKey::artist(&h.title) == NameKey::artist(name)).take(NAMESAKES) {
            let RemoteRef::Artist(at) = &hit.target else { continue };
            let Ok(page) = self.discover.artist(at).await else { continue };
            let cards = remote_cards(page);
            if cards.iter().any(|c| titles.contains(&album_key(&c.title))) {
                return Some((at.provider(), cards));
            }
        }
        None
    }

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

    /// The listed albums with ours in place: the same title, and no years that disagree. Albums of ours
    /// the list lacks are added.
    async fn shelf(
        &self,
        at: ArtistAt,
        name: String,
        mut albums: Vec<AlbumCard>,
        list: ListFrom,
        ours: Option<Vec<AlbumRow>>,
        complete: bool,
    ) -> Result<FullArtist> {
        let ours = ours.unwrap_or_default();
        let files = self.store.files_held(&ours.iter().map(|r| r.id).collect::<Vec<_>>()).await?;
        for row in ours {
            let held = files.get(&row.id).copied().unwrap_or(0);
            let year = |c: &AlbumCard| c.date.map(PartialDate::year);
            let near = |c: &AlbumCard| year(c).zip(row.year).is_none_or(|(a, b)| (a - b).abs() <= 1);
            let same = |c: &&mut AlbumCard| c.ours.is_none() && album_key(&c.title) == album_key(&row.name) && near(c);
            if let Some(card) = albums.iter_mut().find(same) {
                (card.ours, card.held) = (Some(row.uid), held);
                continue;
            }
            albums.push(AlbumCard {
                at: AlbumAt::Ours(row.uid),
                title: row.name,
                date: row.year.and_then(PartialDate::year_only),
                kind: None,
                tracks: Some(row.song_count),
                ours: Some(row.uid),
                held,
                thumbnail: None,
            });
        }
        albums.sort_by(|a, b| {
            let dated = |c: &AlbumCard| c.date.map(|d| d.to_string());
            dated(b).cmp(&dated(a)).then_with(|| a.title.cmp(&b.title))
        });
        Ok(FullArtist { at, name, albums, list, complete })
    }
}

/// A row of an album's page.
fn full_track(song: &Facts, listed: &Listed, play: PlayWith) -> FullTrack {
    let main = || listed.artists.first().map(|a| a.0.clone()).into_iter().collect();
    FullTrack {
        disc: song.disc,
        number: song.track_position,
        title: song.title.clone().unwrap_or_default(),
        artists: if song.artists.is_empty() { main() } else { song.artists.clone() },
        duration_ms: song.length.map(|l| l.ms),
        play,
    }
}

impl Listed {
    fn place(&self, song: &Facts) -> Listing {
        Listing { album: Some(self.title.clone()), disc: song.disc, number: song.track_position }
    }

    fn facts(&self) -> Vec<Facts> {
        self.tracks.iter().map(|t| t.0.clone()).collect()
    }

    /// Whether at least half of these songs are in the list.
    fn has_half(&self, songs: &[Facts]) -> bool {
        align(songs, &self.facts()).agreeing() * 2 >= songs.len()
    }

    fn provider(a: RemoteAlbum) -> Self {
        let tracks = a.tracks.into_iter().enumerate().map(|(i, h)| {
            let facts = Facts {
                title: Some(h.title.clone()),
                artists: h.artists.clone(),
                length: h.duration_ms.map(Length::millis),
                track_position: u32::try_from(i + 1).ok(),
                ..Facts::default()
            };
            (facts, Some(h))
        });
        let from = a.target.provider();
        Self {
            title: a.title,
            artists: a.artists.into_iter().map(|n| (n, None)).collect(),
            date: a.year.and_then(PartialDate::year_only),
            kind: a.album_type.map(|t| t.to_lowercase()),
            label: None,
            thumbnail: a.thumbnail.map(|address| Picture::provider(from, address)),
            tracks: tracks.collect(),
            total: None,
            from: ListFrom::Provider(a.target.provider()),
        }
    }

    fn record(r: Record) -> Self {
        let value = |f| r.values(f).next().map(str::to_owned);
        let page = |name: &String| {
            let mut credited = r.related(Related::CreditedArtist);
            let artist = credited.find(|a| a.credited_as.as_ref().unwrap_or(&a.name) == name)?;
            Some(ArtistAt::Record(artist.reference.clone()))
        };
        Self {
            artists: r.facts.artists.iter().map(|n| (n.clone(), page(n))).collect(),
            date: r.facts.date,
            kind: value(FieldId::ReleaseGroup(ReleaseGroupField::PrimaryType)),
            label: value(FieldId::Release(ReleaseField::Label)),
            thumbnail: record_picture(&r.reference),
            total: r.facts.track_count,
            from: ListFrom::Source(r.reference.source),
            title: r.facts.title.unwrap_or_default(),
            tracks: r.tracks.into_iter().map(|t| (t, None)).collect(),
        }
    }

    /// An album nobody else knows: its songs are all ours.
    fn ours(facts: &Facts) -> Self {
        Self {
            title: facts.title.clone().unwrap_or_default(),
            artists: facts.artists.iter().map(|n| (n.clone(), None)).collect(),
            date: facts.date,
            kind: None,
            label: None,
            thumbnail: None,
            tracks: Vec::new(),
            total: None,
            from: ListFrom::Ours,
        }
    }
}

/// The artist in the catalogue, known by their albums here; else in MusicBrainz, by id.
async fn record_of_artist(
    store: &Store,
    m: &Metadata,
    artist: Id<Artist>,
    albums: &[Id<Release>],
) -> Result<Option<RecordRef>, MetadataError> {
    for album in albums {
        let Some(facts) = store.release_facts(album.raw()).await? else { continue };
        if let Some(found) = m.catalogue_artist(&facts.query).await? {
            return Ok(Some(found));
        }
    }
    let mbid = store.artist_mbid(artist).await?;
    Ok(mbid.and_then(|id| RecordRef::new(Source::MusicBrainz, RecordKind::Artist, id.to_string()).ok()))
}

fn record_card(r: Record) -> Option<AlbumCard> {
    // A release can't be opened by its own page: only an album can.
    let opens = [RecordKind::Album, RecordKind::ReleaseGroup].contains(&r.reference.kind);
    let kind = r.values(FieldId::ReleaseGroup(ReleaseGroupField::PrimaryType)).next().map(str::to_owned);
    opens.then(|| AlbumCard {
        kind,
        title: r.facts.title.unwrap_or_default(),
        date: r.facts.date,
        tracks: r.facts.track_count,
        thumbnail: record_picture(&r.reference),
        at: AlbumAt::Record(r.reference),
        ours: None,
        held: 0,
    })
}

/// The picture of an album a source lists: a MusicBrainz release group's (the Cover Art Archive's),
/// a catalogue album's (the file's image tables); a provider is asked only where neither has one
/// ([`Whole::pictured`], [`Whole::provider_picture`]).
fn record_picture(reference: &RecordRef) -> Option<Picture> {
    Picture::of_record(reference)
}

fn remote_cards(a: RemoteArtist) -> Vec<AlbumCard> {
    let albums = a.albums.into_iter().filter_map(|h| album_card(h, "album"));
    albums.chain(a.singles.into_iter().filter_map(|h| album_card(h, "single"))).collect()
}

fn album_card(h: RemoteHit, kind: &str) -> Option<AlbumCard> {
    let RemoteRef::Album(at) = h.target else { return None };
    let from = at.provider();
    Some(AlbumCard {
        at: AlbumAt::Provider(at),
        title: h.title,
        date: h.year.and_then(PartialDate::year_only),
        kind: Some(h.album_type.map_or_else(|| kind.to_owned(), |t| t.to_lowercase())),
        tracks: None,
        ours: None,
        held: 0,
        thumbnail: h.thumbnail.map(|address| Picture::provider(from, address)),
    })
}

/// Who waits for an artist's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Patience {
    /// A person: the sources get [`SOURCE_WAIT`], then the providers are asked.
    Page,
    /// A background job: the sources get all the time they need; no provider is asked.
    Background,
}

/// A source's answer, when it comes soon enough.
async fn in_time<T: Send + 'static>(
    asked: impl Future<Output = Result<T, MetadataError>> + Send + 'static,
) -> Result<Option<T>> {
    match tokio::time::timeout(SOURCE_WAIT, tokio::spawn(asked)).await {
        Ok(Ok(answer)) => quietly(answer),
        Ok(Err(e)) => {
            warn!(error = %e, "asking for a full list broke off");
            Ok(None)
        }
        Err(_) => {
            info!("a source is still looking for a full list: shown without it");
            Ok(None)
        }
    }
}

/// A source that doesn't answer leaves the page with what is here; only our own store's errors stop it.
fn quietly<T>(answer: Result<T, MetadataError>) -> Result<Option<T>> {
    match answer {
        Ok(found) => Ok(Some(found)),
        Err(MetadataError::Store(e)) => Err(e.into()),
        Err(e) => {
            warn!(error = %e, "a full list is missing: its source didn't answer");
            Ok(None)
        }
    }
}

fn unknown(e: MetadataError) -> ServiceError {
    match e {
        MetadataError::Store(e) => e.into(),
        MetadataError::NotFound(what) => ServiceError::NotFound(what),
        e => ServiceError::Conflict(e.to_string()),
    }
}

fn unanswered(e: StreamError) -> ServiceError {
    match e {
        StreamError::NotFound => ServiceError::NotFound("page"),
        e => ServiceError::Conflict(e.to_string()),
    }
}
