//! Sink accounts: a user's ListenBrainz / Last.fm account, its sealed credential and its health
//! (table `sink_account`, migration 0003; the model is docs/design/SCROBBLES.md §"Sink accounts").
//!
//! `scrobble_sink.enabled` (0002) stays the switch that decides whether listens are queued and
//! claimed. The credential is a [`Sealed`] blob: chorus-auth seals and opens it, the store only
//! keeps it. Marking an account broken names the generation that failed, so a credential set in
//! the meantime is never disabled by a late answer about the old one.

use chorus_domain::id::{Id, UserId};
use chorus_domain::outbox::{AccountState, DeliveryState, FailureClass, Sink};
use chorus_domain::secret::Sealed;
use chorus_domain::time::UnixMs;

use crate::{Result, Store, StoreError, WriteTx};

fn corrupt(column: &'static str, value: impl Into<String>) -> StoreError {
    StoreError::Corrupt { table: "sink_account", column, value: value.into() }
}

/// The last failure talking to the service with this account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkError {
    pub class: FailureClass,
    pub text: String,
    pub at: UnixMs,
}

/// A user's account at a sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkAccount {
    pub user: UserId,
    pub sink: Sink,
    /// The user's switch (`scrobble_sink.enabled`).
    pub enabled: bool,
    pub account_name: String,
    pub sealed: Sealed,
    pub generation: u32,
    pub state: AccountState,
    pub last_error: Option<SinkError>,
    pub last_ok_at: Option<UnixMs>,
    pub created_at: UnixMs,
    pub updated_at: UnixMs,
}

/// One line of `chorusd sink list`: the account (without its credential) and its deliveries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkSummary {
    pub user_name: String,
    pub user: UserId,
    pub sink: Sink,
    pub enabled: bool,
    pub account_name: String,
    pub state: AccountState,
    pub last_error: Option<SinkError>,
    pub last_ok_at: Option<UnixMs>,
    pub deliveries: Vec<(DeliveryState, u64)>,
    /// Likes and deletes for this account, per state (`sink_job`).
    pub jobs: Vec<(DeliveryState, u64)>,
}

/// What happened when the account was last used (recorded by the forwarding adapter).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SinkNote {
    Ok,
    /// A failure of the whole request. [`FailureClass::Auth`] also marks the account
    /// [`AccountState::NeedsAuth`].
    Failed {
        class: FailureClass,
        text: String,
    },
}

struct RawAccount {
    user_id: i64,
    sink: String,
    enabled: i64,
    account_name: String,
    sealed: Vec<u8>,
    generation: i64,
    state: String,
    last_error: Option<String>,
    last_error_text: Option<String>,
    last_error_at: Option<i64>,
    last_ok_at: Option<i64>,
    created_at: i64,
    updated_at: i64,
}

fn last_error(class: Option<&str>, text: Option<String>, at: Option<i64>) -> Result<Option<SinkError>> {
    match (class, at) {
        (Some(c), Some(at)) => Ok(Some(SinkError {
            class: FailureClass::parse(c).ok_or_else(|| corrupt("last_error", c))?,
            text: text.unwrap_or_default(),
            at: UnixMs(at),
        })),
        _ => Ok(None),
    }
}

impl RawAccount {
    fn into_account(self) -> Result<SinkAccount> {
        Ok(SinkAccount {
            user: Id::from_raw(self.user_id),
            sink: Sink::parse(&self.sink).ok_or_else(|| corrupt("sink", &self.sink))?,
            enabled: self.enabled != 0,
            account_name: self.account_name,
            sealed: Sealed::from_bytes(self.sealed),
            generation: u32::try_from(self.generation)
                .map_err(|_| corrupt("generation", self.generation.to_string()))?,
            state: AccountState::parse(&self.state).ok_or_else(|| corrupt("state", &self.state))?,
            last_error: last_error(self.last_error.as_deref(), self.last_error_text, self.last_error_at)?,
            last_ok_at: self.last_ok_at.map(UnixMs),
            created_at: UnixMs(self.created_at),
            updated_at: UnixMs(self.updated_at),
        })
    }
}

