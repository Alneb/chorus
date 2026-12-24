//! A radio in the user's own queue (docs/design/RADIO.md): it starts around something, the next songs stay, and
//! those after them follow what is heard and skipped. The rules are `chorus_domain::radio`'s; here the library,
//! the map of music and the user's plays become its world, and its plan becomes queue entries.
//!
//! The queue stays a queue: a person can move, add and take out songs as in any other. The radio only ever takes
//! away songs it placed itself.

mod world;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use chorus_domain::entity::Artist;
use chorus_domain::id::{Id, TrackUid, UserId};
use chorus_domain::playlist::EntryHints;
use chorus_domain::queue::{Entry, EntryId, Queue, QueueOp};
use chorus_domain::radio::{self, Controls, FIXED, GenreWent, Known, Pick, RadioFrom, Reason, SHOWN, Step, Went};
use chorus_domain::time::UnixMs;
use chorus_metadata::map::{MapArtist, MusicMap};
use chorus_store::{HiddenThing, Named, PlayedThrough, RadioArtist, Store, StoredQueue};
use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};
use uuid::Uuid;

use self::world::{Here, days_ago, first_song};
use crate::discover::hits::{Wished, sign_found};
use crate::discover::identify::Identified;
use crate::error::{Result, ServiceError};
use crate::library::{Library, fresh_seed};
use crate::playlists::Finder;
use crate::queue::Queue as PlayQueue;
use crate::recommend::Recommend;
use crate::services::{area, write};

const DAY_MS: i64 = 86_400_000;
/// Main artists a playlist or genre starts from, and songs of a queue that say how it goes on.
const STARTS: u32 = 12;
/// Songs by artists the library doesn't have, looked for at a time; and how few artists of new music may be left before more are.
const STOCKED: usize = 6;
const STOCK_LOW: usize = 9;
/// Songs of a mix that stands in for a radio.
const MIX: usize = 100;
/// How far back plays say something of an artist.
const LEARNS_FROM_DAYS: i64 = 270;

area!(
    /// The user's radio, and what it has learned.
    Radio,
    radio
);

/// What a radio started from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadioOf {
    pub kind: RadioFrom,
    pub item: Uuid,
    pub name: String,
}

/// A song the radio placed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Placed {
    entry: EntryId,
    track: TrackUid,
    recording: i64,
    back: bool,
    why: Reason,
    known: Known,
}

/// What is kept of a user (`radio.body`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    /// The one the queue plays, or played last.
    running: Option<Running>,
    /// One just planned: it runs from when the queue plays its songs, which the app that asked for it sees to like
    /// for any other list.
    planned: Option<Running>,
}

/// A radio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Running {
    of: RadioOf,
    controls: Controls,
    seed: u64,
    since: UnixMs,
    /// Every song it placed that wasn't replaced by another before it was near.
    placed: Vec<Placed>,
    /// Artists of the map whose song was looked for already.
    looked_for: Vec<String>,
    /// Little new music was left when it last placed songs, and there are artists to look for.
    #[serde(default)]
    low: bool,
    /// The user ended it; the queue doesn't go on after this entry.
    ended_at: Option<EntryId>,
}

/// A song of the radio that is still to come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadioSong {
    pub entry: EntryId,
    pub why: Reason,
    pub known: Known,
    /// It stays whatever is said of the songs before it.
    pub fixed: bool,
}

/// A radio to play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub of: RadioOf,
    pub controls: Controls,
    pub tracks: Vec<TrackUid>,
}

/// The radio as a client shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadioNow {
    pub of: RadioOf,
    pub controls: Controls,
    pub songs: Vec<RadioSong>,
}

/// What a user's plays and words say of an artist.
#[derive(Debug, Clone, PartialEq)]
pub struct LearnedArtist {
    pub artist: Id<Artist>,
    pub name: String,
    pub lean: f64,
    pub heard: u32,
    pub skipped: u32,
    /// 1 more, -1 less: set by hand.
    pub say: i8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LearnedGenre {
    pub name: String,
    pub lean: f64,
    pub heard: u32,
    pub skipped: u32,
    pub say: i8,
}

/// The page of what was learned.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Learned {
    pub artists: Vec<LearnedArtist>,
    pub genres: Vec<LearnedGenre>,
    pub hidden: Vec<HiddenThing>,
}

/// The map, shared by the server's parts.
pub type Map = Arc<dyn MusicMap>;

