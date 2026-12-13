//! Ratings and exclusions (tables `rating`, `exclusion`; REFACTOR-base-schema.md §9).
//!
//! One row per user and [`Target`] (a unique index each). Setting the same value again changes
//! nothing and logs nothing; every real change is a private `Change::Rating` / `Change::Exclusion`.
//! A merge moves the rows with their recording or group (merge.rs lists both tables).

use chorus_domain::change::{Change, Op};
use chorus_domain::id::{Id, ReleaseId, TrackId, UserId};
use chorus_domain::rating::{ExclusionScope, Stars, Target};
use chorus_domain::time::UnixMs;

use crate::merge::{Journal, Mark};
use crate::{Result, Store, StoreError, WriteTx};

/// The target as the tables' three columns (exactly one is set, the tables' CHECK).
const fn columns(t: Target) -> (Option<i64>, Option<i64>, Option<i64>) {
    match t {
        Target::Recording(r) => (Some(r.raw()), None, None),
        Target::ReleaseGroup(g) => (None, Some(g.raw()), None),
        Target::Artist(a) => (None, None, Some(a.raw())),
    }
}

fn target_of(table: &'static str, r: Option<i64>, g: Option<i64>, a: Option<i64>) -> Result<Target> {
    match (r, g, a) {
        (Some(r), None, None) => Ok(Target::Recording(Id::from_raw(r))),
        (None, Some(g), None) => Ok(Target::ReleaseGroup(Id::from_raw(g))),
        (None, None, Some(a)) => Ok(Target::Artist(Id::from_raw(a))),
        _ => Err(StoreError::Corrupt { table, column: "target", value: format!("{r:?}/{g:?}/{a:?}") }),
    }
}

impl WriteTx {
    /// Rate a target (`Some`) or remove its rating (`None`). Returns whether anything changed.
    /// The change goes into the user's own journal (`mark.rs`).
    pub async fn set_rating(&mut self, user: UserId, target: Target, stars: Option<Stars>) -> Result<bool> {
        self.set_rating_as(user, target, stars, Journal::Write).await
    }

    pub(crate) async fn set_rating_as(
        &mut self,
        user: UserId,
        target: Target,
        stars: Option<Stars>,
        journal: Journal,
    ) -> Result<bool> {
        let (u, (rec, group, artist), now) = (user.raw(), columns(target), self.now().0);
        let before = sqlx::query_scalar!(
            "SELECT stars FROM rating WHERE user_id = ? AND recording_id IS ? AND release_group_id IS ? AND artist_id IS ?",
            u,
            rec,
            group,
            artist
        )
        .fetch_optional(self.conn())
        .await?;
        let wanted = stars.map(|s| i64::from(s.get()));
        if before == wanted {
            return Ok(false);
        }
        match wanted {
            None => {
                sqlx::query!(
                    "DELETE FROM rating WHERE user_id = ? AND recording_id IS ? AND release_group_id IS ? AND artist_id IS ?",
                    u,
                    rec,
                    group,
                    artist
                )
                .execute(self.conn())
                .await?;
            }
            Some(stars) if before.is_some() => {
                sqlx::query!(
                    "UPDATE rating SET stars = ?, rated_at = ?
                     WHERE user_id = ? AND recording_id IS ? AND release_group_id IS ? AND artist_id IS ?",
                    stars,
                    now,
                    u,
                    rec,
                    group,
                    artist
                )
                .execute(self.conn())
                .await?;
            }
            Some(stars) => {
                sqlx::query!(
                    "INSERT INTO rating (user_id, stars, recording_id, release_group_id, artist_id, rated_at) VALUES (?, ?, ?, ?, ?, ?)",
                    u,
                    stars,
                    rec,
                    group,
                    artist,
                    now
                )
                .execute(self.conn())
                .await?;
            }
        }
        self.record(Change::Rating { user, target, op: Op::set(wanted.is_some()) });
        if journal == Journal::Write {
            let before = before.and_then(|b| u8::try_from(b).ok()).and_then(Stars::new);
            self.journal_mark(user, Mark::Rating { target, before, after: stars }, None).await?;
        }
        Ok(true)
    }

