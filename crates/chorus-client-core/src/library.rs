//! The library as a client browses it: built from the mirror in one read ([`Library::load`],
//! offline-capable) and then held in memory, so a UI moving through it never touches the disk
//! (TUI.md §How it runs). Rebuild it after a sync pass that changed the mirror
//! ([`crate::session::SyncView::generation`]).
//!
//! Shape: artist → albums (newest first) → the default edition's tracks. Every edition's tracks
//! are indexed, so a queue entry from any edition (or another device) still has a title.
//! Also here: what a selection plays ([`Library::album_from`]), mirror search hits
//! ([`Library::search`]) and the love/hate toggle ([`Library::toggle_feeling`]).

use std::collections::{HashMap, HashSet};

use chorus_domain::id::{
    ArtistUid, PlaylistEntryUid, PlaylistFolderUid, PlaylistUid, RecordingUid, ReleaseGroupUid, ReleaseUid, TrackUid,
};
use chorus_domain::like::Feeling;
use chorus_domain::matching::typed_for;
use chorus_domain::rating::{ExclusionScope, Stars};
use chorus_domain::stream::ProviderId;
use chorus_domain::stream_match::text_key;
use chorus_wire::catalog::{ArtistProfile, EditionPage, MediumDto, ReleaseGroupPage};
use chorus_wire::library::TrackDto;
use chorus_wire::per_user::TargetRef;
use chorus_wire::playlists::{EntryDto, FolderDto};
use chorus_wire::song::SongIs;

use crate::cover::Of;
use crate::format::{credit, sort_key};
use crate::mirror::{DocKey, DocKind, Mirror, MirrorError};
use crate::reads::{ReadError, Reads};

/// Search hits asked of the mirror per query.
pub const SEARCH_LIMIT: u32 = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artist {
    pub id: ArtistUid,
    pub name: String,
    /// Newest first.
    pub albums: Vec<ReleaseGroupUid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Album {
    pub id: ReleaseGroupUid,
    pub title: String,
    pub credit: String,
    pub year: Option<i32>,
    /// The edition shown (the default, else the first): its tracks, its cover.
    pub edition: Option<ReleaseUid>,
    /// Whether the server gives this album cover URLs (none without the `stream` scope).
    pub has_cover: bool,
    /// The default edition's tracks, in disc and track order.
    pub tracks: Vec<TrackUid>,
    /// When the library first held it (`None` in a mirror synced from an older server).
    pub added: Option<chorus_domain::time::UnixMs>,
    /// Some edition has a lossless copy present (the edition rank's `owned_lossless`).
    pub lossless: bool,
    /// A file of it is here: [`Library::artists`] lists it. Otherwise it is only reached from a
    /// song, a search or the history (DISCOVERY.md §Reachable, owned, hidden).
    pub owned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: TrackUid,
    pub recording: RecordingUid,
    pub title: String,
    pub credit: String,
    /// Its album's group; `None` for a track known by name only ([`Library::note`]).
    pub album: Option<ReleaseGroupUid>,
    pub album_title: String,
    pub number: Option<String>,
    /// "Disc 2", "Disc 2: Live at Leeds"; `None` on an edition of one disc.
    pub disc: Option<String>,
    pub duration_ms: Option<u64>,
    /// The service it streams from; `None` when a file on the server plays.
    pub streamed: Option<ProviderId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    pub id: PlaylistUid,
    pub name: String,
    pub owner: String,
    /// The playable entries' tracks, in order (unmatched entries have none).
    pub tracks: Vec<TrackUid>,
    /// Each of `tracks`' entry, in the same order: what taking one out names.
    pub places: Vec<PlaylistEntryUid>,
    /// When each of `tracks` was added to it.
    pub added: Vec<chorus_domain::time::UnixMs>,
    /// The entries nobody could tell the song of, in order.
    pub gaps: Vec<Gap>,
    pub entries: u32,
    /// The person may add to it (owner or editor).
    pub editable: bool,
    /// Rules fill it.
    pub smart: bool,
    /// It is theirs: they may rename and delete it.
    pub mine: bool,
    /// When it was made, and when a song was last added; an older server doesn't say.
    pub created_at: Option<chorus_domain::time::UnixMs>,
    pub last_added_at: Option<chorus_domain::time::UnixMs>,
    /// Its owner's folder: one of [`Library::folders`] only when it is the person's own.
    pub folder: Option<PlaylistFolderUid>,
}

/// An entry of a playlist whose song nobody could tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    pub entry: PlaylistEntryUid,
    pub title: String,
    pub artist: String,
    /// How many of [`Playlist::tracks`] stand before it.
    pub after: usize,
}