impl Radio<'_> {
    /// Plan a radio around a song, album, artist, playlist or genre: its songs, for the app to play like any list. It
    /// runs once the queue has them.
    /// `None`: nothing near it is known.
    pub async fn plan(
        &self,
        map: Option<&Map>,
        user: UserId,
        item: Uuid,
        controls: Option<Controls>,
        with: Finder<'_>,
    ) -> Result<Option<Planned>> {
        let now = with.now;
        let named = self.store.named(&[item]).await?;
        let from = *named.get(&item).ok_or(ServiceError::NotFound("item"))?;
        let guest = self.store.is_guest(user).await?;
        // Albums, artists and genres are the library's (design/GUESTS.md).
        if guest && !matches!(from, Named::Track(_) | Named::Playlist(_)) {
            return Err(ServiceError::NotFound("item"));
        }
        let kind = match from {
            Named::Track(_) => RadioFrom::Song,
            Named::Album(_) => RadioFrom::Album,
            Named::Artist(_) => RadioFrom::Artist,
            Named::Playlist(_) => RadioFrom::Playlist,
            Named::Genre(_) => RadioFrom::Genre,
        };
        let of = RadioOf { kind, item, name: self.store.name_of(user, from).await? };
        let mut kept = self.kept(user).await?;
        let controls = controls.or_else(|| Some(kept.running.as_ref()?.controls)).unwrap_or_default().checked();
        let seed = fresh_seed().0;
        let Some((here, first)) = self.begun(map, user, from, seed, with).await? else {
            if guest {
                return Ok(None);
            }
            // Nothing known around it, and no service that has more: a mix of what is alike, that nothing steers.
            let mix = Recommend { store: self.store }.mix_around(user, from, MIX, None).await?;
            let tracks: Vec<TrackUid> = mix.tracks.iter().map(|t| t.uid).collect();
            return Ok((!tracks.is_empty()).then_some(Planned { of, controls, tracks }));
        };
        let picks = opening(&here, first, &of.name, controls, seed);
        let tracks: Vec<TrackUid> = picks.iter().map(|p| here.songs[p.song].1).collect();
        let mut planned = Running::new(of, controls, seed, now);
        planned.place(
            &here,
            &picks,
            &tracks.iter().map(|t| Entry { id: EntryId::NONE, track: *t }).collect::<Vec<_>>(),
        );
        info!(user = user.raw(), from = planned.of.kind.as_str(), songs = picks.len(), "radio planned");
        let of = planned.of.clone();
        kept.planned = Some(planned);
        self.keep(user, &kept).await?;
        Ok(Some(Planned { of, controls, tracks }))
    }

    /// The music around `from`, and the song a radio there begins with.
    async fn begun(
        &self,
        map: Option<&Map>,
        user: UserId,
        from: Named,
        seed: u64,
        with: Finder<'_>,
    ) -> Result<Option<(Here, usize)>> {
        let starts = self.store.main_artists(from, STARTS).await?;
        let Some(here) = self.grown(map, user, &starts, with).await? else { return Ok(None) };
        let own = match from {
            // A guest's song is another track of the same recording.
            Named::Track(t) => match self.store.track(t).await? {
                Some(row) => here.songs.iter().position(|(c, _)| c.recording == row.recording.raw()),
                None => None,
            },
            _ => None,
        };
        let first = own.or_else(|| first_song(&here, seed));
        Ok(first.map(|first| (here, first)))
    }

    /// A song played by itself goes on as a radio around it; a list at its last song, around what it played, when
    /// the user wants that.
    pub async fn go_on(&self, map: Option<&Map>, user: UserId, with: Finder<'_>) -> Result<Option<StoredQueue>> {
        let queue = self.store.queue(user).await?.queue;
        if !(PlayQueue { store: self.store }.is_to_go_on(user, &queue).await?) {
            return Ok(None);
        }
        let Some(current) = queue.current() else { return Ok(None) };
        let mut kept = self.kept(user).await?;
        let before = kept.running.take();
        if before.as_ref().is_some_and(|r| r.ended_at == Some(current)) {
            return Ok(None);
        }
        let controls = before.map_or_else(Controls::default, |r| r.controls);
        let Some(playing) = queue.current_track() else { return Ok(None) };
        // The last songs, the playing one first: its artist leads.
        let mut last: Vec<TrackUid> = queue.entries().iter().rev().take(STARTS as usize).map(|e| e.track).collect();
        last.insert(0, playing);
        let named = self.store.named(&last.iter().map(|t| t.uuid()).collect::<Vec<_>>()).await?;
        let mut starts: Vec<RadioArtist> = Vec::new();
        for t in &last {
            if let Some(n @ Named::Track(_)) = named.get(&t.uuid()) {
                for a in self.store.main_artists(*n, 1).await? {
                    if !starts.contains(&a) {
                        starts.push(a);
                    }
                }
            }
        }
        let Some(name) = starts.first().map(|a| a.name.clone()) else { return Ok(None) };
        // Nothing is known around it: what shares its genre is better than silence.
        let Some(here) = self.grown(map, user, &starts, with).await? else {
            // The library is not a guest's to play from.
            if self.store.is_guest(user).await? {
                return Ok(None);
            }
            return PlayQueue { store: self.store }.go_on(user).await;
        };
        let seed = fresh_seed().0;
        let had: HashSet<TrackUid> = queue.entries().into_iter().chain(queue.history()).map(|e| e.track).collect();
        let past: Vec<Step> = here
            .songs
            .iter()
            .enumerate()
            .filter(|(_, (_, uid))| had.contains(uid))
            .map(|(song, _)| Step { song, back: false, went: Went::Open })
            .collect();
        let picks = radio::plan(&here.world, controls, &past, &[], SHOWN, seed);
        if picks.is_empty() {
            return Ok(None);
        }
        let song = named.get(&playing.uuid()).filter(|_| queue.is_loose());
        let of = match song {
            Some(s) => {
                RadioOf { kind: RadioFrom::Song, item: playing.uuid(), name: self.store.name_of(user, *s).await? }
            }
            None => RadioOf { kind: RadioFrom::Queue, item: playing.uuid(), name },
        };
        let mut running = Running::new(of, controls, seed, with.now);
        let tracks: Vec<TrackUid> = picks.iter().map(|p| here.songs[p.song].1).collect();
        let mut tx = self.store.write().await?;
        let op = queue.follow_with(tracks);
        // The queue changed meanwhile: its own edit asks again.
        let Ok(stored) = tx.edit_queue(user, queue.version(), op).await? else { return Ok(None) };
        running.place(&here, &picks, &fresh(&queue, &stored.queue));
        kept.running = Some(running);
        tx.put_radio(user, &body(&kept)?).await?;
        tx.commit().await?;
        Ok(Some(stored))
    }

    /// Look at what happened and choose the songs after the fixed ones again. `None`: nothing changed, or no
    /// radio plays.
    pub async fn steer(&self, map: Option<&Map>, user: UserId, now: UnixMs) -> Result<Option<StoredQueue>> {
        let queue = self.store.queue(user).await?.queue;
        let Some(running) = self.running(user, &queue).await? else { return Ok(None) };
        self.steered(map, user, &queue, running, now).await
    }

    /// Other controls. The songs after the fixed ones follow them at once.
    pub async fn control(
        &self,
        map: Option<&Map>,
        user: UserId,
        controls: Controls,
        now: UnixMs,
    ) -> Result<Option<StoredQueue>> {
        let queue = self.store.queue(user).await?.queue;
        let Some(mut running) = self.running(user, &queue).await? else { return Ok(None) };
        running.controls = controls.checked();
        let kept = Kept { running: Some(running.clone()), planned: self.kept(user).await?.planned };
        self.keep(user, &kept).await?;
        self.steered(map, user, &queue, running, now).await
    }

    /// End it: the songs it had still to play go, the playing one stays.
    pub async fn stop(&self, user: UserId) -> Result<Option<StoredQueue>> {
        let queue = self.store.queue(user).await?.queue;
        let Some(mut running) = self.running(user, &queue).await? else { return Ok(None) };
        let entries: Vec<EntryId> = running.to_come(&queue).iter().map(|p| p.entry).collect();
        running.ended_at = queue.current();
        running.placed.clear();
        let text = body(&running.into())?;
        let mut tx = self.store.write().await?;
        let mut stored = None;
        if !entries.is_empty() {
            match tx.edit_queue(user, queue.version(), QueueOp::Remove { entries }).await? {
                Ok(q) => stored = Some(q),
                Err(_) => return Ok(None),
            }
        }
        tx.put_radio(user, &text).await?;
        tx.commit().await?;
        Ok(stored)
    }

    /// The radio the queue is playing, if it is one.
    pub async fn now(&self, user: UserId) -> Result<Option<RadioNow>> {
        let queue = self.store.queue(user).await?.queue;
        let Some(running) = self.running(user, &queue).await? else { return Ok(None) };
        let songs = running.to_come(&queue);
        let songs = songs.into_iter().enumerate().map(|(i, p)| RadioSong {
            entry: p.entry,
            why: p.why.clone(),
            known: p.known,
            fixed: i < FIXED,
        });
        Ok(Some(RadioNow { songs: songs.collect(), of: running.of.clone(), controls: running.controls }))
    }

    async fn kept(&self, user: UserId) -> Result<Kept> {
        // What an older version kept in another shape is over.
        Ok(self.store.radio(user).await?.and_then(|b| serde_json::from_str(&b).ok()).unwrap_or_default())
    }

    async fn keep(&self, user: UserId, kept: &Kept) -> Result<()> {
        let text = body(kept)?;
        write(self.store, async |tx| tx.put_radio(user, &text).await).await
    }

    /// The radio that `queue` plays: the planned one once its songs are there.
    async fn running(&self, user: UserId, queue: &Queue) -> Result<Option<Running>> {
        let mut kept = self.kept(user).await?;
        if let Some(begun) = kept.planned.as_ref().and_then(|p| p.begun(queue)) {
            kept = begun.into();
            self.keep(user, &kept).await?;
        }
        Ok(kept.running.filter(|r| r.plays_in(queue)))
    }

    async fn starts(&self, of: &RadioOf) -> Result<Vec<RadioArtist>> {
        let named = self.store.named(&[of.item]).await?;
        match named.get(&of.item) {
            Some(n) => Ok(self.store.main_artists(*n, STARTS).await?),
            None => Ok(Vec::new()),
        }
    }

    async fn steered(
        &self,
        map: Option<&Map>,
        user: UserId,
        queue: &Queue,
        mut running: Running,
        now: UnixMs,
    ) -> Result<Option<StoredQueue>> {
        let starts = self.starts(&running.of).await?;
        let Some(here) = self.here(map, user, &starts, now).await? else { return Ok(None) };
        let place = here.place_of();
        let past = running.past(queue, &place, &self.store.played_through(user, running.since).await?);
        let to_come = running.to_come(queue);
        // What the user hid meanwhile isn't in the world any more, and goes wherever it stood.
        let pick = |p: &Placed| Some(Pick { song: *place.get(&p.recording)?, back: p.back, why: p.why.clone() });
        let stays: Vec<(&Placed, Pick)> = to_come.iter().filter_map(|p| Some((*p, pick(p)?))).collect();
        let keep: Vec<Pick> = stays.iter().take(FIXED).map(|s| s.1.clone()).collect();
        let plan = radio::plan(&here.world, running.controls, &past, &keep, SHOWN, running.seed);
        // The songs that come out the same keep their entries: an edit less for every device.
        let same = plan.iter().zip(&stays).take_while(|(p, s)| p.song == s.1.song).count();
        let kept: HashSet<EntryId> = stays.iter().take(same).map(|s| s.0.entry).collect();
        let gone: Vec<EntryId> = to_come.iter().map(|p| p.entry).filter(|e| !kept.contains(e)).collect();
        let more = &plan[same..];
        if gone.is_empty() && more.is_empty() {
            return Ok(None);
        }
        // Behind the last song that stays; else behind the last it placed that played.
        let in_queue: HashSet<EntryId> = queue.entries().iter().map(|e| e.id).collect();
        let after = stays.iter().take(same).next_back().map(|s| s.0.entry).or_else(|| {
            running.placed.iter().rev().map(|p| p.entry).find(|e| !gone.contains(e) && in_queue.contains(e))
        });
        let Some(after) = after else { return Ok(None) };
        // One planned meanwhile waits for the app to play it.
        let planned = self.kept(user).await?.planned;
        let mut tx = self.store.write().await?;
        let mut stored = StoredQueue { queue: queue.clone(), ..StoredQueue::default() };
        if !gone.is_empty() {
            let op = QueueOp::Remove { entries: gone.clone() };
            match tx.edit_queue(user, stored.queue.version(), op).await? {
                Ok(q) => stored = q,
                Err(_) => return Ok(None),
            }
        }
        running.placed.retain(|p| !gone.contains(&p.entry));
        if !more.is_empty() {
            let before = stored.queue.clone();
            let tracks = more.iter().map(|p| here.songs[p.song].1).collect();
            match tx.edit_queue(user, before.version(), QueueOp::Insert { after, tracks }).await? {
                Ok(q) => stored = q,
                Err(_) => return Ok(None),
            }
            running.place(&here, more, &fresh(&before, &stored.queue));
        }
        tx.put_radio(user, &body(&Kept { running: Some(running), planned })?).await?;
        tx.commit().await?;
        debug!(user = user.raw(), out = gone.len(), added = more.len(), "radio steered");
        Ok(Some(stored))
    }

    /// Find songs by artists the library doesn't have, a few at a time, so that a radio has new music to
    /// play. The asked services see one search for each. Whether any was found.
    pub async fn stock(&self, map: Option<&Map>, user: UserId, with: Finder<'_>) -> Result<bool> {
        let queue = self.store.queue(user).await?.queue;
        let Some(mut running) = self.running(user, &queue).await?.filter(|r| r.low && r.controls.fresh > 0) else {
            return Ok(false);
        };
        let starts = self.starts(&running.of).await?;
        let Some(here) = self.here(map, user, &starts, with.now).await? else { return Ok(false) };
        let next = here.unmet.iter().filter(|a| !running.looked_for.contains(&a.key) && !a.songs.is_empty());
        let next: Vec<MapArtist> = next.take(STOCKED).cloned().collect();
        running.looked_for.extend(next.iter().map(|a| a.key.clone()));
        running.low = !next.is_empty();
        let found = self.found(user, here.guest, &next, with).await?;
        // The radio may have moved on while the services answered: only what was looked for is written.
        let mut kept = self.kept(user).await?;
        if let Some(r) = kept.running.as_mut().filter(|r| r.seed == running.seed) {
            r.looked_for = running.looked_for;
            r.low = running.low;
            self.keep(user, &kept).await?;
        }
        Ok(found)
    }

    /// Look for the best known song of each artist. Whether any was found.
    async fn found(&self, user: UserId, guest: bool, artists: &[MapArtist], with: Finder<'_>) -> Result<bool> {
        let mut found = false;
        for a in artists {
            let Some(song) = a.songs.first() else { continue };
            let hints =
                EntryHints { title: Some(song.title.clone()), artist: Some(a.name.clone()), ..EntryHints::default() };
            // Only a sure one: a wrong song in a radio is worse than one song less.
            match with.discover.identify(self.store, &hints).await {
                Ok(Identified::Sure(hit)) => {
                    let wanted = Wished { title: &song.title, artist: &a.name };
                    if !guest {
                        found |= crate::guess::place(self.store, with, &hit, wanted).await?.is_some();
                    } else if let Some(signed) = sign_found(with.key, &hit, wanted, with.now) {
                        let library = Library { store: self.store };
                        match library.place_for_guest(with.discover, with.key, &signed, with.now, user).await {
                            Ok(_) => found = true,
                            // Enough for this hour.
                            Err(ServiceError::Conflict(_)) => return Ok(found),
                            Err(e) => return Err(e),
                        }
                    }
                }
                Ok(_) => {}
                Err(e) => warn!(error = %e, "a radio's new song could not be looked for"),
            }
        }
        Ok(found)
    }

    /// Everything a radio has learned of the user, to show and to change.
    pub async fn learned(&self, map: Option<&Map>, user: UserId, now: UnixMs) -> Result<Learned> {
        let says = self.store.artist_says(user).await?;
        let leans = leans(self.store, user, now).await?;
        // A single song heard is no news.
        let told: Vec<_> = leans
            .into_iter()
            .filter(|(a, (lean, heard, skipped))| {
                says.get(a).is_some_and(|s| s.say != 0) || lean.abs() >= 0.9 || (*skipped > 0 && heard + skipped > 1)
            })
            .collect();
        let names = self.store.names_of_artists(&told.iter().map(|t| t.0).collect::<Vec<_>>()).await?;
        let mut artists: Vec<LearnedArtist> = told
            .into_iter()
            .filter_map(|(artist, (lean, heard, skipped))| {
                let say = says.get(&artist).map_or(0, |s| s.say);
                Some(LearnedArtist { artist, name: names.get(&artist)?.clone(), lean, heard, skipped, say })
            })
            .collect();
        artists.sort_by(|a, b| {
            b.say
                .cmp(&a.say)
                .then(b.lean.total_cmp(&a.lean))
                .then(b.heard.cmp(&a.heard))
                .then_with(|| a.name.cmp(&b.name))
        });
        let mut genres: BTreeMap<String, GenreWent> = BTreeMap::new();
        let queue = self.store.queue(user).await?.queue;
        if let Some(running) = self.running(user, &queue).await? {
            let starts = self.starts(&running.of).await?;
            if let Some(here) = self.here(map, user, &starts, now).await? {
                let plays = self.store.played_through(user, running.since).await?;
                genres = radio::genres(&here.world, &running.past(&queue, &here.place_of(), &plays));
            }
        }
        let said: HashMap<String, i8> = self.store.genre_says(user).await?.into_iter().collect();
        for g in said.keys() {
            genres.entry(g.clone()).or_insert(GenreWent { heard: 0, skipped: 0, lean: 0.0, by_hand: true });
        }
        let genres =
            genres.into_iter().filter(|(_, g)| g.by_hand || g.lean.abs() > 0.12).map(|(name, g)| LearnedGenre {
                say: said.get(&name).copied().unwrap_or(0),
                name,
                lean: g.lean,
                heard: g.heard,
                skipped: g.skipped,
            });
        let mut genres: Vec<LearnedGenre> = genres.collect();
        genres.sort_by(|a, b| b.say.cmp(&a.say).then(b.lean.total_cmp(&a.lean)));
        Ok(Learned { artists, genres, hidden: self.store.hidden_things(user).await? })
    }

    /// Whether a guest reached a song of this artist.
    pub async fn guest_met(&self, user: UserId, artist: Id<Artist>) -> Result<bool> {
        Ok(self.store.guest_met(user, artist).await?)
    }

    /// More of an artist (1), less (-1), or as their plays say (0).
    pub async fn say_artist(&self, user: UserId, artist: Id<Artist>, say: i8) -> Result<()> {
        write(self.store, async |tx| tx.say_artist(user, artist, say).await).await
    }

    /// Start again with an artist. Their plays stay in the history.
    pub async fn forget_artist(&self, user: UserId, artist: Id<Artist>) -> Result<()> {
        write(self.store, async |tx| tx.forget_artist(user, artist).await).await
    }

    pub async fn say_genre(&self, user: UserId, genre: &str, say: i8) -> Result<()> {
        let genre = genre.trim().to_lowercase();
        write(self.store, async |tx| tx.say_genre(user, &genre, say).await).await
    }
}

