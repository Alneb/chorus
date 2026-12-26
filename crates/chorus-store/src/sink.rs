//! Scrobble accounts: where a user forwards listens, each a protocol at an address, with its
//! sealed credential and its health (table `scrobble_account`;
//! docs/design/SCROBBLES.md §"Sink accounts").
//!
//! `enabled` is the switch that decides whether listens are queued and claimed. The credential is
//! a [`Sealed`] blob: chorus-auth seals and opens it, the store only keeps it. Marking an account
//! broken names the generation that failed, so a credential set in the meantime is never disabled
//! by a late answer about the old one.

use chorus_domain::change::Change;
use chorus_domain::id::{Id, ScrobbleAccountId, ScrobbleAccountUid, Uid, UserId};
use chorus_domain::outbox::{AccountState, BaseUrl, DeliveryState, FailureClass, LOVES_RETRY_MS, Sink};
use chorus_domain::secret::Sealed;
use chorus_domain::time::UnixMs;

use crate::{Result, Store, StoreError, WriteTx};

/// The past goes to an account so many listens at a time (`ListenBrainz` takes no more in one request), this far apart.
const PAST_BATCH: i64 = 1_000;
const PAST_EVERY_MS: i64 = 20_000;

fn corrupt(column: &'static str, value: impl Into<String>) -> StoreError {
    StoreError::Corrupt { table: "scrobble_account", column, value: value.into() }
}

/// The last failure talking to the service with this account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkError {
    pub class: FailureClass,
    pub text: String,
    pub at: UnixMs,
}

/// Which account, in short: enough to name it in a result (a delete's "deleting at").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRef {
    pub id: ScrobbleAccountId,
    pub uid: ScrobbleAccountUid,
    pub user: UserId,
    pub protocol: Sink,
    pub base_url: BaseUrl,
}

/// A user's account at a scrobble service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinkAccount {
    pub id: ScrobbleAccountId,
    pub uid: ScrobbleAccountUid,
    pub user: UserId,
    pub protocol: Sink,
    pub base_url: BaseUrl,
    /// The user's switch.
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
    pub account: AccountRef,
    pub enabled: bool,
    pub account_name: String,
    pub state: AccountState,
    /// Its last failure, until something was sent again.
    pub last_error: Option<SinkError>,
    pub last_ok_at: Option<UnixMs>,
    /// When it last refused a love for this server's API key ([`WriteTx::note_loves`]).
    pub loves_refused_at: Option<UnixMs>,
    pub deliveries: Vec<(DeliveryState, u64)>,
    /// Likes and deletes for this account, per state (`sink_job`).
    pub jobs: Vec<(DeliveryState, u64)>,
}

/// Which of the past listens go to an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Past {
    /// Not those imported from its own service, which has them.
    NotFromThere,
    /// Those too: for an account that is empty.
    All,
}

/// The past listens an account wasn't sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PastLeft {
    pub others: u64,
    /// Imported from its own service.
    pub from_there: u64,
}

impl SinkAccount {
    /// The service it is at, when that is the protocol's own: what was imported from there is there.
    fn home(&self) -> Option<Sink> {
        (self.base_url == self.protocol.default_url()).then_some(self.protocol)
    }
}

impl Store {
    /// How many of its owner's listens `to` wasn't sent, and wait for nothing.
    pub async fn past_left(&self, to: &SinkAccount) -> Result<PastLeft> {
        let (all, there): (i64, i64) = sqlx::query_as(
            "SELECT count(*), coalesce(sum(l.import_source IS ?3), 0) FROM listen l
             WHERE l.user_id = ?2
               AND NOT EXISTS (SELECT 1 FROM sink_ack k WHERE k.listen_id = l.id AND k.account_id = ?1)
               AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.listen_id = l.id AND o.account_id = ?1)",
        )
        .bind(to.id.raw())
        .bind(to.user.raw())
        .bind(to.home().map_or("", Sink::as_str))
        .fetch_one(self.reader())
        .await?;
        let n = |v: i64| u64::try_from(v).unwrap_or(0);
        Ok(PastLeft { others: n(all - there), from_there: n(there) })
    }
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

/// A credential to store: whose, where, and since when past listens are sent (`None`: none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAccount<'a> {
    pub user: UserId,
    pub protocol: Sink,
    pub base_url: &'a BaseUrl,
    pub account_name: &'a str,
    pub sealed: &'a Sealed,
    /// Also queue the user's listens from this time on (owner, session 009: optional backfill).
    pub backfill_since: Option<UnixMs>,
}

/// `scrobble_account.generation` as read.
pub(crate) fn generation(v: i64) -> Result<u32> {
    u32::try_from(v).map_err(|_| corrupt("generation", v.to_string()))
}