/// See the module docs.
#[derive(Debug, Clone, Default)]
pub struct Library {
    /// Those with an album owned, by name, with those albums.
    pub artists: Vec<Artist>,
    /// Those with an album no file of is here, with those albums ([`crate::arrange::Filter::Saved`]).
    pub elsewhere: Vec<Artist>,
    pub albums: HashMap<ReleaseGroupUid, Album>,
    pub tracks: HashMap<TrackUid, Track>,
    /// Where an album has a song that stands on another release (a single): its number and disc there.
    pub lent: HashMap<(ReleaseGroupUid, TrackUid), LentPlace>,
    /// Tracks the mirror doesn't have: songs newer than the last sync. Named, likeable and playable, but in no list.
    pub outside: HashMap<TrackUid, Track>,
    /// A recording's track on its album's default edition (else the first seen): what a search
    /// hit or a like plays.
    pub by_recording: HashMap<RecordingUid, TrackUid>,
    /// Every edition's album (the server's search answers editions).
    pub by_edition: HashMap<ReleaseUid, ReleaseGroupUid>,
    pub likes: HashMap<RecordingUid, Feeling>,
    /// The user's other marks (stars, ratings, hide-from-shuffle), as mirrored.
    pub marks: Marks,
    pub playlists: Vec<Playlist>,
    /// The person's own folders, by name.
    pub folders: Vec<FolderDto>,
}

/// The number and disc of a song on an album that is lent it, as [`Track`] has them on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LentPlace {
    pub number: String,
    pub disc: Option<String>,
}

/// The user's own marks besides likes, from the mirror (G-157, G-210, G-211).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks {
    /// Starred albums (release groups) and artists.
    pub stars: HashSet<TargetRef>,
    pub ratings: HashMap<TargetRef, Stars>,
    /// Kept out of shuffle and radio (`ExclusionScope::ShuffleRadio`).
    pub hidden: HashSet<TargetRef>,
    /// Never suggested (`ExclusionScope::Recommendations`): a hated artist.
    pub refused: HashSet<TargetRef>,
}

/// What a disc is called, when there are several.
fn disc(page: &EditionPage, m: &MediumDto) -> Option<String> {
    (page.media.len() > 1).then(|| match &m.title {
        Some(title) => format!("Disc {}: {title}", m.position),
        None => format!("Disc {}", m.position),
    })
}

impl Library {
    /// Read every album, edition and artist from the mirror (offline-capable).
    pub async fn load(mirror: &Mirror) -> Result<Self, MirrorError> {
        let groups: Vec<ReleaseGroupPage> = mirror.list_all(DocKind::Group).await?;
        let editions: Vec<EditionPage> = mirror.list_all(DocKind::Edition).await?;
        let artists: Vec<ArtistProfile> = mirror.list_all(DocKind::Artist).await?;
        let mut c = Self::build(&groups, &editions, &artists);
        c.likes = likes(mirror).await?;
        c.marks = marks(mirror).await?;
        (c.playlists, c.folders) = playlists(mirror, &c.by_recording).await?;
        Ok(c)
    }