/// The lean ([`radio::lean`]), songs heard, songs skipped.
pub(crate) type Lean = (f64, u32, u32);

/// How the user stands to each artist they played lately: the lean, songs heard, songs skipped.
pub(crate) async fn leans(store: &Store, user: UserId, now: UnixMs) -> Result<HashMap<Id<Artist>, Lean>> {
    let says = store.artist_says(user).await?;
    let since = UnixMs(now.0 - LEARNS_FROM_DAYS * DAY_MS);
    let mut all: HashMap<Id<Artist>, Vec<(u32, Went)>> = HashMap::new();
    for p in store.played_through(user, since).await? {
        let Some(artist) = p.artist else { continue };
        if says.get(&artist).is_none_or(|s| p.at > s.counts_from) {
            all.entry(artist).or_default().push((days_ago(now, p.at), Went::of(p.ended, p.heard_ms, p.duration_ms)));
        }
    }
    let count = |all: &[(u32, Went)], good: bool| {
        u32::try_from(all.iter().filter(|(_, w)| *w != Went::Open && (w.says() > 0.0) == good).count()).unwrap_or(0)
    };
    let mut out: HashMap<_, _> = all
        .into_iter()
        .map(|(a, w)| (a, (radio::lean(w.iter().copied()), count(&w, true), count(&w, false))))
        .collect();
    for (artist, s) in says.iter().filter(|(_, s)| s.say != 0) {
        out.entry(*artist).or_insert((0.0, 0, 0)).0 = if s.say > 0 { 2.0 } else { -3.0 };
    }
    Ok(out)
}

