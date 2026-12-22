//! Outbox jobs other than listens (table `sink_job`): mirroring likes and
//! deleting listens at the services. Same state machine as the listen outbox
//! (`chorus_domain::outbox::Delivery`), same lease and same rules: an acknowledged (`sent`) job is
//! final, a held one waits for new credentials, a switched-off sink's jobs wait untouched.
//!
//! **Coalescing:** while a job is pending or held, a newer wish about the same subject replaces
//! its body and bumps its `version` instead of queueing a second job. A worker settles only the
//! version it sent; a body that changed while the request was in flight stays pending, due now.

use chorus_domain::id::{Id, ScrobbleAccountId, UserId};
use chorus_domain::outbox::{Delivery, DeliveryState, FailureClass, Job, JobKind, Sink};

use crate::scrobble::OutgoingListen;
use crate::sink::{AccountRef, generation};
use chorus_domain::time::UnixMs;

use crate::{Result, Store, StoreError, WriteTx};

fn corrupt(column: &'static str, value: impl Into<String>) -> StoreError {
    StoreError::Corrupt { table: "sink_job", column, value: value.into() }
}

/// A job claimed by a worker: what to do, for whom, and its delivery before this attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedJob {
    pub id: i64,
    pub account: ScrobbleAccountId,
    /// The credential's generation when it was claimed ([`WriteTx::credential_changed`]).
    pub generation: u32,
    pub job: Job,
    /// The body's version; [`WriteTx::settle_job`] stores the outcome only for this version.
    pub version: i64,
    pub delivery: Delivery,
}

/// A job's stored state (tests, the settings page).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredJob {
    pub id: i64,
    pub account: ScrobbleAccountId,
    pub subject: String,
    pub job: Job,
    pub state: DeliveryState,
    pub reason: Option<String>,
}

fn delivery(
    state: &str,
    attempts: i64,
    next_at: Option<i64>,
    last_error: Option<&str>,
    reason: Option<String>,
    updated_at: i64,
) -> Result<Delivery> {
    let attempts = u32::try_from(attempts).map_err(|_| corrupt("attempts", attempts.to_string()))?;
    let last_error = last_error.map(|e| FailureClass::parse(e).ok_or_else(|| corrupt("last_error", e))).transpose()?;
    Ok(match DeliveryState::parse(state).ok_or_else(|| corrupt("state", state))? {
        DeliveryState::Pending => Delivery::Pending {
            attempts,
            next_at: UnixMs(next_at.ok_or_else(|| corrupt("next_at", "NULL"))?),
            last_error,
        },
        DeliveryState::Sent => Delivery::Sent { at: UnixMs(updated_at) },
        DeliveryState::Failed => Delivery::Failed { attempts, reason: reason.unwrap_or_default() },
        DeliveryState::Held => Delivery::Held { attempts },
    })
}

fn job(body: &str) -> Result<Job> {
    serde_json::from_str(body).map_err(|_| corrupt("body", body))
}

impl Store {
    /// An account's jobs, oldest first.
    pub async fn jobs(&self, account: ScrobbleAccountId) -> Result<Vec<StoredJob>> {
        let a = account.raw();
        let rows = sqlx::query!(
            r#"SELECT id AS "id!: i64", subject, body, state, reason FROM sink_job WHERE account_id = ? ORDER BY id"#,
            a
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(StoredJob {
                    id: r.id,
                    account,
                    subject: r.subject,
                    job: job(&r.body)?,
                    state: DeliveryState::parse(&r.state).ok_or_else(|| corrupt("state", &r.state))?,
                    reason: r.reason,
                })
            })
            .collect()
    }
}

impl WriteTx {
    /// Queue `job` for every enabled account of `user` that can do it (owner, session 009: loves
    /// go to every account that can take them). Returns the accounts it was queued for.
    pub(crate) async fn queue_job_for_enabled(
        &mut self,
        user: UserId,
        subject: &str,
        job: &Job,
    ) -> Result<Vec<AccountRef>> {
        let mut queued = Vec::new();
        for account in self.enabled_accounts(user).await? {
            if self.queue_job(&account, subject, job).await? {
                queued.push(account);
            }
        }
        Ok(queued)
    }

