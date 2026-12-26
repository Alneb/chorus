//! A radio in the user's own queue (docs/design/RADIO.md): it starts around something, the next songs stay, and
//! those after them follow what is heard and skipped. The rules are `chorus_domain::radio`'s; here the library,
//! the map of music and the user's plays become its world, and its plan becomes queue entries.
//!
//! The queue stays a queue: a person can move, add and take out songs as in any other. The radio only ever takes
//! away songs it placed itself.

mod alone;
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
use chorus_store::{HiddenThing, Named, PlayedThrough, RadioArtist, Store, StoredQueue, WriteTx};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};
use uuid::Uuid;

use self::world::{Here, Start, days_ago, first_song};
use crate::discover::hits::Wished;
use crate::discover::identify::Identified;
use crate::error::{Result, ServiceError};
use crate::library::fresh_seed;
use crate::playlists::Finder;
use crate::queue::Queue as PlayQueue;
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
/// Recordings kept of what the last radios began with: about six radios.
const GAVE: usize = 60;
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
    /// A person put it where it is.
    #[serde(default)]
    moved: Option<Moved>,
}

/// Where in the radio (its first song is 0) the radio had put a song, and where a person did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Moved {
    from: usize,
    to: usize,
}

impl Moved {
    const fn went(self) -> Went {
        if self.to < self.from {
            Went::Raised
        } else if self.to > self.from {
            Went::Lowered
        } else {
            Went::Open
        }
    }
}

/// Why the songs to come are looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// A song ended or the queue was edited: only a song that was refused has others chosen.
    Happened,
    /// The listener said how it is to go on.
    Asked,
    /// New music was found.
    Found,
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
    /// Recordings the last radios began with, the newest last: they come less often at the start of the next.
    #[serde(default)]
    gave: Vec<i64>,
}

impl Kept {
    /// The controls of the next radio around something.
    fn controls(&self) -> Controls {
        self.running.as_ref().and_then(Running::hands_on).or(self.usual).unwrap_or_default()
    }

    /// Remember what a radio began with, and forget the oldest.
    fn began(&mut self, placed: &[Placed]) {
        self.gave.extend(placed.iter().map(|p| p.recording));
        self.gave.drain(..self.gave.len().saturating_sub(GAVE));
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
    /// Songs refused (skipped, taken out) when the later songs were last chosen.
    #[serde(default)]
    refused: usize,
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

/// Where one of several stands in a draw: another place with another seed.
const fn drawn_at(seed: u64, id: i64) -> u64 {
    let n = (seed ^ id.cast_unsigned()).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (n ^ (n >> 32)).wrapping_mul(0xd6e8_feb8_6659_fd93)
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
            let tracks = self.alone(user, from, with).await?;
            info!(
                user = user.raw(),
                from = kind.as_str(),
                songs = tracks.len(),
                "nobody is known near a radio's start"
            );
            return Ok((!tracks.is_empty()).then_some(Planned { of, controls, tracks }));
        };
        self.set_up(user, of, controls, begun, with.now).await.map(Some)
    }

    /// Plan a radio around artists who belong together, an area of the map: it begins from some of them, others each
    /// time. `None`: none of them is in the library, or nothing near them is known.
    pub async fn plan_among(
        &self,
        map: Option<&Map>,
        user: UserId,
        artists: &[Uuid],
        controls: Option<Controls>,
        with: Finder<'_>,
    ) -> Result<Option<Planned>> {
        let seed = fresh_seed().0;
        let named = self.store.named(artists).await?;
        let mut among: Vec<(u64, Uuid, i64)> = named
            .into_iter()
            .filter_map(
                |(uid, n)| if let Named::Artist(a) = n { Some((drawn_at(seed, a.raw()), uid, a.raw())) } else { None },
            )
            .collect();
        among.sort_unstable();
        among.truncate(STARTS as usize);
        let Some(&(_, item, _)) = among.first() else { return Ok(None) };
        let ids: Vec<i64> = among.iter().map(|a| a.2).collect();
        let artists = self.store.radio_artists(&ids).await?;
        let first_two: Vec<&str> = artists.iter().take(2).map(|a| a.name.as_str()).collect();
        let name =
            if artists.len() > 2 { format!("{} and more", first_two.join(", ")) } else { first_two.join(" and ") };
        let start = Start { artists, must: HashSet::new(), seed };
        let Some(here) = self.grown(map, user, &start, with).await? else { return Ok(None) };
        let Some(first) = first_song(&here, seed) else { return Ok(None) };
        let of = RadioOf { kind: RadioFrom::Artist, item, name };
        let controls = controls.unwrap_or(self.kept(user).await?.controls()).checked();
        self.set_up(user, of, controls, (start, here, first), with.now).await.map(Some)
    }

