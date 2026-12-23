//! The scrobble outbox: how each listen stands with each account it goes to, and the claims by which it is sent
//! (docs/design/SCROBBLES.md). The states and how they follow one another are chorus-domain's (`Delivery::after`).

use chorus_domain::id::{Id, ListenId, ScrobbleAccountId, UserId};
use chorus_domain::listen::ListenText;
use chorus_domain::outbox::{Delivery, DeliveryState, FailureClass, Sink};
use chorus_domain::time::UnixMs;

use crate::scrobble::{corrupt, raw_text};
use crate::sink::generation;
use crate::{Result, Store, WriteTx};

/// How one listen stands with one scrobble account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenDelivery {
    pub listen: ListenId,
    pub protocol: Sink,
    pub state: DeliveryState,
    /// Tries so far.
    pub attempts: u32,
    /// When it is tried again (`pending`).
    pub next_at: Option<UnixMs>,
    /// What the service said, when it refused.
    pub reason: Option<String>,
}

/// A listen ready to go to a sink.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingListen {
    pub id: ListenId,
    pub user: UserId,
    pub at: UnixMs,
    pub text: ListenText,
}

/// A delivery claimed by a worker: the listen and its delivery as it was before this attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claimed {
    /// The account it goes to (its protocol is the claiming sink's).
    pub account: ScrobbleAccountId,
    /// The credential's generation when it was claimed ([`WriteTx::credential_changed`]).
    pub generation: u32,
    pub listen: OutgoingListen,
    pub delivery: Delivery,
}

/// The stored columns of a delivery, mapped back in one place.
struct RawDelivery {
    state: String,
    attempts: i64,
    next_at: Option<i64>,
    last_error: Option<String>,
    reason: Option<String>,
    updated_at: i64,
}

impl RawDelivery {
    fn into_delivery(self) -> Result<Delivery> {
        let bad = |c: &'static str, v: &str| corrupt("outbox", c, v);
        let attempts = u32::try_from(self.attempts).map_err(|_| bad("attempts", &self.attempts.to_string()))?;
        let last_error = self
            .last_error
            .as_deref()
            .map(|e| FailureClass::parse(e).ok_or_else(|| bad("last_error", e)))
            .transpose()?;
        Ok(match DeliveryState::parse(&self.state).ok_or_else(|| bad("state", &self.state))? {
            DeliveryState::Pending => Delivery::Pending {
                attempts,
                next_at: UnixMs(self.next_at.ok_or_else(|| bad("next_at", "NULL"))?),
                last_error,
            },
            DeliveryState::Sent => Delivery::Sent { at: UnixMs(self.updated_at) },
            DeliveryState::Failed => Delivery::Failed { attempts, reason: self.reason.unwrap_or_default() },
            DeliveryState::Held => Delivery::Held { attempts },
        })
    }
}

/// The columns a delivery is stored as.
pub(crate) struct DeliveryColumns {
    pub(crate) state: &'static str,
    pub(crate) attempts: i64,
    pub(crate) next_at: Option<i64>,
    pub(crate) last_error: Option<&'static str>,
    pub(crate) reason: Option<String>,
}

pub(crate) fn delivery_columns(d: &Delivery) -> DeliveryColumns {
    let (attempts, next_at, last_error, reason) = match d {
        Delivery::Pending { attempts, next_at, last_error } => {
            (*attempts, Some(next_at.0), last_error.map(FailureClass::as_str), None)
        }
        Delivery::Sent { .. } => (0, None, None, None),
        Delivery::Failed { attempts, reason } => (*attempts, None, None, Some(reason.clone())),
        Delivery::Held { attempts } => (*attempts, None, Some(FailureClass::Auth.as_str()), None),
    };
    DeliveryColumns { state: d.state().as_str(), attempts: i64::from(attempts), next_at, last_error, reason }
}