    /// Queue `job` for `user`'s enabled accounts speaking `protocol` only (a correction that only
    /// means something to one protocol, such as ListenBrainz feedback by MBID).
    pub(crate) async fn queue_job_for_protocol(
        &mut self,
        user: UserId,
        protocol: Sink,
        subject: &str,
        job: &Job,
    ) -> Result<bool> {
        let mut any = false;
        for account in self.enabled_accounts(user).await? {
            if account.protocol == protocol {
                any |= self.queue_job(&account, subject, job).await?;
            }
        }
        Ok(any)
    }

    /// Queue `job` for `account` (whether or not it is switched on: a switched-off account's jobs
    /// wait), replacing the body of an open job about the same subject. Returns false when the
    /// protocol can't do this kind of job (Last.fm deletes), or the account refuses loves.
    pub(crate) async fn queue_job(&mut self, account: &AccountRef, subject: &str, job: &Job) -> Result<bool> {
        if !account.protocol.supports(job.kind()) {
            return Ok(false);
        }
        if job.kind() == JobKind::Feedback && self.loves_refused(account.id).await? {
            return Ok(false);
        }
        let body = serde_json::to_string(job).map_err(|e| StoreError::Db(sqlx::Error::Encode(Box::new(e))))?;
        let (a, p, kind, now) = (account.id.raw(), account.protocol.as_str(), job.kind().as_str(), self.now().0);
        let replaced = sqlx::query!(
            r#"UPDATE sink_job SET body = ?1, version = version + 1, updated_at = ?2,
                   next_at = CASE WHEN state = 'pending' THEN ?2 ELSE next_at END
               WHERE account_id = ?3 AND subject = ?4 AND kind = ?5 AND state IN ('pending', 'held')"#,
            body,
            now,
            a,
            subject,
            kind
        )
        .execute(self.conn())
        .await?;
        if replaced.rows_affected() == 0 {
            sqlx::query!(
                r#"INSERT INTO sink_job (account_id, protocol, kind, subject, body, state, next_at, created_at, updated_at)
                   VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6, ?6, ?6)"#,
                a,
                p,
                kind,
                subject,
                body,
                now
            )
            .execute(self.conn())
            .await?;
        }
        Ok(true)
    }

    /// `account` accepted `listen` at `at`, but its delivery was gone when the answer came. When
    /// that is because the listen was deleted while the request was in flight, the deletion found
    /// no acknowledgement to act on, so it is asked for now (it stays at a service that can't
    /// delete). Returns whether a delete was queued.
    pub async fn delete_late_arrival(
        &mut self,
        account: ScrobbleAccountId,
        listen: &OutgoingListen,
        at: UnixMs,
    ) -> Result<bool> {
        let (l, a) = (listen.id.raw(), account.raw());
        let gone = sqlx::query_scalar!(
            r#"SELECT NOT EXISTS (SELECT 1 FROM listen WHERE id = ?1)
                      AND EXISTS (SELECT 1 FROM scrobble_account WHERE id = ?2) AS "gone!: bool""#,
            l,
            a
        )
        .fetch_one(self.conn())
        .await?;
        if !gone {
            return Ok(false);
        }
        let account = self.account_ref(account).await?;
        let job = Job::DeleteListen {
            listened_at: listen.at,
            artist: listen.text.artist().to_owned(),
            title: listen.text.title().to_owned(),
            acked_at: at,
        };
        self.queue_job(&account, &format!("listen:{l}"), &job).await
    }

    /// Claim up to `limit` jobs for `sink` due at `now`, oldest first, leasing them for
    /// `lease_ms` (as [`WriteTx::claim_due`] does for listens). A switched-off account's jobs wait.
    pub async fn claim_due_jobs(
        &mut self,
        sink: Sink,
        now: UnixMs,
        limit: u32,
        lease_ms: i64,
    ) -> Result<Vec<ClaimedJob>> {
        let (s, t, lim) = (sink.as_str(), now.0, i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT j.id AS "id!: i64", j.account_id, j.body, j.version, j.state, j.attempts, j.next_at, j.last_error,
                      j.reason, j.updated_at, a.generation
               FROM sink_job j JOIN scrobble_account a ON a.id = j.account_id
               WHERE j.protocol = ?1 AND a.enabled = 1 AND j.state = 'pending' AND j.next_at <= ?2
               ORDER BY j.id LIMIT ?3"#,
            s,
            t,
            lim
        )
        .fetch_all(self.conn())
        .await?;
        let lease = t.saturating_add(lease_ms);
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            sqlx::query!("UPDATE sink_job SET next_at = ? WHERE id = ?", lease, r.id).execute(self.conn()).await?;
            out.push(ClaimedJob {
                id: r.id,
                account: Id::from_raw(r.account_id),
                generation: generation(r.generation)?,
                job: job(&r.body)?,
                version: r.version,
                delivery: delivery(&r.state, r.attempts, r.next_at, r.last_error.as_deref(), r.reason, r.updated_at)?,
            });
        }
        Ok(out)
    }

    /// Store a job's new state, for the version that was sent. A sent job is never changed, and
    /// a job whose body changed meanwhile is made due now instead (the new wish still has to
    /// go). Returns whether the outcome was stored.
    pub async fn settle_job(&mut self, id: i64, version: i64, d: &Delivery) -> Result<bool> {
        let now = self.now().0;
        let (attempts, next_at, last_error, reason) = match d {
            Delivery::Pending { attempts, next_at, last_error } => {
                (*attempts, Some(next_at.0), last_error.map(FailureClass::as_str), None)
            }
            Delivery::Sent { .. } => (0, None, None, None),
            Delivery::Failed { attempts, reason } => (*attempts, None, None, Some(reason.clone())),
            Delivery::Held { attempts } => (*attempts, None, Some(FailureClass::Auth.as_str()), None),
        };
        let (state, attempts) = (d.state().as_str(), i64::from(attempts));
        let done = sqlx::query!(
            r#"UPDATE sink_job SET state = ?, attempts = ?, next_at = ?, last_error = ?, reason = ?, updated_at = ?
               WHERE id = ? AND version = ? AND state <> 'sent'"#,
            state,
            attempts,
            next_at,
            last_error,
            reason,
            now,
            id,
            version
        )
        .execute(self.conn())
        .await?;
        if done.rows_affected() > 0 {
            return Ok(true);
        }
        sqlx::query!("UPDATE sink_job SET next_at = ?1 WHERE id = ?2 AND state = 'pending'", now, id)
            .execute(self.conn())
            .await?;
        Ok(false)
    }

    /// Held jobs of `account` are due again (the credentials were fixed).
    pub(crate) async fn release_held_jobs(&mut self, account: ScrobbleAccountId) -> Result<u64> {
        let (a, now) = (account.raw(), self.now().0);
        let done = sqlx::query!(
            r#"UPDATE sink_job SET state = 'pending', next_at = ?1, updated_at = ?1
               WHERE account_id = ?2 AND state = 'held'"#,
            now,
            a
        )
        .execute(self.conn())
        .await?;
        Ok(done.rows_affected())
    }

    /// Pending jobs of `account` are due now ("try now").
    pub(crate) async fn retry_jobs_now(&mut self, account: ScrobbleAccountId) -> Result<u64> {
        let (a, now) = (account.raw(), self.now().0);
        let done = sqlx::query!(
            r#"UPDATE sink_job SET next_at = ?1, updated_at = ?1
               WHERE account_id = ?2 AND state = 'pending' AND next_at > ?1"#,
            now,
            a
        )
        .execute(self.conn())
        .await?;
        Ok(done.rows_affected())
    }
}
