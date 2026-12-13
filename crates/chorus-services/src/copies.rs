//! Which copy plays, per user (design/COPY-RULES.md): song pins and rules by format, source or
//! stream. Always the caller's own.

use chorus_domain::copy_rule::{Network, Prefer, RuleTarget};
use chorus_domain::entity::{Copy, CopyRule, Recording, Release};
use chorus_domain::id::{Id, UserId};
use chorus_store::{CopyPin, CopyRuleRow};

use crate::services::{area, pass, pass_write};

area!(
    /// Copy pins and copy rules.
    Copies,
    copies
);

impl Copies<'_> {
    pass! {
        fn copy_pins(user: UserId) -> Vec<CopyPin>;
        fn copy_rules(user: UserId) -> Vec<CopyRuleRow>;
    }

    pass_write! {
        /// Pin (or, with `None`s, unpin) which edition and copy of a recording plays.
        fn set_copy_pin(user: UserId, recording: Id<Recording>, edition: Option<Id<Release>>, copy: Option<Id<Copy>>) -> bool;
        /// Set the rule for this target and network (replacing one there).
        fn set_copy_rule(user: UserId, target: RuleTarget, network: Network, prefer: &Prefer) -> Id<CopyRule>;
        fn delete_copy_rule(user: UserId, rule: Id<CopyRule>) -> bool;
    }
}
