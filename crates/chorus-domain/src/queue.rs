//! The play queue: one per user, kept on the server, versioned (Chorus Connect), with Spotify's
//! two layers (docs/design/SHUFFLE.md §The two-layer queue; owner, 2026-12-11) [G-113, G-151]:
//!
//! - the **context**: what the user started (an album, a playlist, an artist, a search, a list of
//!   tracks), a snapshot of its tracks, played in order or in a shuffled order;
//! - the **user queue** on top: "Play next" puts tracks at its front, "Add to queue" at its end.
//!   It plays before the rest of the context, goes when a new context starts (owner,
//!   2026-12-16), and is never shuffled.
//!
//! The owner chose Spotify's model (2026-12-08): one "now playing" and one
//! queue per user; devices take turns playing it, so handing off is just "another device becomes
//! the player" and nothing has to be merged.
//!
//! **Invariants, held by construction** (fields are private; every change goes through
//! [`Queue::apply`]; a stored queue is re-validated when read back, see [`Queue::validate`]):
//! * entry ids are unique across both layers, `now` and the history, never reused within a queue
//!   (so a stale "remove entry 7" from a slow client can't hit a different entry), and below the
//!   id counter;
//! * a shuffled context's order is a permutation of a subset of its slots, each slot once;
//! * `now` names a context slot that exists, or a user entry that left the user queue to play;
//! * the context holds at most [`MAX_ENTRIES`], the user queue [`MAX_USER`], the history
//!   [`MAX_HISTORY`];
//! * the version goes up by exactly one per successful edit, and a failed edit changes nothing.
//!
//! Edits name *entries*, not tracks: the same track may be queued twice.
//!
//! The version is optimistic concurrency: a client sends the version it saw, and the server
//! refuses the edit (409 + the current queue) if someone else edited first.
//!
//! **The flat view.** [`Queue::entries`] lists everything in play order as one list: the context
//! tracks already played, the current track, the user queue, then the rest of the context. Clients
//! that predate the two layers (and the player's "up next") read it as before; [`Queue::user`]
//! says which of those entries are the user's.

use std::collections::{HashSet, VecDeque};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::entity::Track;
use crate::id::{ArtistUid, PlaylistUid, ReleaseGroupUid, ReleaseUid, TrackUid, Uid};
use crate::shuffle::{self, Algorithm, Seed, Weight};

/// Longest context accepted: the queue is stored and sent as one document. A whole library that is
/// shuffled is dealt in parts ([`Queue::deal`]).
pub const MAX_ENTRIES: usize = 10_000;
/// Longest user queue ("Next in queue").
pub const MAX_USER: usize = 1_000;
/// Played entries kept (for "previous").
pub const MAX_HISTORY: usize = 100;

/// A queue entry's own id (see the module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EntryId(u64);

impl EntryId {
    /// Of a song that isn't in the queue yet: no entry has it.
    pub const NONE: Self = Self(u64::MAX);
}

/// The queue's edit counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(transparent)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct QueueVersion(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Entry {
    pub id: EntryId,
    pub track: TrackUid,
}

crate::wire_enum! {
    /// What happens at the end of the current track / the queue.
    #[derive(Default)]
    pub enum Repeat {
        #[default]
        Off = "off",
        All = "all",
        One = "one",
    }
}

/// What a context was started from: "Next from: <name>" in a client, and Subsonic's view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum ContextRef {
    Album {
        id: ReleaseUid,
    },
    AlbumGroup {
        id: ReleaseGroupUid,
    },
    Playlist {
        id: PlaylistUid,
    },
    Artist {
        id: ArtistUid,
    },
    Search {
        query: String,
    },
    Library {
        /// All of it, shuffled: the queue holds the songs that play about now, and the server deals the others
        /// while it plays, each once. Older apps don't read this.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        whole: bool,
    },
    Liked,
    /// A random mix the server picked with the user's shuffler (`GET /api/library/random-tracks`):
    /// already in its order, so it plays as it came.
    Mix,
    /// An ad-hoc list of tracks (`Replace`, a Subsonic save).
    #[default]
    Tracks,
}

/// Which layer an entry played from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Layer {
    Context,
    User,
}

/// What a shuffle needs to know of a track (artists and albums to spread, taste to weigh). The
/// server supplies it from the library and the user's marks ([`Queue::apply_with`]); without it
/// ([`NoFacts`]) every track is its own artist and album, of neutral weight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackFacts {
    pub artist: Option<ArtistUid>,
    pub album: Option<ReleaseGroupUid>,
    pub taste: shuffle::Taste,
    /// Kept out of shuffle (the user's "exclude from shuffle/radio" on the song, its album or its
    /// main artist): left out by every algorithm.
    pub excluded: bool,
}