fn body(r: &Kept) -> Result<String> {
    serde_json::to_string(r).map_err(|e| ServiceError::Refused(format!("the radio can't be kept: {e}")))
}

/// The entries of `after` that `before` didn't have, in their order.
fn fresh(before: &Queue, after: &Queue) -> Vec<Entry> {
    let had: HashSet<EntryId> = before.entries().iter().map(|e| e.id).collect();
    after.entries().into_iter().filter(|e| !had.contains(&e.id)).collect()
}

impl From<Running> for Kept {
    fn from(running: Running) -> Self {
        Self { running: Some(running), planned: None }
    }
}

impl Running {
    const fn new(of: RadioOf, controls: Controls, seed: u64, since: UnixMs) -> Self {
        Self { of, controls, seed, since, placed: Vec::new(), looked_for: Vec::new(), low: false, ended_at: None }
    }

    /// The planned radio with the entries its songs got, when `queue` has them: its first song and most of the others
    /// (an app leaves out one it doesn't know yet).
    fn begun(&self, queue: &Queue) -> Option<Self> {
        let entries = queue.entries();
        let mut begun = self.clone();
        begun.placed.retain_mut(|p| {
            let entry = entries.iter().find(|e| e.track == p.track);
            p.entry = entry.map_or(EntryId::NONE, |e| e.id);
            entry.is_some()
        });
        let first = begun.placed.first()?.track == self.placed.first()?.track;
        (first && begun.placed.len() * 2 > self.placed.len()).then_some(begun)
    }

