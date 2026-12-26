//! The library in memory ([`Library`], read from the mirror), in the orders the screens show, so a list is
//! there without asking the disk or the server.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chorus_client_core::cover::Of;
use chorus_client_core::format::artists_of;
use chorus_client_core::heard::Heard;
use chorus_client_core::library::{self, Hit, Library, Marks};
use chorus_client_core::offline::Pin;
use chorus_client_core::sorting::{self, Choice, Keys, Order};
use chorus_client_core::where_is::Shown;
use chorus_domain::id::{RecordingUid, ReleaseGroupUid, ReleaseUid, TrackUid};
use chorus_domain::like::Feeling;
use chorus_domain::queue::ContextRef;
use chorus_domain::shuffle::Algorithm;
use chorus_domain::stream::ProviderId;
use chorus_wire::library::{SongArtistDto, TrackDto};
use chorus_wire::per_user::TargetRef;

use crate::browse::{Browsed, Sorting};
use crate::groups::decade;
use crate::orders::Orders;
use crate::views::{Album, Artist, Credited, Own, Place, Playlist, Song, Taker, Weight, Where};

mod pages;
mod pins;

pub use pages::length;
pub use pins::{pin, pinned};

#[derive(Debug, Clone, Default)]
pub struct Shelf {
    pub library: Arc<Library>,
    /// Every song of the library, once, by title ([`Shown`] says what belongs to it).
    songs: Arc<Vec<TrackUid>>,
    /// By title.
    albums: Arc<Vec<ReleaseGroupUid>>,
    pub loved: Arc<HashSet<RecordingUid>>,
    pub hated: Arc<HashSet<RecordingUid>>,
    /// Stars given, albums and artists starred, things kept out of shuffle.
    pub marks: Arc<Marks>,
    pub here: Arc<HashSet<TrackUid>>,
    pub pins: Arc<Vec<Pin>>,
    /// Songs that were to be kept on this phone and couldn't be downloaded.
    pub missed: Arc<HashSet<RecordingUid>>,
    /// The songs of kept albums, artists and playlists, with the name of what keeps them ([`Shelf::cover_pins`]).
    covered: Arc<HashMap<TrackUid, Arc<str>>>,
    /// What the server downloads now; `None`: this person can't have it download anything.
    pub coming: Option<Arc<HashMap<RecordingUid, Way>>>,
    /// Songs played that the library doesn't hold, by the names the server gave.
    pub strangers: Arc<HashMap<TrackUid, TrackDto>>,
    /// Genres and composers that were opened.
    pub groups: Arc<HashMap<Place, Group>>,
    /// What was played, for the home screen.
    pub heard: Arc<Heard>,
    /// The order each playlist is looked at in, where it isn't its own.
    pub sorts: Arc<Orders>,
    /// How often each song was played; read when a list is sorted by it.
    pub plays: Arc<HashMap<RecordingUid, i64>>,
    /// The person's choice of shuffler.
    pub shuffler: Algorithm,
}

/// How a song's download on the server stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// It waits or runs. `why`: what kept it from coming so far, when it was tried.
    Coming {
        from: Option<ProviderId>,
        why: Option<String>,
    },
    /// Its file is in its folder.
    Filed,
    /// It is in the library, and the copy of it here doesn't say so yet.
    Came,
    Failed(String),
}

/// What the server says is of a genre, or by a composer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub tracks: Vec<TrackUid>,
}

/// A streaming service by the name people know.
pub(crate) fn service(of: ProviderId) -> String {
    match of {
        ProviderId::YtMusic => "YouTube Music",
        ProviderId::YouTube => "YouTube",
        ProviderId::SoundCloud => "SoundCloud",
        ProviderId::Bandcamp => "Bandcamp",
    }
    .to_owned()
}

/// `Place`, in the core's terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playing {
    pub source: ContextRef,
    pub tracks: Vec<TrackUid>,
}

impl Shelf {
    pub fn put(&mut self, library: Library) {
        self.love(&library.likes);
        self.marks = Arc::new(library.marks.clone());
        self.library = Arc::new(library);
        self.albums = Arc::new(self.albums_at(Where::All));
        self.songs = Arc::new(self.on_albums(Where::All, &self.albums));
    }