struct RawAccount {
    id: i64,
    uuid: String,
    user_id: i64,
    protocol: String,
    base_url: String,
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

fn account_ref(id: i64, uuid: &str, user: i64, protocol: &str, base_url: &str) -> Result<AccountRef> {
    Ok(AccountRef {
        id: Id::from_raw(id),
        uid: Uid::parse(uuid).map_err(|_| corrupt("uuid", uuid))?,
        user: Id::from_raw(user),
        protocol: Sink::parse(protocol).ok_or_else(|| corrupt("protocol", protocol))?,
        base_url: BaseUrl::parse(base_url).map_err(|_| corrupt("base_url", base_url))?,
    })
}

impl RawAccount {
    fn into_account(self) -> Result<SinkAccount> {
        let r = account_ref(self.id, &self.uuid, self.user_id, &self.protocol, &self.base_url)?;
        Ok(SinkAccount {
            id: r.id,
            uid: r.uid,
            user: r.user,
            protocol: r.protocol,
            base_url: r.base_url,
            enabled: self.enabled != 0,
            account_name: self.account_name,
            sealed: Sealed::from_bytes(self.sealed),
            generation: generation(self.generation)?,
            state: AccountState::parse(&self.state).ok_or_else(|| corrupt("state", &self.state))?,
            last_error: last_error(self.last_error.as_deref(), self.last_error_text, self.last_error_at)?,
            last_ok_at: self.last_ok_at.map(UnixMs),
            created_at: UnixMs(self.created_at),
            updated_at: UnixMs(self.updated_at),
        })
    }
}

fn counts(rows: Vec<(String, i64)>, table: &'static str) -> Result<Vec<(DeliveryState, u64)>> {
    rows.into_iter()
        .map(|(state, n)| {
            let st = DeliveryState::parse(&state).ok_or_else(|| StoreError::Corrupt {
                table,
                column: "state",
                value: state.clone(),
            })?;
            Ok((st, u64::try_from(n).unwrap_or(0)))
        })
        .collect()
}

impl Store {
    /// A credential of the installation itself, sealed (`server_secret`).
    pub async fn server_secret(&self, name: &str) -> Result<Option<Sealed>> {
        let sealed = sqlx::query_scalar!("SELECT sealed FROM server_secret WHERE name = ?", name)
            .fetch_optional(self.reader())
            .await?;
        Ok(sealed.map(Sealed::from_bytes))
    }

    /// One account by id.
    pub async fn sink_account(&self, account: ScrobbleAccountId) -> Result<Option<SinkAccount>> {
        let a = account.raw();
        let r = sqlx::query_as!(
            RawAccount,
            r#"SELECT id AS "id!: i64", uuid, user_id, protocol, base_url, enabled, account_name, sealed, generation,
                      state, last_error, last_error_text, last_error_at, last_ok_at, created_at, updated_at
               FROM scrobble_account WHERE id = ?"#,
            a
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(RawAccount::into_account).transpose()
    }

    /// `user`'s accounts, oldest first.
    pub async fn sink_accounts(&self, user: UserId) -> Result<Vec<SinkAccount>> {
        let u = user.raw();
        let rows = sqlx::query_as!(
            RawAccount,
            r#"SELECT id AS "id!: i64", uuid, user_id, protocol, base_url, enabled, account_name, sealed, generation,
                      state, last_error, last_error_text, last_error_at, last_ok_at, created_at, updated_at
               FROM scrobble_account WHERE user_id = ? ORDER BY id"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(RawAccount::into_account).collect()
    }

    /// `user`'s account named by `uid` (someone else's is `None`, as an unknown one).
    pub async fn user_sink_account(&self, user: UserId, uid: ScrobbleAccountUid) -> Result<Option<SinkAccount>> {
        Ok(self.sink_accounts(user).await?.into_iter().find(|a| a.uid == uid))
    }

    /// `user`'s account speaking `protocol` at `base_url`.
    pub async fn find_sink_account(
        &self,
        user: UserId,
        protocol: Sink,
        base_url: &BaseUrl,
    ) -> Result<Option<SinkAccount>> {
        Ok(self.sink_accounts(user).await?.into_iter().find(|a| a.protocol == protocol && a.base_url == *base_url))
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
            r#"SELECT u.name AS user_name, a.id AS "id!: i64", a.uuid, a.user_id, a.protocol, a.base_url, a.enabled,
                      a.account_name, a.state, a.last_error, a.last_error_text, a.last_error_at, a.last_ok_at,
                      a.loves_refused_at
               FROM scrobble_account a JOIN user u ON u.id = a.user_id
               WHERE ?1 IS NULL OR a.user_id = ?1
               ORDER BY u.name, a.protocol, a.base_url"#,
            only
        )
        .fetch_all(self.reader())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let account = account_ref(r.id, &r.uuid, r.user_id, &r.protocol, &r.base_url)?;
            let state = AccountState::parse(&r.state).ok_or_else(|| corrupt("state", &r.state))?;
            // A failure that was followed by a success is over; a refused credential is not until it is replaced.
            let over = |e: &SinkError| state == AccountState::Active && r.last_ok_at.is_some_and(|ok| ok > e.at.0);
            out.push(SinkSummary {
                user_name: r.user_name,
                enabled: r.enabled != 0,
                account_name: r.account_name,
                state,
                last_error: last_error(r.last_error.as_deref(), r.last_error_text, r.last_error_at)?
                    .filter(|e| !over(e)),
                last_ok_at: r.last_ok_at.map(UnixMs),
                loves_refused_at: r.loves_refused_at.map(UnixMs),
                deliveries: self.account_outbox_counts(account.id).await?,
                jobs: self.account_job_counts(account.id).await?,
                account,
            });
        }
        Ok(out)
    }

