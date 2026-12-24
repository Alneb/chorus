//! Deciding a review item (the curation API of ROADMAP A6 calls this).
//!
//! Accepting merges the pair as the owner's own decision (an event with `Actor::User`, undoable
//! like any other); rejecting keeps the pair apart (identify skips rejected subjects), until its event
//! is undone, which opens the question again.
//! Either way the decision becomes a `match_label`, training data for the learned scorer.
//!
//! Subjects are uuids, so an item survives merges made after it was opened: each uuid is
//! followed through `redirect` to the entity that holds it today.
//!
//! Some items confirm a merge already made (`event_id` set when opened: a tagless file's
//! guessed album joined to its folder's, the owner's "inherit + review"). Accepting keeps it;
//! rejecting undoes it as the user, and the pair is never merged again.

use chorus_domain::curation::{LibraryEntity, ReviewKind};
use chorus_domain::entity::Review;
use chorus_domain::id::Id;
use chorus_domain::identity::Evidence;
use chorus_metadata::model::{EntityKind, LinkMethod};
use serde_json::Value;

use crate::merge::{Actor, Decision, MergeKind, SourceLink, link_candidates};
use crate::{Result, StoreError, WriteTx};

/// What the owner decided (the wire enum lives in chorus-domain).
pub use chorus_domain::curation::Verdict;

/// What deciding did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The pair was merged by the event.
    Merged { event: i64 },
    /// Accepted, but the two were already one (merged since the item was opened).
    AlreadyOne,
    /// The release was linked to the source's record the item proposed.
    Linked { event: Option<i64> },
    /// The file is the song proposed: whoever decided this writes its tags.
    Written,
    /// Rejected: not proposed again unless the event is undone.
    KeptApart { event: i64 },
    /// The item asked to confirm a merge already made; accepting keeps it.
    Confirmed { event: i64 },
    /// The item asked to confirm a merge already made; rejecting undid it (`split` is the undo
    /// event), and the pair is never merged again.
    Undone { event: i64, split: i64 },
    /// One side no longer exists (its files are gone): the item expired.
    Expired,
}

/// What deciding a review kind merges; `None` for kinds whose decision isn't a merge (yet).
pub(crate) const fn merge_kind(kind: ReviewKind) -> Option<MergeKind> {
    match kind.merges() {
        Some(LibraryEntity::Recording) => Some(MergeKind::Recording),
        Some(LibraryEntity::ReleaseGroup) => Some(MergeKind::ReleaseGroup),
        Some(LibraryEntity::Release) => Some(MergeKind::Release),
        Some(LibraryEntity::Artist) => Some(MergeKind::Artist),
        Some(LibraryEntity::Genre) => Some(MergeKind::Genre),
        None => None,
    }
}

/// The two uuids a merge review is about.
fn pair_of(subjects: &str) -> Result<[String; 2]> {
    serde_json::from_str(subjects).map_err(|_| StoreError::Corrupt {
        table: "review_item",
        column: "subjects",
        value: subjects.to_owned(),
    })
}

/// The one uuid a question about one thing is about.
fn one_of(subjects: &str) -> Result<String> {
    match serde_json::from_str::<[String; 1]>(subjects) {
        Ok([uuid]) => Ok(uuid),
        Err(_) => Err(StoreError::Corrupt { table: "review_item", column: "subjects", value: subjects.to_owned() }),
    }
}

/// Why a reviewed pair is settled: what the item showed, and that `user` said so.
fn decided_by(user: Id<chorus_domain::entity::User>, evidence: &str, features: &str) -> Decision {
    let mut evidence: Vec<Evidence> = serde_json::from_str(evidence).unwrap_or_default();
    evidence.push(Evidence::User);
    Decision {
        actor: Actor::User(user),
        evidence,
        confidence: Some(1.0),
        scorer: None,
        features: serde_json::from_str::<Value>(features).ok(),
    }
}

/// Can items of this kind be accepted or rejected today?
pub const fn decidable(kind: ReviewKind) -> bool {
    matches!(kind, ReviewKind::MatchMb | ReviewKind::IdentifyFile) || merge_kind(kind).is_some()
}

impl Outcome {
    /// The wire form (chorus-domain), without the store's event ids.
    pub const fn wire(self) -> chorus_domain::curation::ReviewOutcome {
        use chorus_domain::curation::ReviewOutcome as W;
        match self {
            Self::Merged { .. } => W::Merged,
            Self::AlreadyOne => W::AlreadyOne,
            Self::Linked { .. } => W::Linked,
            Self::Written => W::Written,
            Self::KeptApart { .. } => W::KeptApart,
            Self::Confirmed { .. } => W::Confirmed,
            Self::Undone { .. } => W::Undone,
            Self::Expired => W::Expired,
        }
    }