    fn shown(&self) -> Shown<'_, std::hash::RandomState> {
        Shown { library: &self.library, loved: &self.loved, stars: &self.marks.stars, here: &self.here }
    }

    fn albums_at(&self, at: Where) -> Vec<ReleaseGroupUid> {
        by_title(self.shown().albums(at.into()).map(|a| (a.id, a.title.as_str())))
    }

    fn songs_at(&self, at: Where) -> Vec<TrackUid> {
        self.on_albums(at, &self.albums_at(at))
    }

    /// `albums`: those of this part, by title.
    fn on_albums(&self, at: Where, albums: &[ReleaseGroupUid]) -> Vec<TrackUid> {
        let songs = self.shown().songs(at.into(), albums);
        by_title(songs.into_iter().filter_map(|t| Some((t, self.library.track(t)?.title.as_str()))))
    }

    pub fn love(&mut self, likes: &HashMap<RecordingUid, Feeling>) {
        let with = |feeling| Arc::new(likes.iter().filter(|(_, f)| **f == feeling).map(|(r, _)| *r).collect());
        self.loved = with(Feeling::Love);
        self.hated = with(Feeling::Hate);
    }

    /// The hearts and other marks of `now` in place of those the library was read with.
    pub fn keep_marks(&mut self, now: &Self) {
        self.loved = now.loved.clone();
        self.hated = now.hated.clone();
        self.marks = now.marks.clone();
    }

    pub fn song(&self, id: TrackUid) -> Option<Song> {
        if let Some(t) = self.library.track(id) {
            let album = t.album.and_then(|a| self.library.album(a));
            return Some(Song {
                id: id.to_string(),
                title: t.title.clone(),
                artist: t.credit.clone(),
                album: t.album_title.clone(),
                album_id: t.album.map(|a| a.to_string()),
                cover: album.filter(|a| a.has_cover).and_then(|a| a.edition).or(t.edition).map(|e| e.to_string()),
                number: t.number.clone(),
                disc: t.disc.clone(),
                duration_ms: t.duration_ms.unwrap_or(0),
                loved: self.loved.contains(&t.recording),
                here: self.here.contains(&id),
                pinned: self.pins.contains(&Pin::Track(id)),
                kept_with: self.covered.get(&id).map(ToString::to_string),
                ..self.marked(t.recording, (t.streamed, t.also_streams), t.explicit)
            });
        }
        self.strangers.get(&id).map(|t| self.stranger(t))
    }

    /// Everybody credited on a song, the main artist first.
    pub fn credited(&self, id: TrackUid) -> Vec<Credited> {
        let by = match self.library.track(id) {
            Some(t) => t.by.clone(),
            None => self.strangers.get(&id).map(artists_of).unwrap_or_default(),
        };
        let one = |(i, a): (usize, SongArtistDto)| Credited {
            away: self.marks.is_away(a.id),
            main: i == 0,
            id: a.id.to_string(),
            name: a.name,
        };
        by.into_iter().enumerate().map(one).collect()
    }

    /// The person keeps this song out of what plays by itself: it, its album or its main artist.
    pub fn kept_out(&self, id: TrackUid) -> bool {
        let Some(t) = self.library.track(id) else { return false };
        let on = [
            Some(TargetRef::Recording(t.recording)),
            t.album.map(TargetRef::ReleaseGroup),
            t.by.first().map(|a| TargetRef::Artist(a.id)),
        ];
        on.iter().flatten().any(|on| self.marks.hidden.contains(on))
    }

    /// A song as the library has it, else by the names the server gave.
    pub fn named(&self, t: &TrackDto) -> Song {
        self.song(t.id).unwrap_or_else(|| self.stranger(t))
    }

    fn stranger(&self, t: &TrackDto) -> Song {
        Song {
            id: t.id.to_string(),
            title: t.title.clone(),
            artist: t.artist.clone(),
            album: t.album.clone(),
            album_id: self.library.by_edition.get(&t.album_id).map(ToString::to_string),
            cover: Some(t.album_id.to_string()),
            number: None,
            disc: None,
            duration_ms: t.duration_ms.unwrap_or(0),
            loved: self.loved.contains(&t.recording),
            here: self.here.contains(&t.id),
            pinned: self.pins.contains(&Pin::Track(t.id)),
            kept_with: self.covered.get(&t.id).map(ToString::to_string),
            ..self.marked(t.recording, (t.streamed, t.also_streams), t.explicit)
        }
    }

    fn own(&self, recording: RecordingUid, streams: bool) -> Own {
        match &self.coming {
            Some(coming) if streams => match coming.get(&recording) {
                Some(Way::Coming { .. } | Way::Filed) => Own::Coming,
                Some(Way::Failed(_)) => Own::Failed,
                Some(Way::Came) => Own::No,
                None => Own::Can,
            },
            _ => Own::No,
        }
    }

    /// The songs of several places, each once, in their order.
    pub fn songs_of(&self, places: &[Place]) -> Vec<TrackUid> {
        let mut seen = HashSet::new();
        let all = places.iter().filter_map(|p| self.playing(p)).flat_map(|p| p.tracks);
        all.filter(|t| seen.insert(*t)).collect()
    }

    /// The playlists songs can be added to, the pinned ones and then the one added to last on top; whether each has all of these already.
    pub fn takers(&self, places: &[Place]) -> Vec<Taker> {
        let songs = self.songs_of(places);
        let mut open: Vec<_> = self.library.playlists.iter().filter(|p| p.editable).collect();
        open.sort_by_key(|p| (!p.pinned, std::cmp::Reverse(p.last_added_at.or(p.created_at))));
        let has = |p: &library::Playlist| !songs.is_empty() && songs.iter().all(|t| p.tracks.contains(t));
        open.into_iter().map(|p| Taker { playlist: self.playlist(p), has: has(p) }).collect()
    }

    /// What downloading them would come to.
    pub fn weigh(&self, places: &[Place]) -> Weight {
        let songs = self.rows(&self.songs_of(places));
        Weight {
            songs: count(songs.len()),
            to_server: count(songs.iter().filter(|s| s.own.asks()).count()),
            to_phone: count(songs.iter().filter(|s| !s.here).count()),
        }
    }

    /// Show songs as on their way to the server, or no longer.
    pub fn ask_for(&mut self, songs: &[RecordingUid], on: bool) {
        let Some(coming) = &mut self.coming else { return };
        let coming = Arc::make_mut(coming);
        for song in songs {
            if on {
                coming.insert(*song, Way::Coming { from: None, why: None });
            } else {
                coming.remove(song);
            }
        }
    }

    /// A song's own marks and where it plays `from` (the service it streams from, and the one that has it too); the
    /// rest of the row is filled by the caller.
    fn marked(&self, recording: RecordingUid, from: (Option<ProviderId>, Option<ProviderId>), explicit: bool) -> Song {
        let on = TargetRef::Recording(recording);
        let came = self.coming.as_ref().is_some_and(|c| c.get(&recording) == Some(&Way::Came));
        let from = (from.0.filter(|_| !came), from.1);
        Song {
            streams: from.0.map(service),
            also_streams: from.1.map(service),
            explicit,
            own: self.own(recording, from.0.is_some()),
            hated: self.hated.contains(&recording),
            stars: self.marks.ratings.get(&on).map_or(0, |s| s.get()),
            hidden: self.marks.hidden.contains(&on),
            missed: self.missed.contains(&recording),
            ..Song::default()
        }
    }

    fn rows(&self, tracks: &[TrackUid]) -> Vec<Song> {
        tracks.iter().filter_map(|t| self.song(*t)).collect()
    }

    pub fn cover(&self, hit: Hit) -> Option<String> {
        self.library.cover_of(hit).map(cover_name)
    }

    pub fn album(&self, id: ReleaseGroupUid) -> Option<Album> {
        let a = self.library.album(id)?;
        Some(Album {
            id: id.to_string(),
            title: a.title.clone(),
            artist: a.credit.clone(),
            year: a.year,
            cover: self.cover(Hit::Album(id)),
            songs: count(a.tracks.len()),
            files: count(self.shown().files(&a.tracks)),
            here: self.how_many_here(&a.tracks),
            loved: self.marks.stars.contains(&TargetRef::ReleaseGroup(id)),
            letter: String::new(),
        })
    }

    fn artist(&self, a: &library::Artist) -> Artist {
        Artist {
            id: a.id.to_string(),
            name: a.name.clone(),
            albums: count(a.albums.len()),
            cover: self.cover(Hit::Artist(a.id)),
            here: a.albums.iter().filter_map(|g| self.library.album(*g)).map(|g| self.how_many_here(&g.tracks)).sum(),
            loved: self.marks.stars.contains(&TargetRef::Artist(a.id)),
            letter: String::new(),
        }
    }

    fn playlist(&self, p: &library::Playlist) -> Playlist {
        Playlist {
            id: p.id.to_string(),
            name: p.name.clone(),
            owner: p.owner.clone(),
            songs: p.entries,
            covers: self.covers(&p.tracks),
            editable: p.editable,
            folder: p.folder.filter(|_| p.mine).map(|f| f.to_string()),
            made: p.made(),
            pinned: p.pinned,
            files: count(self.shown().files(&p.tracks)),
            here: self.how_many_here(&p.tracks),
            letter: String::new(),
        }
    }

    fn how_many_here(&self, tracks: &[TrackUid]) -> u32 {
        // Most phones keep a small part: nothing to count then.
        if self.here.is_empty() { 0 } else { count(tracks.iter().filter(|t| self.here.contains(t)).count()) }
    }

    /// What plays without the server, by title.
    fn here_tracks(&self) -> Vec<TrackUid> {
        self.songs_at(Where::Phone)
    }

    /// The rows of the list of songs that are drawn differently than in `before`.
    pub fn changed(&self, before: &Self) -> Vec<Song> {
        let marks = |s: &Self, t: TrackUid| {
            let recording = s.library.track(t).map(|song| song.recording)?;
            let on = TargetRef::Recording(recording);
            let (loved, hated) = (s.loved.contains(&recording), s.hated.contains(&recording));
            let own = s.library.track(t).map(|song| s.own(recording, song.streamed.is_some()));
            let here = (
                s.here.contains(&t),
                s.pins.contains(&Pin::Track(t)),
                s.covered.contains_key(&t),
                s.missed.contains(&recording),
            );
            Some((loved, hated, here, own, s.marks.ratings.get(&on).copied(), s.marks.hidden.contains(&on)))
        };
        let known: HashSet<_> = self.songs.iter().collect();
        // One that isn't of the library, yet on this phone.
        let loose = self.here.union(&before.here).filter(|t| !known.contains(t));
        self.songs
            .iter()
            .chain(loose)
            .filter(|t| marks(self, **t) != marks(before, **t))
            .filter_map(|t| self.song(*t))
            .collect()
    }

    /// The covers of the first four albums among `tracks`.
    pub fn covers(&self, tracks: &[TrackUid]) -> Vec<String> {
        self.covers_of(tracks.iter().map(|t| Hit::Track(*t)))
    }

    /// Four covers from all over `all`: groups that begin with the same albums don't look the same.
    pub fn covers_across(&self, all: &[Hit]) -> Vec<String> {
        let step = (all.len() / 4).max(1);
        self.covers_of((0..step).flat_map(|from| all.iter().skip(from).step_by(step)).copied())
    }

    fn covers_of(&self, hits: impl Iterator<Item = Hit>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for hit in hits {
            if let Some(c) = self.cover(hit)
                && !out.contains(&c)
            {
                out.push(c);
            }
            if out.len() == 4 {
                break;
            }
        }
        out
    }

    pub fn albums(&self, how: &Sorting, at: Where) -> Vec<Album> {
        self.drawn(how, &self.albums_at(at))
    }

    /// The `n` albums added last: only these are drawn, as the home page waits for them.
    pub fn newest(&self, n: usize) -> Vec<Album> {
        let shown = self.shown();
        let mut all: Vec<_> = shown.albums(Where::All.into()).map(|a| (a.added, a.id, a.title.as_str())).collect();
        all.sort_unstable_by_key(|(added, ..)| std::cmp::Reverse(*added));
        // Of those added at once, the title says which stay.
        if let Some(last) = n.checked_sub(1).and_then(|i| all.get(i)).map(|(added, ..)| *added) {
            all.retain(|(added, ..)| *added >= last);
        }
        let mut rows = self.drawn(&Sorting::default(), &by_title(all.into_iter().map(|(_, id, title)| (id, title))));
        rows.truncate(n);
        rows
    }

    fn drawn(&self, how: &Sorting, albums: &[ReleaseGroupUid]) -> Vec<Album> {
        let all: Vec<_> = albums.iter().filter_map(|id| self.library.album(*id)).collect();
        let keys = |a: &&library::Album| Keys::of_album(a);
        let rows = Browsed::Albums.sorted(how, &all, keys, |a, letter| Some(Album { letter, ..self.album(a.id)? }));
        rows.into_iter().flatten().collect()
    }

    pub fn artists(&self, how: &Sorting, at: Where) -> Vec<Artist> {
        let keys = |a: &library::Artist| Keys {
            artist: Some(a.sorts_as.clone()),
            songs: i64::try_from(a.albums.len()).ok(),
            ..Keys::default()
        };
        let draw = |a: &library::Artist, letter| Artist { letter, ..self.artist(a) };
        Browsed::Artists.sorted(how, &self.shown().artists(at.into()), keys, draw)
    }

    /// Every one, wherever its songs are: one that left the list with its first streamed song looked lost.
    pub fn playlists(&self, how: &Sorting) -> Vec<Playlist> {
        // The pinned ones stand over the letters, so none leads to them.
        let draw = |p: &library::Playlist, letter: String| {
            let letter = if p.pinned { String::new() } else { letter };
            Playlist { letter, ..self.playlist(p) }
        };
        let all: Vec<_> = self.library.playlists.iter().collect();
        let mut out = Browsed::Playlists.sorted(how, &all, |p| Keys::of_playlist(p), |p, letter| draw(p, letter));
        out.sort_by_key(|p| !p.pinned);
        out
    }

    pub fn songs(&self, how: &Sorting, at: Where) -> Vec<Song> {
        let all: Vec<_> = self.songs_at(at).iter().filter_map(|t| self.library.track(*t)).collect();
        let keys = |t: &&library::Track| {
            let stars = self.marks.ratings.get(&TargetRef::Recording(t.recording));
            Keys { rating: stars.map(|s| i64::from(s.get())), ..Keys::of_track(t, &self.library) }
        };
        let rows = Browsed::Songs.sorted(how, &all, keys, |t, letter| Some(Song { letter, ..self.song(t.id)? }));
        rows.into_iter().flatten().collect()
    }

    /// Where each playable song of `p` stands in the order it is looked at in.
    pub fn in_order(&self, p: &library::Playlist) -> Vec<usize> {
        let Some(choice) = self.sorts.get(&p.id) else { return (0..p.tracks.len()).collect() };
        let keys = |(i, t): (usize, &TrackUid)| {
            let Some(song) = self.library.track(*t) else { return Keys::default() };
            let stars = self.marks.ratings.get(&TargetRef::Recording(song.recording));
            Keys {
                added: p.added.get(i).map(|at| at.0),
                plays: self.plays.get(&song.recording).copied(),
                rating: stars.map(|s| i64::from(s.get())),
                ..Keys::of_track(song, &self.library)
            }
        };
        sorting::order(&p.tracks.iter().enumerate().map(keys).collect::<Vec<_>>(), *choice)
    }

    fn loved_tracks(&self) -> Vec<TrackUid> {
        let loved = self.loved.iter().filter_map(|r| self.library.by_recording.get(r)).copied();
        by_title(loved.filter_map(|t| Some((t, self.library.track(t)?.title.as_str()))))
    }

    /// The songs of `place` and what the queue calls it; `None` when it isn't in the library any more.
    pub fn playing(&self, place: &Place) -> Option<Playing> {
        let hit = |hit| self.library.hit_tracks(hit);
        let (source, tracks) = match place {
            Place::Album { id } => {
                let id = id.parse().ok()?;
                (ContextRef::AlbumGroup { id }, hit(Hit::Album(id)))
            }
            Place::Artist { id } => {
                let id = id.parse().ok()?;
                (ContextRef::Artist { id }, hit(Hit::Artist(id)))
            }
            Place::Playlist { id } => {
                let id = id.parse().ok()?;
                let tracks =
                    self.library.playlist(id).map(|p| self.in_order(p).into_iter().map(|i| p.tracks[i]).collect());
                (ContextRef::Playlist { id }, tracks.unwrap_or_default())
            }
            Place::Songs => (ContextRef::Library { whole: false }, self.songs.to_vec()),
            Place::Here => (ContextRef::Tracks, self.here_tracks()),
            Place::Loved => (ContextRef::Liked, self.loved_tracks()),
            // Its order is what it is about: played as it comes.
            Place::Month => (ContextRef::Tracks, self.heard.songs.iter().map(|h| h.track.id).collect()),
            Place::Song { id } => (ContextRef::Tracks, vec![id.parse().ok()?]),
            Place::Picked { ids } => (ContextRef::Tracks, ids.iter().filter_map(|id| id.parse().ok()).collect()),
            Place::Genre { .. } | Place::Composer { .. } | Place::Series { .. } => {
                (ContextRef::Tracks, self.groups.get(place)?.tracks.clone())
            }
            Place::Edition { id, .. } => {
                (ContextRef::Album { id: id.parse().ok()? }, self.groups.get(place)?.tracks.clone())
            }
            Place::Decade { from } => {
                let albums = self.decade(*from).into_iter().filter_map(|a| self.library.album(a));
                (ContextRef::Tracks, albums.flat_map(|a| a.tracks.iter().copied()).collect())
            }
            Place::Label { name } => {
                let albums = self.on_label(name).into_iter().filter_map(|a| self.library.album(a));
                (ContextRef::Tracks, albums.flat_map(|a| a.tracks.iter().copied()).collect())
            }
        };
        (!tracks.is_empty()).then_some(Playing { source, tracks })
    }

    /// The albums of ten years, the oldest first.
    pub fn decade(&self, from: i32) -> Vec<ReleaseGroupUid> {
        let all = self.albums.iter().filter_map(|a| Some((self.library.album(*a)?.year?, *a)));
        // Stable: by title within a year.
        let mut years: Vec<_> = all.filter(|(year, _)| decade(*year) == from).collect();
        years.sort_by_key(|(year, _)| *year);
        years.into_iter().map(|(_, a)| a).collect()
    }

    /// The albums on a label, the latest first and those of no known year last.
    pub fn on_label(&self, name: &str) -> Vec<ReleaseGroupUid> {
        let all = self.albums.iter().filter_map(|a| self.library.album(*a));
        // Stable: by title within a year.
        let mut on: Vec<_> = all.filter(|a| a.labels.iter().any(|l| l == name)).map(|a| (a.year, a.id)).collect();
        on.sort_by_key(|(year, _)| std::cmp::Reverse(*year));
        on.into_iter().map(|(_, a)| a).collect()
    }

    /// `n` albums by chance; the same ones for the same `seed`.
    pub fn some_albums(&self, seed: u64, n: usize) -> Vec<Album> {
        use std::hash::BuildHasher;
        let by = std::hash::BuildHasherDefault::<std::hash::DefaultHasher>::default();
        let mut ids = self.albums.to_vec();
        ids.sort_by_cached_key(|id| (by.hash_one((seed, id)), *id));
        ids.truncate(n);
        ids.into_iter().filter_map(|id| self.album(id)).collect()
    }

    /// `away`: what plays without the server comes first.
    pub fn found(&self, hits: Vec<Hit>, away: bool) -> crate::views::Found {
        let mut found = crate::views::Found::default();
        for hit in hits {
            match hit {
                Hit::Artist(a) => found.artists.extend(self.library.artist(a).map(|a| self.artist(a))),
                Hit::Album(g) => found.albums.extend(self.album(g)),
                Hit::Playlist(p) => found.playlists.extend(self.library.playlist(p).map(|p| self.playlist(p))),
                Hit::Track(t) => found.songs.extend(self.song(t)),
            }
        }
        if away {
            found.artists.sort_by_key(|a| a.here == 0);
            found.albums.sort_by_key(|a| a.here == 0);
            found.playlists.sort_by_key(|p| p.here == 0);
            found.songs.sort_by_key(|s| !s.here);
        }
        found
    }
}

