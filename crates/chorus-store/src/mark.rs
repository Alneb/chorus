//! The per-user journal (docs/design/MANUAL-EDITS.md, "Undo of a user's own marks"): every
//! change a user makes to their own marks (a like, a star, a rating, an exclusion) is one
//! `mark` event, private to them. Undo is *semantic*: the mark's earlier value is set again
//! through the same write path (sync changes, sink jobs for likes), refused when the mark has
//! changed since. Row-level replay (the library journal's way) would skip the sink jobs.
//!
//! A child of `merge`: it writes events the same way.

use chorus_domain::id::UserId;
use chorus_domain::identity::Evidence;
use chorus_domain::like::Feeling;
use chorus_domain::rating::{ExclusionScope, Stars, Target};
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Actor, Decision, corrupt};
use crate::like::LikeKey;
use crate::{Result, StoreError, WriteTx};

/// One change of a user's own mark, as journaled: what it was and what it became.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mark", rename_all = "snake_case")]
pub enum Mark {
    Like {
        recording: chorus_domain::id::RecordingId,
        before: Option<Feeling>,
        after: Option<Feeling>,
    },
    /// An album (release group) or artist star.
    Star {
        target: Target,
        on: bool,
    },
    Rating {
        target: Target,
        before: Option<Stars>,
        after: Option<Stars>,
    },
    Exclusion {
        scope: ExclusionScope,
        target: Target,
        on: bool,
    },
}

impl Mark {
    /// The change that takes this one back.
    #[must_use]
    pub const fn reversed(self) -> Self {
        match self {
            Self::Like { recording, before, after } => Self::Like { recording, before: after, after: before },
            Self::Star { target, on } => Self::Star { target, on: !on },
            Self::Rating { target, before, after } => Self::Rating { target, before: after, after: before },
            Self::Exclusion { scope, target, on } => Self::Exclusion { scope, target, on: !on },
        }
    }
}

/// Whether a write journals itself (a user's change) or not (an undo, which writes its own).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Journal {
    Write,
    Skip,
}

/// One entry of a user's own journal.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkEvent {
    pub id: i64,
    pub uuid: String,
    pub at: UnixMs,
    pub mark: Mark,
    /// The event this one took back.
    pub undoes: Option<String>,
    pub undone_by: Option<String>,
}

impl crate::Store {
    /// `user`'s own journal, newest first, before event `before` (row id).
    pub async fn marks(&self, user: UserId, before: Option<i64>, limit: u32) -> Result<Vec<MarkEvent>> {
        let (actor, limit) = (Actor::User(user).as_text(), i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT e.id AS "id!: i64", e.uuid, e.at, e.payload,
                      (SELECT x.uuid FROM event x WHERE x.id = json_extract(e.payload, '$.undoes')) AS undoes,
                      (SELECT x.uuid FROM event x WHERE x.id = e.undone_by) AS undone_by
               FROM event e WHERE e.kind = 'mark' AND e.actor = ? AND (? IS NULL OR e.id < ?)
               ORDER BY e.id DESC LIMIT ?"#,
            actor,
            before,
            before,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let mark: Mark = serde_json::from_str(&r.payload).map_err(|_| corrupt("event", &r.payload))?;
                Ok(MarkEvent {
                    id: r.id,
                    uuid: r.uuid,
                    at: UnixMs(r.at),
                    mark,
                    undoes: r.undoes,
                    undone_by: r.undone_by,
                })
            })
            .collect()
    }

    /// The mark of `user`'s own event (anyone else's is "not found": the journal is private).
    pub async fn own_mark(&self, user: UserId, event: i64) -> Result<Mark> {
        let actor = Actor::User(user).as_text();
        let payload =
            sqlx::query_scalar!("SELECT payload FROM event WHERE id = ? AND kind = 'mark' AND actor = ?", event, actor)
                .fetch_optional(self.reader())
                .await?
                .ok_or(StoreError::NotFound("event"))?;
        serde_json::from_str(&payload).map_err(|_| corrupt("event", &payload))
    }
}

impl WriteTx {
    /// Journal one change of `user`'s own mark.
    pub(crate) async fn journal_mark(&mut self, user: UserId, mark: Mark, undoes: Option<i64>) -> Result<i64> {
        let why = Decision {
            actor: Actor::User(user),
            evidence: vec![Evidence::User],
            confidence: None,
            scorer: None,
            features: None,
        };
        let mut payload = serde_json::to_value(mark).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        if let Some(u) = undoes {
            payload["undoes"] = json!(u);
        }
        self.write_event(&crate::library::public_id(), "mark", &why.actor, &payload, &why, None).await
    }

