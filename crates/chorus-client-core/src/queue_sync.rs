//! The player's queue against the server's (docs/design/CLIENT-CORE.md §Queue sync; CONNECT.md).
//!
//! Owner's choice (CLIENT-CORE.md open question 4, 2026-12-09): local
//! edits are *intents* replayed on top of the server's queue, never overwritten by it.
//!
//! - `base` is the last queue the server confirmed; `pending` the intents it hasn't yet. What
//!   the player shows and plays is `local` = `base` + `pending`, re-derived whenever `base`
//!   changes (an edit confirmed, a 409 carrying the server's queue, someone else's edit).
//! - An intent that no longer fits (it removes an entry someone else removed) is dropped and
//!   reported; the others still apply.
//! - A move is aimed again ([`aim`]) when the queue changed around it: at the nearest neighbour that is left, and with
//!   its song put in again if a radio had replaced it. It is dropped only when nothing around it is left.
//! - An intent that waited long (no server, a restart) is *late*. When the queue moved on meanwhile,
//!   the late ones that say what plays are forgotten ([`QueueSync::forget_late`]): a phone opened
//!   hours later replaced what the desktop was playing. Songs added late are still added, and moves still made.
//! - **Entry ids.** The server mints ids with its own counter, which `QueueDto` doesn't carry,
//!   and a rebase mints new ones anyway. Each intent remembers the ids it created; when a
//!   re-derivation (or the server's answer) gives them other ids, later intents that name them
//!   (`jump`, `remove`, `move`) are rewritten, and the caller remaps what it is playing through
//!   the same [`Remap`].
//!
//! Pure: no I/O, no clock. The player actor drives it (one edit in flight at a time).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use chorus_domain::id::TrackUid;
use chorus_domain::queue::{Entry, EntryId, Queue, QueueError, QueueOp};
use chorus_wire::queue::{Edit, QueueDto};

use crate::taste::Known;

mod aim;
pub use aim::{Aimed, aim};

/// A queue from the server's DTO. The DTO has no id counter; the next id after the largest is
/// enough for a client (ids it mints are provisional until the server answers).
pub fn queue_of(dto: &QueueDto) -> Result<Queue, QueueError> {
    // A server with the two layers sends the whole document: take it as is (validated).
    if let Some(state) = &dto.state {
        return (**state).clone().validate();
    }
    let next_id = dto.entries.iter().map(|e| e.id).max().map_or(Ok(0), |id| {
        serde_json::to_value(id)
            .ok()
            .and_then(|v| v.as_u64())
            .map(|n| n + 1)
            .ok_or(QueueError::Inconsistent("entry id is not a number"))
    })?;
    let v = serde_json::json!({
        "version": dto.version, "entries": dto.entries, "current": dto.current,
        "repeat": dto.repeat, "next_id": next_id,
    });
    serde_json::from_value::<Queue>(v).map_err(|_| QueueError::Inconsistent("not a queue"))?.validate()
}

/// An edit not yet confirmed by the server.
#[derive(Debug, Clone)]
struct Intent {
    seq: u64,
    op: QueueOp,
    /// The entries this intent created when last applied, in minting order.
    created: Vec<Entry>,
    late: bool,
    /// Picked for the device that plays, which is told to play it.
    play: bool,
    /// It was sent and nothing was heard of it: the server may have it.
    unsure: bool,
    /// What was known of the songs then. Replayed with it, a shuffle stays as it is, though a song was loved since.
    known: Arc<Known>,
}

/// Whether `op` adds songs and leaves what plays alone.
const fn only_adds(op: &QueueOp) -> bool {
    matches!(op, QueueOp::Append { .. } | QueueOp::PlayNext { .. } | QueueOp::Insert { .. } | QueueOp::Fill { .. })
}

/// Whether `op` puts songs in another place of the queue.
const fn moves(op: &QueueOp) -> bool {
    matches!(op, QueueOp::Arrange { .. } | QueueOp::Move { .. })
}

/// The entries an adding or moving `op` names.
fn named(op: &QueueOp) -> Vec<EntryId> {
    match op {
        QueueOp::Insert { after, .. } => vec![*after],
        QueueOp::Fill { beside, .. } => vec![*beside],
        QueueOp::Arrange { entries, beside, .. } => entries.iter().copied().chain([*beside]).collect(),
        QueueOp::Move { entry, before } => std::iter::once(*entry).chain(*before).collect(),
        _ => Vec::new(),
    }
}

/// The songs an order is drawn for when `op` is applied to `queue`; none when it draws no new one.
pub fn drawn(queue: &Queue, op: &QueueOp) -> Vec<TrackUid> {
    match op {
        QueueOp::SetShuffle { shuffle: Some(_), .. } => queue.tracks().collect(),
        QueueOp::PlayContext { tracks, .. } | QueueOp::Replace { tracks, .. } if queue.shuffle().is_some() => {
            tracks.clone()
        }
        _ => Vec::new(),
    }
}

