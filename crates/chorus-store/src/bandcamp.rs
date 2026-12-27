//! People's accounts at Bandcamp and what they bought there [G-219]. The sign-in is sealed: chorus-auth opens it.

use chorus_domain::entity::{Recording, Track};
use chorus_domain::id::{Id, RecordingId, ReleaseUid, UserId};
use chorus_domain::secret::Sealed;
use chorus_domain::stream::{BandcampItemUrl, ProviderId, StreamRef};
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
    /// The page everybody sees it at.
    pub shown_at: Option<String>,
}

/// A purchase whose album isn't in its person's library yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToShow {
    pub user: UserId,
    pub sale: String,
    pub shown_at: String,
    pub tries: u32,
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
    /// The album here that it is.
    pub album: Option<ReleaseUid>,
    /// It will stand in the library soon.
    pub to_come: bool,
}

/// A song of a purchase, as it streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoughtSong {
    pub stream: StreamRef,
    pub title: String,
    pub position: Option<u32>,
    pub duration_ms: Option<u64>,
}

type AccountRow = (i64, String, Vec<u8>, bool, Option<i64>, Option<i64>, Option<String>);
type SaleRow =
    (String, String, String, Option<String>, String, i64, Option<String>, Option<i64>, i64, Option<String>, bool);

const ACCOUNT: &str = "SELECT user_id, fan, sealed, automatic, looked_at, due_at, failure FROM bandcamp_account";
/// A guest's purchases stream; nothing of them is saved on the server.
const NO_GUEST: &str = "NOT EXISTS (SELECT 1 FROM user u WHERE u.id = user_id AND u.guest = 1)";
const SALE: &str = "SELECT sale, artist, title, shown_at, state, attempts, reason, next_at, found_at, album, show_at IS NOT NULL FROM bandcamp_sale";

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

fn sale(
    (sale, artist, title, shown_at, state, attempts, reason, next_at, found_at, album, to_come): SaleRow,
) -> Result<Sale> {
    Ok(Sale {
        listed: Listed { sale, artist, title, shown_at },
        state: crate::catalog::wire("bandcamp_sale", "state", state, SaleState::parse)?,
        attempts: u32::try_from(attempts).unwrap_or(u32::MAX),
        reason,
        next_at: next_at.map(UnixMs),
        found_at: UnixMs(found_at),
        album: album.and_then(|a| a.parse().ok()),
        to_come,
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
                SELECT 1 FROM bandcamp_sale s WHERE s.user_id = a.user_id AND s.state = 'waiting' AND s.next_at <= ?1 AND {NO_GUEST}))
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
        let sql = format!(
            "{SALE} WHERE user_id = ? AND state = 'waiting' AND next_at <= ? AND {NO_GUEST} ORDER BY next_at, sale"
        );
        let rows: Vec<SaleRow> =
            sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(user.raw()).bind(now.0).fetch_all(self.reader()).await?;
        rows.into_iter().map(sale).collect()
    }
}

impl Store {
    /// The purchases of `user` that hold nothing but songs among `songs`, and those songs: they come whole from
    /// Bandcamp.
    pub async fn bandcamp_covers(
        &self,
        user: UserId,
        songs: &[RecordingId],
    ) -> Result<Vec<(String, Vec<RecordingId>)>> {
        let ids: Vec<i64> = songs.iter().map(|s| s.raw()).collect();
        let rows: Vec<(String, i64, bool)> = sqlx::query_as(
            "SELECT s.sale, t.recording_id, t.recording_id IN (SELECT value FROM json_each(?2))
             FROM bandcamp_sale s JOIN release r ON r.uuid = s.album JOIN track t ON t.release_id = r.id
             WHERE s.user_id = ?1 AND s.state <> 'done' ORDER BY s.sale",
        )
        .bind(user.raw())
        .bind(serde_json::json!(ids).to_string())
        .fetch_all(self.reader())
        .await?;
        let mut sales: std::collections::BTreeMap<String, (bool, Vec<RecordingId>)> = std::collections::BTreeMap::new();
        for (sale, song, asked) in rows {
            let of = sales.entry(sale).or_insert((true, Vec::new()));
            of.0 &= asked;
            of.1.push(Id::from_raw(song));
        }
        Ok(sales.into_iter().filter(|(_, (all, _))| *all).map(|(sale, (_, songs))| (sale, songs)).collect())
    }