/// An edition's cover is its id; an artist's portrait `<artist>/<edition standing in>`.
fn cover_name(of: Of) -> String {
    match of {
        Of::Edition(e) => e.to_string(),
        Of::Artist { artist, otherwise } => format!("{artist}/{otherwise}"),
    }
}

/// [`cover_name`], read back.
pub fn cover_of(name: &str) -> Option<Of> {
    match name.split_once('/') {
        None => name.parse::<ReleaseUid>().ok().map(Of::Edition),
        Some((a, e)) => Some(Of::Artist { artist: a.parse().ok()?, otherwise: e.parse().ok()? }),
    }
}

/// In the order of their titles, as the lists have them; the same titles always in the same order.
fn by_title<'a, T: Copy + Ord>(rows: impl Iterator<Item = (T, &'a str)>) -> Vec<T> {
    let mut rows: Vec<(T, &str)> = rows.collect();
    rows.sort_unstable();
    let keys: Vec<Keys> =
        rows.iter().map(|(_, title)| Keys { title: Some((*title).into()), ..Keys::default() }).collect();
    let by = Choice { by: Order::Title, reversed: false };
    sorting::order(&keys, by).into_iter().map(|i| rows[i].0).collect()
}

/// With a large first letter, to begin a line.
pub fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

pub fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
pub mod tests {
    use chorus_domain::id::Uid;
    use chorus_domain::time::UnixMs;