/// How entry ids moved in a re-derivation, and the intents that no longer fit (none that may be in the queue already).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Remap {
    pub ids: HashMap<EntryId, EntryId>,
    pub dropped: Vec<(QueueOp, QueueError)>,
}

impl Remap {
    pub fn id(&self, id: EntryId) -> EntryId {
        self.ids.get(&id).copied().unwrap_or(id)
    }
}

/// See the module docs.
#[derive(Debug, Clone, Default)]
pub struct QueueSync {
    base: Queue,
    pending: VecDeque<Intent>,
    local: Queue,
    next_seq: u64,
    /// Counts changes to `base` or `pending`, so a caller saves them only when they changed.
    revision: u64,
    /// What is known of the songs of the last order drawn here.
    known: Arc<Known>,
}

impl QueueSync {
    pub fn new(base: Queue) -> Self {
        Self { local: base.clone(), base, pending: VecDeque::new(), next_seq: 0, revision: 0, known: Arc::default() }
    }

    /// Edits kept from before a restart, replayed on their `base` (those that no longer fit
    /// are dropped and returned). `known`: of the songs in them.
    pub fn restore(base: Queue, ops: Vec<QueueOp>, known: Arc<Known>) -> (Self, Vec<(QueueOp, QueueError)>) {
        let mut qs = Self::new(base);
        qs.known = known;
        let dropped = ops.into_iter().filter_map(|op| qs.edit(op.clone()).err().map(|e| (op, e))).collect();
        qs.mark_late();
        // The app may have ended just before the answer.
        qs.mark_unsure();
        (qs, dropped)
    }

