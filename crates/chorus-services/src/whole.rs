//! Albums and artists in full: every track of an album and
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

mod about;
mod ahead;
mod artist;
mod best;
mod bought;
mod by_list;
mod pictures;
pub(crate) use pictures::Sight;
use pictures::record_picture;
mod save;

pub use best::BestKnown;
pub use chorus_store::{Own, SaveState};
pub use save::{Saved, Wish};

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use chorus_auth::{ServerKey, open_token, sign_token};
use chorus_domain::catalog::HiddenRows;
use chorus_domain::entity::{Artist, Recording, Release};
use chorus_domain::id::{ArtistUid, Id, Isrc, Mbid, RecordingId, ReleaseUid, UserId};
use chorus_domain::playlist::EntryHints;
use chorus_domain::release::PartialDate;
use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, RemoteRef, TrackKind};
use chorus_domain::stream_match::{self, SongOrigin};
use chorus_domain::time::UnixMs;
use chorus_domain::title::Title;
use chorus_metadata::lookup::{Query, Record, Related};
use chorus_metadata::model::{Facts, FieldId, RecordKind, RecordRef, ReleaseField, ReleaseGroupField, Source};
use chorus_metadata::normal::{Length, NameKey};
use chorus_metadata::rules::release::align;
use chorus_providers::stream::{Kinds, RemoteAlbum, RemoteHit, StreamError};
use chorus_store::{AlbumList, KnownArtist, ListedSong, MixedAlbum, ReleaseFacts, RowSource, Store, TrackRow};
use serde::{Deserialize, Serialize};
use tokio::task::JoinHandle;
use tracing::{info, warn};

use crate::art::ArtCache;
use crate::budget;
use crate::discover::Discover;
use crate::discover::cover::Picture;
use crate::discover::hits::{Listing, sign_listed};
use crate::discover::identify::{Identified, Versions};
use crate::discover::on_album::OnAlbum;
use crate::discover::search::{ProviderOutcome, SearchStatus};
use crate::error::{Result, ServiceError};
use crate::metadata::albums::album_key;
use crate::metadata::words::album_page_says;
use crate::metadata::{Metadata, MetadataError};
use crate::services::Services;

const PURPOSE: &str = "wanted-song";
/// How long a search for an album's page may take when no page waits for it.
const PATIENT: Duration = Duration::from_secs(12);
/// Between two albums asked for in the background, and before one a service didn't know is asked for again.
const BETWEEN_LISTS: Duration = Duration::from_secs(5);
const ASKED_AGAIN_MS: i64 = 60 * 24 * 3600 * 1000;
/// How long a page waits for a provider's search when nobody else knows the album.
const SEARCH_WAIT: Duration = Duration::from_secs(3);