    use super::*;
    use crate::views::Page;

    fn n<T>(i: u128) -> Uid<T> {
        Uid::from_u128(i)
    }

    /// Two albums; the second one holds the first one's song again.
    pub fn shelf() -> Shelf {
        let mut library = Library::default();
        for (track, recording, title, album) in [(1, 1, "The Zebra", 1), (2, 2, "apple", 1), (3, 1, "The Zebra", 2)] {
            library.tracks.insert(
                n(track),
                library::Track {
                    id: n(track),
                    recording: n(recording),
                    title: title.into(),
                    credit: "Someone".into(),
                    by: vec![SongArtistDto { id: n(1), name: "Someone".into() }],
                    album: Some(n(album)),
                    album_title: format!("Album {album}"),
                    number: None,
                    disc: None,
                    duration_ms: Some(60_000),
                    streamed: None,
                    also_streams: None,
                    explicit: false,
                    edition: None,
                },
            );
            library.by_recording.entry(n(recording)).or_insert(n(track));
        }
        for (id, year, tracks) in [(1, 1999, vec![n(1), n(2)]), (2, 2007, vec![n(3)])] {
            library.albums.insert(
                n(id),
                library::Album {
                    id: n(id),
                    title: format!("Album {id}"),
                    credit: "Someone".into(),
                    year: Some(year),
                    edition: Some(n(id)),
                    has_cover: true,
                    tracks,
                    added: None,
                    lossless: false,
                    owned: true,
                    labels: vec!["Quay".into(), format!("Harbour {id}")],
                },
            );
        }
        library.artists.push(library::Artist {
            id: n(1),
            name: "Someone".into(),
            sorts_as: "Someone".into(),
            albums: vec![n(2), n(1)],
        });
        library.likes.insert(n(2), Feeling::Love);
        library.likes.insert(n(1), Feeling::Hate);
        let mut shelf = Shelf::default();
        shelf.put(library);
        shelf
    }

