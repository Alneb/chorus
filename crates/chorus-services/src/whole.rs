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

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use chorus_auth::{ServerKey, open_token, sign_token};
use chorus_domain::entity::{Artist, Release};
use chorus_domain::id::{ArtistUid, Id, Isrc, RecordingId, ReleaseUid, UserId};
use chorus_domain::playlist::EntryHints;
use chorus_domain::release::PartialDate;
use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, RemoteRef};
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::{Query, Record, Related};
use chorus_metadata::model::{Facts, FieldId, RecordKind, RecordRef, ReleaseField, ReleaseGroupField, Source};
use chorus_metadata::normal::{Length, NameKey};
use chorus_metadata::rules::release::align;
use chorus_providers::stream::{Kinds, RemoteAlbum, RemoteArtist, RemoteHit, StreamError};
use chorus_store::{AlbumRow, Editions, RowSource, Store, TrackRow};
use tracing::{info, warn};

use crate::discover::Discover;
use crate::discover::hits::{open_hit, sign_hit};
use crate::discover::identify::Identified;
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
    pub thumbnail: Option<String>,
    pub tracks: Vec<FullTrack>,
    pub list: ListFrom,
    /// Whether these are all its songs, as far as the list's source knows.
    pub complete: bool,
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
    pub thumbnail: Option<String>,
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

/// What saving an album did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Saved {
    /// The album here; `None` when no song of it could be placed yet.
    pub album: Option<ReleaseUid>,
    pub songs: u32,
    /// Songs whose stream isn't known: found when somebody plays them.
    pub left: u32,
}

/// An album as its source lists it, before it meets what is here.
struct Listed {
    title: String,
    artists: Vec<(String, Option<ArtistAt>)>,
    date: Option<PartialDate>,
    kind: Option<String>,
    label: Option<String>,
    thumbnail: Option<String>,
    tracks: Vec<(Facts, Option<RemoteHit>)>,
    total: Option<u32>,
    from: ListFrom,
}

/// Full albums and artists, over what this server has and asks.
#[derive(Debug, Clone, Copy)]
pub struct Whole<'a> {
    store: &'a Store,
    discover: &'a Discover,
    /// `None`: no metadata source is on.
    metadata: Option<&'a Metadata>,
    key: &'a ServerKey,
}

impl<'a> Services<'a> {
    pub const fn whole(self, discover: &'a Discover, metadata: Option<&'a Metadata>, key: &'a ServerKey) -> Whole<'a> {
        Whole { store: self.store, discover, metadata, key }
    }
}

impl Whole<'_> {
    /// An album with every track.
    pub async fn album(&self, at: &AlbumAt, now: UnixMs) -> Result<FullAlbum> {
        match at {
            AlbumAt::Ours(uid) => self.album_of_ours(*uid, now).await,
            AlbumAt::Provider(p) => {
                let album = self.discover.album(p).await.map_err(unanswered)?;
                self.joined(at.clone(), Listed::provider(album), None, now).await
            }
            AlbumAt::Record(r) => {
                let Some(m) = self.metadata else { return Err(ServiceError::NotFound("album")) };
                let record = m.album_of_record(r).await.map_err(unknown)?.ok_or(ServiceError::NotFound("album"))?;
                self.joined(at.clone(), Listed::record(record), None, now).await
            }
        }
    }

    async fn album_of_ours(&self, uid: ReleaseUid, now: UnixMs) -> Result<FullAlbum> {
        let id = self.store.resolve_uid(uid).await?.id().ok_or(ServiceError::NotFound("album"))?;
        let ours = self.store.release_facts(id.raw()).await?.ok_or(ServiceError::NotFound("album"))?;
        let rows = self.store.album_tracks(id).await?;
        let rows: HashMap<RecordingId, TrackRow> = rows.into_iter().map(|t| (t.recording, t)).collect();
        // Only what is shown: a song somebody hid stays away from its album's page too.
        let (facts, mine): (Vec<Facts>, Vec<TrackRow>) = ours
            .query
            .tracks
            .iter()
            .zip(&ours.recordings)
            .filter_map(|(f, r)| Some((f.clone(), rows.get(&Id::from_raw(*r))?.clone())))
            .unzip();
        let found = match self.metadata {
            Some(m) => {
                let (m, ours) = (m.clone(), ours.clone());
                in_time(async move { m.whole_album(&ours).await }).await?.flatten().map(Listed::record)
            }
            None => None,
        };
        let listed = match found {
            Some(l) => l,
            None => match self.provider_album(&ours.query).await {
                Some(l) => l,
                None => Listed::ours(&ours.query.facts),
            },
        };
        self.joined(AlbumAt::Ours(uid), listed, Some((facts, mine)), now).await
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
        let theirs: Vec<Facts> = listed.tracks.iter().map(|t| t.0.clone()).collect();
        (align(&ours.tracks, &theirs).agreeing() * 2 >= ours.tracks.len()).then_some(listed)
    }