    /// What an edition plays, in the album's order: its own songs, and those it is lent, whose places are noted.
    fn plays(&mut self, album: ReleaseGroupUid, page: &EditionPage) -> Vec<TrackUid> {
        let own = page.media.iter().flat_map(|m| m.tracks.iter().map(move |t| (m.position, t)));
        let mut order: Vec<_> =
            own.filter(|(_, t)| t.playable).map(|(disc, t)| ((disc, t.position.unwrap_or(u32::MAX)), t.id)).collect();
        for l in &page.lent {
            if !self.tracks.contains_key(&l.track) || order.iter().any(|(_, t)| *t == l.track) {
                continue;
            }
            let medium = page.media.iter().find(|m| m.position == l.disc);
            let place = LentPlace { number: l.number.to_string(), disc: medium.and_then(|m| disc(page, m)) };
            self.lent.insert((album, l.track), place);
            order.push(((l.disc, l.number), l.track));
        }
        // Stable: songs without a number stay as the edition prints them, at the end of their disc.
        order.sort_by_key(|(at, _)| *at);
        order.into_iter().map(|(_, t)| t).collect()
    }

    /// The pure part of [`Self::load`] (tested without a database).
    pub fn build(groups: &[ReleaseGroupPage], editions: &[EditionPage], artists: &[ArtistProfile]) -> Self {
        let mut c = Self::default();
        let editions: HashMap<_, _> = editions.iter().map(|e| (e.edition.id, e)).collect();
        let mut album_of_edition = HashMap::new();
        for g in groups {
            for e in &g.editions {
                album_of_edition.insert(e.id, g);
                c.by_edition.insert(e.id, g.group.id);
            }
        }
        // Every edition's tracks, so any track id has a title.
        for (id, page) in &editions {
            let Some(g) = album_of_edition.get(id) else { continue };
            for (disc, t) in page.media.iter().flat_map(|m| m.tracks.iter().map(|t| (disc(page, m), t))) {
                c.tracks.insert(
                    t.id,
                    Track {
                        id: t.id,
                        recording: t.recording,
                        title: t.title.clone(),
                        credit: credit(&t.credit),
                        album: Some(g.group.id),
                        album_title: g.group.title.clone(),
                        number: t.number.clone(),
                        disc,
                        duration_ms: t.duration_ms,
                        streamed: t.streamed,
                    },
                );
                c.by_recording.entry(t.recording).or_insert(t.id);
            }
        }
        for g in groups {
            let shown = g.group.default_edition.or_else(|| g.editions.first().map(|e| e.id));
            let page = shown.and_then(|e| editions.get(&e));
            let tracks = page.map(|p| c.plays(g.group.id, p)).unwrap_or_default();
            // The default edition wins for what a recording plays.
            for t in tracks.iter().filter(|t| !c.lent.contains_key(&(g.group.id, **t))) {
                if let Some(r) = c.tracks.get(t).map(|t| t.recording) {
                    c.by_recording.insert(r, *t);
                }
            }
            c.albums.insert(
                g.group.id,
                Album {
                    id: g.group.id,
                    title: g.group.title.clone(),
                    credit: credit(&g.group.credit),
                    year: g.group.first_year,
                    edition: shown,
                    // The group's URL is its default edition's (null until a scan settles one).
                    has_cover: g.group.cover_url.is_some() || g.editions.iter().any(|e| e.cover_url.is_some()),
                    tracks,
                    added: g.group.added_at,
                    lossless: g.editions.iter().any(|e| e.rank.owned_lossless),
                    owned: g.group.owned,
                },
            );
        }
        c.artists = artists_of(artists, &c.albums, groups, true);
        c.elsewhere = artists_of(artists, &c.albums, groups, false);
        c
    }

    pub fn track(&self, id: TrackUid) -> Option<&Track> {
        self.tracks.get(&id).or_else(|| self.outside.get(&id))
    }

    /// Remember a track the server answered that the mirror doesn't have.
    pub fn note(&mut self, t: &TrackDto) {
        if self.tracks.contains_key(&t.id) {
            return;
        }
        let track = Track {
            id: t.id,
            recording: t.recording,
            title: t.title.clone(),
            credit: t.artist.clone(),
            album: self.by_edition.get(&t.album_id).copied(),
            album_title: t.album.clone(),
            number: t.number.map(|n| n.to_string()),
            disc: None,
            duration_ms: t.duration_ms,
            streamed: t.streamed,
        };
        self.outside.insert(t.id, track);
    }

    pub fn album(&self, id: ReleaseGroupUid) -> Option<&Album> {
        self.albums.get(&id)
    }