    /// Take back `user`'s own mark event: its earlier value is set again (`key`: the like's key,
    /// with the text its sinks need, for a like). Refused when already undone or when the mark
    /// has changed since. Returns the new event (itself undoable: a redo).
    pub async fn undo_mark(&mut self, user: UserId, event: i64, key: Option<&LikeKey>) -> Result<i64> {
        let actor = Actor::User(user).as_text();
        let row = sqlx::query!(
            r#"SELECT payload, undone_by FROM event WHERE id = ? AND kind = 'mark' AND actor = ?"#,
            event,
            actor
        )
        .fetch_optional(self.conn())
        .await?
        .ok_or(StoreError::NotFound("event"))?;
        if row.undone_by.is_some() {
            return Err(StoreError::Refused("this change is already undone".into()));
        }
        let mark: Mark = serde_json::from_str(&row.payload).map_err(|_| corrupt("event", &row.payload))?;
        if !self.mark_holds(user, mark, key).await? {
            return Err(StoreError::Refused("it has changed since: nothing to undo".into()));
        }
        let back = mark.reversed();
        self.apply_mark(user, back, key).await?;
        let new = self.journal_mark(user, back, Some(event)).await?;
        sqlx::query!("UPDATE event SET undone_by = ? WHERE id = ?", new, event).execute(self.conn()).await?;
        Ok(new)
    }

    /// Whether the mark still has the value the event gave it.
    async fn mark_holds(&mut self, user: UserId, mark: Mark, key: Option<&LikeKey>) -> Result<bool> {
        let (uid, (rec, group, artist)) = (user.raw(), mark_target_columns(mark));
        Ok(match mark {
            Mark::Like { after, .. } => {
                let key = key.ok_or_else(|| corrupt("event", &"a like undone without its key"))?;
                self.feeling_of(user, key).await? == after
            }
            Mark::Star { on, .. } => {
                let count = sqlx::query_scalar!(
                    r#"SELECT COUNT(*) AS "n!: i64" FROM star WHERE user_id = ? AND release_group_id IS ? AND artist_id IS ?"#,
                    uid,
                    group,
                    artist
                )
                .fetch_one(self.conn())
                .await?;
                (count > 0) == on
            }
            Mark::Rating { after, .. } => {
                let now = sqlx::query_scalar!(
                    "SELECT stars FROM rating WHERE user_id = ? AND recording_id IS ? AND release_group_id IS ? AND artist_id IS ?",
                    uid,
                    rec,
                    group,
                    artist
                )
                .fetch_optional(self.conn())
                .await?;
                now == after.map(|s| i64::from(s.get()))
            }
            Mark::Exclusion { scope, on, .. } => {
                let scope = scope.as_str();
                let count = sqlx::query_scalar!(
                    r#"SELECT COUNT(*) AS "n!: i64" FROM exclusion
                       WHERE user_id = ? AND scope = ? AND recording_id IS ? AND release_group_id IS ? AND artist_id IS ?"#,
                    uid,
                    scope,
                    rec,
                    group,
                    artist
                )
                .fetch_one(self.conn())
                .await?;
                (count > 0) == on
            }
        })
    }

    /// Set a mark's `after` value through its normal write path, unjournaled.
    async fn apply_mark(&mut self, user: UserId, mark: Mark, key: Option<&LikeKey>) -> Result<()> {
        match mark {
            Mark::Like { after, .. } => {
                let key = key.ok_or_else(|| corrupt("event", &"a like undone without its key"))?;
                self.set_like_as(user, key, after, Journal::Skip, crate::like::Forward::Sinks).await?;
            }
            Mark::Star { target: Target::ReleaseGroup(g), on } => {
                self.star_release_group_as(user, g, on, Journal::Skip).await?;
            }
            Mark::Star { target: Target::Artist(a), on } => {
                self.star_artist_as(user, a, on, Journal::Skip).await?;
            }
            Mark::Star { target: Target::Recording(_), .. } => return Err(corrupt("event", &"a star on a song")),
            Mark::Rating { target, after, .. } => {
                self.set_rating_as(user, target, after, Journal::Skip).await?;
            }
            Mark::Exclusion { scope, target, on } => {
                self.set_exclusion_as(user, scope, target, on, Journal::Skip).await?;
            }
        }
        Ok(())
    }
}

/// `(recording, group, artist)` of a mark's target, one of them set.
fn mark_target_columns(mark: Mark) -> (Option<i64>, Option<i64>, Option<i64>) {
    let target = match mark {
        Mark::Like { recording, .. } => Target::Recording(recording),
        Mark::Star { target, .. } | Mark::Rating { target, .. } | Mark::Exclusion { target, .. } => target,
    };
    match target {
        Target::Recording(r) => (Some(r.raw()), None, None),
        Target::ReleaseGroup(g) => (None, Some(g.raw()), None),
        Target::Artist(a) => (None, None, Some(a.raw())),
    }
}