    /// The list with what is here in place. `ours` is the album's own songs, when it is one of ours.
    async fn joined(
        &self,
        at: AlbumAt,
        listed: Listed,
        ours: Option<(Vec<Facts>, Vec<TrackRow>)>,
        now: UnixMs,
    ) -> Result<FullAlbum> {
        let (facts, mine) = ours.unwrap_or_default();
        let mut here = self.here(&listed).await?;
        let listed_here: HashSet<RecordingId> = here.values().map(|row| row.recording).collect();
        let theirs: Vec<Facts> = listed.tracks.iter().map(|t| t.0.clone()).collect();
        let mut extra: BTreeMap<usize, TrackRow> = mine.into_iter().enumerate().collect();
        for pair in align(&facts, &theirs).pairs {
            if let Some(row) = extra.remove(&pair.ours) {
                here.insert(pair.theirs, row);
            }
        }
        extra.retain(|_, row| !listed_here.contains(&row.recording));
        let known = u32::try_from(listed.tracks.len()).unwrap_or(u32::MAX);
        let complete = listed.from != ListFrom::Ours && known > 0 && listed.total.is_none_or(|t| t <= known);
        let main = listed.artists.first().map(|a| a.0.clone());
        let mut tracks = Vec::with_capacity(listed.tracks.len() + extra.len());
        for (i, (song, hit)) in listed.tracks.into_iter().enumerate() {
            let title = song.title.clone().unwrap_or_default();
            let artists = if song.artists.is_empty() { main.iter().cloned().collect() } else { song.artists.clone() };
            let duration_ms = song.length.map(|l| l.ms);
            let signed = hit.and_then(|h| sign_hit(self.key, &h, now));
            let play = match (here.remove(&i), signed) {
                (Some(row), _) => PlayWith::Ours(Box::new(row)),
                (None, Some(id)) => PlayWith::Hit(id),
                (None, None) => PlayWith::Find(self.wanted(&song, &artists, &listed.title)),
            };
            tracks.push(FullTrack { disc: song.disc, number: song.track_position, title, artists, duration_ms, play });
        }
        tracks.extend(extra.into_values().map(|row| FullTrack {
            disc: row.disc,
            number: row.number,
            title: row.title.clone(),
            artists: vec![row.artist.clone()],
            duration_ms: row.duration_ms,
            play: PlayWith::Ours(Box::new(row)),
        }));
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
        })
    }

    /// Listed songs that are here already, by their stream or ISRC.
    async fn here(&self, listed: &Listed) -> Result<HashMap<usize, TrackRow>> {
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
        let mut out = HashMap::new();
        for (i, recording) in found {
            if let Some(row) = rows.get(&recording) {
                out.entry(i).or_insert_with(|| row.clone());
            }
        }
        Ok(out)
    }

    /// The signed description of a song to look for.
    fn wanted(&self, song: &Facts, artists: &[String], album: &str) -> String {
        let hints = EntryHints {
            title: song.title.clone(),
            artist: artists.first().cloned(),
            album: Some(album.to_owned()),
            duration_ms: song.length.map(|l| l.ms),
            isrc: song.isrcs.first().cloned(),
            ..EntryHints::default()
        };
        sign_token(self.key, PURPOSE, &serde_json::to_vec(&hints).unwrap_or_default())
    }

    /// Look for a listed song at the providers. It changes nothing: a sure row is given to play, the
    /// others to choose from.
    pub async fn find(&self, id: &str) -> Result<Identified> {
        let hints: EntryHints = open_token(self.key, PURPOSE, id)
            .and_then(|p| serde_json::from_slice(&p).ok())
            .ok_or_else(|| ServiceError::Refused("not a song this server listed".into()))?;
        self.discover.identify(&hints).await
    }

    /// Save an album for `user`: its songs with a known stream get their place here, in one step, and
    /// the album is loved. Downloads nothing, and asks nobody about the other songs.
    pub async fn save(&self, at: &AlbumAt, user: UserId, now: UnixMs) -> Result<Saved> {
        let album = self.album(at, now).await?;
        let mut new = Vec::new();
        let (mut left, mut owned) = (0, None);
        for t in &album.tracks {
            match &t.play {
                PlayWith::Ours(row) => {
                    let same = album_key(&row.album) == album_key(&album.title);
                    owned = owned.or_else(|| same.then_some(row.album_id));
                }
                PlayWith::Hit(id) => {
                    let mut stream = open_hit(self.key, id, now)?;
                    // A row of an album's page often leaves the album out: it is this one.
                    stream.album = Some(album.title.clone());
                    stream.year = stream.year.or_else(|| album.date.map(PartialDate::year));
                    if stream.artists.is_empty() { left += 1 } else { new.push(stream) }
                }
                PlayWith::Find(_) => left += 1,
            }
        }
        if let AlbumAt::Ours(uid) = at {
            owned = self.store.resolve_uid(*uid).await?.id();
        }
        let title = album_key(&album.title);
        let mut tx = self.store.write().await?;
        for stream in &new {
            let placed = tx.materialise_stream(stream).await?;
            if owned.is_none() {
                let (release, name) = tx.release_of_track(placed.track).await?;
                owned = (album_key(&name) == title).then_some(release);
            }
        }
        if let Some(release) = owned {
            tx.star_album(user, release, true).await?;
        }
        tx.commit().await?;
        let uid = match owned {
            Some(release) => self.store.uid_of(release).await?,
            None => None,
        };
        let songs = u32::try_from(new.len()).unwrap_or(u32::MAX);
        info!(songs, left, "album saved");
        Ok(Saved { album: uid, songs, left })
    }

    /// An artist with every album.
    pub async fn artist(&self, at: &ArtistAt) -> Result<FullArtist> {
        match at {
            ArtistAt::Ours(uid) => self.artist_of_ours(*uid).await,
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

    async fn artist_of_ours(&self, uid: ArtistUid) -> Result<FullArtist> {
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
            if let Some((albums, source)) = in_time(asked).await?.flatten() {
                list = (albums.into_iter().filter_map(record_card).collect(), ListFrom::Source(source));
            }
        }
        let complete = list.1 != ListFrom::Ours;
        self.shelf(ArtistAt::Ours(uid), row.name, list.0, list.1, Some(ours), complete).await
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
        for row in ours.unwrap_or_default() {
            let held = self.store.album_tracks(row.id).await?;
            let held = held.iter().filter(|t| matches!(t.source, RowSource::File { .. })).count();
            let held = u32::try_from(held).unwrap_or(u32::MAX);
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

impl Listed {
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
        Self {
            title: a.title,
            artists: a.artists.into_iter().map(|n| (n, None)).collect(),
            date: a.year.and_then(PartialDate::year_only),
            kind: a.album_type.map(|t| t.to_lowercase()),
            label: None,
            thumbnail: a.thumbnail,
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
            thumbnail: None,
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
        at: AlbumAt::Record(r.reference),
        ours: None,
        held: 0,
        thumbnail: None,
    })
}

fn remote_cards(a: RemoteArtist) -> Vec<AlbumCard> {
    let card = |h: RemoteHit, kind: &str| {
        let RemoteRef::Album(at) = h.target else { return None };
        Some(AlbumCard {
            at: AlbumAt::Provider(at),
            title: h.title,
            date: h.year.and_then(PartialDate::year_only),
            kind: Some(h.album_type.map_or_else(|| kind.to_owned(), |t| t.to_lowercase())),
            tracks: None,
            ours: None,
            held: 0,
            thumbnail: h.thumbnail,
        })
    };
    let albums = a.albums.into_iter().filter_map(|h| card(h, "album"));
    albums.chain(a.singles.into_iter().filter_map(|h| card(h, "single"))).collect()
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