    #[test]
    fn everybody_on_a_song_can_be_turned_away_and_the_main_one_takes_it_along() {
        let mut s = shelf();
        let mut library = (*s.library).clone();
        let guest = SongArtistDto { id: n(7), name: "Guest".into() };
        library.tracks.get_mut(&n(1)).unwrap().by.push(guest);
        s.put(library);
        let turned_away = |s: &mut Shelf, artist| {
            s.marks = Arc::new(Marks { hidden: [TargetRef::Artist(artist)].into(), ..Marks::default() });
            let all = s.credited(n(1));
            (all.iter().map(|a| (a.name.clone(), a.main, a.away)).collect::<Vec<_>>(), s.kept_out(n(1)))
        };
        let (one, two) = ("Someone".to_owned(), "Guest".to_owned());
        assert_eq!(turned_away(&mut s, n(1)), (vec![(one.clone(), true, true), (two.clone(), false, false)], true));
        assert_eq!(turned_away(&mut s, n(7)), (vec![(one, true, false), (two, false, true)], false));
    }

    fn by(order: &str) -> Sorting {
        Sorting { by: order.into(), reversed: false }
    }

    #[test]
    fn a_failed_change_of_pins_leaves_what_was_kept_before() {
        let (first, second, loved) = (Pin::Album(n(1)), Pin::Album(n(2)), Pin::Loved);
        let mut s = shelf();
        s.pin(&[second, loved], true);
        let held = s.pin(&[first, second], true);
        s.unpin(&[first, second], &held);
        assert_eq!(*s.pins, [loved, second]);
        let held = s.pin(&[first, second], false);
        assert_eq!(*s.pins, [loved]);
        s.unpin(&[first, second], &held);
        assert_eq!(*s.pins, [loved, second], "the first was never kept");
    }