    /// Deliveries per state for one account.
    pub async fn account_outbox_counts(&self, account: ScrobbleAccountId) -> Result<Vec<(DeliveryState, u64)>> {
        let a = account.raw();
        let rows = sqlx::query!(
            r#"SELECT state, COUNT(*) AS "n!: i64" FROM outbox WHERE account_id = ? GROUP BY state ORDER BY state"#,
            a
        )
        .fetch_all(self.reader())
        .await?;
        counts(rows.into_iter().map(|r| (r.state, r.n)).collect(), "outbox")
    }

    /// Jobs per state for one account.
    pub async fn account_job_counts(&self, account: ScrobbleAccountId) -> Result<Vec<(DeliveryState, u64)>> {
        let a = account.raw();
        let rows = sqlx::query!(
            r#"SELECT state, COUNT(*) AS "n!: i64" FROM sink_job WHERE account_id = ? GROUP BY state ORDER BY state"#,
            a
        )
        .fetch_all(self.reader())
        .await?;
        counts(rows.into_iter().map(|r| (r.state, r.n)).collect(), "sink_job")
    }
}

impl WriteTx {
    /// Keep a credential of the installation itself, already sealed.
    pub async fn set_server_secret(&mut self, name: &str, sealed: &Sealed) -> Result<()> {
        let (bytes, now) = (sealed.as_bytes(), self.now().0);
        sqlx::query!(
            "INSERT INTO server_secret (name, sealed, updated_at) VALUES (?, ?, ?)
             ON CONFLICT (name) DO UPDATE SET sealed = excluded.sealed, updated_at = excluded.updated_at",
            name,
            bytes,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The short form of one account (inside a write).
    pub(crate) async fn account_ref(&mut self, account: ScrobbleAccountId) -> Result<AccountRef> {
        let a = account.raw();
        let r = sqlx::query!(
            r#"SELECT id AS "id!: i64", uuid, user_id, protocol, base_url FROM scrobble_account WHERE id = ?"#,
            a
        )
        .fetch_optional(self.conn())
        .await?
        .ok_or_else(|| corrupt("id", a.to_string()))?;
        account_ref(r.id, &r.uuid, r.user_id, &r.protocol, &r.base_url)
    }

    /// `user`'s enabled accounts (inside a write: queueing likes).
    pub(crate) async fn enabled_accounts(&mut self, user: UserId) -> Result<Vec<AccountRef>> {
        let u = user.raw();
        let rows = sqlx::query!(
            r#"SELECT id AS "id!: i64", uuid, user_id, protocol, base_url FROM scrobble_account
               WHERE user_id = ? AND enabled = 1 ORDER BY id"#,
            u
        )
        .fetch_all(self.conn())
        .await?;
        rows.into_iter().map(|r| account_ref(r.id, &r.uuid, r.user_id, &r.protocol, &r.base_url)).collect()
    }

    /// Set (or replace) the credential of `user`'s account speaking `protocol` at `base_url`: the
    /// account is switched on and active with a new generation and no error, and deliveries held
    /// for bad credentials are due again. With `backfill_since`, the user's listens from then on
    /// are queued for it too. Returns the account and its new generation.
    pub async fn put_sink_account(&mut self, new: &NewAccount<'_>) -> Result<(ScrobbleAccountId, u32)> {
        let (u, p, url, now, blob) =
            (new.user.raw(), new.protocol.as_str(), new.base_url.as_str(), self.now().0, new.sealed.as_bytes());
        let uuid = crate::library::public_id();
        let r = sqlx::query!(
            r#"INSERT INTO scrobble_account (uuid, user_id, protocol, base_url, account_name, sealed, created_at, updated_at)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
               ON CONFLICT (user_id, protocol, base_url) DO UPDATE SET account_name = excluded.account_name,
                   sealed = excluded.sealed, enabled = 1, generation = generation + 1, state = 'active', last_error = NULL,
                   last_error_text = NULL, last_error_at = NULL, loves_refused_at = NULL,
                   updated_at = excluded.updated_at
               RETURNING id AS "id!: i64", generation AS "g!: i64""#,
            uuid,
            u,
            p,
            url,
            new.account_name,
            blob,
            now
        )
        .fetch_one(self.conn())
        .await?;
        let account = Id::from_raw(r.id);
        // A new credential clears a "needs new credentials" alert.
        self.record(Change::Alerts { user: new.user });
        self.release_held(account).await?;
        if let Some(since) = new.backfill_since {
            let home = (*new.base_url == new.protocol.default_url()).then_some(new.protocol);
            self.backfill((account, new.user), since, home, i64::MAX).await?;
        }
        Ok((account, generation(r.g)?))
    }

    /// Queue `user`'s listens since `since` for `account` (those it hasn't got and doesn't wait for already), the
    /// newest first, at most `limit`. When the account is at `home`'s own service, listens imported from that service
    /// are left out: they came from there (the two protocols' names are also their home services' import sources).
    /// They are due a batch at a time: all at once they'd go before what is played now, and every pass would sort
    /// them all while nobody else can write (4.6 s for 106,000 listens).
    async fn backfill(
        &mut self,
        (account, user): (ScrobbleAccountId, UserId),
        since: UnixMs,
        home: Option<Sink>,
        limit: i64,
    ) -> Result<u64> {
        let done = sqlx::query(
            "INSERT INTO outbox (listen_id, account_id, state, attempts, next_at, updated_at)
             SELECT id, ?1, 'pending', 0,
                    max(?4, ifnull((SELECT max(o.next_at) + ?8 FROM outbox o WHERE o.account_id = ?1
                                      AND o.state = 'pending' AND o.attempts = 0), 0))
                      + ((row_number() OVER (ORDER BY listened_at DESC, id DESC) - 1) / ?7) * ?8, ?4
             FROM (SELECT l.id, l.listened_at FROM listen l
                   WHERE l.user_id = ?2 AND l.listened_at >= ?3 AND l.import_source IS NOT ?5
                     AND NOT EXISTS (SELECT 1 FROM sink_ack k WHERE k.listen_id = l.id AND k.account_id = ?1)
                     AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.listen_id = l.id AND o.account_id = ?1)
                   ORDER BY l.listened_at DESC, l.id DESC LIMIT ?6)",
        )
        .bind(account.raw())
        .bind(user.raw())
        .bind(since.0)
        .bind(self.now().0)
        .bind(home.map(Sink::as_str))
        .bind(limit)
        .bind(PAST_BATCH)
        .bind(PAST_EVERY_MS)
        .execute(self.conn())
        .await?;
        Ok(done.rows_affected())
    }

    /// Queue up to `limit` listens of its owner's whole past for `to`. 0: all of them wait or are there.
    pub async fn queue_past(&mut self, to: &SinkAccount, past: Past, limit: u32) -> Result<u64> {
        let home = match past {
            Past::NotFromThere => to.home(),
            Past::All => None,
        };
        self.backfill((to.id, to.user), UnixMs(i64::MIN), home, i64::from(limit)).await
    }

    /// Record how the account fared, if `generation` is still the current one (returns whether
    /// anything was written). An auth failure marks the account `needs_auth`; neither a success
    /// nor another failure clears that (only a new credential or re-enabling does), so a stale
    /// answer can't hide a revoked token.
    pub async fn note_sink_result(
        &mut self,
        account: ScrobbleAccountId,
        generation: u32,
        note: &SinkNote,
    ) -> Result<bool> {
        let (a, g, now) = (account.raw(), i64::from(generation), self.now().0);
        let done = match note {
            SinkNote::Ok => {
                sqlx::query!("UPDATE scrobble_account SET last_ok_at = ? WHERE id = ? AND generation = ?", now, a, g)
                    .execute(self.conn())
                    .await?
            }
            SinkNote::Failed { class, text } => {
                let c = class.as_str();
                sqlx::query!(
                    r#"UPDATE scrobble_account SET last_error = ?1, last_error_text = ?2, last_error_at = ?3,
                           state = CASE WHEN ?1 = 'auth' THEN 'needs_auth' ELSE state END,
                           updated_at = CASE WHEN ?1 = 'auth' THEN ?3 ELSE updated_at END
                       WHERE id = ?4 AND generation = ?5 AND (state = 'active' OR ?1 = 'auth')"#,
                    c,
                    text,
                    now,
                    a,
                    g
                )
                .execute(self.conn())
                .await?
            }
        };
        let written = done.rows_affected() > 0;
        if written && matches!(note, SinkNote::Failed { class: FailureClass::Auth, .. }) {
            // The account needs new credentials: the user's clients raise the alert.
            self.alerts_changed(account).await?;
        }
        Ok(written)
    }

    /// Whether the account's credential was replaced since `generation` (what a claim saw). An
    /// answer refusing the old one must not hold the delivery: held ones are released when the
    /// credential is set, so one held afterwards would wait for ever at a healthy account.
    pub async fn credential_changed(&mut self, account: ScrobbleAccountId, generation: u32) -> Result<bool> {
        let a = account.raw();
        let current = sqlx::query_scalar!("SELECT generation FROM scrobble_account WHERE id = ?", a)
            .fetch_optional(self.conn())
            .await?;
        Ok(current.is_some_and(|g| g != i64::from(generation)))
    }

    /// Tell the account's owner's clients that their alerts may have changed ([`Change::Alerts`]).
    async fn alerts_changed(&mut self, account: ScrobbleAccountId) -> Result<()> {
        let a = account.raw();
        let user = sqlx::query_scalar!("SELECT user_id FROM scrobble_account WHERE id = ?", a)
            .fetch_optional(self.conn())
            .await?;
        if let Some(user) = user {
            self.record(Change::Alerts { user: Id::from_raw(user) });
        }
        Ok(())
    }

    /// Whether the account takes loves. One refused for this server's API key (Last.fm without Pro)
    /// drops the account's waiting loves and stops queueing new ones for [`LOVES_RETRY_MS`]; they
    /// stay in chorus, and the account's owner gets one alert.
    pub async fn note_loves(&mut self, account: ScrobbleAccountId, taken: bool) -> Result<()> {
        let (a, now) = (account.raw(), self.now().0);
        if taken {
            let done = sqlx::query!(
                "UPDATE scrobble_account SET loves_refused_at = NULL WHERE id = ? AND loves_refused_at IS NOT NULL",
                a
            )
            .execute(self.conn())
            .await?;
            if done.rows_affected() == 0 {
                return Ok(());
            }
        } else {
            sqlx::query!("UPDATE scrobble_account SET loves_refused_at = ? WHERE id = ?", now, a)
                .execute(self.conn())
                .await?;
            sqlx::query!(
                "DELETE FROM sink_job WHERE account_id = ? AND kind = 'feedback' AND state IN ('pending', 'held')",
                a
            )
            .execute(self.conn())
            .await?;
        }
        self.alerts_changed(account).await
    }

    /// Whether the account refused a love so lately that none should be queued for it.
    pub(crate) async fn loves_refused(&mut self, account: ScrobbleAccountId) -> Result<bool> {
        let a = account.raw();
        let since = self.now().0.saturating_sub(LOVES_RETRY_MS);
        let at = sqlx::query_scalar!("SELECT loves_refused_at FROM scrobble_account WHERE id = ?", a)
            .fetch_optional(self.conn())
            .await?
            .flatten();
        Ok(at.is_some_and(|at| at > since))
    }

    /// The server got another Last.fm API account: what the old one couldn't do is tried again, and
    /// the alerts about it are over.
    pub async fn lastfm_app_changed(&mut self) -> Result<()> {
        let users = sqlx::query_scalar!(
            "UPDATE scrobble_account SET loves_refused_at = NULL
             WHERE protocol = 'lastfm' AND loves_refused_at IS NOT NULL RETURNING user_id"
        )
        .fetch_all(self.conn())
        .await?;
        for user in users {
            self.record(Change::Alerts { user: Id::from_raw(user) });
        }
        self.admin_alerts_changed().await
    }

    /// Tell every administrator's clients that their alerts may have changed ([`Change::Alerts`]).
    pub async fn admin_alerts_changed(&mut self) -> Result<()> {
        let admins = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM user WHERE is_admin = 1"#)
            .fetch_all(self.conn())
            .await?;
        for user in admins {
            self.record(Change::Alerts { user: Id::from_raw(user) });
        }
        Ok(())
    }

    /// Turn the switch back on after a disable or an auth failure the user fixed at the service:
    /// the account is active again and held deliveries are due. Returns false if there is no
    /// such account.
    pub async fn enable_sink_account(&mut self, account: ScrobbleAccountId) -> Result<bool> {
        let (a, now) = (account.raw(), self.now().0);
        let done = sqlx::query!(
            "UPDATE scrobble_account SET enabled = 1, state = 'active', loves_refused_at = NULL, updated_at = ? WHERE id = ?",
            now,
            a
        )
        .execute(self.conn())
        .await?;
        if done.rows_affected() == 0 {
            return Ok(false);
        }
        self.alerts_changed(account).await?;
        self.release_held(account).await?;
        Ok(true)
    }

    /// Switch the account off: new listens aren't queued for it, and its queue waits untouched.
    pub async fn disable_sink_account(&mut self, account: ScrobbleAccountId) -> Result<bool> {
        let (a, now) = (account.raw(), self.now().0);
        let done = sqlx::query!("UPDATE scrobble_account SET enabled = 0, updated_at = ? WHERE id = ?", now, a)
            .execute(self.conn())
            .await?;
        // A switched-off account raises no alert.
        self.alerts_changed(account).await?;
        Ok(done.rows_affected() > 0)
    }

    /// Forget the account, with its queue (removing is "forget this
    /// destination"; disabling keeps the queue).
    pub async fn remove_sink_account(&mut self, account: ScrobbleAccountId) -> Result<bool> {
        let a = account.raw();
        self.alerts_changed(account).await?; // before the row (and its owner) is gone
        let done = sqlx::query!("DELETE FROM scrobble_account WHERE id = ?", a).execute(self.conn()).await?;
        Ok(done.rows_affected() > 0)
    }

    /// "Try now": every delivery that failed for now is due at once, and held ones are released. The past that is sent
    /// a batch at a time ([`Self::queue_past`]) keeps its turns. Returns how many deliveries were touched.
    pub async fn retry_sink_now(&mut self, account: ScrobbleAccountId) -> Result<u64> {
        let done = sqlx::query(
            "UPDATE outbox SET next_at = ?1, updated_at = ?1
             WHERE account_id = ?2 AND state = 'pending' AND next_at > ?1 AND (attempts > 0 OR last_error IS NOT NULL)",
        )
        .bind(self.now().0)
        .bind(account.raw())
        .execute(self.conn())
        .await?;
        Ok(done.rows_affected() + self.retry_jobs_now(account).await? + self.release_held(account).await?)
    }
}

/// Test helpers: an account with a dummy credential, for tests of the queue (other crates too).
#[cfg(any(test, feature = "test-util"))]
// Fixtures panic on failure by design: a broken fixture is a failed test.
#[allow(clippy::expect_used, clippy::missing_panics_doc)]
pub mod test_support {
    use super::{NewAccount, ScrobbleAccountId, Sealed, Sink, Store, UserId, WriteTx};

