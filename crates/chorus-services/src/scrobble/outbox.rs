//! Delivering listens to ListenBrainz and Last.fm (docs/design/SCROBBLES.md §Outbox).
//!
//! [`ScrobbleSink`] is the seam: the HTTP clients in chorus-providers implement it (one per
//! service, holding each user's credentials). This module owns everything else: claiming due
//! deliveries, batching per user up to the service's limit, applying each outcome through the
//! domain's `Delivery::after`, and storing acknowledgements. A sink only answers "what happened to
//! each listen", classified as `Accepted` or a `RetryClass`.
//!
//! The same pass then runs the sink's due [`Job`]s (likes to mirror, listens to delete), one
//! request each, through the same `Delivery` rules.

use std::collections::BTreeMap;
use std::future::Future;

use chorus_domain::id::UserId;
use chorus_domain::listen::ListenText;
use chorus_domain::outbox::{Delivery, Job, Outcome, Sink};
use chorus_domain::retry::RetryClass;
use chorus_domain::time::UnixMs;
use chorus_store::{Claimed, ClaimedJob, OutgoingListen, Store};
use tracing::{info, warn};

use super::ScrobbleError;

/// A service listens are forwarded to.
pub trait ScrobbleSink: Send + Sync {
    /// Which service this is (decides the batch limit and the outbox rows it serves).
    fn sink(&self) -> Sink;

    /// Submit `listens` of one `user` (at most `sink().max_batch()`, oldest first). Returns one
    /// outcome per listen, in order. A failure of the whole request (network down, credentials
    /// refused) is the same `Refused` for every listen.
    fn submit(&self, user: UserId, listens: &[OutgoingListen]) -> impl Future<Output = Vec<Outcome>> + Send;

    /// Tell the service what `user` is playing now. Best effort: never queued or retried.
    fn now_playing(&self, user: UserId, text: &ListenText) -> impl Future<Output = Result<(), RetryClass>> + Send;

    /// Do one job for `user` (mirror a like, delete a listen). The outbox only hands a sink the
    /// kinds it supports (`Sink::supports`).
    fn run_job(&self, user: UserId, job: &Job) -> impl Future<Output = Outcome> + Send;
}

/// How long a claimed delivery stays invisible to other passes: longer than any request takes,
/// short enough that a crash mid-send is retried soon.
pub const LEASE_MS: i64 = 5 * 60 * 1000;
/// Deliveries claimed per pass.
pub const PASS_LIMIT: u32 = 5_000;

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PassReport {
    pub claimed: usize,
    pub sent: usize,
    /// Still pending (transient or rate limited), due again later.
    pub retrying: usize,
    pub failed: usize,
    pub held: usize,
    /// Outcomes ignored because the delivery had already been settled (never un-sent), or a
    /// job's wish changed while it was in flight (it goes again).
    pub stale: usize,
    /// Of `claimed`, how many were jobs rather than listens.
    pub jobs: usize,
    /// A claim hit [`PASS_LIMIT`]: more may be due now, so the caller should pass again at once
    /// rather than wait for its interval.
    pub full: bool,
}

/// One pass: claim everything due for `sink` at `now`, submit it per user in batches, store the
/// outcomes. Run it on a timer and when a listen is queued.
pub async fn deliver_due<S: ScrobbleSink>(store: &Store, sink: &S, now: UnixMs) -> Result<PassReport, ScrobbleError> {
    let which = sink.sink();
    let mut tx = store.write().await?;
    let claimed = tx.claim_due(which, now, PASS_LIMIT, LEASE_MS).await?;
    tx.commit().await?;
    let full = claimed.len() >= PASS_LIMIT as usize;
    let mut report = PassReport { claimed: claimed.len(), full, ..PassReport::default() };
    let mut by_user: BTreeMap<UserId, Vec<Claimed>> = BTreeMap::new();
    for c in claimed {
        by_user.entry(c.listen.user).or_default().push(c);
    }
    for (user, items) in by_user {
        let mut failed: Option<Outcome> = None;
        for batch in items.chunks(which.max_batch()) {
            // The service failed this user's previous request as a whole (down, timing out, rate
            // limited, credentials refused): the rest get the same answer, unsent. A timeout per
            // batch would stall the pass, the next sink and shutdown.
            let outcomes = if let Some(o) = &failed {
                vec![o.clone(); batch.len()]
            } else {
                let listens: Vec<OutgoingListen> = batch.iter().map(|c| c.listen.clone()).collect();
                sink.submit(user, &listens).await
            };
            failed = failed.or_else(|| whole_request_failure(&outcomes));
            settle_batch(store, which, batch, outcomes, &mut report).await?;
        }
    }
    deliver_due_jobs(store, sink, now, &mut report).await?;
    if report.claimed > 0 {
        info!(sink = %which, ?report, "outbox pass");
    }
    Ok(report)
}