    /// Remember the songs that got `entries`.
    fn place(&mut self, here: &Here, picks: &[Pick], entries: &[Entry]) {
        for (p, e) in picks.iter().zip(entries) {
            let (c, track) = &here.songs[p.song];
            self.placed.push(Placed {
                entry: e.id,
                track: *track,
                recording: c.recording,
                back: p.back,
                why: p.why.clone(),
                known: here.world.songs[p.song].known,
            });
        }
        let used: HashSet<i64> = self.placed.iter().map(|p| p.recording).collect();
        let songs = here.world.songs.iter().zip(&here.songs);
        let left = songs.filter(|(s, (c, _))| s.known == Known::New && !used.contains(&c.recording));
        let left: HashSet<usize> = left.map(|(s, _)| s.artist).collect();
        self.low = left.len() <= STOCK_LOW && !here.unmet.is_empty();
    }

    /// Whether the queue still plays it: its song is on, or some are to come.
    fn plays_in(&self, queue: &Queue) -> bool {
        self.ended_at.is_none()
            && (self.placed.iter().any(|p| Some(p.entry) == queue.current()) || !self.to_come(queue).is_empty())
    }

    /// Its songs after the playing one, in the queue's order.
    fn to_come(&self, queue: &Queue) -> Vec<&Placed> {
        let entries = queue.entries();
        let next = queue.current().and_then(|c| entries.iter().position(|e| e.id == c)).map_or(0, |i| i + 1);
        entries[next.min(entries.len())..].iter().filter_map(|e| self.placed.iter().find(|p| p.entry == e.id)).collect()
    }