    /// Exclude a target from `scope` (`true`) or include it again. Returns whether anything changed.
    /// The change goes into the user's own journal (`mark.rs`).
    pub async fn set_exclusion(
        &mut self,
        user: UserId,
        scope: ExclusionScope,
        target: Target,
        on: bool,
    ) -> Result<bool> {
        self.set_exclusion_as(user, scope, target, on, Journal::Write).await
    }

    pub(crate) async fn set_exclusion_as(
        &mut self,
        user: UserId,
        scope: ExclusionScope,
        target: Target,
        on: bool,
        journal: Journal,
    ) -> Result<bool> {
        let kind = scope;
        let (u, scope, (rec, group, artist), now) = (user.raw(), scope.as_str(), columns(target), self.now().0);
        let done = if on {
            sqlx::query!(
                "INSERT OR IGNORE INTO exclusion (user_id, scope, recording_id, release_group_id, artist_id, created_at)
                 VALUES (?, ?, ?, ?, ?, ?)",
                u,
                scope,
                rec,
                group,
                artist,
                now
            )
            .execute(self.conn())
            .await?
        } else {
            sqlx::query!(
                "DELETE FROM exclusion
                 WHERE user_id = ? AND scope = ? AND recording_id IS ? AND release_group_id IS ? AND artist_id IS ?",
                u,
                scope,
                rec,
                group,
                artist
            )
            .execute(self.conn())
            .await?
        };
        let changed = done.rows_affected() > 0;
        if changed {
            self.record(Change::Exclusion { user, target, op: Op::set(on) });
            if journal == Journal::Write {
                self.journal_mark(user, Mark::Exclusion { scope: kind, target, on }, None).await?;
            }
        }
        Ok(changed)
    }
}