/// How long a page waits for every provider when the main one has answered.
const SOON: Duration = Duration::from_millis(1200);
/// How many mixed albums are asked about in one pass: other programs ask from the same address.
const PART_AT_ONCE: usize = 5;
/// How long a page of ours waits for a metadata source. The question goes on after that, and its
/// answer is there the next time.
const SOURCE_WAIT: Duration = Duration::from_secs(3);
/// How much longer a page that has its list waits for what came out since: MusicBrainz is slow or down often
/// enough that every artist's page took three seconds (owner, 2026-12-24). Later the answer is there.
const NEWER_WAIT: Duration = Duration::from_millis(300);
/// Albums of an artist of ours read to learn who they are in the catalogue.
const ALBUMS_READ: usize = 3;
/// Artists of one name looked at on a provider.
const NAMESAKES: usize = 3;
/// Artists of ours named as near to one the library doesn't have.
const NEAR: u32 = 12;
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
    /// Marked as explicit by its service, or by its file here [G-307].
    pub explicit: bool,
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
    /// The library's artists near one it doesn't have, the nearest first.
    pub near: Vec<(Mbid<Artist>, KnownArtist)>,
    /// The latest first.
    pub albums: Vec<AlbumCard>,
    pub list: ListFrom,
    pub complete: bool,
    /// Why there may be more albums: a provider gave no answer.
    pub why: Option<String>,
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
    /// The album's id at the provider it comes from.
    page: Option<String>,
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
        for version in found.hits {
            let RemoteRef::Track { stream, .. } = &version.hit.target else { continue };
            if self.store.recording_of_stream(stream).await? != Some(recording) {
                hits.push(version);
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
            AlbumAt::Ours(uid) => {
                let album = self.album_of_ours(*uid, now).await?;
                if self.gather(&album).await? { self.album_of_ours(*uid, now).await } else { Ok(album) }
            }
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
        // `Some(None)`: the sources were asked and don't know it.
        let found = match self.metadata {
            Some(m) => {
                let (m, ours) = (m.clone(), ours.clone());
                in_time(async move { m.list_of(&ours).await }).await?.map(|r| r.map(Listed::record))
            }
            None => Some(None),
        };
        let listed = match found {
            Some(Some(l)) => l,
            Some(None) => self.kept_or_asked(id, &ours.query, now).await?,
            // Still looking: a provider isn't asked for what a source may know in a moment.
            None => Listed::ours(&ours.query.facts),
        };
        let numbered = ours.query.tracks.iter().all(|t| t.track_position.is_some());
        let ours = if numbered || listed.from == ListFrom::Ours {
            ours
        } else {
            let done = crate::services::write(self.store, async |tx| tx.number_from_list(id).await).await?;
            if done.numbered + done.moved > 0 {
                self.store.release_facts(id.raw()).await?.unwrap_or(ours)
            } else {
                ours
            }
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
                    if let AlbumAt::Provider(page) = &at {
                        album_page_says(self.store, self.discover, r.id, page).await;
                    }
                    ours = Some(Ours { hidden: r.hidden, ..self.ours(r.id, facts).await? });
                    break;
                }
            }
        }
        self.joined(at, listed, ours, now).await
    }

    /// The list a provider gave once, else the one it gives now; a provider is asked once, and again
    /// weeks later when it knew nothing.
    async fn kept_or_asked(&self, id: Id<Release>, ours: &Query, now: UnixMs) -> Result<Listed> {
        let kept = self.store.album_list(id, now).await?;
        if let Some(listed) = kept.as_ref().and_then(|k| Listed::kept(k, &ours.facts)) {
            return Ok(listed);
        }
        if self.discover.nobody_lists(id) {
            return Ok(Listed::ours(&ours.facts));
        }
        // Asked once a day at most, and by one page at a time.
        self.discover.note_nobody_lists(id);
        let (store, discover, query) = (self.store.clone(), self.discover.clone(), ours.clone());
        let ask = async move { ask_provider(&store, &discover, id, &query).await };
        // The search and the album take a service longer than a page waits. The answer is kept when it comes, and the
        // page has it the next time.
        let asked = tokio::spawn(budget::asked_by(budget::who(), ask));
        match tokio::time::timeout(SEARCH_WAIT, asked).await {
            Ok(Ok(Ok(Some(listed)))) => Ok(listed),
            Ok(Ok(Err(e))) => Err(e),
            Ok(Ok(Ok(None)) | Err(_)) | Err(_) => Ok(Listed::ours(&ours.facts)),
        }
    }

    /// Ask YouTube Music for the lists of streamed albums nobody has given one of, up to `limit`: such an album shows
    /// one song, the one that played. How many were found.
    pub async fn list_streamed(&self, limit: u32, now: UnixMs) -> Result<u32> {
        let before = UnixMs(now.0.saturating_sub(ASKED_AGAIN_MS));
        let mut found = 0;
        for id in self.store.releases_to_list(ProviderId::YtMusic.as_str(), before, limit).await? {
            if !ahead::may_ask() {
                break;
            }
            let Some(ours) = self.store.release_facts(id.raw()).await? else { continue };
            if ask_provider(self.store, self.discover, id, &ours.query).await?.is_some() {
                found += 1;
                crate::services::write(self.store, async |tx| tx.number_from_list(id).await).await?;
            }
            tokio::time::sleep(BETWEEN_LISTS).await;
        }
        Ok(found)
    }

    /// Part the albums of ours that streams of another album of the same name stand on ([`MixedAlbum`]). One
    /// listing for each at a time; without an answer nothing is changed or remembered.
    pub async fn part_mixed(&self) -> Result<u32> {
        let mut left = 0;
        for mixed in self.store.mixed_albums().await?.into_iter().take(PART_AT_ONCE) {
            let Some(found) = self.unasked(&mixed).await? else { continue };
            let done = match found {
                Some(at) => {
                    let Ok(album) = self.discover.album(&at).await else { continue };
                    let songs: Vec<&str> = album.tracks.iter().map(|t| t.title.as_str()).collect();
                    let name = AlbumAt::Provider(at).to_string();
                    crate::services::write(self.store, async |tx| {
                        tx.part_album(mixed.release, Some((&name, &songs))).await
                    })
                    .await?
                }
                None => crate::services::write(self.store, async |tx| tx.part_album(mixed.release, None).await).await?,
            };
            left += done;
        }
        Ok(left)
    }

    /// The next album of that name to ask for, one of another year first. `None`: the provider didn't
    /// answer; `Some(None)`: there is none left.
    async fn unasked(&self, mixed: &MixedAlbum) -> Result<Option<Option<AlbumRef>>> {
        let kinds = Kinds { tracks: false, albums: true, artists: false };
        let words = format!("{} {}", mixed.artist, mixed.title);
        let answer = self.discover.search(&words, kinds, 5, SEARCH_WAIT).await?;
        let answered =
            |p: &ProviderOutcome| p.provider.as_str() == mixed.provider && matches!(p.status, SearchStatus::Ok { .. });
        if !answer.providers.iter().any(answered) {
            return Ok(None);
        }
        let artist = NameKey::artist(&mixed.artist);
        let mut named: Vec<(bool, AlbumRef)> = Vec::new();
        for h in answer.hits {
            let same = album_key(&h.title) == album_key(&mixed.title)
                && h.artists.iter().any(|a| NameKey::artist(a) == artist);
            if let RemoteRef::Album(at) = h.target
                && same
                && at.provider().as_str() == mixed.provider
                && !mixed.asked.contains(&AlbumAt::Provider(at.clone()).to_string())
            {
                named.push((h.year == mixed.year, at));
            }
        }
        named.sort_by_key(|n| n.0);
        Ok(Some(named.into_iter().next().map(|n| n.1)))
    }

    /// The list with what is here in place. `ours` is the album here.
    async fn joined(&self, at: AlbumAt, listed: Listed, ours: Option<Ours>, now: UnixMs) -> Result<FullAlbum> {
        let mut here = self.here(&listed, Vec::new()).await?;
        let ours_uid = match &ours {
            Some(o) if !o.hidden => self.store.uid_of(o.id).await?,
            Some(_) | None => None,
        };
        let extra = ours.map(|o| self.settle_ours(o, &listed, &mut here)).unwrap_or_default();
        let known = u32::try_from(listed.tracks.len()).unwrap_or(u32::MAX);
        let complete = listed.from != ListFrom::Ours && known > 0 && listed.total.is_none_or(|t| t <= known);
        let mut tracks: Vec<FullTrack> = self.playing(&listed, here, now).into_iter().map(|(_, t)| t).collect();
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

    /// The listed songs nobody hid, each with how it plays and its place in the list.
    fn playing(&self, listed: &Listed, mut here: Here, now: UnixMs) -> Vec<(usize, FullTrack)> {
        let mut tracks = Vec::with_capacity(listed.tracks.len());
        for (i, (song, hit)) in listed.tracks.iter().enumerate().filter(|(i, _)| !here.hidden.contains(i)) {
            let play = match (
                here.rows.remove(&i),
                hit.as_ref().and_then(|h| sign_listed(self.key, h, &listed.place(song), now)),
            ) {
                (Some(row), _) => PlayWith::Ours(Box::new(row)),
                (None, Some(id)) => PlayWith::Hit(id),
                (None, None) => PlayWith::Find(self.wanted(song, listed)),
            };
            // The list tells of its own stream; a file here tells for itself.
            let file = matches!(&play, PlayWith::Ours(row) if !matches!(row.source, RowSource::Stream(_)));
            let marked = !file && hit.as_ref().is_some_and(|h| h.explicit);
            tracks.push((i, full_track(song, listed, marked, play)));
        }
        tracks
    }

    /// Put an album's own songs at their place in the list, and take out those a person hid. Returns
    /// the songs the list lacks.
    fn settle_ours(&self, ours: Ours, listed: &Listed, here: &mut Here) -> Vec<FullTrack> {
        let mut elsewhere: HashSet<RecordingId> = here.rows.values().map(|row| row.recording).collect();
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
        // Another song of ours may have taken the place one had.
        elsewhere.retain(|song| here.rows.values().any(|row| row.recording == *song));
        let left = facts.iter().zip(songs).filter_map(|(song, mine)| match mine? {
            Mine::Plays(row) if elsewhere.contains(&row.recording) => None,
            Mine::Plays(row) => Some(full_track(song, listed, false, PlayWith::Ours(row))),
            Mine::Gone => Some(full_track(song, listed, false, PlayWith::Find(self.wanted(song, listed)))),
            Mine::Hidden => None,
        });
        left.collect()
    }

    /// Listed songs that are here already, by their stream or ISRC, else as `named` says.
    async fn here(&self, listed: &Listed, named: Vec<(usize, RecordingId)>) -> Result<Here> {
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
        found.extend(named);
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
        // A song that is on this list by its own stream plays as it is listed (a single as the single).
        for (i, (_, hit)) in listed.tracks.iter().enumerate() {
            let Some(RemoteRef::Track { stream, .. }) = hit.as_ref().map(|h| &h.target) else { continue };
            let Some(row) = here.rows.get_mut(&i).filter(|r| matches!(r.source, RowSource::Stream(_))) else {
                continue;
            };
            if let Some(track) = self.store.track_of_stream(stream).await?
                && track != row.id
                && let Some(own) = self.store.track(track).await?
            {
                *row = own;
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
            album: listed.album_of(song),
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

    fn open_wanted(&self, id: &str) -> Result<Wanted> {
        open_token(self.key, PURPOSE, id)
            .and_then(|p| serde_json::from_slice(&p).ok())
            .ok_or_else(|| ServiceError::Refused("not a song this server listed".into()))
    }

    /// Look for a listed song at the providers, by its album's list when its own search isn't sure. It changes
    /// nothing: a sure row is given to play, the others to choose from. Also where it is listed, for [`sign_listed`].
    pub async fn find(&self, id: &str) -> Result<(Identified, Listing)> {
        let Wanted { hints, at } = self.open_wanted(id)?;
        let place = OnAlbum { disc: at.disc, number: at.number, albums: by_list::EDITIONS };
        Ok((self.discover.identify_on_album(self.store, &hints, place).await?, at))
    }

    /// [`Self::find`] without the album's list, for songs that weren't on it.
    async fn find_alone(&self, id: &str) -> Result<(Identified, Listing)> {
        let Wanted { hints, at } = self.open_wanted(id)?;
        Ok((self.discover.identify(self.store, &hints).await?, at))
    }
}

/// A row of an album's page.
fn full_track(song: &Facts, listed: &Listed, marked: bool, play: PlayWith) -> FullTrack {
    let main = || listed.artists.first().map(|a| a.0.clone()).into_iter().collect();
    FullTrack {
        disc: song.disc,
        number: song.track_position,
        title: song.title.clone().unwrap_or_default(),
        artists: if song.artists.is_empty() { main() } else { song.artists.clone() },
        duration_ms: song.length.map(|l| l.ms),
        explicit: marked || matches!(&play, PlayWith::Ours(row) if row.explicit),
        play,
    }
}

impl Listed {
    fn place(&self, song: &Facts) -> Listing {
        Listing { album: self.album_of(song), disc: song.disc, number: song.track_position }
    }

    /// The album a song is on: the list's, or the song's own when the list is no album.
    fn album_of(&self, song: &Facts) -> Option<String> {
        if self.title.is_empty() { song.release_title.clone() } else { Some(self.title.clone()) }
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
            page: Some(a.target.key().to_owned()),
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
            page: None,
            title: r.facts.title.unwrap_or_default(),
            tracks: r.tracks.into_iter().map(|t| (t, None)).collect(),
        }
    }

    /// A provider's list as it was kept, and what is needed to play from it.
    fn kept(list: &AlbumList, ours: &Facts) -> Option<Self> {
        let (from, album) = list.from.as_ref()?;
        let provider = ProviderId::parse(from)?;
        AlbumRef::parse(provider, album).ok()?;
        let tracks: Vec<(Facts, Option<RemoteHit>)> = list
            .songs
            .iter()
            .map(|s| {
                let stream = s.stream.as_deref().and_then(|s| s.parse().ok());
                let hit = stream.map(|stream| RemoteHit {
                    target: RemoteRef::Track { stream, kind: TrackKind::Song },
                    title: s.title.clone(),
                    version: Title::parse(&s.title).version(),
                    artists: s.artists.clone(),
                    album: ours.title.clone(),
                    duration_ms: s.ms,
                    year: ours.date.map(PartialDate::year),
                    thumbnail: None,
                    explicit: s.explicit,
                    isrc: None,
                    album_type: None,
                    plays: None,
                    pages: Vec::new(),
                    album_page: None,
                });
                let facts = Facts {
                    title: Some(s.title.clone()),
                    artists: s.artists.clone(),
                    length: s.ms.map(Length::millis),
                    disc: s.disc,
                    track_position: s.number,
                    ..Facts::default()
                };
                (facts, hit)
            })
            .collect();
        (!tracks.is_empty()).then(|| Self { tracks, from: ListFrom::Provider(provider), ..Self::ours(ours) })
    }

    /// A provider's list as it is kept.
    fn to_keep(&self) -> Option<(&'static str, String, Vec<ListedSong>)> {
        let ListFrom::Provider(provider) = self.from else { return None };
        let songs = self.tracks.iter().filter_map(|(f, hit)| {
            let stream = hit.as_ref().and_then(|h| match &h.target {
                RemoteRef::Track { stream, .. } => Some(stream.to_string()),
                RemoteRef::Album(_) | RemoteRef::Artist(_) => None,
            });
            Some(ListedSong {
                disc: f.disc,
                number: f.track_position,
                title: f.title.clone()?,
                artists: f.artists.clone(),
                ms: f.length.map(|l| l.ms),
                stream,
                explicit: hit.as_ref().is_some_and(|h| h.explicit),
                ..ListedSong::default()
            })
        });
        Some((provider.as_str(), self.page.clone()?, songs.collect()))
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
            page: None,
        }
    }
}

/// Ask a provider for the list of an album of ours, and keep it.
async fn ask_provider(store: &Store, discover: &Discover, id: Id<Release>, ours: &Query) -> Result<Option<Listed>> {
    let listed = provider_album(store, discover, id, ours).await?;
    crate::services::write(store, async |tx| {
        if let Some((from, album, songs)) = listed.as_ref().and_then(Listed::to_keep) {
            tx.put_album_list(id, Some((from, &album, &songs))).await?;
        }
        tx.note_provider_asked(id).await
    })
    .await?;
    Ok(listed)
}

/// A provider's album that has our songs: the one a song of it told, else one of this title and artist.
async fn provider_album(store: &Store, discover: &Discover, id: Id<Release>, ours: &Query) -> Result<Option<Listed>> {
    let page = store.album_page(id, ProviderId::YtMusic.as_str()).await?;
    if let Some(at) = page.and_then(|p| AlbumRef::parse(ProviderId::YtMusic, &p).ok())
        && let Ok(album) = discover.album(&at).await
    {
        let listed = Listed::provider(album);
        if listed.has_half(&ours.tracks) {
            return Ok(Some(listed));
        }
    }
    let (Some(title), Some(artist)) = (ours.facts.title.as_deref(), ours.facts.artists.first()) else {
        return Ok(None);
    };
    let kinds = Kinds { tracks: false, albums: true, artists: false };
    let Ok(answer) = discover.search(&format!("{artist} {title}"), kinds, 5, PATIENT).await else { return Ok(None) };
    let same = |h: &&RemoteHit| {
        album_key(&h.title) == album_key(title)
            && h.artists.iter().any(|a| NameKey::artist(a) == NameKey::artist(artist))
    };
    let Some(RemoteRef::Album(at)) = answer.hits.iter().find(same).map(|h| &h.target) else { return Ok(None) };
    let Ok(album) = discover.album(at).await else { return Ok(None) };
    let listed = Listed::provider(album);
    if !listed.has_half(&ours.tracks) {
        return Ok(None);
    }
    album_page_says(store, discover, id, at).await;
    Ok(Some(listed))
}

/// A source's answer, when it comes soon enough.
async fn in_time<T: Send + 'static>(
    asked: impl Future<Output = Result<T, MetadataError>> + Send + 'static,
) -> Result<Option<T>> {
    within(SOURCE_WAIT, tokio::spawn(asked)).await
}