/// The jobs part of a pass: claim, run one by one, settle each in its own transaction.
async fn deliver_due_jobs<S: ScrobbleSink>(
    store: &Store,
    sink: &S,
    now: UnixMs,
    report: &mut PassReport,
) -> Result<(), ScrobbleError> {
    let which = sink.sink();
    let mut tx = store.write().await?;
    let claimed: Vec<ClaimedJob> = tx.claim_due_jobs(which, now, PASS_LIMIT, LEASE_MS).await?;
    tx.commit().await?;
    report.claimed += claimed.len();
    report.jobs += claimed.len();
    report.full |= claimed.len() >= PASS_LIMIT as usize;
    for c in claimed {
        let outcome = sink.run_job(c.user, &c.job).await;
        if let Outcome::Refused { reason, .. } = &outcome {
            warn!(sink = %which, job = c.id, kind = %c.job.kind(), %reason, "job refused");
        }
        let next = c.delivery.clone().after(outcome, super::now());
        let mut tx = store.write().await?;
        let stored = tx.settle_job(c.id, c.version, &next).await?;
        tx.commit().await?;
        if !stored {
            report.stale += 1;
            continue;
        }
        count(&next, report);
    }
    Ok(())
}

/// The one refusal every listen of a request got, if the request failed as a whole for a reason
/// that isn't the listens' own (a permanent refusal is about the data; the next batch may be fine).
fn whole_request_failure(outcomes: &[Outcome]) -> Option<Outcome> {
    let first = outcomes.first()?;
    let whole = outcomes.iter().all(|o| o == first);
    match first {
        Outcome::Refused { class, .. } if whole && *class != RetryClass::Permanent => Some(first.clone()),
        _ => None,
    }
}

fn count(d: &Delivery, report: &mut PassReport) {
    match d {
        Delivery::Sent { .. } => report.sent += 1,
        Delivery::Pending { .. } => report.retrying += 1,
        Delivery::Failed { .. } => report.failed += 1,
        Delivery::Held { .. } => report.held += 1,
    }
}

/// Store the outcome of one batch, in one transaction.
async fn settle_batch(
    store: &Store,
    sink: Sink,
    batch: &[Claimed],
    outcomes: Vec<Outcome>,
    report: &mut PassReport,
) -> Result<(), ScrobbleError> {
    if outcomes.len() != batch.len() {
        warn!(%sink, sent = batch.len(), answered = outcomes.len(), "a sink answered for a different number of listens");
    }
    let now = super::now();
    let mut tx = store.write().await?;
    let mut outcomes = outcomes.into_iter();
    for c in batch {
        // A missing answer is a transient failure: the listen is tried again, never lost.
        let outcome = outcomes
            .next()
            .unwrap_or(Outcome::Refused { class: RetryClass::Transient, reason: "no answer from the sink".into() });
        let note = match &outcome {
            Outcome::Refused { reason, .. } => {
                warn!(%sink, listen = c.listen.id.raw(), %reason, "delivery refused");
                None
            }
            Outcome::Accepted => None,
        };
        let next = c.delivery.clone().after(outcome, now);
        if !tx.settle(c.listen.id, sink, &next, note).await? {
            report.stale += 1;
            continue;
        }
        count(&next, report);
    }
    tx.commit().await?;
    Ok(())
}