    /// The songs that played or were taken out, with how they went.
    fn past(&self, queue: &Queue, place: &HashMap<i64, usize>, plays: &[PlayedThrough]) -> Vec<Step> {
        let to_come: HashSet<EntryId> = self.to_come(queue).iter().map(|p| p.entry).collect();
        let there: HashSet<EntryId> =
            queue.entries().iter().chain(&queue.history().collect::<Vec<_>>()).map(|e| e.id).collect();
        let step = |p: &Placed| {
            let play = plays.iter().rev().find(|y| y.recording.raw() == p.recording);
            let went = match play {
                Some(y) => Went::of(y.ended, y.heard_ms, y.duration_ms),
                None if !there.contains(&p.entry) => Went::Removed,
                None => Went::Open,
            };
            Some(Step { song: *place.get(&p.recording)?, back: p.back, went })
        };
        self.placed.iter().filter(|p| !to_come.contains(&p.entry)).filter_map(step).collect()
    }
}

/// The first songs of a radio that begins with `first`.
fn opening(here: &Here, first: usize, name: &str, controls: Controls, seed: u64) -> Vec<Pick> {
    let step = Step { song: first, back: false, went: Went::Open };
    let plan = radio::plan(&here.world, controls, &[step], &[], SHOWN, seed);
    let begins = Pick { song: first, back: false, why: Reason::Back { to: name.to_owned() } };
    std::iter::once(begins).chain(plan).collect()
}