/// Where [`TrackFacts`] come from.
pub trait Facts {
    fn facts(&self, track: TrackUid) -> TrackFacts;
}

/// Nothing known: each track is its own artist and album, no taste, nothing excluded.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoFacts;

impl Facts for NoFacts {
    fn facts(&self, _: TrackUid) -> TrackFacts {
        TrackFacts { artist: None, album: None, taste: shuffle::Taste::default(), excluded: false }
    }
}

/// An edit (see [`Queue::apply`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum QueueOp {
    /// Start a context; the user queue is emptied. With shuffle on, `seed` shuffles it and `start` (if
    /// any) plays first; with shuffle off, it plays from `start` (or the first track).
    PlayContext {
        #[serde(default)]
        source: ContextRef,
        tracks: Vec<TrackUid>,
        start: Option<usize>,
        /// 64 random bits from the client (the same order when an offline intent is replayed).
        #[serde(default)]
        seed: u64,
    },
    /// Play these tracks, starting at index `start` (an album from its third track): a context of
    /// [`ContextRef::Tracks`] in order. Kept for clients that predate `PlayContext`.
    Replace {
        tracks: Vec<TrackUid>,
        start: usize,
    },
    /// Add to the end of the user queue ("Add to queue").
    Append {
        tracks: Vec<TrackUid>,
    },
    /// Add to the front of the user queue ("Play next").
    PlayNext {
        tracks: Vec<TrackUid>,
    },
    /// Put tracks into the context after one of its entries (a playlist's song found while the
    /// playlist plays). After an entry that has played already, they play next from the context.
    Insert {
        after: EntryId,
        tracks: Vec<TrackUid>,
    },
    /// Put tracks where the context's list has them, right before or after one of its entries, played
    /// already or not: an album's song found while the album plays (owner, 2026-12-16). What plays
    /// stays; one put before it comes round with repeat.
    Fill {
        tracks: Vec<TrackUid>,
        beside: EntryId,
        #[serde(default)]
        after: bool,
    },
    /// Remove entries, from either layer. If the current one goes, what would play next starts.
    Remove {
        entries: Vec<EntryId>,
    },
    /// Move an entry of the user queue before another one (`before: None` = to its end). A context
    /// entry moved here is promoted into the user queue (Spotify's drag into the queue); the
    /// context's own order can't be edited.
    Move {
        entry: EntryId,
        before: Option<EntryId>,
    },
    /// Put entries still to come right before or after another one of them, in the order given: the
    /// queue as a person drags it (owner, 2026-12-16). They join the layer `beside` is in, so an
    /// entry goes from either one to the other. `after` the current context entry is the first place
    /// of the context's rest. What the context was started from stays as it was.
    Arrange {
        entries: Vec<EntryId>,
        beside: EntryId,
        #[serde(default)]
        after: bool,
    },
    /// Make an entry current: a context entry moves the context there; a user entry plays now and
    /// the user entries before it are dropped (Spotify); one only the history still has plays
    /// again, then the queue goes on.
    Jump {
        entry: EntryId,
    },
    /// The player finished or skipped `from`: the next user entry, else the next context track,
    /// else (repeat all) a new pass, else stop. Refused if `from` isn't what plays now, so a
    /// replayed or doubled advance can't skip twice.
    Advance {
        from: Option<EntryId>,
    },
    /// Back to what played before `from` (conditional like `Advance`).
    Previous {
        from: Option<EntryId>,
    },
    /// Shuffle on (an algorithm), another algorithm, or off (`None`). On mid-context, everything
    /// but the current track is shuffled; off continues in context order after the current one.
    /// Of the whole library, only what is still to come is shuffled, and off keeps that order.
    SetShuffle {
        shuffle: Option<Algorithm>,
        #[serde(default)]
        seed: u64,
    },
    /// Empty the user queue.
    ClearUserQueue,
    /// Empty both layers and the history.
    Clear,
    SetRepeat {
        repeat: Repeat,
    },
}

impl QueueOp {
    /// Whether the whole queue makes way for something else.
    pub const fn replaces(&self) -> bool {
        matches!(self, Self::PlayContext { .. } | Self::Replace { .. } | Self::Clear)
    }