    /// The purchase of `user` that has the song of `track`.
    pub async fn bandcamp_sale_of(&self, user: UserId, track: Id<Track>) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT s.sale FROM track t JOIN track o ON o.recording_id = t.recording_id
               JOIN release r ON r.id = o.release_id JOIN bandcamp_sale s ON s.album = r.uuid
              WHERE t.id = ? AND s.user_id = ? ORDER BY s.sale LIMIT 1",
        )
        .bind(track.raw())
        .bind(user.raw())
        .fetch_optional(self.reader())
        .await?)
    }

    /// A page at Bandcamp of this album: its own where somebody bought it, else that of a song of it.
    pub async fn bandcamp_page_of_album(&self, album: ReleaseUid) -> Result<Option<BandcampItemUrl>> {
        let page: Option<String> = sqlx::query_scalar(
            "SELECT page FROM (
               SELECT s.shown_at AS page, 0 AS place FROM bandcamp_sale s WHERE s.album = ?1 AND s.shown_at IS NOT NULL
               UNION ALL
               SELECT c.provider_ref, 1 + c.id FROM release r JOIN track t ON t.release_id = r.id
                 JOIN copy c ON c.recording_id = t.recording_id AND c.kind = 'remote' AND c.provider = 'bandcamp'
                WHERE r.uuid = ?1)
             ORDER BY place LIMIT 1",
        )
        .bind(album.to_string())
        .fetch_optional(self.reader())
        .await?;
        Ok(page.and_then(|p| BandcampItemUrl::parse(&p).ok()))
    }

    /// The page at Bandcamp a song streams from.
    pub async fn bandcamp_page_of_song(&self, song: Id<Recording>) -> Result<Option<BandcampItemUrl>> {
        let page: Option<String> = sqlx::query_scalar(
            "SELECT provider_ref FROM copy WHERE recording_id = ? AND kind = 'remote' AND provider = 'bandcamp'
              ORDER BY id LIMIT 1",
        )
        .bind(song.raw())
        .fetch_optional(self.reader())
        .await?;
        Ok(page.and_then(|p| BandcampItemUrl::parse(&p).ok()))
    }

    /// The songs of a purchase that stream from Bandcamp.
    pub async fn bandcamp_songs(&self, user: UserId, sale: &str) -> Result<Vec<BoughtSong>> {
        let rows: Vec<(String, String, Option<u32>, Option<i64>)> = sqlx::query_as(
            "SELECT c.provider_ref, t.title, t.position, COALESCE(c.duration_ms, t.duration_ms)
               FROM bandcamp_sale s JOIN release r ON r.uuid = s.album JOIN track t ON t.release_id = r.id
               JOIN copy c ON c.recording_id = t.recording_id AND c.kind = 'remote' AND c.provider = 'bandcamp'
              WHERE s.user_id = ? AND s.sale = ? ORDER BY t.position, c.id",
        )
        .bind(user.raw())
        .bind(sale)
        .fetch_all(self.reader())
        .await?;
        let song = |(key, title, position, ms): (String, String, Option<u32>, Option<i64>)| {
            let stream = StreamRef::parse(ProviderId::Bandcamp, &key).ok()?;
            let duration_ms = ms.and_then(|ms| u64::try_from(ms).ok()).filter(|ms| *ms > 0);
            Some(BoughtSong { stream, title, position, duration_ms })
        };
        Ok(rows.into_iter().filter_map(song).collect())
    }

    /// The purchase whose album is to be put into its person's library next.
    pub async fn bandcamp_to_show(&self, now: UnixMs) -> Result<Option<ToShow>> {
        let row: Option<(i64, String, String, i64)> = sqlx::query_as(
            "SELECT user_id, sale, shown_at, show_tries FROM bandcamp_sale
             WHERE show_at <= ? AND shown_at IS NOT NULL ORDER BY show_at, user_id, sale LIMIT 1",
        )
        .bind(now.0)
        .fetch_optional(self.reader())
        .await?;
        Ok(row.map(|(user, sale, shown_at, tries)| ToShow {
            user: Id::from_raw(user),
            sale,
            shown_at,
            tries: u32::try_from(tries).unwrap_or(u32::MAX),
        }))
    }
}