impl Store {
    /// `user`'s account at `sink`, if one is set.
    pub async fn sink_account(&self, user: UserId, sink: Sink) -> Result<Option<SinkAccount>> {
        let (u, s) = (user.raw(), sink.as_str());
        let r = sqlx::query_as!(
            RawAccount,
            r#"SELECT a.user_id, a.sink, s.enabled, a.account_name, a.sealed, a.generation, a.state, a.last_error,
                      a.last_error_text, a.last_error_at, a.last_ok_at, a.created_at, a.updated_at
               FROM sink_account a JOIN scrobble_sink s ON s.user_id = a.user_id AND s.sink = a.sink
               WHERE a.user_id = ? AND a.sink = ?"#,
            u,
            s
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(RawAccount::into_account).transpose()
    }

    /// Every account with its delivery counts (`chorusd sink list`, the admin's outbox page).
    pub async fn sink_summaries(&self) -> Result<Vec<SinkSummary>> {
        self.summaries(None).await
    }

    /// `user`'s own accounts with their delivery counts (the settings page).
    pub async fn user_sink_summaries(&self, user: UserId) -> Result<Vec<SinkSummary>> {
        self.summaries(Some(user)).await
    }

    async fn summaries(&self, only: Option<UserId>) -> Result<Vec<SinkSummary>> {
        let only = only.map(Id::raw);
        let rows = sqlx::query!(
            r#"SELECT u.name AS user_name, a.user_id, a.sink, s.enabled, a.account_name, a.state, a.last_error,
                      a.last_error_text, a.last_error_at, a.last_ok_at
               FROM sink_account a
               JOIN scrobble_sink s ON s.user_id = a.user_id AND s.sink = a.sink
               JOIN user u ON u.id = a.user_id
               WHERE ?1 IS NULL OR a.user_id = ?1
               ORDER BY u.name, a.sink"#,
            only
        )
        .fetch_all(self.reader())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let sink = Sink::parse(&r.sink).ok_or_else(|| corrupt("sink", &r.sink))?;
            let user: UserId = Id::from_raw(r.user_id);
            out.push(SinkSummary {
                user_name: r.user_name,
                user,
                sink,
                enabled: r.enabled != 0,
                account_name: r.account_name,
                state: AccountState::parse(&r.state).ok_or_else(|| corrupt("state", &r.state))?,
                last_error: last_error(r.last_error.as_deref(), r.last_error_text, r.last_error_at)?,
                last_ok_at: r.last_ok_at.map(UnixMs),
                deliveries: self.user_outbox_counts(user, sink).await?,
                jobs: self.user_job_counts(user, sink).await?,
            });
        }
        Ok(out)
    }

    /// Deliveries per state for one user and sink.
    pub async fn user_outbox_counts(&self, user: UserId, sink: Sink) -> Result<Vec<(DeliveryState, u64)>> {
        let (u, s) = (user.raw(), sink.as_str());
        let rows = sqlx::query!(
            r#"SELECT o.state, COUNT(*) AS "n!: i64" FROM outbox o JOIN listen l ON l.id = o.listen_id
               WHERE o.sink = ? AND l.user_id = ? GROUP BY o.state ORDER BY o.state"#,
            s,
            u
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let st = DeliveryState::parse(&r.state).ok_or_else(|| StoreError::Corrupt {
                    table: "outbox",
                    column: "state",
                    value: r.state.clone(),
                })?;
                Ok((st, u64::try_from(r.n).unwrap_or(0)))
            })
            .collect()
    }
}

impl WriteTx {
    /// Set (or replace) `user`'s credential for `sink`: the switch goes on, the account becomes
    /// active with a new generation and no error, and deliveries held for bad credentials are due
    /// again. Returns the new generation.
    pub async fn put_sink_account(
        &mut self,
        user: UserId,
        sink: Sink,
        account_name: &str,
        sealed: &Sealed,
    ) -> Result<u32> {
        self.set_sink(user, sink, true).await?;
        let (u, s, now, blob) = (user.raw(), sink.as_str(), self.now().0, sealed.as_bytes());
        let generation = sqlx::query_scalar!(
            r#"INSERT INTO sink_account (user_id, sink, account_name, sealed, created_at, updated_at)
               VALUES (?1, ?2, ?3, ?4, ?5, ?5)
               ON CONFLICT (user_id, sink) DO UPDATE SET account_name = excluded.account_name, sealed = excluded.sealed,
                   generation = generation + 1, state = 'active', last_error = NULL, last_error_text = NULL,
                   last_error_at = NULL, updated_at = excluded.updated_at
               RETURNING generation AS "g!: i64""#,
            u,
            s,
            account_name,
            blob,
            now
        )
        .fetch_one(self.conn())
        .await?;
        self.release_held(user, sink).await?;
        u32::try_from(generation).map_err(|_| corrupt("generation", generation.to_string()))
    }

