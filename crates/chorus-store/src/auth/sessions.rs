//! Browser sessions, by the hash of their token (table `session`).

use chorus_domain::entity::User;
use chorus_domain::id::Id;

use super::UserRow;
use crate::{Result, Store, WriteTx};

/// How a browser session was established (the `session.method` column).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionMethod {
    Oidc,
    /// The local username/password form (`POST /auth/login`).
    Password,
}

impl SessionMethod {
    /// The stored name. `Password` is stored as `local`, the name the `session.method` CHECK reserves for it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Oidc => "oidc",
            Self::Password => "local",
        }
    }
}

/// A live browser session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub user: UserRow,
    pub expires_ms: i64,
    pub last_used_ms: i64,
}

impl WriteTx {
    /// Store a new session (by token hash).
    pub async fn create_session(
        &mut self,
        hash: &[u8; 32],
        user: Id<User>,
        method: SessionMethod,
        expires_ms: i64,
    ) -> Result<()> {
        let (h, u, now, method) = (hash.as_slice(), user.raw(), self.now().0, method.as_str());
        sqlx::query!(
            "INSERT INTO session (hash, user_id, method, created_at, last_used_at, expires_at) VALUES (?, ?, ?, ?, ?, ?)",
            h,
            u,
            method,
            now,
            now,
            expires_ms
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Slide a session's expiry forward.
    pub async fn touch_session(&mut self, hash: &[u8; 32], expires_ms: i64) -> Result<()> {
        let (h, now) = (hash.as_slice(), self.now().0);
        sqlx::query!("UPDATE session SET last_used_at = ?, expires_at = ? WHERE hash = ?", now, expires_ms, h)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    pub async fn delete_session(&mut self, hash: &[u8; 32]) -> Result<()> {
        let h = hash.as_slice();
        sqlx::query!("DELETE FROM session WHERE hash = ?", h).execute(self.conn()).await?;
        Ok(())
    }

    /// "Log out everywhere": delete every session of `user` and bump its generation, which kills
    /// URLs signed for those sessions. Returns how many sessions there were; `None` if no such user.
    pub async fn logout_user(&mut self, user: Id<User>) -> Result<Option<u64>> {
        let u = user.raw();
        let bumped = sqlx::query!("UPDATE user SET generation = generation + 1 WHERE id = ?", u)
            .execute(self.conn())
            .await?
            .rows_affected();
        if bumped == 0 {
            return Ok(None);
        }
        let n = sqlx::query!("DELETE FROM session WHERE user_id = ?", u).execute(self.conn()).await?.rows_affected();
        Ok(Some(n))
    }

    /// Drop expired sessions; returns how many.
    pub async fn purge_sessions(&mut self) -> Result<u64> {
        let now = self.now().0;
        Ok(sqlx::query!("DELETE FROM session WHERE expires_at <= ?", now).execute(self.conn()).await?.rows_affected())
    }
}

impl Store {
    /// A live session by token hash: unexpired (sliding) and created after `created_after` (the
    /// absolute lifetime), of somebody who needn't sign in at the identity provider again first.
    pub async fn session(&self, hash: &[u8; 32], now_ms: i64, created_after: i64) -> Result<Option<SessionRow>> {
        let h = hash.as_slice();
        let r = sqlx::query!(
            r#"SELECT u.id AS "id!: i64", u.uuid, u.name, u.is_admin, u.curator, u.guest, u.disabled_at IS NOT NULL AS "disabled!: bool", u.generation, s.expires_at, s.last_used_at
               FROM session s JOIN user u ON u.id = s.user_id
               WHERE s.hash = ? AND s.expires_at > ? AND s.created_at > ? AND u.paused_at IS NULL"#,
            h,
            now_ms,
            created_after
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(|r| {
            Ok(SessionRow {
                user: UserRow::from_db(
                    r.id,
                    r.uuid,
                    r.name,
                    (r.is_admin, r.curator, r.guest, r.disabled),
                    r.generation,
                )?,
                expires_ms: r.expires_at,
                last_used_ms: r.last_used_at,
            })
        })
        .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::store;

    #[tokio::test]
    async fn sessions_have_an_absolute_lifetime_and_logout_everywhere() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let u = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), false).await.unwrap();
        tx.create_session(&[1; 32], u, SessionMethod::Oidc, i64::MAX).await.unwrap();
        tx.create_session(&[2; 32], u, SessionMethod::Password, i64::MAX).await.unwrap();
        tx.commit().await.unwrap();
        let created = crate::now().0;
        assert!(store.session(&[1; 32], 0, created - 60_000).await.unwrap().is_some());
        assert!(store.session(&[1; 32], 0, created + 60_000).await.unwrap().is_none(), "too old, however slid");
        assert_eq!(store.user_by_id(u).await.unwrap().unwrap().generation, 1);

        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.logout_user(u).await.unwrap(), Some(2));
        assert_eq!(tx.logout_user(Id::from_raw(99)).await.unwrap(), None);
        tx.commit().await.unwrap();
        assert!(store.session(&[2; 32], 0, i64::MIN).await.unwrap().is_none());
        assert_eq!(store.user_by_id(u).await.unwrap().unwrap().generation, 2, "signed URLs die too");
    }
}
