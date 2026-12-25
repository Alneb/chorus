//! A radio in the user's own queue (docs/design/RADIO.md): it starts around something, the next songs stay, and
//! those after them follow what is heard and skipped. The rules are `chorus_domain::radio`'s; here the library,
//! the map of music and the user's plays become its world, and its plan becomes queue entries.
//!
//! The queue stays a queue: a person can move, add and take out songs as in any other. The radio only ever takes
//! away songs it placed itself.

mod taste;
mod world;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use chorus_domain::entity::Artist;
use chorus_domain::id::{Id, TrackUid, UserId};
use chorus_domain::play_origin::{PlayOrigin, RadioSpot};
use chorus_domain::playlist::EntryHints;
use chorus_domain::queue::{Entry, EntryId, Queue, QueueOp};
use chorus_domain::radio::{self, Controls, FIXED, GenreWent, Known, Pick, RadioFrom, Reason, SHOWN, Step, Went};
use chorus_domain::time::UnixMs;
use chorus_metadata::map::{MapArtist, MusicMap};
use chorus_store::{HiddenThing, Named, PlayedThrough, RadioArtist, Store, StoredQueue};
use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};
use uuid::Uuid;

use self::world::{Here, Start, days_ago, first_song};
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
/// Songs of the queue before it that a radio goes on from; one after a single song only from that song.
const BEFORE: usize = 10;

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
    /// How the controls stood before a radio through the whole taste, which has its own.
    #[serde(default)]
    usual: Option<Controls>,
}

impl Kept {
    /// The controls of the next radio around something.
    fn controls(&self) -> Controls {
        self.running.as_ref().and_then(Running::hands_on).or(self.usual).unwrap_or_default()
    }

    /// `running` is the one that runs, unless another began since it was read: that one's queue is there now, and
    /// would get no more songs.
    fn take_up(&mut self, running: &mut Running) {
        if self.running.as_ref().is_some_and(|r| r.seed != running.seed && r.since > running.since) {
            return;
        }
        running.follow(self);
        self.usual = Some(self.controls());
        self.planned.take_if(|p| p.seed == running.seed);
        self.running = Some(running.clone());
    }
}

/// A radio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Running {
    of: RadioOf,
    controls: Controls,
    seed: u64,
    since: UnixMs,
    /// The artists it is around, the main one first. Empty in one an older version kept: then those of `of`.
    #[serde(default)]
    starts: Vec<i64>,
    /// Recordings the queue had played before it, the last one last. None comes again.
    #[serde(default)]
    before: Vec<i64>,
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

impl Running {
    /// The controls a radio after this one begins with. One through the whole taste has its own.
    fn hands_on(&self) -> Option<Controls> {
        (self.of.kind != RadioFrom::Taste).then_some(self.controls)
    }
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

/// Whether a queue at its end goes on ([`Radio::go_on`]).
#[derive(Debug, Clone, PartialEq)]
pub enum GoesOn {
    With(Box<StoredQueue>),
    No,
    /// Too little is there around it: music is to be looked for first.
    Short,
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
    /// Plan a radio around a song, album, artist, playlist or genre, or through the user's whole taste: its songs, for the app to play like any list. It
    /// runs once the queue has them.
    /// `None`: nothing near it is known.
    pub async fn plan(
        &self,
        map: Option<&Map>,
        user: UserId,
        item: Option<Uuid>,
        controls: Option<Controls>,
        with: Finder<'_>,
    ) -> Result<Option<Planned>> {
        let Some(item) = item else { return self.plan_taste(map, user, controls, with).await };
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
        let controls = controls.unwrap_or(self.kept(user).await?.controls()).checked();
        let seed = fresh_seed().0;
        let Some(begun) = self.begun(map, user, from, seed, with).await? else {
            if guest {
                return Ok(None);
            }
            // Nothing known around it, and no service that has more: a mix of what is alike, that nothing steers.
            let mix = Recommend { store: self.store }.mix_around(user, from, MIX, None).await?;
            let tracks: Vec<TrackUid> = mix.tracks.iter().map(|t| t.uid).collect();
            return Ok((!tracks.is_empty()).then_some(Planned { of, controls, tracks }));
        };
        self.set_up(user, of, controls, begun, with.now).await.map(Some)
    }

