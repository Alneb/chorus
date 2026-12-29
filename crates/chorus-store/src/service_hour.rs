//! How often each outside service answered, by the hour (table `service_hour`).

use chorus_domain::time::UnixMs;

use crate::{Result, Store, WriteTx};

/// One hour of one service.
#[derive(Debug, Clone, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct ServiceHour {
    /// Hours since 1970.
    pub hour: i64,
    pub service: String,
    pub ok: i64,
    pub failed: i64,
    pub last_ok: Option<i64>,
    pub failed_at: Option<i64>,
    pub failure: Option<String>,
}

impl WriteTx {
    /// Add what was counted since the last time, and drop the hours before `keep_from`.
    pub async fn add_service_hours(&mut self, counted: &[ServiceHour], keep_from: i64) -> Result<()> {
        for c in counted {
            sqlx::query(
                "INSERT INTO service_hour (hour, service, ok, failed, last_ok, failed_at, failure)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT (hour, service) DO UPDATE SET
                    ok = ok + excluded.ok, failed = failed + excluded.failed,
                    last_ok = coalesce(excluded.last_ok, last_ok),
                    failed_at = coalesce(excluded.failed_at, failed_at),
                    failure = coalesce(excluded.failure, failure)",
            )
            .bind(c.hour)
            .bind(&c.service)
            .bind(c.ok)
            .bind(c.failed)
            .bind(c.last_ok)
            .bind(c.failed_at)
            .bind(&c.failure)
            .execute(self.conn())
            .await?;
        }
        sqlx::query("DELETE FROM service_hour WHERE hour < ?").bind(keep_from).execute(self.conn()).await?;
        Ok(())
    }
}

impl Store {
    /// Every hour since `from`, the oldest first.
    pub async fn service_hours(&self, from: UnixMs) -> Result<Vec<ServiceHour>> {
        Ok(sqlx::query_as(
            "SELECT hour, service, ok, failed, last_ok, failed_at, failure FROM service_hour
              WHERE hour >= ? ORDER BY hour, service",
        )
        .bind(from.0.div_euclid(3_600_000))
        .fetch_all(self.reader())
        .await?)
    }
}
