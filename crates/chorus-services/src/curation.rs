//! Curation (design/API-CURATION.md): the review inbox, the journal of library events with undo,
//! hand merges, and the library-wide numbers (last scan, totals, background jobs). The `curate`
//! and `admin` scope checks stay in the adapters.

use chorus_domain::curation::{LibraryEntity, Verdict};
use chorus_domain::entity::{Event, Review};
use chorus_domain::id::{Id, UserId};
use chorus_domain::time::UnixMs;
use chorus_store::{
    Actor, Decision, EventFilter, EventRow, LibraryCounts, MbLookupCounts, MergeKind, OutboxCount, ReviewFilter,
    ReviewOutcome, ReviewRow, ScanRow, SideFacts,
};

use crate::error::Result;
use crate::services::{area, pass, pass_write, write};

area!(
    /// Reviews, the journal, merges and library-wide status.
    Curation,
    curation
);

impl Curation<'_> {
    pass! {
        /// One page of review items, and how many match.
        fn reviews(filter: ReviewFilter) -> (Vec<ReviewRow>, u64);
        fn open_reviews() -> u64;
        fn review(id: Id<Review>) -> Option<ReviewRow>;
        /// What one side of a merge review is today (by the uuid the item names).
        fn review_side(entity: LibraryEntity, uuid: &str) -> Option<SideFacts>;
        /// Library events, newest first.
        fn events(filter: &EventFilter) -> Vec<EventRow>;
        /// The events that touched one entity, under any uuid it was known by.
        fn entity_events(entity: LibraryEntity, uuid: &str, filter: &EventFilter) -> Vec<EventRow>;
        fn event(id: Id<Event>) -> Option<EventRow>;
        fn last_scan() -> Option<ScanRow>;
        /// Library totals and files per codec.
        fn counts() -> LibraryCounts;
        fn mb_lookup_counts(now: UnixMs) -> MbLookupCounts;
        fn outbox_counts_by_account() -> Vec<OutboxCount>;
    }

    pass_write! {
        /// Undo a library event as `actor`; the split event that records it.
        fn undo_event(event: i64, actor: &Actor) -> i64;
        /// Merge `from` into `into` (rows of `kind`); the merge event.
        fn merge(kind: MergeKind, from: i64, into: i64, why: &Decision) -> i64;
    }

    /// Decide review items as `user`, in one transaction: all of them, or (on the first refusal)
    /// none. One outcome per item, in order.
    pub async fn decide_reviews(&self, items: &[(Id<Review>, Verdict)], user: UserId) -> Result<Vec<ReviewOutcome>> {
        write(self.store, async |tx| {
            let mut out = Vec::with_capacity(items.len());
            for &(item, verdict) in items {
                out.push(tx.decide_review(item, verdict, user).await?);
            }
            Ok(out)
        })
        .await
    }
}

/// Whether a review item of this kind can be decided yet (the store's rule).
pub use chorus_store::review_decidable as decidable;
