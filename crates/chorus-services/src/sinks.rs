//! Scrobble accounts (design/SINKS-IMPORTS.md): a person's ListenBrainz and Last.fm accounts,
//! and the admin's view of everyone's. Credential checks against the services stay in
//! `chorus-server` (the adapter reaches them through its ports).

use chorus_domain::id::{ScrobbleAccountId, ScrobbleAccountUid, UserId};
use chorus_domain::outbox::AccountState;
use chorus_store::{NewAccount, SinkSummary};
pub use chorus_store::{Past, PastLeft, SinkAccount};

use crate::services::{area, pass, pass_write};

area!(
    /// Scrobble accounts.
    Sinks,
    sinks
);

impl Sinks<'_> {
    /// `user`'s accounts that raise an alert [G-033]: switched on, but the service refused the
    /// credential (`needs_auth`), so nothing reaches it until the user sets a new one. A
    /// switched-off account raises none (the user chose to hold it).
    pub async fn needing_credentials(&self, user: UserId) -> crate::error::Result<Vec<SinkSummary>> {
        let all = self.store.user_sink_summaries(user).await?;
        Ok(all.into_iter().filter(|s| s.enabled && s.state == AccountState::NeedsAuth).collect())
    }

    /// `user`'s accounts that take no loves for want of Last.fm Pro [G-234] (one alert each).
    pub async fn refusing_loves(&self, user: UserId) -> crate::error::Result<Vec<SinkSummary>> {
        let all = self.store.user_sink_summaries(user).await?;
        Ok(all.into_iter().filter(|s| s.enabled && s.loves_refused_at.is_some()).collect())
    }

    /// Queue its owner's past listens for `to`; how many. In portions: whoever saves something in between
    /// doesn't wait for a hundred thousand rows.
    pub async fn queue_past(&self, to: &SinkAccount, past: Past) -> crate::error::Result<u64> {
        const PORTION: u32 = 10_000;
        let mut queued = 0;
        loop {
            let mut tx = self.store.write().await?;
            let some = tx.queue_past(to, past, PORTION).await?;
            tx.commit().await?;
            queued += some;
            if some < u64::from(PORTION) {
                return Ok(queued);
            }
        }
    }

    pass! {
        fn user_sink_summaries(user: UserId) -> Vec<SinkSummary>;
        /// One of `user`'s accounts (another user's is `None`).
        fn user_sink_account(user: UserId, uid: ScrobbleAccountUid) -> Option<SinkAccount>;
        /// How many of its owner's listens an account wasn't sent.
        fn past_left(to: &SinkAccount) -> PastLeft;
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