    /// The event the decision made or kept (a merge, or the split that undid one).
    pub const fn event(self) -> Option<i64> {
        match self {
            Self::Merged { event }
            | Self::Confirmed { event }
            | Self::KeptApart { event }
            | Self::Undone { split: event, .. } => Some(event),
            Self::Linked { event } => event,
            Self::Written | Self::AlreadyOne | Self::Expired => None,
        }
    }
}

/// A review item as it is stored.
struct OpenReview {
    kind: String,
    subjects: String,
    evidence: String,
    features: Option<String>,
    state: String,
    event_id: Option<i64>,
    undone_by: Option<i64>,
}

impl WriteTx {
    /// Decide an open review item as `user`.
    pub async fn decide_review(
        &mut self,
        item: Id<Review>,
        verdict: Verdict,
        user: Id<chorus_domain::entity::User>,
    ) -> Result<Outcome> {
        let item_id = item.raw();
        let row = self.waiting_review(item_id).await?;
        let review_kind = ReviewKind::parse(&row.kind).ok_or_else(|| StoreError::Corrupt {
            table: "review_item",
            column: "kind",
            value: row.kind.clone(),
        })?;
        if review_kind == ReviewKind::MatchMb {
            return self.decide_match(item_id, &row.subjects, row.features.as_deref(), verdict, user).await;
        }
        if review_kind == ReviewKind::IdentifyFile {
            return self.decide_song(item_id, &row, verdict, user).await;
        }
        let kind = merge_kind(review_kind)
            .ok_or_else(|| StoreError::Refused(format!("review kind {} can't be decided yet", row.kind)))?;
        let [a, b] = pair_of(&row.subjects)?;
        let (a, b) = (self.current_id(kind, &a).await?, self.current_id(kind, &b).await?);
        let features = row.features.clone().unwrap_or_else(|| row.evidence.clone());
        let why = decided_by(user, &row.evidence, &features);
        let label = [&row.kind, &row.subjects, &features].map(String::as_str);

        // An item opened together with its merge ("inherit + review"): the merge stands until
        // the owner rejects it, which undoes it. Undone some other way meanwhile: nothing to confirm.
        let applied = row.event_id.filter(|_| row.undone_by.is_none());
        let (state, outcome) = match (verdict, applied, a, b) {
            (Verdict::Accept, Some(event), ..) => ("accepted", Outcome::Confirmed { event }),
            (Verdict::Reject, Some(event), ..) => {
                let split = self.undo_event(event, &Actor::User(user)).await?;
                ("rejected", Outcome::Undone { event, split })
            }
            (_, None, None, _) | (_, None, _, None) => ("expired", Outcome::Expired),
            (Verdict::Reject, None, Some(a), Some(b)) => {
                let before = self.before_refusing().await?;
                self.label_review(label, false).await?;
                let event = self.journal_refusal(item_id, (kind.as_str(), a, Some(b)), before, &why).await?;
                ("rejected", Outcome::KeptApart { event })
            }
            (Verdict::Accept, None, Some(a), Some(b)) if a == b => ("accepted", Outcome::AlreadyOne),
            (Verdict::Accept, None, Some(a), Some(b)) => {
                // The older entity survives, as in identify.
                let event = self.merge(kind, a.max(b), a.min(b), &why).await?;
                ("accepted", Outcome::Merged { event })
            }
        };

        // The item keeps the merge it was about, undone or not.
        let event = if let Outcome::Undone { event, .. } = outcome { Some(event) } else { outcome.event() };
        self.close_review(item_id, state, event).await?;
        // A "no" labelled the pair above, or by undoing its merge.
        if verdict == Verdict::Accept && outcome != Outcome::Expired {
            self.label_review(label, true).await?;
        }
        Ok(outcome)
    }

    /// The item, while it waits for an answer.
    async fn waiting_review(&mut self, item_id: i64) -> Result<OpenReview> {
        let row = sqlx::query_as!(
            OpenReview,
            r#"SELECT kind AS "kind!: String", subjects AS "subjects!: String", evidence AS "evidence!: String",
                      features, state AS "state!: String", event_id,
                      (SELECT undone_by FROM event e WHERE e.id = review_item.event_id) AS undone_by
               FROM review_item WHERE id = ?"#,
            item_id
        )
        .fetch_optional(self.conn())
        .await?
        .ok_or(StoreError::NotFound("review"))?;
        if row.state != "open" {
            return Err(StoreError::Refused(format!("this review item is already {}", row.state)));
        }
        Ok(row)
    }