/// The answer to a question that is asked already; it goes on when this no longer waits for it.
async fn within<T>(wait: Duration, asked: JoinHandle<Result<T, MetadataError>>) -> Result<Option<T>> {
    match tokio::time::timeout(wait, asked).await {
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
        e => ServiceError::Conflict(e.said()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chorus_domain::audio::Codec;
    use chorus_domain::stream::StreamRef;
    use chorus_domain::time::DurationMs;
    use chorus_providers::stream::canned::Canned;
    use chorus_store::testutil::{add_file, artist, file, store};
    use chorus_store::{NewStream, TrackPlace};

    use super::*;

    /// An album streamed first, and then the files of another one with its name: the provider's listing
    /// parts them. While nobody answers, nothing changes and it is asked for again.
    #[tokio::test]
    async fn a_providers_listing_parts_two_albums_of_one_name() {
        let (store, dir) = store().await;
        let songs = [("4IJI6soiQhI", "Sweet Daisy", "Burial", 201), ("tIOBLlehkpA", "Rivers", "Burial", 201)];
        for (n, (id, title, by, secs)) in (1..).zip(songs) {
            let stream = NewStream {
                stream: StreamRef::parse(ProviderId::YtMusic, id).unwrap(),
                title: title.into(),
                artists: vec![artist(by)],
                album: Some("Untrue".into()),
                year: Some(2024),
                duration: Some(DurationMs(secs * 1000)),
                place: TrackPlace { disc: Some(1), number: Some(n) },
                explicit: false,
            };
            crate::services::write(&store, async |tx| tx.materialise_stream(&stream).await).await.unwrap();
        }
        add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
        let (_, ours) = add_file(&store, &file("a/2.mp3", "Near Dark", 2, Codec::Mp3)).await;
        crate::services::write(&store, async |tx| tx.settle_library().await).await.unwrap();
        let album = store.track(ours).await.unwrap().unwrap().album_id;
        assert_eq!(store.album_tracks(album).await.unwrap().len(), 4);

        let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
        let key = ServerKey::load_or_create(&dir.path().join("key")).unwrap();
        let nobody = Discover::none();
        assert_eq!(Services::new(&store).whole(&nobody, None, &art, &key).part_mixed().await.unwrap(), 0);
        let mut canned = Canned::ytmusic(&songs);
        canned.album = Some(RemoteAlbum {
            target: AlbumRef::parse(ProviderId::YtMusic, "MPREb_untrue01").unwrap(),
            title: "Untrue".into(),
            artists: vec!["Burial".into()],
            year: Some(2024),
            album_type: None,
            thumbnail: None,
            tracks: canned.rows.clone(),
            tags: Vec::new(),
        });
        let discover = Discover::new(vec![Arc::new(canned)], None);
        assert_eq!(Services::new(&store).whole(&discover, None, &art, &key).part_mixed().await.unwrap(), 2);
        let left: Vec<_> = store.album_tracks(album).await.unwrap().into_iter().map(|t| t.title).collect();
        assert_eq!(left, ["Archangel", "Near Dark"]);
    }

    /// Another song of ours takes its place on the list: it stands after the list then, it doesn't go.
    #[tokio::test]
    async fn a_song_whose_place_was_taken_stays_on_the_page() {
        let (store, dir) = store().await;
        add_file(&store, &file("a/1.mp3", "Archangel", 1, Codec::Mp3)).await;
        let (_, dark) = add_file(&store, &file("a/2.mp3", "Near Dark", 2, Codec::Mp3)).await;
        let row = store.track(dark).await.unwrap().unwrap();
        let art = ArtCache::new(dir.path().join("art"), 1 << 20).unwrap();
        let key = ServerKey::load_or_create(&dir.path().join("key")).unwrap();
        let nobody = Discover::none();
        let whole = Services::new(&store).whole(&nobody, None, &art, &key);
        let album = row.album_id;
        let facts = store.release_facts(album.raw()).await.unwrap().unwrap();
        let mut listed = Listed::ours(&facts.query.facts);
        listed.tracks = vec![(facts.query.tracks[0].clone(), None)];
        let ours = whole.ours(album, facts).await.unwrap();
        // The list's one song had an ISRC of the other one.
        let mut here = Here::default();
        here.rows.insert(0, row);
        let after = whole.settle_ours(ours, &listed, &mut here);
        assert_eq!(here.rows[&0].title, "Archangel");
        assert_eq!(after.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Near Dark"]);
    }
}
