//! What went wrong (table `report`): told by the apps and the server by themselves, or written by a person.

use chorus_domain::id::UserId;
use chorus_domain::time::UnixMs;

use crate::{Result, Store, WriteTx};

/// So many are kept: open ones before those dealt with, what a person wrote before the rest, then the newest.
const KEPT: i64 = 500;

/// One to keep.
#[derive(Debug, Clone, Copy)]
pub struct NewReport<'a> {
    /// `None`: the server itself.
    pub user: Option<UserId>,
    /// A person wrote it: never counted as one with another.
    pub by_person: bool,
    pub app: &'a str,
    pub what: &'a str,
    pub detail: &'a str,
    pub server: &'a str,
    /// Automatic ones with the same are one trouble.
    pub same: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ReportRow {
    pub id: i64,
    pub user_name: Option<String>,
    pub kind: String,
    pub app: String,
    pub what: String,
    pub detail: String,
    pub server: String,
    pub times: i64,
    pub first_at: i64,
    pub last_at: i64,
    pub done_at: Option<i64>,
}

impl WriteTx {
    /// Keep it; the same trouble once more is counted.
    pub async fn add_report(&mut self, r: NewReport<'_>) -> Result<()> {
        sqlx::query(
            "INSERT INTO report (user_id, kind, app, what, detail, server, same, first_at, last_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
             ON CONFLICT (same) WHERE kind = 'auto' AND done_at IS NULL DO UPDATE SET
                times = times + 1, user_id = excluded.user_id, app = excluded.app, what = excluded.what,
                detail = excluded.detail, server = excluded.server, last_at = excluded.last_at",
        )
        .bind(r.user.map(UserId::raw))
        .bind(if r.by_person { "person" } else { "auto" })
        .bind(r.app)
        .bind(r.what)
        .bind(r.detail)
        .bind(r.server)
        .bind(r.same)
        .bind(self.now().0)
        .execute(self.conn())
        .await?;
        sqlx::query(
            "DELETE FROM report WHERE id IN (SELECT id FROM report
              ORDER BY done_at IS NULL DESC, kind = 'person' DESC, last_at DESC LIMIT -1 OFFSET ?)",
        )
        .bind(KEPT)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Somebody dealt with it. Whether it was there and open.
    pub async fn finish_report(&mut self, id: i64) -> Result<bool> {
        let done = sqlx::query("UPDATE report SET done_at = ? WHERE id = ? AND done_at IS NULL")
            .bind(self.now().0)
            .bind(id)
            .execute(self.conn())
            .await?;
        Ok(done.rows_affected() > 0)
    }
}

impl Store {
    /// All that are kept, the last one heard of first.
    pub async fn reports(&self) -> Result<Vec<ReportRow>> {
        Ok(sqlx::query_as(
            "SELECT r.id, u.name AS user_name, r.kind, r.app, r.what, r.detail, r.server, r.times, r.first_at,
                    r.last_at, r.done_at
               FROM report r LEFT JOIN user u ON u.id = r.user_id ORDER BY r.last_at DESC",
        )
        .fetch_all(self.reader())
        .await?)
    }

    /// When the server itself last reported something: what came after is still to be told.
    pub async fn server_reported(&self) -> Result<Option<UnixMs>> {
        let at: Option<i64> = sqlx::query_scalar("SELECT max(last_at) FROM report WHERE user_id IS NULL")
            .fetch_one(self.reader())
            .await?;
        Ok(at.map(UnixMs))
    }
}