    /// Keep a radio that begins so as the planned one.
    async fn set_up(
        &self,
        user: UserId,
        of: RadioOf,
        controls: Controls,
        (start, here, first): (Start, Here, usize),
        now: UnixMs,
    ) -> Result<Planned> {
        let picks = opening(&here, first, &of.name, controls, start.seed);
        let tracks: Vec<TrackUid> = picks.iter().map(|p| here.songs[p.song].1).collect();
        let mut planned = Running::new(of, controls, start.seed, now);
        planned.starts = start.artists.iter().map(|a| a.id.raw()).collect();
        planned.place(
            &here,
            &picks,
            &tracks.iter().map(|t| Entry { id: EntryId::NONE, track: *t }).collect::<Vec<_>>(),
        );
        info!(user = user.raw(), from = planned.of.kind.as_str(), songs = picks.len(), "radio planned");
        let of = planned.of.clone();
        self.change(user, |kept| kept.planned = Some(planned)).await?;
        Ok(Planned { of, controls, tracks })
    }

    /// The music around `from`, and the song a radio there begins with.
    async fn begun(
        &self,
        map: Option<&Map>,
        user: UserId,
        from: Named,
        seed: u64,
        with: Finder<'_>,
    ) -> Result<Option<(Start, Here, usize)>> {
        // A guest's song is another track of the same recording.
        let song = match from {
            Named::Track(t) => self.store.track(t).await?.map(|row| row.recording.raw()),
            _ => None,
        };
        let artists = self.store.main_artists(from, STARTS).await?;
        let start = Start { artists, must: song.into_iter().collect(), seed };
        let Some(here) = self.grown(map, user, &start, with).await? else { return Ok(None) };
        let own = song.and_then(|song| here.songs.iter().position(|(c, _)| c.recording == song));
        let first = own.or_else(|| first_song(&here, seed));
        Ok(first.map(|first| (start, here, first)))
    }

    /// A song played by itself goes on as a radio around it; a list at its last song, around what it played, when
    /// the user wants that. `looked`: music was looked for already ([`Self::gather`]), so what is there must do.
    pub async fn go_on(&self, map: Option<&Map>, user: UserId, looked: bool, now: UnixMs) -> Result<GoesOn> {
        let queue = self.store.queue(user).await?.queue;
        if !(PlayQueue { store: self.store }.is_to_go_on(user, &queue).await?) {
            return Ok(GoesOn::No);
        }
        let Some(current) = queue.current() else { return Ok(GoesOn::No) };
        let kept = self.kept(user).await?;
        let (controls, before) = (kept.controls(), kept.running);
        if before.as_ref().is_some_and(|r| r.ended_at == Some(current)) {
            return Ok(GoesOn::No);
        }
        let Some(playing) = queue.current_track() else { return Ok(GoesOn::No) };
        let (named, starts) = self.ending(&queue, playing).await?;
        let Some(name) = starts.first().map(|a| a.name.clone()) else { return Ok(GoesOn::No) };
        let recordings = self.played(&queue).await?;
        let seed = fresh_seed().0;
        let start = Start { artists: starts, must: recordings.iter().copied().collect(), seed };
        let Some(mut here) = self.here(map, user, &start, now).await? else {
            if !looked {
                return Ok(GoesOn::Short);
            }
            // The library is not a guest's to play from.
            if self.store.is_guest(user).await? {
                return Ok(GoesOn::No);
            }
            // Nothing is known around it: what shares its genre is better than silence.
            let mixed = PlayQueue { store: self.store }.go_on(user).await?;
            return Ok(mixed.map_or(GoesOn::No, |q| GoesOn::With(Box::new(q))));
        };
        let song = named.get(&playing.uuid()).filter(|_| queue.is_loose());
        let of = match song {
            Some(s) => {
                RadioOf { kind: RadioFrom::Song, item: playing.uuid(), name: self.store.name_of(user, *s).await? }
            }
            None => RadioOf { kind: RadioFrom::Queue, item: playing.uuid(), name },
        };
        let mut running = Running::new(of, controls, seed, now);
        running.starts = start.artists.iter().map(|a| a.id.raw()).collect();
        let place = here.place_of();
        running.before = recordings.into_iter().filter(|r| place.contains_key(r)).collect();
        here.leave_out(&running.others(&queue), &running.before);
        let past = running.past(&queue, &place, &[]);
        let picks = radio::plan(&here.world, controls, &past, &[], SHOWN, seed);
        if picks.is_empty() {
            return Ok(GoesOn::No);
        }
        let tracks: Vec<TrackUid> = picks.iter().map(|p| here.songs[p.song].1).collect();
        let mut tx = self.store.write().await?;
        let op = queue.follow_with(tracks);
        // The queue changed meanwhile: its own edit asks again.
        let Ok(stored) = tx.edit_queue(user, queue.version(), op).await? else { return Ok(GoesOn::No) };
        running.place(&here, &picks, &fresh(&queue, &stored.queue));
        let kept = Kept { running: Some(running), usual: Some(controls), ..read(tx.radio(user).await?) };
        tx.put_radio(user, &body(&kept)?).await?;
        tx.commit().await?;
        Ok(GoesOn::With(Box::new(stored)))
    }