    /// Record how the account fared, if `generation` is still the current one (returns whether
    /// anything was written). An auth failure marks the account `needs_auth`; neither a success
    /// nor another failure clears that (only a new credential or re-enabling does), so a stale
    /// answer can't hide a revoked token.
    pub async fn note_sink_result(
        &mut self,
        user: UserId,
        sink: Sink,
        generation: u32,
        note: &SinkNote,
    ) -> Result<bool> {
        let (u, s, g, now) = (user.raw(), sink.as_str(), i64::from(generation), self.now().0);
        let done = match note {
            SinkNote::Ok => {
                sqlx::query!(
                    "UPDATE sink_account SET last_ok_at = ? WHERE user_id = ? AND sink = ? AND generation = ?",
                    now,
                    u,
                    s,
                    g
                )
                .execute(self.conn())
                .await?
            }
            SinkNote::Failed { class, text } => {
                let c = class.as_str();
                sqlx::query!(
                    r#"UPDATE sink_account SET last_error = ?1, last_error_text = ?2, last_error_at = ?3,
                           state = CASE WHEN ?1 = 'auth' THEN 'needs_auth' ELSE state END,
                           updated_at = CASE WHEN ?1 = 'auth' THEN ?3 ELSE updated_at END
                       WHERE user_id = ?4 AND sink = ?5 AND generation = ?6 AND (state = 'active' OR ?1 = 'auth')"#,
                    c,
                    text,
                    now,
                    u,
                    s,
                    g
                )
                .execute(self.conn())
                .await?
            }
        };
        Ok(done.rows_affected() > 0)
    }

    /// Turn the switch back on after `chorusd sink disable` or an auth failure the user fixed at
    /// the service: the account is active again and held deliveries are due. Returns false if
    /// there is no account.
    pub async fn enable_sink_account(&mut self, user: UserId, sink: Sink) -> Result<bool> {
        let (u, s, now) = (user.raw(), sink.as_str(), self.now().0);
        let done = sqlx::query!(
            r#"UPDATE sink_account SET state = 'active', updated_at = ? WHERE user_id = ? AND sink = ?"#,
            now,
            u,
            s
        )
        .execute(self.conn())
        .await?;
        if done.rows_affected() == 0 {
            return Ok(false);
        }
        self.set_sink(user, sink, true).await?;
        self.release_held(user, sink).await?;
        Ok(true)
    }

    /// Forget the account and turn forwarding off. Queued deliveries stay (pending, never claimed
    /// while the switch is off), so setting the account again later resumes them.
    pub async fn remove_sink_account(&mut self, user: UserId, sink: Sink) -> Result<bool> {
        let (u, s) = (user.raw(), sink.as_str());
        let done =
            sqlx::query!("DELETE FROM scrobble_sink WHERE user_id = ? AND sink = ?", u, s).execute(self.conn()).await?;
        Ok(done.rows_affected() > 0)
    }

