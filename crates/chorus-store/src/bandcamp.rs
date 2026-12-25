//! People's accounts at Bandcamp and what they bought there [G-219]. The sign-in is sealed: chorus-auth opens it.

use chorus_domain::id::{Id, UserId};
use chorus_domain::secret::Sealed;
use chorus_domain::time::UnixMs;

use crate::{Result, Store, WriteTx};

/// Somebody's account at Bandcamp.
#[derive(Debug)]
pub struct BandcampAccount {
    pub user: UserId,
    pub fan: String,
    pub sealed: Sealed,
    /// What is bought from now on comes by itself.
    pub automatic: bool,
    pub looked_at: Option<UnixMs>,
    pub due_at: Option<UnixMs>,
    pub failure: Option<String>,
}

chorus_domain::wire_enum! {
    /// How far a purchase is (`bandcamp_sale.state`).
    pub enum SaleState {
        There = "there",
        Waiting = "waiting",
        Done = "done",
        Failed = "failed",
    }
}

/// A purchase, as Bandcamp lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub sale: String,
    pub artist: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sale {
    pub listed: Listed,
    pub state: SaleState,
    pub attempts: u32,
    pub reason: Option<String>,
    /// When one that waits is fetched.
    pub next_at: Option<UnixMs>,
    pub found_at: UnixMs,
}

type AccountRow = (i64, String, Vec<u8>, bool, Option<i64>, Option<i64>, Option<String>);
type SaleRow = (String, String, String, String, i64, Option<String>, Option<i64>, i64);

const ACCOUNT: &str = "SELECT user_id, fan, sealed, automatic, looked_at, due_at, failure FROM bandcamp_account";
const SALE: &str = "SELECT sale, artist, title, state, attempts, reason, next_at, found_at FROM bandcamp_sale";

fn account((user, fan, sealed, automatic, looked_at, due_at, failure): AccountRow) -> BandcampAccount {
    BandcampAccount {
        user: Id::from_raw(user),
        fan,
        sealed: Sealed::from_bytes(sealed),
        automatic,
        looked_at: looked_at.map(UnixMs),
        due_at: due_at.map(UnixMs),
        failure,
    }
}

fn sale((sale, artist, title, state, attempts, reason, next_at, found_at): SaleRow) -> Result<Sale> {
    Ok(Sale {
        listed: Listed { sale, artist, title },
        state: crate::catalog::wire("bandcamp_sale", "state", state, SaleState::parse)?,
        attempts: u32::try_from(attempts).unwrap_or(u32::MAX),
        reason,
        next_at: next_at.map(UnixMs),
        found_at: UnixMs(found_at),
    })
}

impl Store {
    pub async fn bandcamp_account(&self, user: UserId) -> Result<Option<BandcampAccount>> {
        let row: Option<AccountRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{ACCOUNT} WHERE user_id = ?")))
            .bind(user.raw())
            .fetch_optional(self.reader())
            .await?;
        Ok(row.map(account))
    }

    /// Accounts whose list is to be read at `now`, or that have a purchase to fetch. One that failed is left alone until
    /// its time, whatever waits.
    pub async fn bandcamp_due(&self, now: UnixMs) -> Result<Vec<BandcampAccount>> {
        let rows: Vec<AccountRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{ACCOUNT} a WHERE a.due_at IS NOT NULL AND (a.due_at <= ?1 OR a.failure IS NULL AND EXISTS (
                SELECT 1 FROM bandcamp_sale s WHERE s.user_id = a.user_id AND s.state = 'waiting' AND s.next_at <= ?1))
             ORDER BY a.user_id"
        )))
        .bind(now.0)
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(account).collect())
    }

    /// Somebody's purchases, the last found first.
    pub async fn bandcamp_sales(&self, user: UserId) -> Result<Vec<Sale>> {
        let sql = format!("{SALE} WHERE user_id = ? ORDER BY found_at DESC, artist, title, sale");
        let rows: Vec<SaleRow> =
            sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(user.raw()).fetch_all(self.reader()).await?;
        rows.into_iter().map(sale).collect()
    }

    /// The purchases of `user` to fetch at `now`.
    pub async fn bandcamp_waiting(&self, user: UserId, now: UnixMs) -> Result<Vec<Sale>> {
        let sql = format!("{SALE} WHERE user_id = ? AND state = 'waiting' AND next_at <= ? ORDER BY next_at, sale");
        let rows: Vec<SaleRow> =
            sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(user.raw()).bind(now.0).fetch_all(self.reader()).await?;
        rows.into_iter().map(sale).collect()
    }
}