    /// Whether it says what plays now.
    pub const fn picks(&self) -> bool {
        matches!(self, Self::PlayContext { .. } | Self::Replace { .. } | Self::Jump { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum QueueError {
    #[error("no queue entry {0:?}")]
    UnknownEntry(EntryId),
    #[error("start index {start} is past the {len} tracks given")]
    StartOutOfRange { start: usize, len: usize },
    #[error("the queue would hold {0} entries; the limit is {MAX_ENTRIES}")]
    TooLong(usize),
    #[error("the user queue would hold {0} entries; the limit is {MAX_USER}")]
    UserQueueTooLong(usize),
    #[error("an entry can't be moved before itself")]
    MoveBeforeItself,
    #[error("entries move only within the user queue (a context entry can be moved into it)")]
    MoveTargetNotQueued,
    #[error("entry {0:?} is not one still to come")]
    NotToCome(EntryId),
    /// `Advance`/`Previous` named a "now" that isn't current any more (another device moved on).
    #[error("entry {0:?} isn't what plays now")]
    NotCurrent(Option<EntryId>),
    /// A stored queue that breaks an invariant (hand-edited, or a bug): reported, never repaired.
    #[error("stored queue is inconsistent: {0}")]
    Inconsistent(&'static str),
}

/// A shuffled context's play order: `slots` index the context's entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ShuffleOrder {
    algorithm: Algorithm,
    seed: Seed,
    cycle: u32,
    slots: Vec<u32>,
}

/// The context layer (see the module docs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Context {
    source: ContextRef,
    entries: Vec<Entry>,
    order: Option<ShuffleOrder>,
    /// Index into the play order of the last context track started; `None` before the first.
    position: Option<u32>,
}

impl Context {
    /// The play order as slots into `entries`.
    fn play_order(&self) -> Vec<usize> {
        match &self.order {
            Some(o) => o.slots.iter().map(|s| *s as usize).collect(),
            None => (0..self.entries.len()).collect(),
        }
    }

    fn slot_of(&self, id: EntryId) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }
}

/// What plays now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "layer", rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum Now {
    Context {
        slot: u32,
    },
    /// A user entry leaves the user queue when it starts.
    User {
        entry: Entry,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Played {
    entry: Entry,
    from: Layer,
}

/// What an edit did besides changing the queue: a notice a client shows once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Applied {
    pub notice: Option<shuffle::Fallback>,
}

/// The queue (see the module docs).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Queue {
    version: QueueVersion,
    /// The next entry id to hand out.
    next_id: u64,
    repeat: Repeat,
    /// The user's shuffle preference; it survives a new context (Spotify).
    shuffle: Option<Algorithm>,
    now: Option<Now>,
    user: Vec<Entry>,
    context: Option<Context>,
    /// The last played entries, oldest first (a list on the wire).
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<Played>))]
    history: VecDeque<Played>,
}

/// The stored forms: this one, and the flat queue of before the two layers (read as one context).
#[derive(Deserialize)]
#[serde(untagged)]
enum Stored {
    V2 {
        version: QueueVersion,
        next_id: u64,
        repeat: Repeat,
        shuffle: Option<Algorithm>,
        now: Option<Now>,
        user: Vec<Entry>,
        context: Option<Context>,
        history: VecDeque<Played>,
    },
    V1 {
        version: QueueVersion,
        entries: Vec<Entry>,
        current: Option<EntryId>,
        repeat: Repeat,
        next_id: u64,
    },
}