    #[test]
    fn a_song_on_two_albums_is_listed_once_whatever_the_case() {
        let titles: Vec<_> = shelf().songs(&Sorting::default(), Where::All).into_iter().map(|s| s.title).collect();
        assert_eq!(titles, ["apple", "The Zebra"]);
    }

    #[test]
    fn the_newest_albums_are_the_first_of_the_whole_list() {
        let mut library = Library::clone(&shelf().library);
        for (id, title, added) in [(3, "Zoo", Some(9)), (4, "Ark", Some(5)), (5, "Bay", Some(5)), (6, "Old", None)] {
            let album = library::Album {
                id: n(id),
                title: title.into(),
                added: added.map(chorus_domain::time::UnixMs),
                ..library.albums[&n(1)].clone()
            };
            library.albums.insert(n(id), album);
        }
        let mut s = shelf();
        s.put(library);
        let whole = s.albums(&Sorting::default(), Where::All);
        for few in 0..=whole.len() + 1 {
            assert_eq!(s.newest(few), whole[..few.min(whole.len())], "{few}");
        }
    }

    #[test]
    fn what_is_here_is_counted_and_only_changed_rows_are_told() {
        let before = shelf();
        let mut now = before.clone();
        now.here = Arc::new(HashSet::from([n(2)]));
        let titles = |songs: Vec<Song>| songs.into_iter().map(|s| s.title).collect::<Vec<_>>();
        assert_eq!(titles(now.changed(&before)), ["apple"]);
        assert_eq!(now.changed(&now), []);
        let here: Vec<_> = now.albums(&by("title"), Where::All).into_iter().map(|a| (a.here, a.songs)).collect();
        assert_eq!(here, [(1, 2), (0, 1)]);
        assert_eq!(now.artists(&Sorting::default(), Where::All)[0].here, 1);
        assert_eq!(titles(now.page(&Place::Here).unwrap().songs), ["apple"]);
        // A heart on a song that is on two albums: one row.
        now.love(&HashMap::from([(n(1), Feeling::Love), (n(2), Feeling::Love)]));
        assert_eq!(titles(now.changed(&before)), ["apple", "The Zebra"]);
    }

    #[test]
    fn a_song_that_could_not_be_downloaded_says_so_on_every_album() {
        let before = shelf();
        let mut now = before.clone();
        now.missed = Arc::new(HashSet::from([n(1)]));
        assert_eq!(
            now.changed(&before).into_iter().map(|s| (s.title, s.missed)).collect::<Vec<_>>(),
            [("The Zebra".to_owned(), true)]
        );
        assert!(now.song(n(1)).unwrap().missed && now.song(n(3)).unwrap().missed && !now.song(n(2)).unwrap().missed);
    }

    #[test]
    fn pages_say_what_they_are() {
        let s = shelf();
        let album = Place::Album { id: n::<()>(1).to_string() };
        let page = s.page(&album).unwrap();
        assert_eq!((page.title.as_str(), page.facts.as_str()), ("Album 1", "1999 · 2 songs · 2 min"));
        assert_eq!(page.by_id, Some(n::<()>(1).to_string()));
        assert_eq!(page.songs.len(), 2);
        let artist = s.page(&Place::Artist { id: n::<()>(1).to_string() }).unwrap();
        assert_eq!(artist.albums.iter().map(|a| a.year).collect::<Vec<_>>(), [Some(2007), Some(1999)]);
        let loved = s.page(&Place::Loved).unwrap();
        assert_eq!(
            loved.songs.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(),
            ["apple"],
            "a hated song isn't loved"
        );
        assert_eq!(s.page(&Place::Album { id: n::<()>(9).to_string() }), None);
    }