impl Store {
    /// What rating a library track rates: its recording (a song's marks are on the recording).
    pub async fn track_target(&self, track: TrackId) -> Result<Option<Target>> {
        let t = track.raw();
        let r = sqlx::query_scalar!(r#"SELECT recording_id AS "r!: i64" FROM track WHERE id = ?"#, t)
            .fetch_optional(self.reader())
            .await?;
        Ok(r.map(|r| Target::Recording(Id::from_raw(r))))
    }

    /// What rating a release rates: its group (an album is a group, not one edition).
    pub async fn release_target(&self, release: ReleaseId) -> Result<Option<Target>> {
        let r = release.raw();
        let g = sqlx::query_scalar!(r#"SELECT release_group_id AS "g!: i64" FROM release WHERE id = ?"#, r)
            .fetch_optional(self.reader())
            .await?;
        Ok(g.map(|g| Target::ReleaseGroup(Id::from_raw(g))))
    }

    /// Every rating of a user.
    pub async fn ratings(&self, user: UserId) -> Result<Vec<(Target, Stars, UnixMs)>> {
        let u = user.raw();
        let rows = sqlx::query!(
            "SELECT stars, recording_id, release_group_id, artist_id, rated_at FROM rating WHERE user_id = ?
             ORDER BY rated_at, rowid",
            u
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|row| {
                let stars = u8::try_from(row.stars).ok().and_then(Stars::new).ok_or_else(|| StoreError::Corrupt {
                    table: "rating",
                    column: "stars",
                    value: row.stars.to_string(),
                })?;
                Ok((
                    target_of("rating", row.recording_id, row.release_group_id, row.artist_id)?,
                    stars,
                    UnixMs(row.rated_at),
                ))
            })
            .collect()
    }

    /// Everything a user keeps out of `scope`.
    pub async fn exclusions(&self, user: UserId, scope: ExclusionScope) -> Result<Vec<Target>> {
        let (u, s) = (user.raw(), scope.as_str());
        let rows = sqlx::query!(
            "SELECT recording_id, release_group_id, artist_id FROM exclusion WHERE user_id = ? AND scope = ? ORDER BY rowid",
            u,
            s
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|row| target_of("exclusion", row.recording_id, row.release_group_id, row.artist_id))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::identify::tests::{identify, kate};
    use crate::testutil::{add_file, file, store};

    async fn owner(store: &Store) -> UserId {
        let mut tx = store.write().await.unwrap();
        let u = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        u
    }

    #[tokio::test]
    async fn a_rating_is_set_changed_and_cleared_once_each() {
        let (store, _d) = store().await;
        add_file(&store, &file("Sync/a.opus", "Archangel", 1, Codec::Opus)).await;
        let user = owner(&store).await;
        let rec: i64 = sqlx::query_scalar("SELECT id FROM recording").fetch_one(store.reader()).await.unwrap();
        let t = Target::Recording(Id::from_raw(rec));
        let (three, five) = (Stars::new(3), Stars::new(5));
        let mut tx = store.write().await.unwrap();
        assert!(tx.set_rating(user, t, three).await.unwrap());
        assert!(!tx.set_rating(user, t, three).await.unwrap(), "the same rating again changes nothing");
        assert!(tx.set_rating(user, t, five).await.unwrap());
        assert_eq!(tx.pending_changes(), 1, "two upserts of one rating log once per transaction");
        tx.commit().await.unwrap();
        let rated: Vec<_> = store.ratings(user).await.unwrap().into_iter().map(|(t, s, _)| (t, s)).collect();
        assert_eq!(rated, vec![(t, five.unwrap())]);
        let mut tx = store.write().await.unwrap();
        assert!(tx.set_rating(user, t, None).await.unwrap());
        assert!(!tx.set_rating(user, t, None).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(store.ratings(user).await.unwrap(), vec![]);
    }

    /// Two editions' groups merge: the remaster's rating and exclusion move to the survivor; when
    /// both groups were rated, the survivor's own rating stays (the merge keeps the twin in its log).
    #[tokio::test]
    async fn ratings_and_exclusions_follow_a_merge() {
        let (store, _d) = store().await;
        add_file(&store, &kate("Sync/KB/HoL/03.opus", "Hounds of Love", "Cloudbusting", 309_000)).await;
        add_file(
            &store,
            &kate("Sync/KB/HoL18/03.opus", "Hounds of Love (2018 Remaster)", "Cloudbusting - 2018 Remaster", 310_000),
        )
        .await;
        let user = owner(&store).await;
        let groups: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM release_group ORDER BY id").fetch_all(store.reader()).await.unwrap();
        let recs: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM recording ORDER BY id").fetch_all(store.reader()).await.unwrap();
        let (old, new) = (Target::ReleaseGroup(Id::from_raw(groups[0])), Target::ReleaseGroup(Id::from_raw(groups[1])));
        let mut tx = store.write().await.unwrap();
        tx.set_rating(user, old, Stars::new(4)).await.unwrap();
        tx.set_rating(user, new, Stars::new(2)).await.unwrap();
        tx.set_rating(user, Target::Recording(Id::from_raw(recs[1])), Stars::new(5)).await.unwrap();
        tx.set_exclusion(user, ExclusionScope::ShuffleRadio, new, true).await.unwrap();
        tx.commit().await.unwrap();
        let r = identify(&store).await;
        assert_eq!((r.recordings_merged, r.groups_merged), (1, 1));
        let mut ratings: Vec<_> = store.ratings(user).await.unwrap().into_iter().map(|(t, s, _)| (t, s)).collect();
        ratings.sort_by_key(|(_, s)| *s);
        assert_eq!(
            ratings,
            vec![(old, Stars::new(4).unwrap()), (Target::Recording(Id::from_raw(recs[0])), Stars::new(5).unwrap())],
            "the older group survives with its own rating; the song's rating moved"
        );
        assert_eq!(store.exclusions(user, ExclusionScope::ShuffleRadio).await.unwrap(), vec![old]);
    }
}