    /// The server queue the pending intents were made on, the intents in order, and what they know of the songs.
    pub fn kept(&self) -> (&Queue, Vec<QueueOp>, &Arc<Known>) {
        (&self.base, self.pending.iter().map(|i| i.op.clone()).collect(), &self.known)
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// What plays and shows: the server's queue with the pending intents applied.
    pub fn local(&self) -> &Queue {
        &self.local
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// What the next edits know of the songs ([`drawn`]). While others wait, what those know is kept beside it.
    pub fn know(&mut self, known: Known) {
        let waits = !self.pending.is_empty();
        self.known = Arc::new(if waits { self.known.and(known) } else { known });
    }

    /// Apply an edit locally and keep it as an intent. Refused (and forgotten) if it doesn't fit.
    pub fn edit(&mut self, op: QueueOp) -> Result<(), QueueError> {
        self.intend(op, false)
    }

    /// An edit that picks what another device plays now.
    pub fn pick(&mut self, op: QueueOp) -> Result<(), QueueError> {
        self.intend(op, true)
    }

    /// Whether such a pick still waits for the server.
    pub fn picks(&self) -> bool {
        self.pending.iter().any(|i| i.play)
    }

    fn intend(&mut self, op: QueueOp, play: bool) -> Result<(), QueueError> {
        let op = self.opened(op);
        let created = apply(&mut self.local, &op, &self.known)?;
        self.next_seq += 1;
        self.revision += 1;
        let known = self.known.clone();
        self.pending.push_back(Intent { seq: self.next_seq, op, created, late: false, play, unsure: false, known });
        Ok(())
    }

    /// A shuffled list that names no first song gets the one drawn here. It is heard at once, and the server, which
    /// knows more of what was played, would draw another: the song changed under the listener a moment later.
    fn opened(&self, op: QueueOp) -> QueueOp {
        let QueueOp::PlayContext { tracks, start: None, .. } = &op else { return op };
        if self.local.shuffle().is_none() {
            return op;
        }
        let mut drawn = self.local.clone();
        // With all of them hated they play in order, which naming one would undo.
        let first = match drawn.apply_with(op.clone(), &*self.known) {
            Ok(applied) if applied.notice.is_none() => drawn.current_track(),
            _ => None,
        };
        let at = first.and_then(|first| tracks.iter().position(|t| *t == first));
        match op {
            QueueOp::PlayContext { source, tracks, seed, .. } => {
                QueueOp::PlayContext { source, tracks, start: at, seed }
            }
            other => other,
        }
    }

    /// What waits now has waited long: another device doesn't start by itself any more.
    pub fn mark_late(&mut self) {
        self.pending.iter_mut().for_each(|i| (i.late, i.play) = (true, false));
    }

    /// The answer to the edit sent last was lost: it may be in the server's queue already.
    pub fn mark_unsure(&mut self) {
        if let Some(first) = self.pending.front_mut() {
            first.unsure = true;
        }
    }

    /// Before adopting `server`: if the queue moved on, forget the late intents that don't only
    /// add or move songs, and what was done to the songs of a forgotten one: ids are counted per queue, so in the
    /// other one they are other songs. Answers how many.
    pub fn forget_late(&mut self, server: &Queue) -> usize {
        if server.version() == self.base.version() {
            return 0;
        }
        let before = self.pending.len();
        let mut gone: HashSet<EntryId> = HashSet::new();
        self.pending.retain(|i| {
            let stays = !i.late || (only_adds(&i.op) || moves(&i.op)) && named(&i.op).iter().all(|e| !gone.contains(e));
            if !stays {
                gone.extend(i.created.iter().map(|e| e.id));
            }
            stays
        });
        before - self.pending.len()
    }

    /// The intent to send next, and its number.
    pub fn next_to_send(&self) -> Option<(u64, Edit)> {
        self.pending.front().map(|i| (i.seq, Edit { expect: self.base.version(), op: i.op.clone(), play: i.play }))
    }

    /// No server (offline-only use, or tests): every intent is final at once.
    pub fn settle_locally(&mut self) {
        self.revision += 1;
        self.pending.clear();
        self.base = self.local.clone();
    }

    /// The server applied intent `seq` and answered `server`.
    pub fn confirmed(&mut self, seq: u64, server: Queue) -> Remap {
        let mut ids = HashMap::new();
        if self.pending.front().is_some_and(|i| i.seq == seq)
            && let Some(intent) = self.pending.pop_front()
        {
            pair(&intent.created, &new_entries(&self.base, &server), &mut ids);
        }
        self.base = server;
        self.rederive(ids)
    }

    /// Whether a queue the server told is older than what is known here (or the same): two edits at once can be
    /// told in the wrong order.
    pub fn is_old(&self, server: &Queue) -> bool {
        server.version() <= self.base.version()
    }

    /// The server's queue now, whatever its version (a restored server counts from a lower one again): someone
    /// else's edit, or a 409's body. The intents are replayed on it, save songs that turn out to be in it.
    pub fn adopt(&mut self, server: Queue) -> Remap {
        if self.first_landed(&server)
            && let Some(first) = self.pending.front().map(|i| i.seq)
        {
            return self.confirmed(first, server);
        }
        self.base = server;
        self.rederive(HashMap::new())
    }

    /// Whether the songs the first intent adds are in `server` though its answer never came. It was made on `base`,
    /// so nothing can have been added before them. Other intents may be repeated: they say how things end up.
    fn first_landed(&self, server: &Queue) -> bool {
        let Some(first) = self.pending.front().filter(|i| i.unsure && only_adds(&i.op)) else { return false };
        let tracks = |entries: &[Entry]| {
            let mut t: Vec<TrackUid> = entries.iter().map(|e| e.track).collect();
            t.sort_unstable();
            t
        };
        let new = new_entries(&self.base, server);
        !self.is_old(server) && new.get(..first.created.len()).is_some_and(|n| tracks(n) == tracks(&first.created))
    }

    /// The server refused intent `seq` (422/400): forget it.
    pub fn refused(&mut self, seq: u64) -> Remap {
        self.pending.retain(|i| i.seq != seq);
        self.rederive(HashMap::new())
    }

    fn rederive(&mut self, mut ids: HashMap<EntryId, EntryId>) -> Remap {
        self.revision += 1;
        let mut local = self.base.clone();
        let mut kept = VecDeque::with_capacity(self.pending.len());
        let mut dropped = Vec::new();
        let seen = std::mem::take(&mut self.local).entries();
        for intent in std::mem::take(&mut self.pending) {
            let op = rewrite(intent.op.clone(), &ids);
            match apply(&mut local, &op, &intent.known) {
                Ok(created) => {
                    pair(&intent.created, &created, &mut ids);
                    kept.push_back(Intent { op, created, ..intent });
                }
                Err(e) => match self.aimed(&mut local, &seen, &op, &intent, &mut ids) {
                    Some(again) => kept.extend(again),
                    // The server had it already, only its answer was lost: a song moved on from is not current now.
                    None if intent.unsure => {}
                    None => dropped.push((op, e)),
                },
            }
        }
        self.pending = kept;
        self.local = local;
        Remap { ids, dropped }
    }

    /// `op`, a move that no longer fits `local`, [aimed](aim) again and applied: the intents that take its place.
    /// `seen`: the list as it was here, under the ids of then.
    fn aimed(
        &mut self,
        local: &mut Queue,
        seen: &[Entry],
        op: &QueueOp,
        intent: &Intent,
        ids: &mut HashMap<EntryId, EntryId>,
    ) -> Option<Vec<Intent>> {
        let QueueOp::Arrange { entries, beside, after } = op else { return None };
        let now = |e: &Entry| Entry { id: ids.get(&e.id).copied().unwrap_or(e.id), track: e.track };
        let seen: Vec<Entry> = seen.iter().map(now).collect();
        let Aimed { ops, lost } = aim(local, &seen, (entries, *beside, *after))?;
        let mut next = local.clone();
        let mut again = Vec::with_capacity(ops.len());
        for op in ops {
            let created = apply(&mut next, &op, &intent.known).ok()?;
            pair(&lost, &created, ids);
            self.next_seq += 1;
            again.push(Intent { seq: self.next_seq, op, created, unsure: false, ..intent.clone() });
        }
        *local = next;
        Some(again)
    }
}

/// Apply `op`; the entries it created.
fn apply(q: &mut Queue, op: &QueueOp, known: &Known) -> Result<Vec<Entry>, QueueError> {
    let before = q.clone();
    q.apply_with(op.clone(), known)?;
    Ok(new_entries(&before, q))
}

/// The entries of `after` that `before` didn't have, in minting order.
fn new_entries(before: &Queue, after: &Queue) -> Vec<Entry> {
    let old: HashSet<EntryId> = before.entries().iter().map(|e| e.id).collect();
    let mut new: Vec<Entry> = after.entries().into_iter().filter(|e| !old.contains(&e.id)).collect();
    new.sort_by_key(|e| e.id);
    new
}

/// Which of the entries `new` each of `old` is: the same track, the nth of it to the nth. Never by
/// place: the server knows what was heard, which this device doesn't [`crate::taste`], so its order differs, and it may leave
/// songs out. Paired by place, the playing song took another one's name (2026-12-12).
fn pair(old: &[Entry], new: &[Entry], ids: &mut HashMap<EntryId, EntryId>) {
    let mut of_track: HashMap<TrackUid, VecDeque<EntryId>> = HashMap::new();
    for e in new {
        of_track.entry(e.track).or_default().push_back(e.id);
    }
    for e in old {
        if let Some(id) = of_track.get_mut(&e.track).and_then(VecDeque::pop_front)
            && id != e.id
        {
            ids.insert(e.id, id);
        }
    }
}

/// `op` with the entry ids it names moved through `ids`.
fn rewrite(op: QueueOp, ids: &HashMap<EntryId, EntryId>) -> QueueOp {
    let m = |id: EntryId| ids.get(&id).copied().unwrap_or(id);
    match op {
        QueueOp::Remove { entries } => QueueOp::Remove { entries: entries.into_iter().map(m).collect() },
        QueueOp::Move { entry, before } => QueueOp::Move { entry: m(entry), before: before.map(m) },
        QueueOp::Arrange { entries, beside, after } => {
            QueueOp::Arrange { entries: entries.into_iter().map(m).collect(), beside: m(beside), after }
        }
        QueueOp::Insert { after, tracks } => QueueOp::Insert { after: m(after), tracks },
        QueueOp::Fill { tracks, beside, after } => QueueOp::Fill { tracks, beside: m(beside), after },
        QueueOp::Jump { entry } => QueueOp::Jump { entry: m(entry) },
        QueueOp::Advance { from } => QueueOp::Advance { from: from.map(m) },
        QueueOp::Previous { from } => QueueOp::Previous { from: from.map(m) },
        op @ (QueueOp::PlayContext { .. }
        | QueueOp::Replace { .. }
        | QueueOp::Append { .. }
        | QueueOp::PlayNext { .. }
        | QueueOp::SetShuffle { .. }
        | QueueOp::ClearUserQueue
        | QueueOp::Clear
        | QueueOp::SetRepeat { .. }) => op,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use chorus_domain::id::Uid;
    use chorus_domain::queue::{QueueVersion, Repeat};

    use super::*;

    fn t(ids: &[i64]) -> Vec<TrackUid> {
        ids.iter().map(|&i| Uid::from_u128(i.unsigned_abs().into())).collect()
    }

    fn tracks(q: &Queue) -> Vec<i64> {
        q.entries().iter().map(|e| i64::try_from(e.track.uuid().as_u128()).unwrap_or(-1)).collect()
    }

    /// The server's queue after `ops` (the server's own apply, its own ids).
    fn server(ops: &[QueueOp]) -> Queue {
        let mut q = Queue::default();
        for op in ops {
            q.apply(op.clone()).unwrap();
        }
        q
    }

    /// G-009: kept intents replay on their base after a restart; one that no longer fits is
    /// dropped and reported, and every change moves the revision.
    #[test]
    fn kept_intents_restore_on_their_base() {
        let mut s = QueueSync::new(Queue::default());
        let r0 = s.revision();
        s.edit(QueueOp::Append { tracks: t(&[1, 2]) }).unwrap();
        assert!(s.revision() > r0);
        let (base, ops, _) = s.kept();
        let mut ops = ops;
        let id = |n: u64| serde_json::from_value::<EntryId>(serde_json::json!(n)).unwrap();
        ops.push(QueueOp::Remove { entries: vec![id(0)] });
        ops.push(QueueOp::Jump { entry: id(99) });
        let (restored, dropped) = QueueSync::restore(base.clone(), ops, Arc::default());
        assert_eq!(restored.pending(), 2, "the append and the remove of its first entry");
        assert_eq!(restored.local().entries().len(), 1);
        assert_eq!(dropped.len(), 1, "the jump to an entry that never was");
    }

    /// A phone opened hours later: its old "play this" doesn't replace what plays now, the song it
    /// added is added. Without another's edit, everything it did offline still counts.
    #[test]
    fn late_intents_do_not_replace_a_queue_that_moved_on() {
        let base = server(&[QueueOp::Append { tracks: t(&[1, 2]) }]);
        let ops = vec![QueueOp::Append { tracks: t(&[7]) }, QueueOp::Replace { tracks: t(&[10]), start: 0 }];
        let (mut s, _) = QueueSync::restore(base.clone(), ops.clone(), Arc::default());
        assert_eq!(s.forget_late(&base), 0, "nobody else changed it");
        let moved =
            server(&[QueueOp::Append { tracks: t(&[1, 2]) }, QueueOp::Replace { tracks: t(&[5, 6]), start: 0 }]);
        assert_eq!(s.forget_late(&moved), 1);
        s.adopt(moved.clone());
        assert_eq!(tracks(s.local()), [5, 7, 6], "what plays stays; the added song waits in the user's queue");

        let mut live = QueueSync::new(base);
        live.pick(ops[1].clone()).unwrap();
        assert_eq!(live.forget_late(&moved), 0, "just asked for: it wins, as before");
        live.adopt(moved);
        assert!(live.next_to_send().unwrap().1.play, "replayed after a conflict, it is still picked");
        live.mark_late();
        assert!(!live.picks(), "nothing starts to play hours later");
    }

    /// Two devices that go on from one queue give new songs the same ids: a song moved in the list played here without
    /// a network is another song in the list that was started elsewhere meanwhile.
    #[test]
    fn a_late_move_in_a_forgotten_list_moves_nothing_in_another() {
        let first = QueueOp::Append { tracks: t(&[1, 2]) };
        let base = server(std::slice::from_ref(&first));
        let mut s = QueueSync::new(base);
        s.edit(QueueOp::Replace { tracks: t(&[10, 11, 12, 13]), start: 0 }).unwrap();
        let here: Vec<EntryId> = s.local().entries().iter().map(|e| e.id).collect();
        s.edit(QueueOp::Arrange { entries: vec![here[3]], beside: here[1], after: false }).unwrap();
        assert_eq!(tracks(s.local()), [10, 13, 11, 12]);
        s.mark_late();
        let theirs = server(&[first, QueueOp::Replace { tracks: t(&[20, 21, 22, 23]), start: 0 }]);
        assert_eq!(theirs.entries().iter().map(|e| e.id).collect::<Vec<_>>(), here, "the same ids");
        assert_eq!(s.forget_late(&theirs), 2, "the list, and the move in it");
        s.adopt(theirs);
        assert_eq!(tracks(s.local()), [20, 21, 22, 23]);
    }

    #[test]
    fn a_dto_round_trips_and_keeps_the_invariants() {
        let q = server(&[QueueOp::Append { tracks: t(&[1, 2]) }, QueueOp::SetRepeat { repeat: Repeat::All }]);
        let dto = QueueDto {
            version: q.version(),
            entries: q.entries(),
            current: q.current(),
            repeat: q.repeat(),
            position_ms: 0,
            state: None,
        };
        let back = queue_of(&dto).unwrap();
        assert_eq!((back.entries(), back.version(), back.repeat()), (q.entries(), q.version(), Repeat::All));
        let dangling = QueueDto { current: Some(back.entries()[0].id), entries: vec![], ..dto };
        assert!(queue_of(&dangling).is_err());
    }

    #[test]
    fn a_conflict_replays_intents_and_remaps_the_ids_they_minted() {
        // We think the queue is empty; meanwhile the server got two entries from another device.
        let mut s = QueueSync::new(Queue::default());
        s.edit(QueueOp::Replace { tracks: t(&[10]), start: 0 }).unwrap();
        let mine = s.local().current().unwrap();
        s.edit(QueueOp::Append { tracks: t(&[11]) }).unwrap();
        let appended = s.local().entries()[1].id;
        s.edit(QueueOp::Jump { entry: appended }).unwrap();
        let (_, first) = s.next_to_send().unwrap();
        assert_eq!(first.expect, QueueVersion(0));

        let theirs = server(&[QueueOp::Append { tracks: t(&[1, 2]) }]);
        let remap = s.adopt(theirs.clone());
        assert_eq!(remap.dropped, vec![]);
        // Replace wins (it replaces), the ids moved past the server's, the jump followed.
        assert_eq!(tracks(s.local()), [10, 11]);
        let (now_mine, now_appended) = (s.local().entries()[0].id, s.local().entries()[1].id);
        assert_ne!(now_mine, mine);
        assert_eq!((remap.id(mine), remap.id(appended)), (now_mine, now_appended));
        assert_eq!(s.local().current(), Some(now_appended));
        assert_eq!(s.next_to_send().unwrap().1.expect, theirs.version());

        // The server applies the three intents one by one; its ids are the ones we derived.
        let mut srv = theirs;
        for _ in 0..3 {
            let (seq, Edit { expect, op, .. }) = s.next_to_send().unwrap();
            assert_eq!(expect, srv.version());
            srv.apply(op).unwrap();
            let r = s.confirmed(seq, srv.clone());
            assert!(r.ids.is_empty(), "{r:?}");
        }
        assert_eq!((s.pending(), s.local()), (0, &srv));
    }

    #[test]
    fn the_servers_ids_win_when_they_differ_from_ours() {
        // The server's counter is past ours (it minted ids for entries since removed).
        let mut srv = server(&[QueueOp::Append { tracks: t(&[1, 2]) }]);
        let gone = srv.entries();
        srv.apply(QueueOp::Remove { entries: gone.iter().map(|e| e.id).collect() }).unwrap();
        let dto = QueueDto {
            version: srv.version(),
            entries: vec![],
            current: None,
            repeat: Repeat::Off,
            position_ms: 0,
            state: None,
        };
        let mut s = QueueSync::new(queue_of(&dto).unwrap());
        s.edit(QueueOp::Append { tracks: t(&[7]) }).unwrap();
        let mine = s.local().entries()[0].id;
        s.edit(QueueOp::Jump { entry: mine }).unwrap();
        let (seq, Edit { op, .. }) = s.next_to_send().unwrap();
        srv.apply(op).unwrap();
        let theirs = srv.entries()[0].id;
        assert_ne!(theirs, mine, "the server minted another id");
        let r = s.confirmed(seq, srv.clone());
        assert_eq!(r.id(mine), theirs);
        let (_, jump) = s.next_to_send().unwrap();
        assert_eq!(jump.op, QueueOp::Jump { entry: theirs }, "the pending jump names the server's id");
    }

    #[test]
    fn an_intent_that_no_longer_fits_is_dropped_and_the_rest_apply() {
        let base = server(&[QueueOp::Append { tracks: t(&[1, 2, 3]) }]);
        let ids: Vec<EntryId> = base.entries().iter().map(|e| e.id).collect();
        let mut s = QueueSync::new(base.clone());
        s.edit(QueueOp::Remove { entries: vec![ids[1]] }).unwrap();
        s.edit(QueueOp::Append { tracks: t(&[4]) }).unwrap();
        // Someone else removed entry 2 first.
        let mut srv = base;
        srv.apply(QueueOp::Remove { entries: vec![ids[1]] }).unwrap();
        let r = s.adopt(srv.clone());
        assert_eq!(r.dropped.len(), 1);
        assert!(matches!(r.dropped[0].1, QueueError::UnknownEntry(_)));
        assert_eq!(tracks(s.local()), [1, 3, 4]);
        assert_eq!(s.pending(), 1);
        // A stale server queue is ignored; a refusal forgets the intent.
        assert!(s.is_old(&srv));
        let (seq, _) = s.next_to_send().unwrap();
        s.refused(seq);
        assert_eq!((s.pending(), tracks(s.local())), (0, vec![1, 3]));
    }

    /// A list of 1 to 6 that plays the first, and its entries.
    fn list() -> (Queue, Vec<EntryId>) {
        let q = server(&[QueueOp::Replace { tracks: t(&[1, 2, 3, 4, 5, 6]), start: 0 }]);
        let ids = q.entries().iter().map(|e| e.id).collect();
        (q, ids)
    }

    /// The server's word after what waits here was sent to it.
    fn sent(s: &mut QueueSync, srv: &mut Queue) {
        while let Some((seq, Edit { expect, op, .. })) = s.next_to_send() {
            assert_eq!(expect, srv.version());
            srv.apply(op).unwrap();
            s.confirmed(seq, srv.clone());
        }
    }

    /// Owner, 2026-12-26: "at some point the move would not be applied". The radio had replaced the song it was
    /// put beside, or the moved one itself.
    #[test]
    fn a_move_finds_its_place_in_a_queue_that_changed_meanwhile() {
        let (base, e) = list();
        // 6 goes behind 3.
        let put = QueueOp::Arrange { entries: vec![e[5]], beside: e[2], after: true };
        for (gone, expected) in [
            (vec![e[2]], vec![1, 2, 6, 4, 5, 9]),
            (vec![e[2], e[1]], vec![1, 6, 4, 5, 9]),
            (vec![e[5]], vec![1, 2, 3, 6, 4, 5, 9]),
            (vec![e[5], e[2]], vec![1, 2, 6, 4, 5, 9]),
        ] {
            let mut s = QueueSync::new(base.clone());
            s.edit(put.clone()).unwrap();
            let mut srv = base.clone();
            srv.apply(QueueOp::Remove { entries: gone.clone() }).unwrap();
            let last = srv.entries().last().unwrap().id;
            srv.apply(QueueOp::Fill { tracks: t(&[9]), beside: last, after: true }).unwrap();
            assert_eq!(s.adopt(srv.clone()).dropped, vec![], "{gone:?}");
            assert_eq!(tracks(s.local()), expected, "{gone:?}");
            sent(&mut s, &mut srv);
            assert_eq!((tracks(&srv), s.local()), (expected, &srv));
        }
    }

    /// Songs are taken from the front while it is on its way.
    #[test]
    fn a_move_lands_though_the_songs_before_it_play_meanwhile() {
        let (base, e) = list();
        let mut s = QueueSync::new(base.clone());
        s.edit(QueueOp::Arrange { entries: vec![e[5]], beside: e[1], after: true }).unwrap();
        let mut srv = base;
        for _ in 0..2 {
            srv.apply(QueueOp::Advance { from: srv.current() }).unwrap();
        }
        assert_eq!(s.adopt(srv).dropped, vec![]);
        assert_eq!(tracks(s.local()), [1, 2, 3, 6, 4, 5], "3 plays, it comes next");
    }

    /// Moved twice before the server heard of it, and replaced there: the second move is of the song put in again.
    #[test]
    fn a_song_put_in_again_can_be_moved_on() {
        let (base, e) = list();
        let mut s = QueueSync::new(base.clone());
        for beside in [e[1], e[3]] {
            s.edit(QueueOp::Arrange { entries: vec![e[5]], beside, after: true }).unwrap();
        }
        s.mark_late();
        let mut srv = base;
        srv.apply(QueueOp::Remove { entries: vec![e[5]] }).unwrap();
        assert_eq!(s.forget_late(&srv), 0, "a move says nothing of what plays");
        assert_eq!(s.adopt(srv.clone()).dropped, vec![]);
        assert_eq!(tracks(s.local()), [1, 2, 3, 4, 6, 5]);
        sent(&mut s, &mut srv);
        assert_eq!(tracks(&srv), [1, 2, 3, 4, 6, 5]);
    }

    #[test]
    fn a_move_in_a_list_that_is_gone_is_told() {
        let (base, e) = list();
        let mut s = QueueSync::new(base.clone());
        s.edit(QueueOp::Arrange { entries: vec![e[5]], beside: e[1], after: true }).unwrap();
        let mut srv = base;
        srv.apply(QueueOp::Replace { tracks: t(&[20, 21]), start: 0 }).unwrap();
        assert_eq!(s.adopt(srv.clone()).dropped.len(), 1);
        assert_eq!(s.local(), &srv);
    }

    /// The server shuffles the same songs into another order: every entry keeps its song.
    #[test]
    fn a_shuffle_the_server_orders_otherwise_never_renames_a_song() {
        use chorus_domain::queue::ContextRef;
        use chorus_domain::shuffle::Algorithm;
        let play = |seed| QueueOp::PlayContext {
            source: ContextRef::Library { whole: false },
            tracks: t(&[1, 2, 3, 4, 5, 6, 7, 8]),
            start: None,
            seed,
        };
        let mut base = Queue::default();
        base.apply(QueueOp::SetShuffle { shuffle: Some(Algorithm::Pure), seed: 1 }).unwrap();
        // The server's ids are ahead of this device's too.
        let mut server = base.clone();
        server.apply(QueueOp::Append { tracks: t(&[9]) }).unwrap();
        server.apply(QueueOp::Clear).unwrap();
        let mut qs = QueueSync::new(base);
        qs.edit(play(1)).unwrap();
        let mine = qs.local().clone();
        let other = (2..50).find_map(|seed| {
            let mut s = server.clone();
            s.apply(play(seed)).unwrap();
            (tracks(&s)[0] != tracks(&mine)[0]).then_some(s)
        });
        let server = other.unwrap();
        let (seq, ..) = qs.next_to_send().unwrap();
        let remap = qs.confirmed(seq, server.clone());
        for e in mine.entries() {
            let now = server.entries().into_iter().find(|s| s.id == remap.id(e.id)).unwrap();
            assert_eq!(now.track, e.track);
        }
    }

    /// On shuffling a playlist a song appeared and was replaced at once: the server drew its own first song.
    #[test]
    fn a_shuffle_begins_on_the_server_with_the_song_begun_here() {
        use chorus_domain::queue::ContextRef;
        use chorus_domain::shuffle::Algorithm;
        let tracks = t(&[1, 2, 3, 4, 5, 6, 7, 8]);
        let play = QueueOp::PlayContext { source: ContextRef::Tracks, tracks, start: None, seed: 5 };
        let mut qs = QueueSync::default();
        qs.edit(QueueOp::SetShuffle { shuffle: Some(Algorithm::Pure), seed: 1 }).unwrap();
        qs.settle_locally();
        qs.edit(play.clone()).unwrap();
        let begun = qs.local().current_track();
        let (seq, edit) = qs.next_to_send().unwrap();
        let QueueOp::PlayContext { source, tracks, start, .. } = edit.op else { panic!("another edit") };
        assert_eq!(start.map(|s| tracks[s]), begun);
        // The server draws another order whatever it is told but that song.
        for seed in 6..20 {
            let mut server = qs.kept().0.clone();
            let theirs = QueueOp::PlayContext { source: source.clone(), tracks: tracks.clone(), start, seed };
            server.apply(theirs).unwrap();
            let mut told = qs.clone();
            told.confirmed(seq, server);
            assert_eq!(told.local().current_track(), begun);
        }

        // In order, the first song is the list's own.
        let mut qs = QueueSync::default();
        qs.edit(play.clone()).unwrap();
        assert_eq!(qs.next_to_send().unwrap().1.op, play);
    }

    /// "1 queue edit(s) no longer fit" after a skip whose answer was lost, though the server had it.
    #[test]
    fn a_skip_whose_answer_was_lost_is_no_news() {
        let base = server(&[QueueOp::Append { tracks: t(&[1, 2, 3]) }]);
        let mut s = QueueSync::new(base.clone());
        let skip = QueueOp::Advance { from: base.current() };
        s.edit(skip.clone()).unwrap();
        let mut srv = base;
        srv.apply(skip).unwrap();
        let mut sure = s.clone();
        assert_eq!(sure.adopt(srv.clone()).dropped.len(), 1, "somebody else skipped");
        s.mark_unsure();
        assert_eq!(s.adopt(srv.clone()).dropped, vec![]);
        assert_eq!((s.pending(), s.local()), (0, &srv));
    }

    /// A shuffle made here keeps what is hidden out and one artist's songs apart, and stays the same when it is
    /// replayed, though more is known by then.
    #[test]
    fn a_shuffle_made_here_knows_the_songs() {
        use chorus_domain::queue::{ContextRef, Facts, NoFacts, TrackFacts};
        use chorus_domain::shuffle::Algorithm;
        let songs = t(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
        // 1 to 4 are of one artist, 9 is hidden.
        let known = |hidden: i64| -> Known {
            let of = |i: i64| {
                let artist = if i <= 4 { 100 } else { 100 + i.unsigned_abs() };
                TrackFacts {
                    artist: Some(Uid::from_u128(artist.into())),
                    excluded: i == hidden,
                    ..NoFacts.facts(t(&[i])[0])
                }
            };
            (1..=9).map(|i| (t(&[i])[0], of(i))).collect()
        };
        let play = QueueOp::PlayContext { source: ContextRef::Tracks, tracks: songs.clone(), start: None, seed: 5 };
        let shuffle = QueueOp::SetShuffle { shuffle: Some(Algorithm::Spread), seed: 1 };
        let mut qs = QueueSync::default();
        assert!(drawn(qs.local(), &play).is_empty(), "in order");
        qs.edit(shuffle.clone()).unwrap();
        assert_eq!(drawn(qs.local(), &play), songs);
        qs.know(known(9));
        qs.edit(play.clone()).unwrap();
        let order = tracks(qs.local());
        assert!(order.len() == 8 && !order.contains(&9), "{order:?}");
        assert!(order.windows(2).all(|w| w[0] > 4 || w[1] > 4), "{order:?}");
        assert_eq!(drawn(qs.local(), &shuffle).len(), 9, "the hidden one is asked about too");

        // Something was marked meanwhile: neither a newer queue of the server nor a restart draws another order.
        qs.edit(QueueOp::Advance { from: qs.local().current() }).unwrap();
        let order = tracks(qs.local());
        qs.adopt(Queue::default());
        assert_eq!(tracks(qs.local()), order);
        let (base, ops, kept) = qs.kept();
        let (again, dropped) = QueueSync::restore(base.clone(), ops, kept.clone());
        assert_eq!((again.local().current_track(), tracks(again.local())), (qs.local().current_track(), order));
        assert!(dropped.is_empty(), "{dropped:?}");
    }
}