    /// Find music around the last songs of the queue, where there is too little for a radio ([`GoesOn::Short`]). It
    /// asks services and so may take long; the queue isn't touched.
    pub async fn gather(&self, map: Option<&Map>, user: UserId, with: Finder<'_>) -> Result<()> {
        let queue = self.store.queue(user).await?.queue;
        let Some(playing) = queue.current_track() else { return Ok(()) };
        let artists = self.ending(&queue, playing).await?.1;
        self.grown(map, user, &Start { artists, ..Start::default() }, with).await.map(drop)
    }

    /// The last songs of a queue by their tracks, and their artists, the playing one's first: it leads.
    async fn ending(&self, queue: &Queue, playing: TrackUid) -> Result<(HashMap<Uuid, Named>, Vec<RadioArtist>)> {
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
        Ok((named, starts))
    }

    /// The recordings that played in `queue`, the playing one last.
    async fn played(&self, queue: &Queue) -> Result<Vec<i64>> {
        let played: Vec<TrackUid> = queue.history().map(|e| e.track).chain(queue.current_track()).collect();
        let of = self.store.recordings_of_tracks(&played).await?;
        Ok(played.iter().filter_map(|t| of.get(t).map(|r| r.raw())).collect())
    }

    /// Look at what happened and choose the songs after the fixed ones again. `None`: nothing changed, or no
    /// radio plays.
    pub async fn steer(&self, map: Option<&Map>, user: UserId, now: UnixMs) -> Result<Option<StoredQueue>> {
        let queue = self.store.queue(user).await?.queue;
        let Some(running) = self.running(user, &queue).await? else { return Ok(None) };
        let running = self.taken_up(user, running).await?;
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
        let running = self.taken_up(user, running).await?;
        self.steered(map, user, &queue, running, now).await
    }