    /// Give `user` an enabled account speaking `protocol` (dummy credential). Returns its id.
    pub async fn add_account(tx: &mut WriteTx, user: UserId, protocol: Sink) -> ScrobbleAccountId {
        let url = protocol.default_url();
        let sealed = Sealed::from_bytes(vec![1; 40]);
        let new =
            NewAccount { user, protocol, base_url: &url, account_name: "me", sealed: &sealed, backfill_since: None };
        tx.put_sink_account(&new).await.expect("account stored").0
    }

    /// `user`'s account speaking `protocol` at its default address (made by [`add_account`]).
    pub async fn account_of(store: &Store, user: UserId, protocol: Sink) -> ScrobbleAccountId {
        let found = store.find_sink_account(user, protocol, &protocol.default_url()).await.expect("read");
        found.expect("the test made this account").id
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::device::DeviceKind;
    use chorus_domain::listen::{ImportSource, ListenOrigin, ListenText, NewListen};

    use super::*;
    use crate::testutil::{owner as user, store};

    fn sealed(b: u8) -> Sealed {
        Sealed::from_bytes(vec![b; 40])
    }

    async fn put(
        tx: &mut WriteTx,
        user: UserId,
        protocol: Sink,
        url: &str,
        name: &str,
        b: u8,
    ) -> (ScrobbleAccountId, u32) {
        let url = BaseUrl::parse(url).unwrap();
        let s = sealed(b);
        let new = NewAccount { user, protocol, base_url: &url, account_name: name, sealed: &s, backfill_since: None };
        tx.put_sink_account(&new).await.unwrap()
    }

    const LB: &str = "https://api.listenbrainz.org";
    const KOITO: &str = "https://koito.example/apis/listenbrainz";
    const LFM: &str = "https://ws.audioscrobbler.com/2.0";

    #[tokio::test]
    async fn every_state_and_class_fits_the_schema() {
        let (store, _dir) = store().await;
        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        let mut last = None;
        for (s, url) in [(Sink::ListenBrainz, LB), (Sink::LastFm, LFM)] {
            let (a, g) = put(&mut tx, u, s, url, "me", 1).await;
            for c in FailureClass::ALL {
                let note = SinkNote::Failed { class: *c, text: "x".into() };
                let written = tx.note_sink_result(a, g, &note).await.unwrap();
                // Written while active; once needs_auth only another auth failure is.
                assert_eq!(written, *c != FailureClass::RateLimited, "{c:?}");
            }
            last = Some(a);
        }
        tx.commit().await.unwrap();
        assert_eq!(AccountState::ALL.len(), 2, "both states written above (active, then needs_auth)");
        let a = store.sink_account(last.unwrap()).await.unwrap().unwrap();
        assert_eq!(a.state, AccountState::NeedsAuth, "auth was among the failures");
    }

    #[tokio::test]
    async fn a_late_failure_for_an_old_credential_changes_nothing() {
        let (store, _dir) = store().await;
        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        let (a, g1) = put(&mut tx, u, Sink::ListenBrainz, LB, "me", 1).await;
        let (same, g2) = put(&mut tx, u, Sink::ListenBrainz, &format!("{LB}/"), "me2", 2).await;
        assert_eq!(
            (same, g1, g2),
            (a, 1, 2),
            "the same address (a trailing slash is the same) replaces the credential"
        );
        let auth = SinkNote::Failed { class: FailureClass::Auth, text: "401".into() };
        assert!(!tx.note_sink_result(a, g1, &auth).await.unwrap());
        tx.commit().await.unwrap();
        let acc = store.sink_account(a).await.unwrap().unwrap();
        assert_eq!((acc.state, acc.account_name.as_str(), acc.sealed.as_bytes()[0]), (AccountState::Active, "me2", 2));
        assert!(acc.enabled && acc.last_error.is_none());

        let mut tx = store.write().await.unwrap();
        assert!(tx.note_sink_result(a, g2, &auth).await.unwrap());
        assert!(tx.note_sink_result(a, g2, &SinkNote::Ok).await.unwrap());
        tx.commit().await.unwrap();
        let acc = store.sink_account(a).await.unwrap().unwrap();
        assert_eq!(acc.state, AccountState::NeedsAuth, "a success doesn't clear needs_auth");
        assert_eq!(acc.last_error.map(|e| e.class), Some(FailureClass::Auth));

        let mut tx = store.write().await.unwrap();
        assert!(tx.enable_sink_account(a).await.unwrap());
        assert!(!tx.enable_sink_account(Id::from_raw(999)).await.unwrap(), "no account");
        tx.commit().await.unwrap();
        assert_eq!(store.sink_account(a).await.unwrap().unwrap().state, AccountState::Active);
    }

    #[tokio::test]
    async fn a_failure_is_told_until_something_is_sent_again() {
        let (store, _dir) = store().await;
        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        let (a, g) = put(&mut tx, u, Sink::ListenBrainz, LB, "me", 1).await;
        let down = SinkNote::Failed { class: FailureClass::Transient, text: "500".into() };
        assert!(tx.note_sink_result(a, g, &down).await.unwrap());
        tx.commit().await.unwrap();
        assert!(store.user_sink_summaries(u).await.unwrap()[0].last_error.is_some());
        tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        let mut tx = store.write().await.unwrap();
        assert!(tx.note_sink_result(a, g, &SinkNote::Ok).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(store.user_sink_summaries(u).await.unwrap()[0].last_error, None);
    }

    #[tokio::test]
    async fn disabling_and_removing() {
        let (store, _dir) = store().await;
        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        let (a, _) = put(&mut tx, u, Sink::LastFm, LFM, "me", 1).await;
        assert!(tx.disable_sink_account(a).await.unwrap());
        tx.commit().await.unwrap();
        let list = store.sink_summaries().await.unwrap();
        assert_eq!(list.len(), 1);
        assert!(!list[0].enabled && list[0].user_name == "owner" && list[0].deliveries.is_empty());
        let mut tx = store.write().await.unwrap();
        assert!(tx.remove_sink_account(a).await.unwrap());
        assert!(!tx.remove_sink_account(a).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(store.sink_account(a).await.unwrap(), None);
        assert_eq!(store.sink_summaries().await.unwrap(), Vec::new());
    }

    #[tokio::test]
    async fn a_users_own_summaries_leave_the_others_out() {
        let (store, _dir) = store().await;
        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        let guest = tx.create_user(&chorus_domain::user::UserName::parse("guest").unwrap(), false).await.unwrap();
        put(&mut tx, u, Sink::LastFm, LFM, "me", 1).await;
        let (g, _) = put(&mut tx, guest, Sink::ListenBrainz, LB, "g", 1).await;
        tx.commit().await.unwrap();
        assert_eq!(store.sink_summaries().await.unwrap().len(), 2);
        let own = store.user_sink_summaries(guest).await.unwrap();
        assert_eq!(own.iter().map(|s| (s.account.user, s.account.id)).collect::<Vec<_>>(), [(guest, g)]);
        let uid = own[0].account.uid;
        assert!(store.user_sink_account(u, uid).await.unwrap().is_none(), "someone else's account is not found");
    }

    /// Two accounts of one protocol (listenbrainz.org and a Koito server) each get every new
    /// listen, are delivered and acknowledged apart, and removing one leaves the other's queue.
    #[tokio::test]
    async fn two_servers_of_one_protocol_each_get_every_listen() {
        let (store, _dir) = store().await;
        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        let (lb, _) = put(&mut tx, u, Sink::ListenBrainz, LB, "me", 1).await;
        let (koito, _) = put(&mut tx, u, Sink::ListenBrainz, KOITO, "me", 2).await;
        assert_ne!(lb, koito);
        let k = DeviceKind::Scrobbler;
        let pano = tx.create_device(u, "pano", k, k.default_scopes(), false).await.unwrap();
        let text = ListenText::new("Burial", "Archangel", None).unwrap();
        let l = NewListen {
            user: u,
            at: UnixMs(1_000),
            text,
            origin: ListenOrigin::External { client: pano },
            recording: None,
        };
        let id = tx.insert_listen(&l, None, None).await.unwrap().id().unwrap();
        tx.commit().await.unwrap();
        let mut tx = store.write().await.unwrap();
        let c = tx.claim_due(Sink::ListenBrainz, UnixMs(i64::MAX - 1), 10, 1).await.unwrap();
        tx.commit().await.unwrap();
        let mut got: Vec<_> = c.iter().map(|c| (c.account, c.listen.id)).collect();
        got.sort();
        assert_eq!(got, [(lb, id), (koito, id)]);
        let mut tx = store.write().await.unwrap();
        assert!(tx.remove_sink_account(koito).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(store.account_outbox_counts(lb).await.unwrap(), [(DeliveryState::Pending, 1)]);
        assert_eq!(store.account_outbox_counts(koito).await.unwrap(), []);
    }

    /// The whole past goes to an account that is connected already: in portions, the newest first, once each, a batch
    /// at a time, with what came from its own service only when asked for, and "try now" doesn't make all of it due.
    #[tokio::test]
    async fn the_whole_past_is_queued_in_turns() {
        let (store, _dir) = store().await;
        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        for at in 1..=2_500 {
            let text = ListenText::new("Burial", &format!("t{at}"), None).unwrap();
            let origin = ListenOrigin::Imported { source: ImportSource::ListenBrainz };
            let l = NewListen { user: u, at: UnixMs(at * 1_000), text, origin, recording: None };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        let account = test_support::add_account(&mut tx, u, Sink::ListenBrainz).await;
        tx.commit().await.unwrap();
        let to = store.sink_accounts(u).await.unwrap().remove(0);
        assert_eq!(store.past_left(&to).await.unwrap(), PastLeft { others: 0, from_there: 2_500 });
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.queue_past(&to, Past::NotFromThere, 1_500).await.unwrap(), 0, "they are there");
        assert_eq!(tx.queue_past(&to, Past::All, 1_500).await.unwrap(), 1_500);
        assert_eq!(tx.queue_past(&to, Past::All, 1_500).await.unwrap(), 1_000);
        assert_eq!(tx.queue_past(&to, Past::All, 1_500).await.unwrap(), 0, "each of them once");
        let turns: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT o.next_at - (SELECT min(next_at) FROM outbox), count(*), max(l.listened_at)
             FROM outbox o JOIN listen l ON l.id = o.listen_id GROUP BY o.next_at ORDER BY o.next_at",
        )
        .fetch_all(tx.conn())
        .await
        .unwrap();
        let step = PAST_EVERY_MS;
        assert_eq!(
            turns,
            [(0, 1_000, 2_500_000), (step, 500, 1_500_000), (2 * step, 1_000, 1_000_000)],
            "what is queued later waits for what was queued before"
        );
        assert_eq!(tx.retry_sink_now(account).await.unwrap(), 0);
        let now = tx.now();
        assert_eq!(tx.claim_due(Sink::ListenBrainz, now, 5_000, 1).await.unwrap().len(), 1_000);
        tx.commit().await.unwrap();
    }

    /// Backfill queues past listens from a date on, but never sends a listen back to the
    /// service it was imported from.
    #[tokio::test]
    async fn backfill_sends_the_past_but_not_back_home() {
        let (store, _dir) = store().await;
        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        for (at, source) in
            [(1_000, ImportSource::LastFm), (5_000, ImportSource::ListenBrainz), (6_000, ImportSource::LastFm)]
        {
            let text = ListenText::new("Burial", &format!("t{at}"), None).unwrap();
            let l =
                NewListen { user: u, at: UnixMs(at), text, origin: ListenOrigin::Imported { source }, recording: None };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        let (lb, koito) = (BaseUrl::parse(LB).unwrap(), BaseUrl::parse(KOITO).unwrap());
        let s = sealed(1);
        let mut new = NewAccount {
            user: u,
            protocol: Sink::ListenBrainz,
            base_url: &lb,
            account_name: "me",
            sealed: &s,
            backfill_since: Some(UnixMs(2_000)),
        };
        let (at_lb, _) = tx.put_sink_account(&new).await.unwrap();
        new.base_url = &koito;
        let (at_koito, _) = tx.put_sink_account(&new).await.unwrap();
        tx.commit().await.unwrap();
        let pending = |n| vec![(DeliveryState::Pending, n)];
        assert_eq!(
            store.account_outbox_counts(at_lb).await.unwrap(),
            pending(1),
            "only the Last.fm import after the date"
        );
        assert_eq!(store.account_outbox_counts(at_koito).await.unwrap(), pending(2), "both listens after the date");
    }
}
