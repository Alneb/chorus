//! Putting entries still to come beside another one: what dragging rows of the queue does
//! (docs/design/SHUFFLE.md, "QueueOp changes").

use std::collections::{HashMap, HashSet};

use super::{Entry, EntryId, MAX_ENTRIES, NoFacts, Now, Queue, QueueError, TrackUid, to_u32};

impl Queue {
    /// Entries as the context's slots from `at`, played from `place` of its order on (unshuffled,
    /// both are the same).
    pub(super) fn put_in_context(&mut self, at: usize, place: usize, new: Vec<Entry>) {
        let Some(ctx) = self.context.as_mut() else { return };
        let n = new.len();
        ctx.entries.splice(at..at, new);
        if let Some(o) = ctx.order.as_mut() {
            for s in &mut o.slots {
                if *s as usize >= at {
                    *s += to_u32(n);
                }
            }
            o.slots.splice(place..place, (at..at + n).map(to_u32));
        }
        if let Some(Now::Context { slot }) = self.now.as_mut()
            && *slot as usize >= at
        {
            *slot += to_u32(n);
        }
    }

    /// Where a context entry is in the play order, as that place.
    fn place_of(&self, id: EntryId) -> Option<usize> {
        let ctx = self.context.as_ref()?;
        let slot = ctx.slot_of(id)?;
        ctx.play_order().iter().position(|s| *s == slot)
    }

    pub(super) fn arrange(&mut self, ids: &[EntryId], beside: EntryId, after: bool) -> Result<(), QueueError> {
        if ids.contains(&beside) {
            return Err(QueueError::MoveBeforeItself);
        }
        let to_come = self.to_come();
        let mut seen = HashSet::new();
        let mut moved = Vec::with_capacity(ids.len());
        for &id in ids.iter().filter(|id| seen.insert(**id)) {
            moved.push(*to_come.get(&id).ok_or(QueueError::NotToCome(id))?);
        }
        // Right after what plays is the first place of the rest.
        let next = self.next_place();
        let first = after && next > 0 && self.place_of(beside) == Some(next - 1);
        if !first && !to_come.contains_key(&beside) {
            return Err(QueueError::NotToCome(beside));
        }
        if moved.is_empty() {
            return Ok(());
        }
        // None of them plays now, so this starts nothing else.
        self.remove(ids, &NoFacts)?;
        if let Some(i) = self.user.iter().position(|e| e.id == beside) {
            Self::check_user(self.user.len() + moved.len())?;
            let at = i + usize::from(after);
            self.user.splice(at..at, moved);
            return Ok(());
        }
        self.arrange_in_context(moved, beside, after)
    }

    /// The first place of the context that hasn't played.
    fn next_place(&self) -> usize {
        self.context.as_ref().and_then(|c| c.position).map_or(0, |p| p as usize + 1)
    }

    /// What hasn't played yet: the user's entries and the rest of the context.
    fn to_come(&self) -> HashMap<EntryId, Entry> {
        let mut all: HashMap<EntryId, Entry> = self.user.iter().map(|e| (e.id, *e)).collect();
        if let Some(c) = &self.context {
            all.extend(c.play_order().into_iter().skip(self.next_place()).map(|s| (c.entries[s].id, c.entries[s])));
        }
        all
    }

    pub(super) fn fill(&mut self, tracks: &[TrackUid], beside: EntryId, after: bool) -> Result<(), QueueError> {
        let place = self.place_of(beside).ok_or(QueueError::UnknownEntry(beside))? + usize::from(after);
        let new = self.mint(tracks);
        let n = new.len();
        self.arrange_in_context(new, beside, after)?;
        // What has played grew: the position still names the same entry.
        if let Some(p) = self.context.as_mut().and_then(|c| c.position.as_mut())
            && place <= *p as usize
        {
            *p += to_u32(n);
        }
        Ok(())
    }

    fn arrange_in_context(&mut self, moved: Vec<Entry>, beside: EntryId, after: bool) -> Result<(), QueueError> {
        let (Some(ctx), Some(place)) = (self.context.as_ref(), self.place_of(beside)) else {
            return Err(QueueError::UnknownEntry(beside));
        };
        let len = ctx.entries.len() + moved.len();
        if len > MAX_ENTRIES {
            return Err(QueueError::TooLong(len));
        }
        let place = place + usize::from(after);
        let at = if ctx.order.is_some() { ctx.slot_of(beside).unwrap_or_default() + usize::from(after) } else { place };
        self.put_in_context(at, place, moved);
        Ok(())
    }
}