    #[test]
    fn picked_songs_play_in_the_order_they_were_picked() {
        let ids = [2, 1].map(|i| n::<()>(i).to_string()).to_vec();
        let picked = Place::Picked { ids };
        assert_eq!(shelf().playing(&picked).unwrap().tracks, [n(2), n(1)]);
        assert_eq!((shelf().page(&picked), pin(&picked)), (None, None));
        assert_eq!(shelf().playing(&Place::Picked { ids: Vec::new() }).map(|p| p.tracks), None);
    }

    #[test]
    fn a_decade_and_an_opened_genre_have_pages() {
        let mut s = shelf();
        let nineties = s.page(&Place::Decade { from: 1990 }).unwrap();
        assert_eq!((nineties.title.as_str(), nineties.albums.len(), nineties.songs.len()), ("1990s", 1, 2));
        // A label lists its albums the latest first, and an album names its labels.
        let label = |name: &str| s.page(&Place::Label { name: name.into() }).unwrap();
        let quay = label("Quay");
        assert_eq!((quay.title.as_str(), quay.songs.len()), ("Quay", 3));
        assert_eq!(quay.albums.iter().map(|a| a.year).collect::<Vec<_>>(), [Some(2007), Some(1999)]);
        assert_eq!((label("Harbour 1").albums.len(), label("Elsewhere").albums.len()), (1, 0));
        assert_eq!(s.page(&Place::Album { id: n::<()>(1).to_string() }).unwrap().labels, ["Quay", "Harbour 1"]);
        let genre = Place::Genre { id: "g".into() };
        assert_eq!(s.page(&genre), None, "not read yet");
        let tracks = vec![n(1), n(2), n(3)];
        s.groups = Arc::new(HashMap::from([(genre.clone(), Group { name: "Ambient".into(), tracks })]));
        let page = s.page(&genre).unwrap();
        assert_eq!((page.title.as_str(), page.albums.len(), page.songs.len()), ("Ambient", 2, 3));
        assert_eq!(page.by_id, None);
        // A composer leads to their page as an artist only where they have one.
        let (sings, writes) = (n::<()>(1).to_string(), n::<()>(77).to_string());
        let wrote = |id: &String| Place::Composer { id: id.clone() };
        let of = |name: &str| Group { name: name.into(), tracks: vec![n(1)] };
        s.groups = Arc::new(HashMap::from([(wrote(&sings), of("Someone")), (wrote(&writes), of("Nobody"))]));
        assert_eq!(s.page(&wrote(&sings)).unwrap().by_id, Some(sings));
        assert_eq!(s.page(&wrote(&writes)).unwrap().by_id, None);
    }

    #[test]
    fn a_playlists_songs_have_their_entries_beside_them_where_they_can_be_taken_out() {
        let mut library = (*shelf().library).clone();
        let list = |id, editable| library::Playlist {
            id: n(id),
            name: "Mix".into(),
            owner: "me".into(),
            // 9 isn't in the library: no row, and no entry for one.
            tracks: vec![n(1), n(9), n(2), n(1)],
            places: vec![n(21), n(22), n(23), n(24)],
            added: Vec::new(),
            guesses: HashSet::from([n(23)]),
            gaps: vec![library::Gap {
                entry: n(25),
                title: "Lost".into(),
                artist: String::new(),
                after: 2,
                lookup: Some(chorus_domain::link::StreamLookup::NoResult),
                gone: false,
            }],
            entries: 5,
            editable,
            mine: editable,
            pinned: false,
            kind: chorus_domain::playlist::PlaylistKind::Static,
            created_at: None,
            last_added_at: None,
            folder: None,
            follows: None,
        };
        library.playlists = vec![list(1, true), list(2, false)];
        let mut s = Shelf::default();
        s.put(library);
        let page = |id: u128| s.page(&Place::Playlist { id: n::<()>(id).to_string() }).unwrap();
        let (own, shared) = (page(1), page(2));
        assert_eq!(own.songs.len(), 3);
        assert_eq!(own.entries, [21, 23, 24].map(|e| n::<()>(e).to_string()));
        assert!(own.mine && !shared.mine && shared.entries.is_empty());
        assert_eq!((&own.guesses[..], &shared.guesses[..]), (&[1][..], &[1][..]), "its place among the songs shown");
        let lost = |p: &Page| p.gaps.iter().map(|g| (g.entry.is_some(), g.at)).collect::<Vec<_>>();
        assert_eq!(
            (lost(&own), lost(&shared)),
            (vec![(true, 1)], vec![(false, 1)]),
            "after the one song shown before it"
        );
        assert!(own.facts.starts_with("4 songs · 1 not found · "), "{}", own.facts);
        assert_eq!(own.gaps[0].why, "No service has it");
        // A best guess the mirror has no album of still has its cover.
        let mut library = (*s.library).clone();
        library.outside.insert(
            n(9),
            library::Track { id: n(9), album: None, edition: Some(n(77)), ..library.tracks[&n(1)].clone() },
        );
        s.put(library);
        let own = s.page(&Place::Playlist { id: n::<()>(1).to_string() }).unwrap();
        assert_eq!((own.songs.len(), own.songs[1].cover.clone()), (4, Some(n::<()>(77).to_string())));
    }