    pub fn artist(&self, id: ArtistUid) -> Option<&Artist> {
        self.artists.iter().chain(&self.elsewhere).find(|a| a.id == id)
    }

    /// Every track of an artist's albums, newest album first.
    pub fn artist_tracks(&self, artist: &Artist) -> Vec<TrackUid> {
        let all = artist.albums.iter().filter_map(|a| self.albums.get(a)).flat_map(|a| a.tracks.iter().copied());
        // A single's song that its album is lent plays once.
        let mut seen = HashSet::new();
        all.filter(|t| seen.insert(*t)).collect()
    }

    pub fn feeling(&self, track: TrackUid) -> Option<Feeling> {
        self.track(track).and_then(|t| self.likes.get(&t.recording)).copied()
    }

    /// The write that pressing love (or hate) on `track` means: set it, or clear it when it is
    /// already set. `None` for a track the library doesn't hold.
    pub fn toggle_feeling(&self, track: TrackUid, feeling: Feeling) -> Option<crate::writes::Op> {
        let recording = self.track(track)?.recording;
        let next = (self.feeling(track) != Some(feeling)).then_some(feeling);
        Some(crate::writes::Op::Like { recording, feeling: next })
    }

    /// The track's own rating (its recording's), if rated.
    pub fn rating(&self, track: TrackUid) -> Option<Stars> {
        let recording = self.track(track)?.recording;
        self.marks.ratings.get(&TargetRef::Recording(recording)).copied()
    }

    /// The write that rates a track's recording (`None` clears; on the server a song's rating
    /// also sets love/hate: 5★ loves, 1★ hates, 2–4★ clear). Like [`Self::toggle_feeling`], the
    /// library isn't changed here: the write lands in the mirror and the next load shows it.
    pub fn rate(&self, track: TrackUid, stars: Option<Stars>) -> Option<crate::writes::Op> {
        let target = TargetRef::Recording(self.track(track)?.recording);
        Some(crate::writes::Op::Rate { target, stars })
    }

    /// The write that stars the track's album, or unstars it if starred; and which it is.
    pub fn toggle_album_star(&self, track: TrackUid) -> Option<(crate::writes::Op, bool)> {
        let group = self.track(track)?.album?;
        let on = !self.marks.stars.contains(&TargetRef::ReleaseGroup(group));
        Some((crate::writes::Op::Star { target: crate::writes::StarTarget::ReleaseGroup(group), on }, on))
    }

    /// The write that hides the track from shuffle and radio, or shows it again; and which it is.
    pub fn toggle_hidden(&self, track: TrackUid) -> Option<(crate::writes::Op, bool)> {
        let target = TargetRef::Recording(self.track(track)?.recording);
        let on = !self.marks.hidden.contains(&target);
        Some((crate::writes::Op::Exclude { target, scope: ExclusionScope::ShuffleRadio, on }, on))
    }

    /// What playing a track means: its album's tracks, starting at it (as tuna and most players
    /// do). A track whose album doesn't list it (another edition) plays alone.
    pub fn album_from(&self, track: TrackUid) -> Option<(Vec<TrackUid>, usize)> {
        let album = self.albums.get(&self.track(track)?.album?)?;
        Some(match album.tracks.iter().position(|t| *t == track) {
            Some(i) => (album.tracks.clone(), i),
            None => (vec![track], 0),
        })
    }

    /// The edition whose cover stands for `hit`: an album's shown edition, a track's album's,
    /// an artist's portrait, or their newest album with a cover.
    pub fn cover_of(&self, hit: Hit) -> Option<Of> {
        let of = |g: &ReleaseGroupUid| self.albums.get(g).filter(|a| a.has_cover).and_then(|a| a.edition);
        match hit {
            Hit::Album(g) => of(&g).map(Of::Edition),
            Hit::Track(t) => of(&self.track(t)?.album?).map(Of::Edition),
            Hit::Artist(a) => {
                let otherwise = self.artist(a)?.albums.iter().find_map(of)?;
                Some(Of::Artist { artist: a, otherwise })
            }
            Hit::Playlist(p) => {
                let edition =
                    self.playlist(p)?.tracks.iter().filter_map(|t| self.track(*t)?.album).find_map(|g| of(&g));
                edition.map(Of::Edition)
            }
        }
    }

