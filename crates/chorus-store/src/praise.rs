//! What the music magazines praised (tables `reviewer` and `review`) [G-184].

use std::collections::{HashMap, HashSet};

use chorus_domain::review::Reviewer;
use chorus_domain::time::UnixMs;

use crate::{Result, Store, StoreError, WriteTx};

/// How the last question for a magazine's list went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewerAsked {
    pub at: UnixMs,
    /// Why it gave none.
    pub trouble: Option<String>,
}

/// A review of one album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PraiseRow {
    pub by: Reviewer,
    pub url: String,
    /// As the magazine names them.
    pub artist: String,
    pub album: String,
    /// What the magazine files it under.
    pub genre: Option<String>,
    pub published: UnixMs,
    /// The album that was found, as JSON.
    pub found: Option<String>,
}

type Row = (String, String, String, String, Option<String>, i64, Option<String>);

fn bad(column: &'static str, value: &str) -> StoreError {
    StoreError::Corrupt { table: "review", column, value: value.to_owned() }
}

fn review((by, url, artist, album, genre, published, found): Row) -> Result<PraiseRow> {
    let by = Reviewer::parse(&by).ok_or_else(|| bad("reviewer", &by))?;
    Ok(PraiseRow { by, url, artist, album, genre, published: UnixMs(published), found })
}

impl WriteTx {
    /// How asking a magazine went.
    pub async fn note_reviewer(&mut self, by: Reviewer, asked: &ReviewerAsked) -> Result<()> {
        sqlx::query(
            "INSERT INTO reviewer (name, asked_at, trouble) VALUES (?, ?, ?)
             ON CONFLICT (name) DO UPDATE SET asked_at = excluded.asked_at, trouble = excluded.trouble",
        )
        .bind(by.as_str())
        .bind(asked.at.0)
        .bind(&asked.trouble)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Keep these reviews; one that is there stays as it is.
    pub async fn put_reviews(&mut self, all: &[PraiseRow]) -> Result<()> {
        for r in all {
            sqlx::query(
                "INSERT OR IGNORE INTO review (reviewer, url, artist, album, genre, published_at)
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(r.by.as_str())
            .bind(&r.url)
            .bind(&r.artist)
            .bind(&r.album)
            .bind(&r.genre)
            .bind(r.published.0)
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }

    /// The album a review is about was looked for.
    pub async fn found_review(&mut self, of: &PraiseRow, found: Option<&str>, now: UnixMs) -> Result<()> {
        sqlx::query(
            "UPDATE review SET looked_at = ?, found = ? WHERE reviewer = ? AND url = ? AND artist = ? AND album = ?",
        )
        .bind(now.0)
        .bind(found)
        .bind(of.by.as_str())
        .bind(&of.url)
        .bind(&of.artist)
        .bind(&of.album)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Drop the reviews from before `since`.
    pub async fn drop_reviews_before(&mut self, since: UnixMs) -> Result<()> {
        sqlx::query("DELETE FROM review WHERE published_at < ?").bind(since.0).execute(self.conn()).await?;
        Ok(())
    }
}

impl Store {
    /// How asking each magazine went last.
    pub async fn reviewers_asked(&self) -> Result<HashMap<Reviewer, ReviewerAsked>> {
        let rows: Vec<(String, i64, Option<String>)> =
            sqlx::query_as("SELECT name, asked_at, trouble FROM reviewer").fetch_all(self.reader()).await?;
        // One that a newer chorus asked is nobody here.
        let of = |(name, at, trouble): (String, i64, _)| {
            Some((Reviewer::parse(&name)?, ReviewerAsked { at: UnixMs(at), trouble }))
        };
        Ok(rows.into_iter().filter_map(of).collect())
    }

    /// Reviews whose album was not looked for yet, or was looked for in vain before `again`, the newest first.
    pub async fn reviews_to_find(&self, again: UnixMs, most: u32) -> Result<Vec<PraiseRow>> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT reviewer, url, artist, album, genre, published_at, found FROM review INDEXED BY review_by_day
              WHERE looked_at IS NULL OR (found IS NULL AND looked_at < ?)
              ORDER BY published_at DESC LIMIT ?",
        )
        .bind(again.0)
        .bind(most)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(review).collect()
    }

    /// The articles of a magazine that are kept.
    pub async fn articles_of(&self, by: Reviewer) -> Result<HashSet<String>> {
        let urls: Vec<String> = sqlx::query_scalar("SELECT DISTINCT url FROM review WHERE reviewer = ?")
            .bind(by.as_str())
            .fetch_all(self.reader())
            .await?;
        Ok(urls.into_iter().collect())
    }

    /// Every review since then whose album was found, the newest first.
    pub async fn reviews_found(&self, since: UnixMs) -> Result<Vec<PraiseRow>> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT reviewer, url, artist, album, genre, published_at, found FROM review
              WHERE published_at >= ? AND found IS NOT NULL ORDER BY published_at DESC",
        )
        .bind(since.0)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(review).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::store;

    #[tokio::test]
    async fn a_review_is_looked_for_once_and_again_after_a_while_when_nothing_was_found() {
        let (store, _dir) = store().await;
        let of = |url: &str, day: i64| PraiseRow {
            by: Reviewer::Quietus,
            url: url.into(),
            artist: "Qasu".into(),
            album: "Serpent".into(),
            genre: Some("Metal".into()),
            published: UnixMs(day),
            found: None,
        };
        let mut tx = store.write().await.unwrap();
        tx.put_reviews(&[of("a", 10), of("b", 20)]).await.unwrap();
        tx.note_reviewer(Reviewer::Quietus, &ReviewerAsked { at: UnixMs(5), trouble: Some("away".into()) })
            .await
            .unwrap();
        tx.note_reviewer(Reviewer::Quietus, &ReviewerAsked { at: UnixMs(6), trouble: None }).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(
            store.reviewers_asked().await.unwrap()[&Reviewer::Quietus],
            ReviewerAsked { at: UnixMs(6), trouble: None }
        );
        let due = async |again: i64| -> Vec<String> {
            let all = store.reviews_to_find(UnixMs(again), 10).await.unwrap();
            all.into_iter().map(|r| r.url).collect()
        };
        assert_eq!(due(0).await, ["b", "a"]);

        let mut tx = store.write().await.unwrap();
        tx.found_review(&of("a", 10), Some("{}"), UnixMs(100)).await.unwrap();
        tx.found_review(&of("b", 20), None, UnixMs(100)).await.unwrap();
        // The same list again changes nothing.
        tx.put_reviews(&[of("a", 10), of("b", 20)]).await.unwrap();
        // A column names several albums.
        let second = PraiseRow { album: "Another".into(), ..of("a", 10) };
        tx.put_reviews(std::slice::from_ref(&second)).await.unwrap();
        tx.found_review(&second, None, UnixMs(200)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.articles_of(Reviewer::Quietus).await.unwrap(), ["a", "b"].map(String::from).into());
        assert_eq!(due(100).await, Vec::<String>::new());
        assert_eq!(due(101).await, ["b"]);
        let found = store.reviews_found(UnixMs(10)).await.unwrap();
        assert_eq!(found, [PraiseRow { found: Some("{}".into()), ..of("a", 10) }]);
        let mut tx = store.write().await.unwrap();
        tx.drop_reviews_before(UnixMs(20)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.reviews_found(UnixMs(0)).await.unwrap(), []);
    }
}