impl Store {
    /// How these listens stand with their user's scrobble accounts.
    pub async fn listen_deliveries(&self, listens: &[ListenId]) -> Result<Vec<ListenDelivery>> {
        let ids = serde_json::to_string(&listens.iter().map(|l| l.raw()).collect::<Vec<_>>())
            .map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let rows = sqlx::query!(
            r#"SELECT o.listen_id AS "listen_id!: i64", a.protocol, o.state, o.attempts, o.next_at, o.reason
               FROM json_each(?) j
               JOIN outbox o ON o.listen_id = j.value
               JOIN scrobble_account a ON a.id = o.account_id
               ORDER BY o.listen_id, o.account_id"#,
            ids
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(ListenDelivery {
                    listen: Id::from_raw(r.listen_id),
                    protocol: Sink::parse(&r.protocol)
                        .ok_or_else(|| corrupt("scrobble_account", "protocol", &r.protocol))?,
                    state: DeliveryState::parse(&r.state).ok_or_else(|| corrupt("outbox", "state", &r.state))?,
                    attempts: u32::try_from(r.attempts).unwrap_or(0),
                    next_at: r.next_at.map(UnixMs),
                    reason: r.reason,
                })
            })
            .collect()
    }

    /// A delivery's current state.
    pub async fn delivery(&self, listen: ListenId, account: ScrobbleAccountId) -> Result<Option<Delivery>> {
        let (l, a) = (listen.raw(), account.raw());
        let r = sqlx::query_as!(
            RawDelivery,
            r#"SELECT state, attempts, next_at, last_error, reason, updated_at FROM outbox WHERE listen_id = ? AND account_id = ?"#,
            l,
            a
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(RawDelivery::into_delivery).transpose()
    }

    /// Deliveries per state to every account speaking `sink` (tests, a quick overview).
    pub async fn outbox_counts(&self, sink: Sink) -> Result<Vec<(DeliveryState, u64)>> {
        let s = sink.as_str();
        let rows = sqlx::query!(
            r#"SELECT o.state, COUNT(*) AS "n!: i64" FROM outbox o JOIN scrobble_account a ON a.id = o.account_id
               WHERE a.protocol = ? GROUP BY o.state ORDER BY o.state"#,
            s
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let st = DeliveryState::parse(&r.state).ok_or_else(|| corrupt("outbox", "state", &r.state))?;
                Ok((st, u64::try_from(r.n).unwrap_or(0)))
            })
            .collect()
    }
}