impl<'de> Deserialize<'de> for Queue {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match Stored::deserialize(d)? {
            Stored::V2 { version, next_id, repeat, shuffle, now, user, context, history } => {
                Self { version, next_id, repeat, shuffle, now, user, context, history }
            }
            Stored::V1 { version, entries, current, repeat, next_id } => {
                let position = current.and_then(|c| entries.iter().position(|e| e.id == c));
                // A `current` that names no entry stays visibly wrong (slot past the end), so
                // `validate` reports it instead of the read quietly dropping it.
                let now = match (current, position) {
                    (Some(_), None) => Some(Now::Context { slot: u32::MAX }),
                    (_, p) => p.map(|p| Now::Context { slot: u32::try_from(p).unwrap_or(u32::MAX) }),
                };
                let context = (!entries.is_empty()).then(|| Context {
                    source: ContextRef::Tracks,
                    entries,
                    order: None,
                    position: position.map(|p| u32::try_from(p).unwrap_or(u32::MAX)),
                });
                Self {
                    version,
                    next_id,
                    repeat,
                    shuffle: None,
                    now,
                    user: Vec::new(),
                    context,
                    history: VecDeque::new(),
                }
            }
        })
    }
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl Queue {
    pub const fn version(&self) -> QueueVersion {
        self.version
    }

    pub const fn repeat(&self) -> Repeat {
        self.repeat
    }

    pub const fn shuffle(&self) -> Option<Algorithm> {
        self.shuffle
    }

    /// What the context was started from (`None`: no context).
    pub fn source(&self) -> Option<&ContextRef> {
        self.context.as_ref().map(|c| &c.source)
    }

    /// The user queue ("Next in queue"), front first.
    pub fn user(&self) -> &[Entry] {
        &self.user
    }

    /// What played before the current entry, the last one last.
    pub fn history(&self) -> impl Iterator<Item = Entry> {
        self.history.iter().map(|p| p.entry)
    }

    /// Whether an entry is one of the context, not of the user queue: only behind those can be [inserted](QueueOp::Insert).
    pub fn in_context(&self, entry: EntryId) -> bool {
        self.context.as_ref().is_some_and(|c| c.slot_of(entry).is_some())
    }

    /// The entry that plays now.
    pub fn current(&self) -> Option<EntryId> {
        self.now_entry().map(|e| e.id)
    }

    fn now_entry(&self) -> Option<Entry> {
        match self.now? {
            Now::User { entry } => Some(entry),
            Now::Context { slot } => self.context.as_ref()?.entries.get(slot as usize).copied(),
        }
    }

    /// The current entry's track.
    pub fn current_track(&self) -> Option<Uid<Track>> {
        self.now_entry().map(|e| e.track)
    }

    /// Everything in play order as one list (the module docs' flat view): the context already
    /// played, the current entry, the user queue, then the rest of the context.
    pub fn entries(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        let ctx = self.context.as_ref();
        let order = ctx.map(Context::play_order).unwrap_or_default();
        // The position is the last context track started (playing now, or before a user entry).
        let played_to = ctx.and_then(|c| c.position).map_or(0, |p| p as usize + 1);
        if let Some(c) = ctx {
            out.extend(order.iter().take(played_to).map(|s| c.entries[*s]));
        }
        if let Some(Now::User { entry }) = self.now {
            out.push(entry);
        }
        out.extend(self.user.iter().copied());
        if let Some(c) = ctx {
            out.extend(order.iter().skip(played_to).map(|s| c.entries[*s]));
        }
        out
    }

    /// The playing entry's track and those after it, `n` at most.
    pub fn upcoming(&self, n: usize) -> Vec<Uid<Track>> {
        let entries = self.entries();
        let at = self.current().and_then(|c| entries.iter().position(|e| e.id == c)).unwrap_or(0);
        entries.iter().skip(at).take(n).map(|e| e.track).collect()
    }

    /// What plays is the last there is: nothing comes after it, nor again.
    pub fn at_the_end(&self) -> bool {
        self.now.is_some() && self.repeat == Repeat::Off && self.user.is_empty() && self.context_left() == 0
    }

    /// One song that was played by itself, from no list: found by a search, in all songs, in the history.
    pub fn is_loose(&self) -> bool {
        let from_a_list = |s: &ContextRef| {
            matches!(
                s,
                ContextRef::Album { .. }
                    | ContextRef::AlbumGroup { .. }
                    | ContextRef::Playlist { .. }
                    | ContextRef::Artist { .. }
                    | ContextRef::Liked
            )
        };
        self.context.as_ref().is_some_and(|c| c.entries.len() == 1 && !from_a_list(&c.source))
    }

    /// The edit that has `tracks` follow everything: at the end of the context, or queued when there is none.
    pub fn follow_with(&self, tracks: Vec<TrackUid>) -> QueueOp {
        let last = self.context.as_ref().and_then(|c| c.entries.get(*c.play_order().last()?));
        match last {
            Some(e) => QueueOp::Insert { after: e.id, tracks },
            None => QueueOp::Append { tracks },
        }
    }

    /// Apply an edit with no track facts ([`NoFacts`]): a shuffle treats each track as its own
    /// artist and album. The server uses [`Self::apply_with`].
    pub fn apply(&mut self, op: QueueOp) -> Result<Applied, QueueError> {
        self.apply_with(op, &NoFacts)
    }

    /// Apply an edit. On error the queue is unchanged: the edit runs on a copy that replaces the
    /// queue only when it succeeds.
    pub fn apply_with(&mut self, op: QueueOp, facts: &dyn Facts) -> Result<Applied, QueueError> {
        let mut next = self.clone();
        let applied = next.edit(op, facts)?;
        next.version.0 += 1;
        *self = next;
        Ok(applied)
    }

    fn edit(&mut self, op: QueueOp, facts: &dyn Facts) -> Result<Applied, QueueError> {
        match op {
            QueueOp::PlayContext { source, tracks, start, seed } => {
                return self.play_context(source, &tracks, start, Seed(seed), facts);
            }
            QueueOp::Replace { tracks, start } => {
                let start = (!tracks.is_empty()).then_some(start);
                return self.play_context(ContextRef::Tracks, &tracks, start, Seed(0), facts);
            }
            QueueOp::Append { tracks } => self.queue(self.user.len(), &tracks, facts)?,
            QueueOp::PlayNext { tracks } => self.queue(0, &tracks, facts)?,
            QueueOp::Insert { after, tracks } => self.insert(after, &tracks)?,
            QueueOp::Fill { tracks, beside, after } => self.fill(&tracks, beside, after)?,
            QueueOp::Remove { entries } => self.remove(&entries, facts)?,
            QueueOp::Move { entry, before } => self.move_entry(entry, before)?,
            QueueOp::Arrange { entries, beside, after } => self.arrange(&entries, beside, after)?,
            QueueOp::Jump { entry } => self.jump(entry)?,
            QueueOp::Advance { from } => {
                self.check_now(from)?;
                self.advance(facts);
            }
            QueueOp::Previous { from } => {
                self.check_now(from)?;
                self.previous();
            }
            QueueOp::SetShuffle { shuffle, seed } => return Ok(self.set_shuffle(shuffle, Seed(seed), facts)),
            QueueOp::ClearUserQueue => self.user.clear(),
            QueueOp::Clear => {
                self.user.clear();
                self.context = None;
                self.now = None;
                self.history.clear();
            }
            QueueOp::SetRepeat { repeat } => self.repeat = repeat,
        }
        Ok(Applied::default())
    }

    fn play_context(
        &mut self,
        source: ContextRef,
        tracks: &[TrackUid],
        start: Option<usize>,
        seed: Seed,
        facts: &dyn Facts,
    ) -> Result<Applied, QueueError> {
        if let Some(s) = start.filter(|s| *s >= tracks.len() && !tracks.is_empty()) {
            return Err(QueueError::StartOutOfRange { start: s, len: tracks.len() });
        }
        // An empty context has no track to start at.
        let start = start.filter(|_| !tracks.is_empty());
        if tracks.len() > MAX_ENTRIES {
            return Err(QueueError::TooLong(tracks.len()));
        }
        self.push_history_now();
        // Something else is opened: what was queued by hand goes too (owner, 2026-12-16).
        self.user.clear();
        let entries = self.mint(tracks);
        let mut ctx = Context { source, entries, order: None, position: None };
        let mut applied = Applied::default();
        if let Some(algorithm) = self.shuffle {
            let (order, notice) = shuffled(&ctx.entries, start, algorithm, seed, 0, None, facts);
            ctx.order = order;
            applied.notice = notice;
        }
        // The first track: `start` (first in a shuffled order too), else the order's first.
        let first = match (&ctx.order, start) {
            (_, Some(s)) => Some(s),
            (Some(o), None) => o.slots.first().map(|s| *s as usize),
            (None, None) => (!ctx.entries.is_empty()).then_some(0),
        };
        self.now = first.map(|s| Now::Context { slot: to_u32(s) });
        ctx.position = first.and_then(|s| ctx.play_order().iter().position(|x| *x == s)).map(to_u32);
        self.context = Some(ctx);
        Ok(applied)
    }

    fn insert(&mut self, after: EntryId, tracks: &[TrackUid]) -> Result<(), QueueError> {
        let ctx = self.context.as_ref().ok_or(QueueError::UnknownEntry(after))?;
        let slot = ctx.slot_of(after).ok_or(QueueError::UnknownEntry(after))?;
        let len = ctx.entries.len() + tracks.len();
        if len > MAX_ENTRIES {
            return Err(QueueError::TooLong(len));
        }
        // Never before what has played: the position, or the slot itself when shuffle left it out.
        let place = ctx.play_order().iter().position(|s| *s == slot);
        let next = ctx.position.map_or(0, |p| p as usize + 1);
        let place = place.map_or(next, |p| p + 1).max(next);
        // Unshuffled, the play order is the entries' own, so the place is the slot.
        let at = if ctx.order.is_some() { slot + 1 } else { place };
        let new = self.mint(tracks);
        self.put_in_context(at, place, new);
        Ok(())
    }

    /// New entries in the user queue from place `at` on.
    fn queue(&mut self, at: usize, tracks: &[TrackUid], facts: &dyn Facts) -> Result<(), QueueError> {
        Self::check_user(self.user.len() + tracks.len())?;
        let new = self.mint(tracks);
        self.user.splice(at..at, new);
        self.start_if_idle(facts);
        Ok(())
    }

    /// When nothing plays and the user queue gains entries, the first one plays.
    fn start_if_idle(&mut self, facts: &dyn Facts) {
        if self.now.is_none() && !self.user.is_empty() && self.context_left() == 0 {
            self.advance(facts);
        }
    }

    /// Context tracks after the position.
    fn context_left(&self) -> usize {
        self.context
            .as_ref()
            .map_or(0, |c| c.play_order().len().saturating_sub(c.position.map_or(0, |p| p as usize + 1)))
    }

    fn check_now(&self, from: Option<EntryId>) -> Result<(), QueueError> {
        if self.current() == from { Ok(()) } else { Err(QueueError::NotCurrent(from)) }
    }

    fn push_history_now(&mut self) {
        let played = match self.now {
            Some(Now::User { entry }) => Played { entry, from: Layer::User },
            Some(Now::Context { .. }) => match self.now_entry() {
                Some(entry) => Played { entry, from: Layer::Context },
                None => return,
            },
            None => return,
        };
        self.history.push_back(played);
        while self.history.len() > MAX_HISTORY {
            self.history.pop_front();
        }
    }

    /// Next: the user queue first, then the context, then (repeat all) a new pass, else stop.
    fn advance(&mut self, facts: &dyn Facts) {
        self.push_history_now();
        if !self.user.is_empty() {
            let entry = self.user.remove(0);
            self.now = Some(Now::User { entry });
            return;
        }
        let Some(ctx) = self.context.as_mut() else {
            self.now = None;
            return;
        };
        let order = ctx.play_order();
        let next = ctx.position.map_or(0, |p| p as usize + 1);
        if let Some(slot) = order.get(next) {
            ctx.position = Some(to_u32(next));
            self.now = Some(Now::Context { slot: to_u32(*slot) });
            return;
        }
        if self.repeat == Repeat::All && !order.is_empty() {
            // A new pass: a shuffled context draws a new order, kept clear of the old tail.
            if let Some(o) = ctx.order.clone() {
                let previous: Vec<usize> = order.clone();
                let (new, _) = shuffled(&ctx.entries, None, o.algorithm, o.seed, o.cycle + 1, Some(&previous), facts);
                ctx.order = new;
            }
            let order = ctx.play_order();
            ctx.position = Some(0);
            self.now = order.first().map(|s| Now::Context { slot: to_u32(*s) });
            return;
        }
        // The end: nothing plays; the context stays (its position at the end).
        self.now = None;
    }

    /// Back to the last played entry; the current one goes back where it came from.
    fn previous(&mut self) {
        let Some(last) = self.history.pop_back() else { return };
        match self.now {
            Some(Now::User { entry }) => self.user.insert(0, entry),
            Some(Now::Context { .. }) => {
                if let Some(c) = self.context.as_mut() {
                    c.position = c.position.and_then(|p| p.checked_sub(1));
                }
            }
            None => {}
        }
        // The entry may have moved into the user queue since it played (promoted): it plays now,
        // so it leaves the queue (an entry is in one place only).
        self.user.retain(|e| e.id != last.entry.id);
        match last.from {
            Layer::User => self.now = Some(Now::User { entry: last.entry }),
            Layer::Context => {
                let Some(c) = self.context.as_mut() else {
                    self.now = Some(Now::User { entry: last.entry });
                    return;
                };
                let Some(slot) = c.slot_of(last.entry.id) else {
                    // The context changed since: play the entry on its own.
                    self.now = Some(Now::User { entry: last.entry });
                    return;
                };
                c.position = c.play_order().iter().position(|s| *s == slot).map(to_u32);
                self.now = Some(Now::Context { slot: to_u32(slot) });
            }
        }
    }

    fn set_shuffle(&mut self, shuffle: Option<Algorithm>, seed: Seed, facts: &dyn Facts) -> Applied {
        self.shuffle = shuffle;
        if self.is_whole_library() {
            return self.shuffle_to_come(seed, facts);
        }
        let current_slot = match self.now {
            Some(Now::Context { slot }) => Some(slot as usize),
            _ => None,
        };
        let Some(ctx) = self.context.as_mut() else { return Applied::default() };
        // The last context track started, as a slot (the position indexes the *play order*, which
        // is about to change).
        let last_started = ctx.position.and_then(|p| ctx.play_order().get(p as usize).copied());
        let mut applied = Applied::default();
        if let Some(algorithm) = shuffle {
            // Everything else is shuffled; the current track stays first.
            let (order, notice) = shuffled(&ctx.entries, current_slot, algorithm, seed, 0, None, facts);
            ctx.order = order;
            applied.notice = notice;
            ctx.position = current_slot.and_then(|s| ctx.play_order().iter().position(|x| *x == s)).map(to_u32);
        } else {
            ctx.order = None;
            // Off: continue in context order after the current track (or the last one started).
            ctx.position = current_slot.or(last_started).map(to_u32);
        }
        applied
    }

    fn remove(&mut self, ids: &[EntryId], facts: &dyn Facts) -> Result<(), QueueError> {
        let known = |id: EntryId| {
            self.user.iter().any(|e| e.id == id)
                || self.context.as_ref().is_some_and(|c| c.slot_of(id).is_some())
                || matches!(self.now, Some(Now::User { entry }) if entry.id == id)
        };
        if let Some(&missing) = ids.iter().find(|&&id| !known(id)) {
            return Err(QueueError::UnknownEntry(missing));
        }
        let current_goes = self.current().is_some_and(|c| ids.contains(&c));
        self.user.retain(|e| !ids.contains(&e.id));
        if let Some(ctx) = self.context.as_mut() {
            let current_slot = match self.now {
                Some(Now::Context { slot }) => Some(slot as usize),
                _ => None,
            };
            // Each slot once, even if an id was named twice.
            let mut gone: Vec<usize> = ids.iter().filter_map(|id| ctx.slot_of(*id)).collect();
            gone.sort_unstable();
            gone.dedup();
            if !gone.is_empty() {
                let order = ctx.play_order();
                let pos = ctx.position.map(|p| p as usize);
                // The position counts the kept tracks before (and at) it.
                let kept_before = pos.map(|p| order.iter().take(p + 1).filter(|s| !gone.contains(s)).count());
                let remap = |s: usize| s - gone.iter().filter(|g| **g < s).count();
                let new_slots: Vec<u32> =
                    order.iter().filter(|s| !gone.contains(s)).map(|s| to_u32(remap(*s))).collect();
                ctx.entries =
                    ctx.entries.iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|(_, e)| *e).collect();
                if let Some(o) = ctx.order.as_mut() {
                    o.slots = new_slots;
                }
                ctx.position = kept_before.and_then(|k| k.checked_sub(1)).map(to_u32);
                if let Some(s) = current_slot.filter(|s| !gone.contains(s)) {
                    self.now = Some(Now::Context { slot: to_u32(remap(s)) });
                }
            }
        }
        if current_goes {
            // What would play next starts (not counted as played).
            self.now = None;
            self.advance_without_history(facts);
        }
        Ok(())
    }

    fn advance_without_history(&mut self, facts: &dyn Facts) {
        let history = std::mem::take(&mut self.history);
        self.advance(facts);
        self.history = history;
    }

    fn move_entry(&mut self, entry: EntryId, before: Option<EntryId>) -> Result<(), QueueError> {
        if before == Some(entry) {
            return Err(QueueError::MoveBeforeItself);
        }
        if let Some(b) = before
            && !self.user.iter().any(|e| e.id == b)
        {
            return Err(QueueError::MoveTargetNotQueued);
        }
        let moved = if let Some(i) = self.user.iter().position(|e| e.id == entry) {
            self.user.remove(i)
        } else {
            // A context entry (not the current one) is promoted into the user queue.
            let ctx = self.context.as_mut().ok_or(QueueError::UnknownEntry(entry))?;
            let slot = ctx.slot_of(entry).ok_or(QueueError::UnknownEntry(entry))?;
            if matches!(self.now, Some(Now::Context { slot: s }) if s as usize == slot) {
                return Err(QueueError::MoveTargetNotQueued);
            }
            Self::check_user(self.user.len() + 1)?;
            let e = ctx.entries[slot];
            self.remove(&[entry], &NoFacts)?;
            e
        };
        let to = before.and_then(|b| self.user.iter().position(|e| e.id == b)).unwrap_or(self.user.len());
        self.user.insert(to, moved);
        Ok(())
    }

    fn jump(&mut self, entry: EntryId) -> Result<(), QueueError> {
        if self.current() == Some(entry) {
            return Ok(());
        }
        if let Some(i) = self.user.iter().position(|e| e.id == entry) {
            self.push_history_now();
            let e = self.user[i];
            self.user.drain(..=i);
            self.now = Some(Now::User { entry: e });
            return Ok(());
        }
        let in_context = self.context.as_ref().is_some_and(|c| c.slot_of(entry).is_some());
        if !in_context && let Some(played) = self.history.iter().find(|p| p.entry.id == entry).copied() {
            // Played earlier, from a list that is gone: it plays on its own, then the queue goes on.
            self.history.retain(|p| p.entry.id != entry);
            self.push_history_now();
            self.now = Some(Now::User { entry: played.entry });
            return Ok(());
        }
        let ctx = self.context.as_mut().ok_or(QueueError::UnknownEntry(entry))?;
        let slot = ctx.slot_of(entry).ok_or(QueueError::UnknownEntry(entry))?;
        let Some(pos) = ctx.play_order().iter().position(|s| *s == slot) else {
            // Left out of the shuffled order (excluded): it still plays when picked.
            return Err(QueueError::UnknownEntry(entry));
        };
        self.push_history_now();
        let ctx = self.context.as_mut().ok_or(QueueError::UnknownEntry(entry))?;
        ctx.position = Some(to_u32(pos));
        self.now = Some(Now::Context { slot: to_u32(slot) });
        Ok(())
    }

    /// Check the invariants of a queue read back from storage.
    pub fn validate(self) -> Result<Self, QueueError> {
        let mut seen = HashSet::new();
        let ctx_entries = self.context.as_ref().map(|c| c.entries.as_slice()).unwrap_or_default();
        let now_user = match self.now {
            Some(Now::User { entry }) => Some(entry),
            _ => None,
        };
        for e in ctx_entries.iter().chain(&self.user).chain(now_user.iter()) {
            if !seen.insert(e.id) {
                return Err(QueueError::Inconsistent("duplicate entry id"));
            }
            if e.id.0 >= self.next_id {
                return Err(QueueError::Inconsistent("entry id not below the id counter"));
            }
        }
        if ctx_entries.len() > MAX_ENTRIES || self.user.len() > MAX_USER || self.history.len() > MAX_HISTORY {
            return Err(QueueError::Inconsistent("longer than the limit"));
        }
        if let Some(c) = &self.context {
            if let Some(o) = &c.order {
                let mut slots = HashSet::new();
                if !o.slots.iter().all(|s| (*s as usize) < c.entries.len() && slots.insert(*s)) {
                    return Err(QueueError::Inconsistent("shuffle order isn't a permutation of the context's slots"));
                }
            }
            if c.position.is_some_and(|p| p as usize >= c.play_order().len()) {
                return Err(QueueError::Inconsistent("context position past its play order"));
            }
        }
        if let Some(Now::Context { slot }) = self.now
            && self.context.as_ref().is_none_or(|c| slot as usize >= c.entries.len())
        {
            return Err(QueueError::Inconsistent("current context slot doesn't exist"));
        }
        Ok(self)
    }

    const fn check_user(len: usize) -> Result<(), QueueError> {
        if len > MAX_USER { Err(QueueError::UserQueueTooLong(len)) } else { Ok(()) }
    }

    /// New entries with fresh ids. Only called after the length checks.
    fn mint(&mut self, tracks: &[Uid<Track>]) -> Vec<Entry> {
        tracks
            .iter()
            .map(|&track| {
                let id = EntryId(self.next_id);
                self.next_id += 1;
                Entry { id, track }
            })
            .collect()
    }
}