impl WriteTx {
    /// A purchase's page was read. `again`: it is read once more then; `None`: that was all.
    pub async fn bandcamp_shown(
        &mut self,
        sale: &ToShow,
        album: Option<ReleaseUid>,
        again: Option<UnixMs>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE bandcamp_sale SET show_at = ?, album = COALESCE(?, album), show_tries = show_tries + 1
             WHERE user_id = ? AND sale = ?",
        )
        .bind(again.map(|t| t.0))
        .bind(album.map(|a| a.to_string()))
        .bind(sale.user.raw())
        .bind(&sale.sale)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Connect an account, or connect it again. Another one's purchases are forgotten; the files stay.
    pub async fn connect_bandcamp(&mut self, user: UserId, fan: &str, sealed: &Sealed) -> Result<()> {
        sqlx::query("DELETE FROM bandcamp_account WHERE user_id = ? AND fan <> ?")
            .bind(user.raw())
            .bind(fan)
            .execute(self.conn())
            .await?;
        let now = self.now().0;
        sqlx::query(
            "INSERT INTO bandcamp_account (user_id, fan, sealed, due_at, automatic) VALUES (?, ?, ?, ?, 0)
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
        let (automatic, looked): (bool, Option<i64>) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT automatic AND {NO_GUEST}, looked_at FROM bandcamp_account WHERE user_id = ?"
        )))
        .bind(user.raw())
        .fetch_optional(self.conn())
        .await?
        .ok_or(crate::StoreError::NotFound("Bandcamp account"))?;
        let fetch = automatic && looked.is_some();
        let mut waiting = 0;
        for l in listed {
            // One that was listed before its page was known is shown now.
            let known = sqlx::query(
                "UPDATE bandcamp_sale SET artist = ?, title = ?, shown_at = COALESCE(?, shown_at),
                        show_at = CASE WHEN shown_at IS NULL AND ? IS NOT NULL THEN ? ELSE show_at END
                 WHERE user_id = ? AND sale = ?",
            )
            .bind(&l.artist)
            .bind(&l.title)
            .bind(&l.shown_at)
            .bind(&l.shown_at)
            .bind(now)
            .bind(user.raw())
            .bind(&l.sale)
            .execute(self.conn())
            .await?;
            if known.rows_affected() > 0 {
                continue;
            }
            let state = if fetch { SaleState::Waiting } else { SaleState::There };
            sqlx::query(
                "INSERT INTO bandcamp_sale (user_id, sale, artist, title, state, next_at, found_at, shown_at, show_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(user.raw())
            .bind(&l.sale)
            .bind(&l.artist)
            .bind(&l.title)
            .bind(state.as_str())
            .bind(fetch.then_some(now))
            .bind(now)
            .bind(&l.shown_at)
            .bind(l.shown_at.as_ref().map(|_| now))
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
        Listed { sale: sale.into(), artist: "A Band".into(), title: format!("Album {sale}"), shown_at: None }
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
        // Bought albums stream; that they are downloaded too is one's own choice.
        tx.set_bandcamp_automatic(user, true).await.unwrap();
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