impl WriteTx {
    /// Queue a new listen for every account the user has enabled.
    pub(crate) async fn enqueue(&mut self, listen: ListenId, user: UserId) -> Result<()> {
        let (l, u, now) = (listen.raw(), user.raw(), self.now().0);
        sqlx::query!(
            r#"INSERT OR IGNORE INTO outbox (listen_id, account_id, state, attempts, next_at, updated_at)
               SELECT ?1, id, 'pending', 0, ?3, ?3 FROM scrobble_account WHERE user_id = ?2 AND enabled = 1"#,
            l,
            u,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Queue a listen that came from an import for every account the user has enabled, except the
    /// service it was exported from, and those that have it. A listen heard live is left alone: it
    /// was queued when it was stored.
    pub async fn forward_import(&mut self, listen: ListenId) -> Result<()> {
        let (l, now) = (listen.raw(), self.now().0);
        let (lb, lastfm) = (Sink::ListenBrainz.default_url(), Sink::LastFm.default_url());
        let (lb, lastfm) = (lb.as_str(), lastfm.as_str());
        // The two protocols' names are also their home services' import sources.
        sqlx::query!(
            r#"INSERT OR IGNORE INTO outbox (listen_id, account_id, state, attempts, next_at, updated_at)
               SELECT l.id, a.id, 'pending', 0, ?2, ?2 FROM listen l JOIN scrobble_account a ON a.user_id = l.user_id
               WHERE l.id = ?1 AND l.import_source IS NOT NULL AND a.enabled = 1
                 AND NOT (a.protocol = l.import_source AND a.base_url IN (?3, ?4))
                 AND NOT EXISTS (SELECT 1 FROM sink_ack k WHERE k.listen_id = l.id AND k.account_id = a.id)"#,
            l,
            now,
            lb,
            lastfm
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Claim up to `limit` deliveries to accounts speaking `sink` that are due at `now`, oldest
    /// listen first, and push their `next_at` out by `lease_ms`, so a worker that dies mid-send
    /// leaves them to be retried after the lease. A listen the account has acknowledged is never
    /// claimed, nor one for a switched-off account or a disabled user's (it waits, pending, until they are on again).
    pub async fn claim_due(&mut self, sink: Sink, now: UnixMs, limit: u32, lease_ms: i64) -> Result<Vec<Claimed>> {
        let (s, t, lim) = (sink.as_str(), now.0, i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT o.listen_id AS "id!: i64", o.account_id, o.state, o.attempts, o.next_at, o.last_error, o.reason,
                      o.updated_at, l.user_id, l.listened_at, l.artist, l.title, l.release, l.release_artist, l.track_number,
                      l.duration_ms, l.recording_mbid, l.release_mbid, l.artist_mbids, l.isrc, l.client, l.page, l.service, a.generation
               FROM outbox o JOIN listen l ON l.id = o.listen_id JOIN scrobble_account a ON a.id = o.account_id
                    JOIN user u ON u.id = a.user_id AND u.disabled_at IS NULL
               WHERE a.protocol = ?1 AND a.enabled = 1 AND o.state = 'pending' AND o.next_at <= ?2
                 AND NOT EXISTS (SELECT 1 FROM sink_ack k WHERE k.listen_id = o.listen_id AND k.account_id = o.account_id)
               ORDER BY l.listened_at, l.id LIMIT ?3"#,
            s,
            t,
            lim
        )
        .fetch_all(self.conn())
        .await?;
        let lease = t.saturating_add(lease_ms);
        let claimed = crate::browse::json_list(&rows.iter().map(|r| (r.id, r.account_id)).collect::<Vec<_>>())?;
        sqlx::query!(
            "UPDATE outbox SET next_at = ? WHERE (listen_id, account_id) IN
               (SELECT value ->> 0, value ->> 1 FROM json_each(?))",
            lease,
            claimed
        )
        .execute(self.conn())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let delivery = RawDelivery {
                state: r.state,
                attempts: r.attempts,
                next_at: r.next_at,
                last_error: r.last_error,
                reason: r.reason,
                updated_at: r.updated_at,
            }
            .into_delivery()?;
            let mut text = raw_text!(r).into_text("listen")?;
            (text.page, text.service) = (r.page, r.service);
            let listen = OutgoingListen {
                id: Id::from_raw(r.id),
                user: Id::from_raw(r.user_id),
                at: UnixMs(r.listened_at),
                text,
            };
            let generation = generation(r.generation)?;
            out.push(Claimed { account: Id::from_raw(r.account_id), generation, listen, delivery });
        }
        Ok(out)
    }

    /// Store a delivery's new state. A delivery already sent is never changed (returns false), and
    /// becoming sent stores the acknowledgement in the same transaction.
    pub async fn settle(
        &mut self,
        listen: ListenId,
        account: ScrobbleAccountId,
        d: &Delivery,
        note: Option<&str>,
    ) -> Result<bool> {
        let (l, a, now) = (listen.raw(), account.raw(), self.now().0);
        let c = delivery_columns(d);
        let done = sqlx::query!(
            r#"UPDATE outbox SET state = ?, attempts = ?, next_at = ?, last_error = ?, reason = ?, updated_at = ?
               WHERE listen_id = ? AND account_id = ? AND state <> 'sent'"#,
            c.state,
            c.attempts,
            c.next_at,
            c.last_error,
            c.reason,
            now,
            l,
            a
        )
        .execute(self.conn())
        .await?;
        if done.rows_affected() == 0 {
            return Ok(false);
        }
        if let Delivery::Sent { at } = d {
            sqlx::query!(
                "INSERT OR IGNORE INTO sink_ack (listen_id, account_id, acked_at, note) VALUES (?, ?, ?, ?)",
                l,
                a,
                at.0,
                note
            )
            .execute(self.conn())
            .await?;
        }
        Ok(true)
    }

    /// The account's credentials were fixed: every held delivery is due again now.
    pub async fn release_held(&mut self, account: ScrobbleAccountId) -> Result<u64> {
        let (a, now) = (account.raw(), self.now().0);
        let done = sqlx::query!(
            r#"UPDATE outbox SET state = 'pending', next_at = ?1, updated_at = ?1
               WHERE account_id = ?2 AND state = 'held'"#,
            now,
            a
        )
        .execute(self.conn())
        .await?;
        Ok(done.rows_affected() + self.release_held_jobs(account).await?)
    }
}