/// A shuffled order of a context's slots (`first` first), or `None` when it plays in order
/// (every entry excluded: the notice says so).
fn shuffled(
    entries: &[Entry],
    first: Option<usize>,
    algorithm: Algorithm,
    seed: Seed,
    cycle: u32,
    previous: Option<&[usize]>,
    facts: &dyn Facts,
) -> (Option<ShuffleOrder>, Option<shuffle::Fallback>) {
    // Keys: the artist and album uuids when known, else the track's own (each track apart).
    let items: Vec<shuffle::Entry<usize, u128>> = entries
        .iter()
        .enumerate()
        .filter_map(|(slot, e)| {
            let f = facts.facts(e.track);
            let own = e.track.uuid().as_u128();
            let excluded = f.excluded && Some(slot) != first;
            let weight = if f.excluded { Weight::NEVER } else { f.taste.weight_in(algorithm) };
            // Chance leaves excluded entries out; the others get weight 0 (never).
            (!excluded || algorithm != Algorithm::Pure).then(|| shuffle::Entry {
                id: slot,
                artist: f.artist.map_or(own, |a| a.uuid().as_u128()),
                album: f.album.map_or(own, |a| a.uuid().as_u128()),
                weight,
            })
        })
        .collect();
    let o = shuffle::order(&items, first, algorithm, seed, cycle, previous);
    if o.fallback.is_some() {
        return (None, o.fallback);
    }
    let slots = o.ids.into_iter().map(to_u32).collect();
    (Some(ShuffleOrder { algorithm, seed, cycle, slots }), None)
}

mod arrange;
mod whole;
pub use whole::{DEAL_BELOW, DEALT_AHEAD};
#[cfg(test)]
mod tests;
