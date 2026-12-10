//! Scrobble accounts (design/SINKS-IMPORTS.md): a person's ListenBrainz and Last.fm accounts,
//! and the admin's view of everyone's. Credential checks against the services stay in
//! `chorus-server` (the adapter reaches them through its ports).

use chorus_domain::id::{ScrobbleAccountId, ScrobbleAccountUid, UserId};
use chorus_store::{NewAccount, SinkAccount, SinkSummary};

use crate::services::{area, pass, pass_write};

area!(
    /// Scrobble accounts.
    Sinks,
    sinks
);

impl Sinks<'_> {
    pass! {
        fn user_sink_summaries(user: UserId) -> Vec<SinkSummary>;
        /// One of `user`'s accounts (another user's is `None`).
        fn user_sink_account(user: UserId, uid: ScrobbleAccountUid) -> Option<SinkAccount>;
        /// Every user's accounts.
        fn sink_summaries() -> Vec<SinkSummary>;
    }

    pass_write! {
        /// Add or update an account; its id and how many listens were queued for it.
        fn put_sink_account(new: &NewAccount<'_>) -> (ScrobbleAccountId, u32);
        fn enable_sink_account(account: ScrobbleAccountId) -> bool;
        fn disable_sink_account(account: ScrobbleAccountId) -> bool;
        fn remove_sink_account(account: ScrobbleAccountId) -> bool;
        /// Make the account's waiting deliveries due now; how many.
        fn retry_sink_now(account: ScrobbleAccountId) -> u64;
    }
}