    /// Keep a radio that begins so as the planned one.
    async fn set_up(
        &self,
        user: UserId,
        of: RadioOf,
        controls: Controls,
        (start, mut here, first): (Start, Here, usize),
        now: UnixMs,
    ) -> Result<Planned> {
        here.tire(&self.kept(user).await?.gave);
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
        self.change(user, |kept| {
            kept.began(&planned.placed);
            kept.planned = Some(planned);
        })
        .await?;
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
        // The song itself, whichever of its tracks this is.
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
        let (controls, before, gave) = (kept.controls(), kept.running, kept.gave);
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
        here.tire(&gave);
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
        let mut kept = Kept { usual: Some(controls), ..read(tx.radio(user).await?) };
        kept.began(&running.placed);
        kept.running = Some(running);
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

    /// Look at what happened: add songs at the end, and choose the open ones again if there is a reason to
    /// ([`Look`]). `None`: nothing changed, or no radio plays.
    pub async fn steer(&self, map: Option<&Map>, user: UserId, look: Look, now: UnixMs) -> Result<Option<StoredQueue>> {
        let queue = self.store.queue(user).await?.queue;
        let Some(running) = self.running(user, &queue).await? else { return Ok(None) };
        let running = self.taken_up(user, running).await?;
        self.steered(map, user, &queue, running, look, now).await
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
        self.steered(map, user, &queue, running, Look::Asked, now).await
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
        let (songs, stay) = (running.to_come(&queue), running.stay(&queue));
        let songs = songs.into_iter().enumerate().map(|(i, p)| RadioSong {
            entry: p.entry,
            why: p.why.clone(),
            known: p.known,
            fixed: i < stay,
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
        look: Look,
        now: UnixMs,
    ) -> Result<Option<StoredQueue>> {
        // However few are left there: what was hidden goes all the same.
        let start = self.start_of(&running).await?;
        let Some(mut here) = self.around(map, user, &start, now).await? else { return Ok(None) };
        let others = running.others(queue);
        here.leave_out(&others, &running.before);
        let place = here.place_of();
        let past = running.past(queue, &place, &self.store.played_through(user, running.since).await?);
        let to_come = running.to_come(queue);
        for (p, m) in to_come.iter().filter_map(|p| Some((p, p.moved?))) {
            if let Some(song) = place.get(&p.recording) {
                here.hint(*song, m.went());
            }
        }
        // What the user hid meanwhile isn't in the world any more, and goes wherever it stood. So does what they
        // queued themselves, unless they put the radio's own somewhere too.
        let twice = |p: &Placed| p.moved.is_none() && others.contains(&p.track);
        let pick = |p: &Placed| Some(Pick { song: *place.get(&p.recording)?, back: p.back, why: p.why.clone() });
        let stays: Vec<(&Placed, Pick)> =
            to_come.iter().filter(|p| !twice(p)).filter_map(|p| Some((*p, pick(p)?))).collect();
        let refused = past.iter().filter(|s| s.went.says() < 0.0).count();
        let again = running.chooses_again(look, queue, refused);
        let stay: HashSet<EntryId> = to_come.iter().take(running.stay(queue)).map(|p| p.entry).collect();
        let stays_put = |(i, s): &(usize, &(&Placed, Pick))| !again || *i < FIXED || stay.contains(&s.0.entry);
        let keep: Vec<Pick> = stays.iter().enumerate().filter(stays_put).map(|(_, s)| s.1.clone()).collect();
        let plan = radio::plan(&here.world, running.controls, &past, &keep, SHOWN.max(keep.len()), running.seed);
        // The songs that come out the same keep their entries: an edit less for every device.
        let same = plan.iter().zip(&stays).take_while(|(p, s)| p.song == s.1.song).count();
        let kept: HashSet<EntryId> = stays.iter().take(same).map(|s| s.0.entry).collect();
        let gone: Vec<EntryId> = to_come.iter().map(|p| p.entry).filter(|e| !kept.contains(e)).collect();
        let more = &plan[same..];
        if gone.is_empty() && more.is_empty() {
            self.heeded(user, &running, refused).await?;
            return Ok(None);
        }
        // Behind what stays, whoever put it there.
        let last = [stays.iter().take(same).next_back().map(|s| s.0.entry), running.held(queue, &gone)];
        let last = queue.entries().iter().rev().map(|e| e.id).find(|e| last.contains(&Some(*e)));
        let tracks = more.iter().map(|p| here.songs[p.song].1).collect();
        let add = follows(queue, last, &gone, tracks);
        let mut tx = self.store.write().await?;
        let mut stored = StoredQueue { queue: queue.clone(), ..StoredQueue::default() };
        if !gone.is_empty() {
            let op = QueueOp::Remove { entries: gone.clone() };
            match tx.edit_queue(user, stored.queue.version(), op).await? {
                Ok(q) => stored = q,
                Err(_) => return Ok(None),
            }
        }
        running.refused = refused;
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

    /// Nothing changed after `refused` songs: the next song that ends well is no reason to choose again.
    async fn heeded(&self, user: UserId, running: &Running, refused: usize) -> Result<()> {
        if running.refused == refused {
            return Ok(());
        }
        self.change(user, |kept| {
            if let Some(r) = kept.running.as_mut().filter(|r| r.seed == running.seed) {
                r.refused = refused;
            }
        })
        .await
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
        let found = self.found(&next, with).await?;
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
    async fn found(&self, artists: &[MapArtist], with: Finder<'_>) -> Result<bool> {
        let mut found = false;
        let songs: Vec<_> = artists.iter().filter_map(|a| Some((a, a.songs.first()?))).collect();
        // All at once: somebody may be waiting for the first, and a service that is silent costs its whole time.
        let answers = join_all(songs.iter().map(async |(a, song)| {
            let hints =
                EntryHints { title: Some(song.title.clone()), artist: Some(a.name.clone()), ..EntryHints::default() };
            with.discover.identify(self.store, &hints).await
        }))
        .await;
        for ((a, song), answer) in songs.into_iter().zip(answers) {
            // Only a sure one: a wrong song in a radio is worse than one song less.
            match answer {
                Ok(Identified::Sure(hit)) => {
                    let wanted = Wished { title: &song.title, artist: &a.name };
                    found |= crate::guess::place(self.store, with, &hit, wanted).await?.is_some();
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

/// Whether `op` puts songs that are in the queue in another place, and which.
pub(crate) fn moves(op: &QueueOp) -> Vec<EntryId> {
    match op {
        QueueOp::Arrange { entries, .. } => entries.clone(),
        QueueOp::Move { entry, .. } => vec![*entry],
        _ => Vec::new(),
    }
}

/// A person moved `entries` of the queue `was`, which is `now` so: the radio leaves them there. Part of that very edit,
/// so that no choice of songs comes between.
pub(crate) async fn moved(tx: &mut WriteTx, user: UserId, was: &Queue, now: &Queue, entries: &[EntryId]) -> Result<()> {
    let mut kept = read(tx.radio(user).await?);
    // One the app has only just begun to play: with its songs in another order it wouldn't be known again.
    if let Some(mut begun) = kept.planned.as_ref().and_then(|p| p.begun(was)) {
        kept.take_up(&mut begun);
    }
    let Some(running) = kept.running.as_mut().filter(|r| r.plays_in(now)) else { return Ok(()) };
    running.arranged(now, entries);
    tx.put_radio(user, &body(&kept)?).await?;
    Ok(())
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
            refused: 0,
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

    /// Take over what was looked for ([`Radio::stock`]) and moved ([`moved`]) meanwhile: both write beside whoever
    /// chooses songs.
    fn follow(&mut self, kept: &Kept) {
        if let Some(now) = kept.running.as_ref().filter(|r| r.seed == self.seed) {
            for a in &now.looked_for {
                if !self.looked_for.contains(a) {
                    self.looked_for.push(a.clone());
                }
            }
            for p in &mut self.placed {
                if let Some(same) = now.placed.iter().find(|n| n.entry == p.entry) {
                    p.moved = same.moved;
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
                moved: None,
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

    /// The last entry to come that a person put there, by moving it or as a song of their own. None of `gone`.
    fn held(&self, queue: &Queue, gone: &[EntryId]) -> Option<EntryId> {
        let by_hand = |e: &EntryId| self.placed.iter().find(|p| p.entry == *e).is_none_or(|p| p.moved.is_some());
        let entries = queue.entries();
        let to_come = entries.iter().rev().map(|e| e.id).take_while(|e| Some(*e) != queue.current());
        to_come.filter(|e| !gone.contains(e)).find(by_hand)
    }

    /// How many of its songs to come stay, whatever is said of those before them: the next ones, and all up to the last
    /// one a person put somewhere. One of those changed would move what they placed, or take away what it stands beside.
    fn stay(&self, queue: &Queue) -> usize {
        let Some(held) = self.held(queue, &[]) else { return FIXED };
        let from_there = queue.entries().into_iter().skip_while(|e| e.id != held).skip(1);
        let behind = from_there.filter(|e| self.placed.iter().any(|p| p.entry == e.id)).count();
        self.to_come(queue).len().saturating_sub(behind).max(FIXED)
    }

    /// Whether the open songs are chosen again. Rows that change under a reader are the exception: a song heard to its
    /// end changes none, and new music comes behind what somebody has put in order.
    fn chooses_again(&self, look: Look, queue: &Queue, refused: usize) -> bool {
        match look {
            Look::Happened => refused != self.refused,
            Look::Asked => true,
            Look::Found => self.held(queue, &[]).is_none(),
        }
    }

    /// Where a song to come stands in the radio, the played ones counted.
    fn place_in(&self, queue: &Queue, entry: EntryId) -> Option<usize> {
        let to_come = self.to_come(queue);
        let at = to_come.iter().position(|p| p.entry == entry)?;
        Some(self.placed.len() - to_come.len() + at)
    }

    /// Remember that a person moved `entries`, which made `queue`. Moved again, a song still counts from where the radio
    /// had put it; the songs that made room weren't moved.
    fn arranged(&mut self, queue: &Queue, entries: &[EntryId]) {
        for entry in entries {
            let Some(to) = self.place_in(queue, *entry) else { continue };
            for (at, p) in self.placed.iter_mut().enumerate().filter(|(_, p)| p.entry == *entry) {
                p.moved = Some(Moved { from: p.moved.map_or(at, |m| m.from), to });
            }
        }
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
mod tests;
