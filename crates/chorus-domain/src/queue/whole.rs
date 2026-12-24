//! The whole library, shuffled: the queue holds the part of it that plays about now, and the server deals the
//! rest while it plays (docs/design/SHUFFLE.md, "The whole library") [G-224].

use std::collections::HashSet;

use super::{
    Applied, Context, ContextRef, Entry, EntryId, Facts, MAX_ENTRIES, MAX_HISTORY, Now, Queue, QueueError, Seed,
    TrackUid, shuffled, to_u32,
};

/// Songs still to come after a deal.
pub const DEALT_AHEAD: usize = 300;
/// With fewer than this still to come, more are dealt.
pub const DEAL_BELOW: usize = 100;
/// Songs that played stay in the list as long as the history can go back to them.
const PLAYED_KEPT: usize = MAX_HISTORY;

impl Context {
    /// The play order as slots into `entries`.
    pub(super) fn play_order(&self) -> Vec<usize> {
        match &self.order {
            Some(o) => o.slots.iter().map(|s| *s as usize).collect(),
            None => (0..self.entries.len()).collect(),
        }
    }

    /// The place in the play order of what comes next.
    pub(super) fn next_place(&self) -> usize {
        self.position.map_or(0, |p| p as usize + 1)
    }
}

impl Queue {
    /// Whether it goes through the whole library, of which it holds a part.
    pub fn is_whole_library(&self) -> bool {
        matches!(self.source(), Some(ContextRef::Library { whole: true }))
    }

    /// The context's songs, in the order they play: those that played (what plays among them), and those to come.
    pub fn context_parts(&self) -> (Vec<Entry>, Vec<Entry>) {
        let Some(c) = &self.context else { return (Vec::new(), Vec::new()) };
        let mut played: Vec<Entry> = c.play_order().into_iter().map(|s| c.entries[s]).collect();
        let to_come = played.split_off(c.next_place().min(played.len()));
        (played, to_come)
    }

    /// The order it plays in becomes the context's own. What that order left out goes.
    fn settle_order(&mut self) {
        let Some(ctx) = self.context.as_mut() else { return };
        if ctx.order.is_none() {
            return;
        }
        let order = ctx.play_order();
        if let Some(Now::Context { slot }) = self.now {
            self.now = match order.iter().position(|s| *s == slot as usize) {
                Some(place) => Some(Now::Context { slot: to_u32(place) }),
                None => ctx.entries.get(slot as usize).map(|entry| Now::User { entry: *entry }),
            };
        }
        ctx.entries = order.into_iter().map(|s| ctx.entries[s]).collect();
        ctx.order = None;
    }

    /// The shuffle button while the whole library plays: only what is still to come changes its order. What played
    /// doesn't come again, and there is no order of a list to go back to.
    pub(super) fn shuffle_to_come(&mut self, seed: Seed, facts: &dyn Facts) -> Applied {
        self.settle_order();
        let (Some(ctx), Some(algorithm)) = (self.context.as_mut(), self.shuffle) else { return Applied::default() };
        let next = ctx.next_place();
        if next >= ctx.entries.len() {
            return Applied::default();
        }
        let (order, notice) = shuffled(&ctx.entries[next..], None, algorithm, seed, 0, None, facts);
        ctx.order = order.map(|mut o| {
            let to_come = o.slots.iter().map(|s| *s + to_u32(next));
            o.slots = (0..to_u32(next)).chain(to_come).collect();
            o
        });
        Applied { notice }
    }

    /// Of a list as long as a queue can be, only the songs that come first stay, without `out`; the others are
    /// dealt later. Part of the edit that began it, so the version stays.
    pub fn shorten(&mut self, out: &HashSet<EntryId>) {
        self.settle_order();
        if let Some(ctx) = self.context.as_mut() {
            let begun = ctx.next_place();
            let kept = ctx.entries.iter().enumerate().filter(|(i, e)| *i < begun || !out.contains(&e.id));
            ctx.entries = kept.map(|(_, e)| *e).take(begun + DEALT_AHEAD).collect();
        }
    }

    /// Take `out` from the songs still to come and put `tracks` behind the rest of them. What played long ago
    /// leaves the list too. An edit of its own.
    pub fn deal(&mut self, out: &HashSet<EntryId>, tracks: &[TrackUid]) -> Result<(), QueueError> {
        let mut next = self.clone();
        next.settle_order();
        let new = next.mint(tracks);
        if let Some(ctx) = next.context.as_mut() {
            let begun = ctx.next_place();
            // What plays, or played last before a song of the user's, isn't one of those that go.
            let gone = begun.saturating_sub(PLAYED_KEPT + 1);
            let kept = ctx.entries.iter().enumerate().skip(gone);
            let kept = kept.filter(|(i, e)| *i < begun || !out.contains(&e.id)).map(|(_, e)| *e);
            ctx.entries = kept.chain(new).collect();
            ctx.position = ctx.position.map(|p| p.saturating_sub(to_u32(gone)));
            if ctx.entries.len() > MAX_ENTRIES {
                return Err(QueueError::TooLong(ctx.entries.len()));
            }
            if let Some(Now::Context { slot }) = next.now.as_mut() {
                *slot = slot.saturating_sub(to_u32(gone));
            }
        }
        next.version.0 += 1;
        *self = next;
        Ok(())
    }
}