    /// Training data: the question's kind, subjects and features, and the person's answer.
    async fn label_review(&mut self, [kind, subjects, features]: [&str; 3], same: bool) -> Result<()> {
        let (label, now) = (i64::from(same), self.now().0);
        sqlx::query!(
            "INSERT INTO match_label (kind, subjects, features, label, source, created_at)
             VALUES (?, ?, ?, ?, 'review', ?)",
            kind,
            subjects,
            features,
            label,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// "Is this album that release of MusicBrainz?": accepting links it to the first candidate (a
    /// person chooses another by linking it: `link_source`), rejecting refuses them all. Both write
    /// their training labels where they link and refuse.
    async fn decide_match(
        &mut self,
        item: i64,
        subjects: &str,
        features: Option<&str>,
        verdict: Verdict,
        user: Id<chorus_domain::entity::User>,
    ) -> Result<Outcome> {
        let release = self.current_id(MergeKind::Release, &one_of(subjects)?).await?;
        let features = features.unwrap_or_default();
        let first = link_candidates(features)?.into_iter().next();
        let actor = Actor::User(user);
        let (state, outcome) = match (verdict, release, first) {
            (_, None, _) | (Verdict::Accept, _, None) => ("expired", Outcome::Expired),
            (Verdict::Reject, Some(id), _) => {
                let before = self.before_refusing().await?;
                self.refuse_candidates(EntityKind::Release, id, &actor).await?;
                let event =
                    self.journal_refusal(item, ("release", id, None), before, &Decision::by_hand(&actor)).await?;
                ("rejected", Outcome::KeptApart { event })
            }
            (Verdict::Accept, Some(id), Some(c)) => {
                let entity = EntityKind::Release;
                let link = SourceLink { entity, id, record: c.record, method: LinkMethod::User, confidence: 1.0 };
                let done = self.link_source((entity, id), &[link], &Decision::by_hand(&actor)).await?;
                ("accepted", Outcome::Linked { event: done.event })
            }
        };
        self.close_review(item, state, outcome.event()).await?;
        Ok(outcome)
    }

    /// "Is this file that song?": a yes leaves the writing to who asked, for a file can't be written in here; a no
    /// is remembered, and the file isn't asked about again.
    async fn decide_song(
        &mut self,
        item: i64,
        row: &OpenReview,
        verdict: Verdict,
        user: Id<chorus_domain::entity::User>,
    ) -> Result<Outcome> {
        let recording = self.current_id(MergeKind::Recording, &one_of(&row.subjects)?).await?;
        let features = row.features.as_deref().unwrap_or("{}");
        let label = [row.kind.as_str(), &row.subjects, features];
        let (state, outcome) = match (verdict, recording) {
            (_, None) => ("expired", Outcome::Expired),
            (Verdict::Accept, Some(_)) => {
                self.label_review(label, true).await?;
                ("accepted", Outcome::Written)
            }
            (Verdict::Reject, Some(id)) => {
                let before = self.before_refusing().await?;
                self.label_review(label, false).await?;
                let why = decided_by(user, &row.evidence, features);
                let event = self.journal_refusal(item, ("recording", id, None), before, &why).await?;
                ("rejected", Outcome::KeptApart { event })
            }
        };
        self.close_review(item, state, outcome.event()).await?;
        Ok(outcome)
    }

    async fn close_review(&mut self, item: i64, state: &str, event: Option<i64>) -> Result<()> {
        let now = self.now().0;
        sqlx::query!(
            "UPDATE review_item SET state = ?, decided_at = ?, event_id = ? WHERE id = ?",
            state,
            now,
            event,
            item
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The id that holds `uuid` today: its own row, else where its redirects lead.
    async fn current_id(&mut self, kind: MergeKind, uuid: &str) -> Result<Option<i64>> {
        let ent = kind.as_str();
        let own = match kind {
            MergeKind::Recording => {
                sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM recording WHERE uuid = ?"#, uuid)
                    .fetch_optional(self.conn())
                    .await?
            }
            MergeKind::ReleaseGroup => {
                sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM release_group WHERE uuid = ?"#, uuid)
                    .fetch_optional(self.conn())
                    .await?
            }
            MergeKind::Release => {
                sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM release WHERE uuid = ?"#, uuid)
                    .fetch_optional(self.conn())
                    .await?
            }
            MergeKind::Artist => {
                sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM artist WHERE uuid = ?"#, uuid)
                    .fetch_optional(self.conn())
                    .await?
            }
            // No review asks about these.
            MergeKind::Track | MergeKind::Genre => None,
        };
        if own.is_some() {
            return Ok(own);
        }
        // Redirects are chained one hop at merge time, so one lookup reaches the survivor.
        Ok(sqlx::query_scalar!(
            r#"SELECT new_id AS "id!: i64" FROM redirect WHERE entity = ? AND old_uuid = ?"#,
            ent,
            uuid
        )
        .fetch_optional(self.conn())
        .await?)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::identify::tests::{count, identify, kate};
    use crate::testutil::{add_file, store};

    async fn user(store: &crate::Store) -> Id<chorus_domain::entity::User> {
        if let Some(u) = store.user_by_name("owner").await.unwrap() {
            return u.id;
        }
        crate::testutil::owner(store).await
    }

    async fn open_item(store: &crate::Store) -> Id<Review> {
        Id::from_raw(
            sqlx::query_scalar("SELECT id FROM review_item WHERE state = 'open'")
                .fetch_one(store.reader())
                .await
                .unwrap(),
        )
    }

    async fn decide(store: &crate::Store, item: Id<Review>, v: Verdict) -> Result<Outcome> {
        let u = user(store).await;
        let mut tx = store.write().await.unwrap();
        let out = tx.decide_review(item, v, u).await;
        tx.commit().await.unwrap();
        out
    }

    pub(crate) async fn doubtful_pair(store: &crate::Store) -> Id<Review> {
        add_file(store, &kate("Sync/KB/A/03.opus", "Hounds of Love", "Cloudbusting", 309_000)).await;
        add_file(store, &kate("Sync/KB/B/03.opus", "The Whole Story", "Cloudbusting", 313_500)).await;
        assert_eq!(identify(store).await.reviews_opened, 1);
        open_item(store).await
    }

    #[tokio::test]
    async fn accepting_merges_as_the_owner_and_can_be_undone() {
        let (store, _dir) = store().await;
        let item = doubtful_pair(&store).await;
        let Outcome::Merged { event } = decide(&store, item, Verdict::Accept).await.unwrap() else {
            panic!("expected a merge")
        };
        assert_eq!(count(&store, "SELECT COUNT(*) FROM recording").await, 1);
        let actor: String = sqlx::query_scalar("SELECT actor FROM event WHERE id = ?")
            .bind(event)
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert!(actor.starts_with("user:"), "{actor}");
        assert_eq!(count(&store, "SELECT COUNT(*) FROM match_label WHERE label = 1 AND source = 'review'").await, 1);
        let again = decide(&store, item, Verdict::Accept).await;
        assert!(matches!(again, Err(StoreError::Refused(_))), "decided once");

        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::User(u)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(count(&store, "SELECT COUNT(*) FROM recording").await, 2);
    }

    #[tokio::test]
    async fn rejecting_keeps_the_pair_apart_for_good() {
        let (store, _dir) = store().await;
        let item = doubtful_pair(&store).await;
        let done = decide(&store, item, Verdict::Reject).await.unwrap();
        assert!(matches!(done, Outcome::KeptApart { .. }), "{done:?}");
        let r = identify(&store).await;
        assert_eq!((r.recordings_merged, r.reviews_opened), (0, 0), "{r:?}");
        assert_eq!(count(&store, "SELECT COUNT(*) FROM match_label WHERE label = 0").await, 1);
    }

    /// A "no" is in the journal, and taking it back asks again [G-441].
    #[tokio::test]
    async fn a_rejection_can_be_undone() {
        let (store, _dir) = store().await;
        let item = doubtful_pair(&store).await;
        let event = decide(&store, item, Verdict::Reject).await.unwrap().event().expect("an event");
        let shown = store.event(Id::from_raw(event)).await.unwrap().unwrap();
        assert!(shown.undoable && shown.from.is_some() && shown.into.is_some(), "{shown:?}");

        let u = user(&store).await;
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::User(u)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(open_item(&store).await, item, "the same question, open again");
        assert_eq!(count(&store, "SELECT COUNT(*) FROM match_label").await, 0, "the answer is forgotten");
        assert_eq!(count(&store, "SELECT COUNT(*) FROM recording").await, 2);
        let r = identify(&store).await;
        assert_eq!((r.reviews_opened, r.reviews_settled), (0, 0), "it stays the one question: {r:?}");
        assert!(matches!(decide(&store, item, Verdict::Accept).await.unwrap(), Outcome::Merged { .. }));
    }
}