    fn mix(id: u128, tracks: Vec<TrackUid>) -> library::Playlist {
        library::Playlist {
            id: n(id),
            name: "Mix".into(),
            owner: "me".into(),
            places: (1..).map(n).take(tracks.len()).collect(),
            entries: count(tracks.len()),
            tracks,
            added: Vec::new(),
            guesses: HashSet::new(),
            gaps: Vec::new(),
            editable: true,
            mine: true,
            pinned: false,
            kind: chorus_domain::playlist::PlaylistKind::Static,
            created_at: None,
            last_added_at: None,
            folder: None,
            follows: None,
        }
    }

    /// Three of one name; the two with songs that only stream had left the list, and the empty one stood there alone
    /// (owner, 2026-12-26).
    #[test]
    fn whatever_can_be_added_to_is_in_the_list() {
        let mut library = (*shelf().library).clone();
        for t in library.tracks.values_mut() {
            t.streamed = Some(chorus_domain::stream::ProviderId::YtMusic);
        }
        library.playlists = vec![mix(1, vec![n(1), n(2)]), mix(2, Vec::new()), mix(3, vec![n(2)])];
        let mut s = Shelf::default();
        s.put(library);
        let mut listed: Vec<_> = s.playlists(&by("name")).into_iter().map(|p| (p.id, p.songs, p.here)).collect();
        let mut open: Vec<_> = s.takers(&[]).into_iter().map(|t| (t.playlist.id, t.playlist.songs, 0)).collect();
        listed.sort();
        open.sort();
        assert_eq!((listed.len(), &listed), (3, &open));
    }

    #[test]
    fn a_pinned_playlist_stands_first_in_every_order_and_where_songs_are_added() {
        let mut library = (*shelf().library).clone();
        library.playlists = ["Apple", "Berry", "Cherry", "Date"]
            .iter()
            .zip(1..)
            .map(|(name, id)| library::Playlist {
                name: (*name).to_owned(),
                pinned: id == 3,
                last_added_at: Some(UnixMs(100 - i64::try_from(id).unwrap())),
                ..mix(id, Vec::new())
            })
            .collect();
        let mut s = Shelf::default();
        s.put(library);
        let names = |by_what: &str, back: bool| {
            let how = Sorting { reversed: back, ..by(by_what) };
            s.playlists(&how).into_iter().map(|p| p.name).collect::<Vec<_>>()
        };
        assert_eq!(names("title", false), ["Cherry", "Apple", "Berry", "Date"]);
        assert_eq!(names("title", true), ["Cherry", "Date", "Berry", "Apple"]);
        assert_eq!(s.playlists(&by("title"))[0].letter, "", "no letter leads to it");
        let takers: Vec<_> = s.takers(&[]).into_iter().map(|t| t.playlist.name).collect();
        assert_eq!(takers, ["Cherry", "Apple", "Berry", "Date"]);
    }

    #[test]
    fn a_kept_playlist_keeps_what_was_added_to_it_since() {
        let mut library = (*shelf().library).clone();
        library.playlists = vec![mix(1, vec![n(2)])];
        let kept = pin(&Place::Playlist { id: n::<()>(1).to_string() }).unwrap();
        assert_eq!(kept.tracks(&library), [n(2)]);
        library.playlists[0].tracks = vec![n(3), n(2)];
        assert_eq!(kept.tracks(&library), [n(3), n(2)]);
    }

    #[test]
    fn chance_picks_the_same_albums_for_the_same_seed() {
        let s = shelf();
        assert_eq!(s.some_albums(7, 24), s.some_albums(7, 24));
        assert_eq!((s.some_albums(7, 24).len(), s.some_albums(7, 1).len()), (2, 1));
        let first = |seed| s.some_albums(seed, 1)[0].id.clone();
        assert!((0..50).any(|seed| first(seed) != first(0)), "another seed picks others");
    }

    #[test]
    fn a_song_the_library_does_not_hold_has_the_servers_names_and_its_own_album() {
        let track = |id: u128, album: u128| {
            serde_json::from_value::<TrackDto>(serde_json::json!({
                "id": n::<()>(id), "recording": n::<()>(id), "title": "Loner", "artist": "Burial",
                "artist_id": null, "album": "Antidawn", "album_id": n::<()>(album), "disc": null, "number": null,
                "year": null, "duration_ms": 1000, "codec": "opus", "bitrate_kbps": null, "stream_url": null,
            }))
            .unwrap()
        };
        let mut library = (*shelf().library).clone();
        library.by_edition.insert(n(1), n(1));
        let mut s = Shelf::default();
        s.put(library);
        let stranger = s.named(&track(9, 8));
        assert_eq!((stranger.title.as_str(), stranger.album_id), ("Loner", None));
        assert_eq!(s.named(&track(9, 1)).album_id, Some(n::<()>(1).to_string()));
        assert_eq!(s.named(&track(1, 8)).title, "The Zebra", "the library's own names come first");
    }

    #[test]
    fn orders_and_covers() {
        let s = shelf();
        let years: Vec<_> = s.albums(&by("year"), Where::All).into_iter().map(|a| a.year).collect();
        assert_eq!(years, [Some(2007), Some(1999)]);
        let titles =
            |how: &Sorting| s.songs(how, Where::All).into_iter().map(|s| (s.letter, s.title)).collect::<Vec<_>>();
        assert_eq!(titles(&by("title")), [("A".into(), "apple".into()), ("T".into(), "The Zebra".to_owned())]);
        assert!(titles(&by("length")).iter().all(|(letter, _)| letter.is_empty()));
        let of = Of::Artist { artist: n(4), otherwise: n(5) };
        assert_eq!(cover_of(&cover_name(of)), Some(of));
        assert_eq!(cover_of("../etc"), None);
    }
}
