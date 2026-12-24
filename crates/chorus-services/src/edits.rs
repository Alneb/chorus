//! Manual library edits (design/MANUAL-EDITS.md): field edits and renames as journal events,
//! splits of what the scanner joined, and credit rules. The `curate` check stays in the adapters.

use chorus_domain::entity::Copy;
use chorus_domain::id::Id;
use chorus_store::{Actor, CreditRuleRow, Edit, Separate, SeparateCopies};

use crate::error::Result;
use crate::services::{area, pass, pass_write, write};

area!(
    /// Manual edits.
    Edits,
    edits
);

impl Edits<'_> {
    pass! {
        /// The recording a copy belongs to (row id).
        fn copy_recording(copy: Id<Copy>) -> i64;
        fn credit_rules() -> Vec<CreditRuleRow>;
        /// How many credits a credit-rule event changed.
        fn event_credits(event: i64) -> u32;
    }

    pass_write! {
        /// One edit as `actor`; its journal event.
        fn edit(edit: &Edit, actor: &Actor) -> i64;
        /// Split what the scanner joined; (the old entity, the new one) as row ids.
        fn separate(what: &Separate, actor: &Actor) -> (i64, i64);
        /// Split copies off that play another song; (the event, the new recording) as row ids.
        fn separate_copies(what: &SeparateCopies, actor: &Actor) -> (i64, i64);
    }

    /// Apply several edits as `actor` in one transaction: all of them or none. Each one's journal event.
    pub async fn apply(&self, edits: &[Edit], actor: &Actor) -> Result<Vec<i64>> {
        write(self.store, async |tx| {
            let mut events = Vec::with_capacity(edits.len());
            for e in edits {
                events.push(tx.edit(e, actor).await?);
            }
            Ok(events)
        })
        .await
    }
}