    /// What a hit plays from its start.
    pub fn hit_tracks(&self, hit: Hit) -> Vec<TrackUid> {
        match hit {
            Hit::Artist(a) => self.artist(a).map(|a| self.artist_tracks(a)).unwrap_or_default(),
            Hit::Album(g) => self.album(g).map(|a| a.tracks.clone()).unwrap_or_default(),
            Hit::Track(t) => vec![t],
            Hit::Playlist(p) => self.playlist(p).map(|p| p.tracks.clone()).unwrap_or_default(),
        }
    }

    pub fn playlist(&self, id: PlaylistUid) -> Option<&Playlist> {
        self.playlists.iter().find(|p| p.id == id)
    }

    /// The playlists a query names [G-319]: every word of it starts a word of the name (accents
    /// and case folded, as the mirror's search does). In the library's order, by name.
    pub fn playlists_named(&self, query: &str) -> Vec<Hit> {
        let query = text_key(query);
        if query.is_empty() {
            return Vec::new();
        }
        let named = |p: &&Playlist| {
            let name = text_key(&p.name);
            query.split(' ').all(|q| name.split(' ').any(|w| w.starts_with(q)))
        };
        self.playlists.iter().filter(named).map(|p| Hit::Playlist(p.id)).collect()
    }

    /// The playlists a query was probably meant to name: as [`Self::playlists_named`], a mistyped
    /// word counting for the one it is near to.
    pub fn playlists_nearly_named(&self, query: &str) -> Vec<Hit> {
        let query = text_key(query);
        if query.is_empty() {
            return Vec::new();
        }
        let nearly = |p: &&Playlist| {
            let name = text_key(&p.name);
            query.split(' ').all(|q| name.split(' ').any(|w| w.starts_with(q) || typed_for(q, w).is_some()))
        };
        self.playlists.iter().filter(nearly).map(|p| Hit::Playlist(p.id)).collect()
    }

    /// The mirror's full-text search (accents folded, word prefixes; MIRROR.md §As built) as
    /// hits this library can show: artists, then albums, then songs (tuna's order), each group in
    /// the mirror's ranking. Keys the library doesn't hold (an artist with no album, an
    /// edition) are skipped.
    pub async fn search(&self, mirror: &Mirror, query: &str) -> Result<Vec<Hit>, MirrorError> {
        Ok(self.hits(&mirror.search(query, SEARCH_LIMIT).await?))
    }

    /// The pure part of [`Self::search`].
    pub fn hits(&self, keys: &[DocKey]) -> Vec<Hit> {
        let (mut artists, mut albums, mut tracks) = (Vec::new(), Vec::new(), Vec::new());
        for key in keys {
            match *key {
                DocKey::Artist(a) if self.artist(a).is_some() => artists.push(Hit::Artist(a)),
                DocKey::Group(g) if self.albums.contains_key(&g) => albums.push(Hit::Album(g)),
                DocKey::Recording(r) => tracks.extend(self.by_recording.get(&r).map(|t| Hit::Track(*t))),
                DocKey::Artist(_)
                | DocKey::Group(_)
                | DocKey::Edition(_)
                | DocKey::Copies(_)
                | DocKey::Playlist(_)
                | DocKey::Playlists
                | DocKey::Likes
                | DocKey::Stars
                | DocKey::Ratings
                | DocKey::Exclusions
                | DocKey::Queue
                | DocKey::Settings
                | DocKey::CopyRules => {}
            }
        }
        artists.into_iter().chain(albums).chain(tracks).collect()
    }
}

/// One search result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Artist(ArtistUid),
    Album(ReleaseGroupUid),
    Playlist(PlaylistUid),
    Track(TrackUid),
}

