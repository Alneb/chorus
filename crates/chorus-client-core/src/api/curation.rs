//! Curation (scope `curate`; design/API-CURATION.md): the review inbox, the library's history, merges and scans.

use chorus_domain::curation::{ActorKind, EventKind, LibraryEntity, ReviewKind, ReviewState, Verdict};
use chorus_domain::id::{EventUid, ReviewUid};
use chorus_wire::curation::{
    BatchDecided, BatchDecision, Decide, DecideBatch, Decided, EventDto, EventPage, LibraryRef, MergeRequest,
    ReviewDto, ReviewPage, ScanStatus,
};
use reqwest::Method;

use super::{Api, Failure};

impl Api {
    /// `GET /api/reviews`: the review inbox, open items first, oldest first.
    pub async fn reviews(
        &self,
        kind: Option<ReviewKind>,
        state: Option<ReviewState>,
        limit: u32,
        offset: u32,
    ) -> Result<ReviewPage, Failure> {
        let q = query(&[("kind", kind.map(ReviewKind::as_str)), ("state", state.map(ReviewState::as_str))]);
        self.get(&format!("api/reviews?limit={limit}&offset={offset}{q}")).await
    }

    pub async fn review(&self, id: ReviewUid) -> Result<ReviewDto, Failure> {
        self.get(&format!("api/reviews/{id}")).await
    }

    /// Accept (merge) or reject (keep apart for good) one review item.
    pub async fn decide_review(&self, id: ReviewUid, verdict: Verdict) -> Result<Decided, Failure> {
        self.send(Method::POST, &format!("api/reviews/{id}"), Some(&Decide { verdict })).await
    }

    /// Decide many items at once: all of them, or none.
    pub async fn decide_reviews(&self, decisions: Vec<BatchDecision>) -> Result<BatchDecided, Failure> {
        self.send(Method::POST, "api/reviews/batch", Some(&DecideBatch { decisions })).await
    }

    /// `GET /api/history`: the journal, newest first; pass the last page's `next` as `before`.
    pub async fn history(
        &self,
        actor: Option<ActorKind>,
        kind: Option<EventKind>,
        before: Option<EventUid>,
        limit: u32,
    ) -> Result<EventPage, Failure> {
        let before = before.map(|b| b.to_string());
        let q = query(&[
            ("actor", actor.map(ActorKind::as_str)),
            ("kind", kind.map(EventKind::as_str)),
            ("before", before.as_deref()),
        ]);
        self.get(&format!("api/history?limit={limit}{q}")).await
    }

    /// The events that touched one entity (`id` is its uuid).
    pub async fn entity_history(&self, kind: LibraryEntity, id: &str, limit: u32) -> Result<EventPage, Failure> {
        self.get(&format!("api/library/{}/{id}/history?limit={limit}", kind.as_str())).await
    }

    /// Undo a library event; answers the split that records it.
    pub async fn undo_event(&self, id: EventUid) -> Result<EventDto, Failure> {
        self.send::<(), _>(Method::POST, &format!("api/history/{id}/undo"), None).await
    }

    /// Merge `from` into `into` by hand (the same kind; not artists yet).
    pub async fn merge(&self, from: LibraryRef, into: LibraryRef) -> Result<EventDto, Failure> {
        self.send(Method::POST, "api/merges", Some(&MergeRequest { from, into })).await
    }

    /// Start a library scan in the background (409 while one runs).
    pub async fn start_scan(&self) -> Result<ScanStatus, Failure> {
        self.send::<(), _>(Method::POST, "api/admin/scans", None).await
    }

    /// End the running scan at its next file (409 when none runs).
    pub async fn cancel_scan(&self) -> Result<ScanStatus, Failure> {
        self.send::<(), _>(Method::DELETE, "api/admin/scans", None).await
    }

    pub async fn scan_status(&self) -> Result<ScanStatus, Failure> {
        self.get("api/admin/scans").await
    }
}

/// `&name=value` for each value present (values here are enum names and uuids: URL-safe).
fn query(pairs: &[(&str, Option<&str>)]) -> String {
    pairs.iter().filter_map(|(k, v)| v.map(|v| format!("&{k}={v}"))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_become_query_pairs() {
        assert_eq!(query(&[("kind", Some("merge_recordings")), ("state", None)]), "&kind=merge_recordings");
    }
}