    /// "Try now": every pending delivery of `user` to `sink` is due at once, and held ones are
    /// released. Returns how many deliveries were touched.
    pub async fn retry_sink_now(&mut self, user: UserId, sink: Sink) -> Result<u64> {
        let (u, s, now) = (user.raw(), sink.as_str(), self.now().0);
        let done = sqlx::query!(
            r#"UPDATE outbox SET next_at = ?1, updated_at = ?1
               WHERE sink = ?2 AND state = 'pending' AND next_at > ?1
                 AND listen_id IN (SELECT id FROM listen WHERE user_id = ?3)"#,
            now,
            s,
            u
        )
        .execute(self.conn())
        .await?;
        Ok(done.rows_affected() + self.retry_jobs_now(user, sink).await? + self.release_held(user, sink).await?)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::outbox::AccountState;

    use super::*;
    use crate::testutil::store;

    async fn user(store: &Store) -> UserId {
        let mut tx = store.write().await.unwrap();
        let u = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        u
    }

    #[tokio::test]
    async fn every_state_and_class_fits_the_schema() {
        let (store, _dir) = store().await;
        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        for s in Sink::ALL {
            let g = tx.put_sink_account(u, *s, "me", &Sealed::from_bytes(vec![1; 40])).await.unwrap();
            for c in FailureClass::ALL {
                let note = SinkNote::Failed { class: *c, text: "x".into() };
                let written = tx.note_sink_result(u, *s, g, &note).await.unwrap();
                // Written while active; once needs_auth only another auth failure is.
                assert_eq!(written, *c != FailureClass::RateLimited, "{c:?}");
            }
        }
        tx.commit().await.unwrap();
        assert_eq!(AccountState::ALL.len(), 2, "both states written above (active, then needs_auth)");
        let a = store.sink_account(u, Sink::LastFm).await.unwrap().unwrap();
        assert_eq!(a.state, AccountState::NeedsAuth, "auth was among the failures");
    }

    #[tokio::test]
    async fn a_late_failure_for_an_old_credential_changes_nothing() {
        let (store, _dir) = store().await;
        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        let g1 = tx.put_sink_account(u, Sink::ListenBrainz, "me", &Sealed::from_bytes(vec![1; 40])).await.unwrap();
        let g2 = tx.put_sink_account(u, Sink::ListenBrainz, "me2", &Sealed::from_bytes(vec![2; 40])).await.unwrap();
        assert_eq!((g1, g2), (1, 2));
        let auth = SinkNote::Failed { class: FailureClass::Auth, text: "401".into() };
        assert!(!tx.note_sink_result(u, Sink::ListenBrainz, g1, &auth).await.unwrap());
        tx.commit().await.unwrap();
        let a = store.sink_account(u, Sink::ListenBrainz).await.unwrap().unwrap();
        assert_eq!((a.state, a.account_name.as_str(), a.sealed.as_bytes()[0]), (AccountState::Active, "me2", 2));
        assert!(a.enabled && a.last_error.is_none());

        let mut tx = store.write().await.unwrap();
        assert!(tx.note_sink_result(u, Sink::ListenBrainz, g2, &auth).await.unwrap());
        assert!(tx.note_sink_result(u, Sink::ListenBrainz, g2, &SinkNote::Ok).await.unwrap());
        tx.commit().await.unwrap();
        let a = store.sink_account(u, Sink::ListenBrainz).await.unwrap().unwrap();
        assert_eq!(a.state, AccountState::NeedsAuth, "a success doesn't clear needs_auth");
        assert_eq!(a.last_error.map(|e| e.class), Some(FailureClass::Auth));

        let mut tx = store.write().await.unwrap();
        assert!(tx.enable_sink_account(u, Sink::ListenBrainz).await.unwrap());
        assert!(!tx.enable_sink_account(u, Sink::LastFm).await.unwrap(), "no account");
        tx.commit().await.unwrap();
        assert_eq!(store.sink_account(u, Sink::ListenBrainz).await.unwrap().unwrap().state, AccountState::Active);
    }

    #[tokio::test]
    async fn disabling_and_removing() {
        let (store, _dir) = store().await;
        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        tx.put_sink_account(u, Sink::LastFm, "me", &Sealed::from_bytes(vec![1; 40])).await.unwrap();
        tx.set_sink(u, Sink::LastFm, false).await.unwrap();
        tx.commit().await.unwrap();
        let list = store.sink_summaries().await.unwrap();
        assert_eq!(list.len(), 1);
        assert!(!list[0].enabled && list[0].user_name == "owner" && list[0].deliveries.is_empty());
        let mut tx = store.write().await.unwrap();
        assert!(tx.remove_sink_account(u, Sink::LastFm).await.unwrap());
        assert!(!tx.remove_sink_account(u, Sink::LastFm).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(store.sink_account(u, Sink::LastFm).await.unwrap(), None);
        assert_eq!(store.sink_summaries().await.unwrap(), Vec::new());
    }

    #[tokio::test]
    async fn a_users_own_summaries_leave_the_others_out() {
        let (store, _dir) = store().await;
        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        let guest = tx.create_user(&chorus_domain::user::UserName::parse("guest").unwrap(), false).await.unwrap();
        tx.put_sink_account(u, Sink::LastFm, "me", &Sealed::from_bytes(vec![1; 40])).await.unwrap();
        tx.put_sink_account(guest, Sink::ListenBrainz, "g", &Sealed::from_bytes(vec![1; 40])).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.sink_summaries().await.unwrap().len(), 2);
        let own = store.user_sink_summaries(guest).await.unwrap();
        assert_eq!(own.iter().map(|s| (s.user, s.sink)).collect::<Vec<_>>(), [(guest, Sink::ListenBrainz)]);
    }
}