impl WriteTx {
    /// Connect an account, or connect it again. Another one's purchases are forgotten; the files stay.
    pub async fn connect_bandcamp(&mut self, user: UserId, fan: &str, sealed: &Sealed) -> Result<()> {
        sqlx::query("DELETE FROM bandcamp_account WHERE user_id = ? AND fan <> ?")
            .bind(user.raw())
            .bind(fan)
            .execute(self.conn())
            .await?;
        let now = self.now().0;
        sqlx::query(
            "INSERT INTO bandcamp_account (user_id, fan, sealed, due_at) VALUES (?, ?, ?, ?)
             ON CONFLICT (user_id) DO UPDATE SET sealed = excluded.sealed, due_at = excluded.due_at, failure = NULL",
        )
        .bind(user.raw())
        .bind(fan)
        .bind(sealed.as_bytes())
        .bind(now)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Whether there was one.
    pub async fn disconnect_bandcamp(&mut self, user: UserId) -> Result<bool> {
        let gone =
            sqlx::query("DELETE FROM bandcamp_account WHERE user_id = ?").bind(user.raw()).execute(self.conn()).await?;
        Ok(gone.rows_affected() > 0)
    }

    pub async fn set_bandcamp_automatic(&mut self, user: UserId, automatic: bool) -> Result<()> {
        sqlx::query("UPDATE bandcamp_account SET automatic = ? WHERE user_id = ?")
            .bind(automatic)
            .bind(user.raw())
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// Keep the list that was read just now, to be read again at `again`. What is new since the reading before waits to
    /// be fetched where the person wants that; the first list only says what there is. The number that wait.
    pub async fn put_bandcamp_sales(&mut self, user: UserId, listed: &[Listed], again: UnixMs) -> Result<u32> {
        let now = self.now().0;
        let (automatic, looked): (bool, Option<i64>) =
            sqlx::query_as("SELECT automatic, looked_at FROM bandcamp_account WHERE user_id = ?")
                .bind(user.raw())
                .fetch_optional(self.conn())
                .await?
                .ok_or(crate::StoreError::NotFound("Bandcamp account"))?;
        let fetch = automatic && looked.is_some();
        let mut waiting = 0;
        for l in listed {
            let known = sqlx::query("UPDATE bandcamp_sale SET artist = ?, title = ? WHERE user_id = ? AND sale = ?")
                .bind(&l.artist)
                .bind(&l.title)
                .bind(user.raw())
                .bind(&l.sale)
                .execute(self.conn())
                .await?;
            if known.rows_affected() > 0 {
                continue;
            }
            let state = if fetch { SaleState::Waiting } else { SaleState::There };
            sqlx::query(
                "INSERT INTO bandcamp_sale (user_id, sale, artist, title, state, next_at, found_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(user.raw())
            .bind(&l.sale)
            .bind(&l.artist)
            .bind(&l.title)
            .bind(state.as_str())
            .bind(fetch.then_some(now))
            .bind(now)
            .execute(self.conn())
            .await?;
            waiting += u32::from(fetch);
        }
        sqlx::query("UPDATE bandcamp_account SET looked_at = ?, due_at = ?, failure = NULL WHERE user_id = ?")
            .bind(now)
            .bind(again.0)
            .bind(user.raw())
            .execute(self.conn())
            .await?;
        Ok(waiting)
    }

    /// The account can't be read, and why. `again`: when it is tried; `None`, once it is connected anew.
    pub async fn bandcamp_failed(&mut self, user: UserId, why: &str, again: Option<UnixMs>) -> Result<()> {
        sqlx::query("UPDATE bandcamp_account SET failure = ?, due_at = ? WHERE user_id = ?")
            .bind(why)
            .bind(again.map(|t| t.0))
            .bind(user.raw())
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// Have purchases fetched: these, or all that aren't here. The number that wait now.
    pub async fn want_bandcamp_sales(&mut self, user: UserId, sales: Option<&[String]>) -> Result<u64> {
        let now = self.now().0;
        let these = sales.map(|s| serde_json::json!(s).to_string());
        let wanted = sqlx::query(
            "UPDATE bandcamp_sale SET state = 'waiting', next_at = ?1, attempts = 0, reason = NULL
             WHERE user_id = ?2 AND state IN ('there', 'failed', 'done')
               AND CASE WHEN ?3 IS NULL THEN state <> 'done' ELSE sale IN (SELECT value FROM json_each(?3)) END",
        )
        .bind(now)
        .bind(user.raw())
        .bind(these)
        .execute(self.conn())
        .await?;
        Ok(wanted.rows_affected())
    }

    /// How fetching a purchase ended. `again`: when it is tried once more, for one that failed for now.
    pub async fn bandcamp_fetched(
        &mut self,
        user: UserId,
        sale: &str,
        failure: Option<&str>,
        again: Option<UnixMs>,
    ) -> Result<()> {
        let state = match (failure, again) {
            (None, _) => SaleState::Done,
            (Some(_), Some(_)) => SaleState::Waiting,
            (Some(_), None) => SaleState::Failed,
        };
        sqlx::query(
            "UPDATE bandcamp_sale SET state = ?, reason = ?, next_at = ?, attempts = attempts + 1
             WHERE user_id = ? AND sale = ?",
        )
        .bind(state.as_str())
        .bind(failure)
        .bind(again.filter(|_| failure.is_some()).map(|t| t.0))
        .bind(user.raw())
        .bind(sale)
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::SaleState::{Done, Failed, There, Waiting};
    use super::*;
    use crate::testutil::{owner, store};

    fn listed(sale: &str) -> Listed {
        Listed { sale: sale.into(), artist: "A Band".into(), title: format!("Album {sale}") }
    }

    #[tokio::test]
    async fn the_first_list_only_tells_and_what_is_bought_after_it_comes_by_itself() {
        let (store, _dir) = store().await;
        let user = owner(&store).await;
        let (sealed, later) = (Sealed::from_bytes(vec![1, 2]), UnixMs(i64::MAX));
        let states = async || -> Vec<(String, SaleState)> {
            let all = store.bandcamp_sales(user).await.unwrap();
            let mut all: Vec<_> = all.into_iter().map(|s| (s.listed.sale, s.state)).collect();
            all.sort_by(|a, b| a.0.cmp(&b.0));
            all
        };
        let mut tx = store.write().await.unwrap();
        tx.connect_bandcamp(user, "some-one", &sealed).await.unwrap();
        assert_eq!(tx.put_bandcamp_sales(user, &[listed("p1"), listed("p2")], later).await.unwrap(), 0);
        assert_eq!(tx.put_bandcamp_sales(user, &[listed("p1"), listed("p3")], later).await.unwrap(), 1);
        tx.commit().await.unwrap();
        let expected = |all: &[(&str, SaleState)]| all.iter().map(|(s, st)| ((*s).to_owned(), *st)).collect::<Vec<_>>();
        assert_eq!(states().await, expected(&[("p1", There), ("p2", There), ("p3", Waiting)]));
        let far = UnixMs(i64::MAX - 1);
        assert_eq!(store.bandcamp_due(far).await.unwrap().len(), 1, "a purchase waits");
        assert_eq!(store.bandcamp_waiting(user, far).await.unwrap().len(), 1);

        let mut tx = store.write().await.unwrap();
        tx.bandcamp_fetched(user, "p3", None, None).await.unwrap();
        assert_eq!(tx.want_bandcamp_sales(user, Some(&["p1".into()])).await.unwrap(), 1);
        tx.bandcamp_fetched(user, "p1", Some("no such file"), None).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(states().await, expected(&[("p1", Failed), ("p2", There), ("p3", Done)]));
        assert!(store.bandcamp_due(far).await.unwrap().is_empty());

        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.want_bandcamp_sales(user, None).await.unwrap(), 2, "all that aren't here");
        tx.bandcamp_failed(user, "too many questions", Some(UnixMs(far.0 - 1))).await.unwrap();
        tx.commit().await.unwrap();
        assert!(store.bandcamp_due(UnixMs(far.0 - 2)).await.unwrap().is_empty(), "it wants to be left alone");
        assert_eq!(store.bandcamp_due(far).await.unwrap().len(), 1);
        let mut tx = store.write().await.unwrap();
        tx.bandcamp_failed(user, "signed out", None).await.unwrap();
        tx.commit().await.unwrap();
        assert!(store.bandcamp_due(far).await.unwrap().is_empty(), "nothing is asked without a sign-in");

        let mut tx = store.write().await.unwrap();
        tx.connect_bandcamp(user, "some-one", &sealed).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(states().await.len(), 3, "the same account again: its purchases are known");
        let mut tx = store.write().await.unwrap();
        tx.connect_bandcamp(user, "another", &sealed).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(states().await, []);
        let mut tx = store.write().await.unwrap();
        assert!(tx.disconnect_bandcamp(user).await.unwrap());
        tx.commit().await.unwrap();
        assert!(store.bandcamp_account(user).await.unwrap().is_none());
    }
}