    /// End it: the songs it had still to play go, the playing one stays.
    pub async fn stop(&self, user: UserId) -> Result<Option<StoredQueue>> {
        let queue = self.store.queue(user).await?.queue;
        let Some(mut running) = self.running(user, &queue).await? else { return Ok(None) };
        let entries: Vec<EntryId> = running.to_come(&queue).iter().map(|p| p.entry).collect();
        running.ended_at = queue.current();
        running.placed.clear();
        let mut tx = self.store.write().await?;
        let mut stored = None;
        if !entries.is_empty() {
            match tx.edit_queue(user, queue.version(), QueueOp::Remove { entries }).await? {
                Ok(q) => stored = Some(q),
                Err(_) => return Ok(None),
            }
        }
        let mut kept = read(tx.radio(user).await?);
        kept.planned.take_if(|p| p.seed == running.seed);
        kept.running = Some(running);
        tx.put_radio(user, &body(&kept)?).await?;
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

    /// What the radio says of where `entry` came from: one of its songs, or the song it went on from by itself.
    pub(crate) async fn origin_of(&self, user: UserId, queue: &Queue, entry: Entry) -> Result<Option<PlayOrigin>> {
        let kept = self.kept(user).await?;
        let begun = kept.planned.as_ref().and_then(|p| p.begun(queue));
        Ok(begun.or(kept.running).and_then(|r| r.origin_of(queue, entry)))
    }

    async fn kept(&self, user: UserId) -> Result<Kept> {
        Ok(read(self.store.radio(user).await?))
    }

    /// Change what is kept, from how it is at that moment: others write there too.
    async fn change(&self, user: UserId, how: impl FnOnce(&mut Kept)) -> Result<()> {
        let mut tx = self.store.write().await?;
        let mut kept = read(tx.radio(user).await?);
        how(&mut kept);
        tx.put_radio(user, &body(&kept)?).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The radio that `queue` plays: the planned one once its songs are there. It only looks: whoever chooses
    /// songs writes it down ([`Self::taken_up`]).
    async fn running(&self, user: UserId, queue: &Queue) -> Result<Option<Running>> {
        let kept = self.kept(user).await?;
        let begun = kept.planned.as_ref().and_then(|p| p.begun(queue));
        Ok(begun.or(kept.running).filter(|r| r.plays_in(queue)))
    }

    /// Keep `running` as the one that runs. One planned meanwhile waits for the app to play it.
    async fn taken_up(&self, user: UserId, mut running: Running) -> Result<Running> {
        self.change(user, |kept| kept.take_up(&mut running)).await?;
        Ok(running)
    }

    /// What a radio is around. The songs it is made of are there, however little they were played.
    async fn start_of(&self, running: &Running) -> Result<Start> {
        let mut artists = self.store.radio_artists(&running.starts).await?;
        if artists.is_empty()
            && let Some(n) = self.store.named(&[running.of.item]).await?.get(&running.of.item)
        {
            artists = self.store.main_artists(*n, STARTS).await?;
        }
        let must = running.before.iter().copied().chain(running.placed.iter().map(|p| p.recording)).collect();
        Ok(Start { artists, must, seed: running.seed })
    }

    async fn steered(
        &self,
        map: Option<&Map>,
        user: UserId,
        queue: &Queue,
        mut running: Running,
        now: UnixMs,
    ) -> Result<Option<StoredQueue>> {
        // However few are left there: what was hidden goes all the same.
        let start = self.start_of(&running).await?;
        let Some(mut here) = self.around(map, user, &start, now).await? else { return Ok(None) };
        here.leave_out(&running.others(queue), &running.before);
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
        let tracks = more.iter().map(|p| here.songs[p.song].1).collect();
        let add = follows(queue, stays.iter().take(same).next_back().map(|s| s.0.entry), &gone, tracks);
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
            match tx.edit_queue(user, before.version(), add).await? {
                Ok(q) => stored = q,
                Err(_) => return Ok(None),
            }
            running.place(&here, more, &fresh(&before, &stored.queue));
        }
        let mut kept = read(tx.radio(user).await?);
        running.follow(&kept);
        kept.running = Some(running);
        tx.put_radio(user, &body(&kept)?).await?;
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
        let start = self.start_of(&running).await?;
        let Some(here) = self.around(map, user, &start, with.now).await? else { return Ok(false) };
        let next: Vec<MapArtist> = running.to_look_for(&here).take(STOCKED).cloned().collect();
        running.looked_for.extend(next.iter().map(|a| a.key.clone()));
        running.low = !next.is_empty();
        let found = self.found(user, here.guest, &next, with).await?;
        // The radio may have moved on while the services answered: only what was looked for is written.
        self.change(user, |kept| {
            if let Some(r) = kept.running.as_mut().filter(|r| r.seed == running.seed) {
                r.looked_for = running.looked_for;
                r.low = running.low;
            }
        })
        .await?;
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
            let start = self.start_of(&running).await?;
            if let Some(here) = self.around(map, user, &start, now).await? {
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

/// What an older version kept in another shape is over.
fn read(body: Option<String>) -> Kept {
    body.and_then(|b| serde_json::from_str(&b).ok()).unwrap_or_default()
}

fn body(r: &Kept) -> Result<String> {
    serde_json::to_string(r).map_err(|e| ServiceError::Refused(format!("the radio can't be kept: {e}")))
}

/// The entries of `after` that `before` didn't have, in their order.
fn fresh(before: &Queue, after: &Queue) -> Vec<Entry> {
    let had: HashSet<EntryId> = before.entries().iter().map(|e| e.id).collect();
    after.entries().into_iter().filter(|e| !had.contains(&e.id)).collect()
}

/// How a radio's new songs come in: behind `last`, the last of its songs that stays; else where the first of those that
/// are `gone` stood; with none to come, behind everything. A queue without a list has them at its end.
fn follows(queue: &Queue, last: Option<EntryId>, gone: &[EntryId], tracks: Vec<TrackUid>) -> QueueOp {
    let entries = queue.entries();
    let end = match last {
        Some(last) => entries.iter().position(|e| e.id == last).map(|i| i + 1),
        None => entries.iter().position(|e| gone.contains(&e.id)),
    };
    let before = &entries[..end.unwrap_or(entries.len())];
    match before.iter().rev().find(|e| queue.in_context(e.id)) {
        Some(e) => QueueOp::Insert { after: e.id, tracks },
        None => QueueOp::Append { tracks },
    }
}

impl Running {
    const fn new(of: RadioOf, controls: Controls, seed: u64, since: UnixMs) -> Self {
        Self {
            of,
            controls,
            seed,
            since,
            starts: Vec::new(),
            before: Vec::new(),
            placed: Vec::new(),
            looked_for: Vec::new(),
            low: false,
            ended_at: None,
        }
    }

    /// The planned radio with the entries its songs got, when `queue` has them: its first song and most of the others
    /// (an app leaves out one it doesn't know yet), in its order: in a small library another radio's queue has many of
    /// them too.
    fn begun(&self, queue: &Queue) -> Option<Self> {
        let entries = queue.entries();
        let mut begun = self.clone();
        let mut from = 0;
        let mut in_order = true;
        begun.placed.retain_mut(|p| {
            let Some(at) = entries.iter().position(|e| e.track == p.track) else { return false };
            in_order &= at >= from;
            from = at;
            p.entry = entries[at].id;
            true
        });
        let first = begun.placed.first()?.track == self.placed.first()?.track;
        (first && in_order && begun.placed.len() * 2 > self.placed.len()).then_some(begun)
    }

    /// Take over what was looked for meanwhile ([`Radio::stock`] writes beside whoever chooses songs).
    fn follow(&mut self, kept: &Kept) {
        if let Some(now) = kept.running.as_ref().filter(|r| r.seed == self.seed) {
            for a in &now.looked_for {
                if !self.looked_for.contains(a) {
                    self.looked_for.push(a.clone());
                }
            }
        }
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
        self.low = left.len() <= STOCK_LOW && self.to_look_for(here).next().is_some();
    }

    /// The songs in the queue that somebody else put there: those there now, and those played since it began.
    fn others(&self, queue: &Queue) -> HashSet<TrackUid> {
        let own: HashSet<EntryId> = self.placed.iter().map(|p| p.entry).collect();
        let since = queue.history().skip_while(|e| !own.contains(&e.id));
        queue.entries().into_iter().chain(since).filter(|e| !own.contains(&e.id)).map(|e| e.track).collect()
    }

    /// Artists of new music that weren't looked for yet, the nearest first.
    fn to_look_for<'a>(&'a self, here: &'a Here) -> impl Iterator<Item = &'a MapArtist> {
        here.unmet.iter().filter(|a| !a.songs.is_empty() && !self.looked_for.contains(&a.key))
    }

    fn origin_of(&self, queue: &Queue, entry: Entry) -> Option<PlayOrigin> {
        if let Some((at, p)) = self.placed.iter().enumerate().find(|(_, p)| p.entry == entry.id) {
            let place = u32::try_from(at + 1).unwrap_or(u32::MAX);
            return Some(PlayOrigin::Radio(RadioSpot { known: p.known, place, wander: self.controls.wander }));
        }
        // Its songs may be there before the first event of the one it goes on from: that one was picked by hand.
        let start = self.of.kind == RadioFrom::Song && self.of.item == entry.track.uuid();
        (start && self.plays_in(queue)).then_some(PlayOrigin::Hand)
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

    /// The songs before it, then its own that played or were taken out, with how they went. One that left the
    /// world meanwhile (hidden) keeps its place: else every later song would be chosen again.
    fn past(&self, queue: &Queue, place: &HashMap<i64, usize>, plays: &[PlayedThrough]) -> Vec<Step> {
        let to_come: HashSet<EntryId> = self.to_come(queue).iter().map(|p| p.entry).collect();
        let there: HashSet<EntryId> =
            queue.entries().iter().chain(&queue.history().collect::<Vec<_>>()).map(|e| e.id).collect();
        let at = |recording: i64| place.get(&recording).copied().unwrap_or(usize::MAX);
        let step = |p: &Placed| {
            let play = plays.iter().rev().find(|y| y.recording.raw() == p.recording);
            let went = match play {
                Some(y) => Went::of(y.ended, y.heard_ms, y.duration_ms),
                None if !there.contains(&p.entry) => Went::Removed,
                None => Went::Open,
            };
            Step { song: at(p.recording), back: p.back, went }
        };
        let last = if self.of.kind == RadioFrom::Song { 1 } else { BEFORE };
        let before = self.before[self.before.len().saturating_sub(last)..].iter().map(|r| Step {
            song: at(*r),
            back: false,
            went: Went::Open,
        });
        before.chain(self.placed.iter().filter(|p| !to_come.contains(&p.entry)).map(step)).collect()
    }
}

/// The first songs of a radio that begins with `first`.
fn opening(here: &Here, first: usize, name: &str, controls: Controls, seed: u64) -> Vec<Pick> {
    let step = Step { song: first, back: false, went: Went::Open };
    let plan = radio::plan(&here.world, controls, &[step], &[], SHOWN, seed);
    let begins = Pick { song: first, back: false, why: Reason::Back { to: name.to_owned() } };
    std::iter::once(begins).chain(plan).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_songs_go_where_the_old_ones_stood_and_never_behind_the_playing_one() {
        let tracks: Vec<TrackUid> = (1..=5).map(TrackUid::from_u128).collect();
        let mut queue = Queue::default();
        let op = QueueOp::PlayContext {
            source: chorus_domain::queue::ContextRef::default(),
            tracks,
            start: Some(2),
            seed: 1,
        };
        queue.apply(op).unwrap();
        let e: Vec<EntryId> = queue.entries().iter().map(|e| e.id).collect();
        let after = |queue: &Queue, last, gone: &[EntryId]| match follows(queue, last, gone, Vec::new()) {
            QueueOp::Insert { after, .. } => Some(after),
            _ => None,
        };
        assert_eq!(after(&queue, Some(e[3]), &[e[4]]), Some(e[3]));
        assert_eq!(after(&queue, None, &[e[4]]), Some(e[3]), "one that is not the radio's");
        assert_eq!(after(&queue, None, &[e[3], e[4]]), Some(e[2]));
        assert_eq!(after(&queue, None, &[]), Some(e[4]));
        // A song of the user queue can't be inserted behind.
        queue.apply(QueueOp::PlayNext { tracks: vec![TrackUid::from_u128(9)] }).unwrap();
        let own = queue.user()[0].id;
        assert_eq!(after(&queue, Some(own), &[e[3]]), Some(e[2]));
        let mut bare = Queue::default();
        bare.apply(QueueOp::Append { tracks: vec![TrackUid::from_u128(9)] }).unwrap();
        assert_eq!(after(&bare, bare.current(), &[]), None);
    }

    /// A list was played while the radio before it chose songs: the old one was written over the new one, whose queue
    /// then ran out.
    #[test]
    fn a_radio_that_began_meanwhile_stays() {
        let of = RadioOf { kind: RadioFrom::Queue, item: Uuid::nil(), name: "Alder".to_owned() };
        let radio = |seed: u64, since: i64| Running::new(of.clone(), Controls::default(), seed, UnixMs(since));
        let mut kept = Kept { running: Some(radio(2, 20)), ..Kept::default() };
        kept.take_up(&mut radio(1, 10));
        assert_eq!(kept.running, Some(radio(2, 20)));
        // One planned later takes its turn, and is not planned any more.
        kept.planned = Some(radio(3, 30));
        kept.take_up(&mut radio(3, 30));
        assert_eq!((&kept.running, &kept.planned), (&Some(radio(3, 30)), &None));
    }

    #[test]
    fn a_radio_through_the_taste_leaves_the_controls_of_the_others_alone() {
        let radio = |kind: RadioFrom, controls: Controls, seed: u64| {
            let of = RadioOf { kind, item: Uuid::nil(), name: String::new() };
            Running::new(of, controls, seed, UnixMs(i64::try_from(seed).unwrap()))
        };
        let set = Controls { wander: 10, fresh: 20, language: 30 };
        let mut kept = Kept::default();
        kept.take_up(&mut radio(RadioFrom::Song, set, 1));
        // It chooses songs more than once.
        for _ in 0..2 {
            kept.take_up(&mut radio(RadioFrom::Taste, Controls::DISCOVERS, 2));
            assert_eq!(kept.controls(), set);
        }
        kept.take_up(&mut radio(RadioFrom::Song, Controls::default(), 3));
        assert_eq!(kept.controls(), Controls::default());
    }

    /// Seen once in the API's tests, 2026-12-24: the radio that played had most songs of the next one, which was taken
    /// for running on that queue and was gone when its own came.
    #[test]
    fn a_planned_radio_is_not_the_one_that_plays_the_same_songs_in_another_order() {
        let of = RadioOf { kind: RadioFrom::Song, item: Uuid::nil(), name: "Birch 1".to_owned() };
        let mut planned = Running::new(of, Controls::default(), 1, UnixMs(0));
        for n in 1..=6_u8 {
            planned.placed.push(Placed {
                entry: EntryId::NONE,
                track: TrackUid::from_u128(n.into()),
                recording: n.into(),
                back: false,
                why: Reason::Back { to: String::new() },
                known: Known::New,
            });
        }
        let plays = |tracks: &[u128]| {
            let mut queue = Queue::default();
            let tracks = tracks.iter().map(|t| TrackUid::from_u128(*t)).collect();
            queue.apply(QueueOp::Replace { tracks, start: 0 }).unwrap();
            planned.begun(&queue).map(|r| r.placed.len())
        };
        assert_eq!(plays(&[1, 2, 3, 4, 5, 6]), Some(6));
        assert_eq!(plays(&[1, 2, 4, 5, 6]), Some(5), "an app leaves out one it doesn't know yet");
        assert_eq!(plays(&[9, 3, 1, 5, 2, 6, 4]), None, "another radio");
        assert_eq!(plays(&[1, 2, 3]), None, "too few of them");
        assert_eq!(plays(&[2, 3, 4, 5, 6]), None, "it doesn't begin with its song");
    }
}