/// Artists with at least one album that is (or isn't) `owned`, by name. Albums whose credited artists have no profile in the
/// mirror go under their first credited name, so nothing mirrored is unreachable.
fn artists_of(
    profiles: &[ArtistProfile],
    albums: &HashMap<ReleaseGroupUid, Album>,
    groups: &[ReleaseGroupPage],
    owned: bool,
) -> Vec<Artist> {
    let year = |g: &ReleaseGroupUid| albums.get(g).and_then(|a| a.year).unwrap_or(i32::MIN);
    let mut placed = HashSet::new();
    let mut out: Vec<(String, Artist)> = Vec::new();
    for p in profiles {
        let mut own: Vec<ReleaseGroupUid> =
            p.groups.iter().map(|g| g.id).filter(|g| albums.get(g).is_some_and(|a| a.owned == owned)).collect();
        if own.is_empty() {
            continue;
        }
        own.sort_by_key(|g| std::cmp::Reverse(year(g)));
        placed.extend(own.iter().copied());
        out.push((
            sort_key(p.sort_name.as_deref().unwrap_or(&p.name)),
            Artist { id: p.id, name: p.name.clone(), albums: own },
        ));
    }
    let mut orphans: HashMap<ArtistUid, Artist> = HashMap::new();
    for g in groups.iter().filter(|g| g.group.owned == owned && !placed.contains(&g.group.id)) {
        let Some(first) = g.group.credit.first() else { continue };
        orphans
            .entry(first.artist)
            .or_insert_with(|| Artist { id: first.artist, name: first.name.clone(), albums: Vec::new() })
            .albums
            .push(g.group.id);
    }
    for (_, mut a) in orphans {
        a.albums.sort_by_key(|g| std::cmp::Reverse(year(g)));
        out.push((sort_key(&a.name), a));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.into_iter().map(|(_, a)| a).collect()
}

/// A missing per-user document (not synced yet) is an empty list, not an error.
fn or_empty<T: Default>(r: Result<T, ReadError>) -> Result<T, MirrorError> {
    match r {
        Ok(v) => Ok(v),
        Err(ReadError::NotFound | ReadError::Api(_)) => Ok(T::default()),
        Err(ReadError::Mirror(e)) => Err(e),
    }
}

/// The user's stars, ratings and shuffle exclusions as mirrored (empty before the first sync).
pub async fn marks(mirror: &Mirror) -> Result<Marks, MirrorError> {
    let stars = or_empty(mirror.stars().await)?.into_iter().map(|s| s.target).collect();
    let ratings = or_empty(mirror.ratings().await)?.into_iter().map(|r| (r.target, r.stars)).collect();
    let kept_out = or_empty(mirror.exclusions(None).await)?;
    let of = |scope| kept_out.iter().filter(|e| e.scope == scope).map(|e| e.target).collect();
    let (hidden, refused) = (of(ExclusionScope::ShuffleRadio), of(ExclusionScope::Recommendations));
    Ok(Marks { stars, ratings, hidden, refused })
}

pub async fn likes(mirror: &Mirror) -> Result<HashMap<RecordingUid, Feeling>, MirrorError> {
    let all = or_empty(mirror.likes(u32::MAX).await)?;
    Ok(all.into_iter().filter_map(|l| Some((l.recording?, l.feeling))).collect())
}

/// The track that plays an entry now.
fn playable(e: &EntryDto, known: &HashMap<RecordingUid, TrackUid>) -> Option<TrackUid> {
    let waiting = || match e.song {
        SongIs::Silent { recording } => known.get(&recording).copied(),
        _ => None,
    };
    e.track.as_ref().map(|t| t.id).or_else(waiting)
}

fn gaps(entries: &[EntryDto], known: &HashMap<RecordingUid, TrackUid>) -> Vec<Gap> {
    let (mut after, mut gaps) = (0, Vec::new());
    for e in entries {
        if playable(e, known).is_some() {
            after += 1;
        } else if matches!(e.song, SongIs::Unknown { .. }) {
            let title = e.hints.title.clone().unwrap_or_else(|| "A song without a name".to_owned());
            gaps.push(Gap { entry: e.id, title, artist: e.hints.artist.clone().unwrap_or_default(), after });
        }
    }
    gaps
}

/// `known`: a song added without the server has no track yet, so the library's copy of it stands in.
async fn playlists(
    mirror: &Mirror,
    known: &HashMap<RecordingUid, TrackUid>,
) -> Result<(Vec<Playlist>, Vec<FolderDto>), MirrorError> {
    let (list, mut folders) = or_empty(mirror.playlists().await.map(|l| (l.playlists, l.folders)))?;
    let mut out = Vec::with_capacity(list.len());
    for p in list {
        let all = match mirror.playlist(p.id).await {
            Ok(d) => d.entries,
            Err(ReadError::NotFound | ReadError::Api(_)) => Vec::new(),
            Err(ReadError::Mirror(e)) => return Err(e),
        };
        let gaps = gaps(&all, known);
        let (tracks, (places, added)) =
            all.iter().filter_map(|e| Some((playable(e, known)?, (e.id, e.added_at)))).unzip();
        let editable = p.kind.by_hand() && p.access != chorus_domain::playlist::Access::Viewer;
        out.push(Playlist {
            id: p.id,
            name: p.name,
            owner: p.owner,
            tracks,
            places,
            added,
            gaps,
            entries: p.entries,
            editable,
            smart: p.kind == chorus_domain::playlist::PlaylistKind::Smart,
            mine: p.access == chorus_domain::playlist::Access::Owner,
            created_at: p.created_at,
            last_added_at: p.last_added_at,
            folder: p.folder,
        });
    }
    out.sort_by_key(|p| sort_key(&p.name));
    folders.sort_by_key(|f| sort_key(&f.name));
    Ok((out, folders))
}

#[cfg(test)]
mod lent_tests {
    use chorus_domain::id::Uid;
    use serde_json::json;

    use super::*;
    use crate::offline::Pin;

    fn n<T>(i: u128) -> Uid<T> {
        Uid::from_u128(i)
    }

    fn page(of: u128, songs: &[(u128, u32)], lent: &serde_json::Value) -> (ReleaseGroupPage, EditionPage) {
        let (group, edition): (ReleaseGroupUid, ReleaseUid) = (n(of), n(of));
        let head = json!({"id": edition, "group": group, "title": format!("Album {of}"), "credit": [], "media": 1,
            "formats": [], "rank": {"owned_lossless": false, "present_copies": 1, "tracks": songs.len()}});
        let tracks: Vec<_> = songs
            .iter()
            .map(|(id, at)| {
                let (track, recording): (TrackUid, RecordingUid) = (n(*id), n(*id));
                json!({"id": track, "recording": recording, "position": at, "number": at.to_string(),
                       "title": format!("Song {id}"), "credit": []})
            })
            .collect();
        let album = json!({"group": {"id": group, "title": format!("Album {of}"), "credit": [], "secondary_types": [],
            "editions": 1, "default_edition": edition}, "editions": [head.clone()],
            "default": {"edition": edition, "reason": "only_edition", "rule_pick": edition}});
        let edition = json!({"edition": head, "media": [{"position": 1, "tracks": tracks}], "lent": lent});
        (serde_json::from_value(album).unwrap(), serde_json::from_value(edition).unwrap())
    }

    /// The owner's report (2026-12-23): downloading the album left out the song that came first as a single.
    #[test]
    fn an_album_plays_and_downloads_the_song_its_single_has() {
        let track: TrackUid = n(9);
        let (single, on_single) = page(1, &[(9, 1)], &json!([]));
        let (album, on_album) = page(2, &[(3, 1), (4, 3)], &json!([{"disc": 1, "number": 2, "track": track}]));
        let lib = Library::build(&[single, album], &[on_single, on_album], &[]);
        let songs = [n(3), track, n(4)];
        assert_eq!(lib.album(n(2)).unwrap().tracks, songs);
        assert_eq!(Pin::Album(n(2)).tracks(&lib), songs);
        assert_eq!(lib.lent[&(n(2), track)], LentPlace { number: "2".into(), disc: None });
        assert_eq!(lib.track(track).unwrap().album, Some(n(1)), "it is still the single's");
        let artist = Artist { id: n(1), name: "Someone".into(), albums: vec![n(2), n(1)] };
        assert_eq!(lib.artist_tracks(&artist), songs, "once, though both have it");
    }
}
