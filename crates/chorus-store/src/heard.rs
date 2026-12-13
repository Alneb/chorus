//! Recently and most played albums and songs [G-116]: the user's listens, through the links that
//! say which recording a text is. What all of them add up to is `listen_stats.rs`.

use chorus_domain::id::UserId;
use chorus_domain::time::UnixMs;

use crate::browse::u32_of;
use crate::{AlbumRow, ArtistRow, Result, Store, TrackRow};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeardOrder {
    /// The last one played first.
    Recent,
    /// The one played most first; equals by the last play.
    Most,
}

/// Which listens count, and how much of the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeardQuery {
    pub order: HeardOrder,
    /// Only listens from this time on.
    pub since: UnixMs,
    pub limit: u32,
    pub offset: u32,
}

/// An album or a song with what its listens add up to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard<T> {
    pub item: T,
    pub plays: u32,
    pub last: UnixMs,
}

struct Counted {
    id: i64,
    plays: i64,
    last: i64,
}

impl Store {
    /// The albums the user played. A song on several counts for one of them: an album before a
    /// single, the oldest first.
    pub async fn heard_albums(&self, user: UserId, q: HeardQuery) -> Result<Vec<Heard<AlbumRow>>> {
        let counted = self.counted(user, true, q).await?;
        let rows = self.album_rows(&ids(&counted)).await?;
        Ok(joined(&counted, rows, |a| a.id.raw()))
    }

    pub async fn heard_songs(&self, user: UserId, q: HeardQuery) -> Result<Vec<Heard<TrackRow>>> {
        let counted = self.counted(user, false, q).await?;
        let rows = self.track_rows(&ids(&counted)).await?;
        Ok(joined(&counted, rows, |t| t.id.raw()))
    }

    /// The artists the user played: everybody a song credits counts.
    pub async fn heard_artists(&self, user: UserId, q: HeardQuery) -> Result<Vec<Heard<ArtistRow>>> {
        let (user, most) = (user.raw(), q.order == HeardOrder::Most);
        let (limit, offset) = (i64::from(q.limit), i64::from(q.offset));
        let counted = sqlx::query_as!(
            Counted,
            r#"SELECT p.artist_id AS "id!: i64", count(*) AS "plays!: i64", max(l.listened_at) AS "last!: i64"
               FROM listen l JOIN listen_link k ON k.user_id = l.user_id AND k.messy_key = l.messy_key
               JOIN recording c ON c.id = k.recording_id JOIN artist_credit_part p ON p.credit_id = c.credit_id
               JOIN artist a ON a.id = p.artist_id AND (a.hidden = 0 OR a.id IN (SELECT id FROM artist_visiting))
               WHERE l.user_id = ?1 AND l.listened_at >= ?2
               GROUP BY 1 ORDER BY CASE WHEN ?3 THEN count(*) END DESC, 3 DESC, 1 LIMIT ?4 OFFSET ?5"#,
            user,
            q.since.0,
            most,
            limit,
            offset
        )
        .fetch_all(self.reader())
        .await?;
        let rows = self.artist_rows(&ids(&counted)).await?;
        Ok(joined(&counted, rows, |a| a.id.raw()))
    }

    /// Plays per release (`albums`) or per track.
    async fn counted(&self, user: UserId, albums: bool, q: HeardQuery) -> Result<Vec<Counted>> {
        let (user, most) = (user.raw(), q.order == HeardOrder::Most);
        let (limit, offset) = (i64::from(q.limit), i64::from(q.offset));
        Ok(sqlx::query_as!(
            Counted,
            r#"WITH heard AS MATERIALIZED (
                   SELECT k.recording_id AS rec, count(*) AS plays, max(l.listened_at) AS last
                   FROM listen l JOIN listen_link k ON k.user_id = l.user_id AND k.messy_key = l.messy_key
                   JOIN recording c ON c.id = k.recording_id AND (c.hidden = 0 OR c.id IN (SELECT id FROM recording_visiting))
                   WHERE l.user_id = ?1 AND l.listened_at >= ?2 GROUP BY k.recording_id),
               placed AS MATERIALIZED (
                   SELECT (SELECT t.id FROM track t JOIN release r ON r.id = t.release_id JOIN release_group g ON g.id = r.release_group_id
                           WHERE t.recording_id = h.rec AND (r.hidden = 0 OR r.id IN (SELECT id FROM release_visiting))
                           ORDER BY r.hidden, g.primary_type IS NOT 'album', r.date_year IS NULL, r.date_year, t.id LIMIT 1) AS track, h.plays, h.last
                   FROM heard h)
               SELECT CASE WHEN ?3 THEN t.release_id ELSE t.id END AS "id!: i64", sum(p.plays) AS "plays!: i64", max(p.last) AS "last!: i64"
               FROM placed p JOIN track t ON t.id = p.track
               GROUP BY 1 ORDER BY CASE WHEN ?4 THEN sum(p.plays) END DESC, max(p.last) DESC, 1 LIMIT ?5 OFFSET ?6"#,
            user,
            q.since.0,
            albums,
            most,
            limit,
            offset
        )
        .fetch_all(self.reader())
        .await?)
    }
}

fn ids(counted: &[Counted]) -> Vec<i64> {
    counted.iter().map(|c| c.id).collect()
}

/// The rows keep the counts' order; one that vanished in between is left out.
fn joined<T>(counted: &[Counted], rows: Vec<T>, id: impl Fn(&T) -> i64) -> Vec<Heard<T>> {
    let mut rest = counted.iter();
    rows.into_iter()
        .filter_map(|item| {
            let c = rest.find(|c| c.id == id(&item))?;
            Some(Heard { item, plays: u32_of(c.plays), last: UnixMs(c.last) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::device::DeviceKind;
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
    use chorus_domain::user::UserName;

    use super::*;
    use crate::testutil::{add_file, file, store};
    use crate::{StatsQuery, StatsStep};

    const DAY: i64 = 86_400_000;

    async fn tx_user(store: &Store) -> UserId {
        let mut tx = store.write().await.unwrap();
        let id = tx.create_user(&UserName::parse("silent").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        id
    }

    #[tokio::test]
    async fn plays_are_counted_per_song_and_album_for_one_user_and_time() {
        let (store, _dir) = store().await;
        let mut songs = Vec::new();
        for (path, title, n) in [("Sync/a.opus", "Archangel", 1), ("Sync/b.opus", "Near Dark", 2)] {
            let (_, track) = add_file(&store, &file(path, title, n, Codec::Opus)).await;
            songs.push((title, store.recording_of_track(track).await.unwrap().unwrap()));
        }
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
        let other = tx.create_user(&UserName::parse("other").unwrap(), false).await.unwrap();
        let kind = DeviceKind::Scrobbler;
        let client = tx.create_device(user, "pano", kind, kind.default_scopes(), false).await.unwrap();
        // Archangel twice long ago, Near Dark once today; somebody else's listens don't count.
        let listens = [(user, 0, 10), (user, 0, 11), (user, 1, 100), (other, 1, 101), (other, 1, 102)];
        for (who, song, day) in listens {
            let (title, recording) = songs[song];
            let text = ListenText::new("Burial", title, Some("Untrue")).unwrap();
            let at = UnixMs(1_700_000_000_000 + day * DAY);
            let l = NewListen {
                user: who,
                at,
                text,
                origin: ListenOrigin::External { client },
                recording: Some(recording),
            };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
        tx.commit().await.unwrap();

        let q = HeardQuery { order: HeardOrder::Most, since: UnixMs(0), limit: 10, offset: 0 };
        let told = |h: Vec<Heard<TrackRow>>| -> Vec<(String, u32)> {
            h.into_iter().map(|h| (h.item.title, h.plays)).collect()
        };
        let most = told(store.heard_songs(user, q).await.unwrap());
        assert_eq!(most, [("Archangel".to_owned(), 2), ("Near Dark".to_owned(), 1)]);
        let recent = told(store.heard_songs(user, HeardQuery { order: HeardOrder::Recent, ..q }).await.unwrap());
        assert_eq!(recent, [("Near Dark".to_owned(), 1), ("Archangel".to_owned(), 2)]);
        let late = HeardQuery { since: UnixMs(1_700_000_000_000 + 50 * DAY), ..q };
        assert_eq!(told(store.heard_songs(user, late).await.unwrap()), [("Near Dark".to_owned(), 1)]);
        assert_eq!(
            told(store.heard_songs(user, HeardQuery { offset: 1, ..q }).await.unwrap()),
            [("Near Dark".to_owned(), 1)]
        );

        let artists = store.heard_artists(user, q).await.unwrap();
        assert_eq!(artists.iter().map(|h| (h.item.name.as_str(), h.plays)).collect::<Vec<_>>(), [("Burial", 3)]);

        // Counted on the user's own clock: two hours east, the same times are two hours later.
        let all = StatsQuery { since: None, until: UnixMs(1_700_000_000_000 + 100 * DAY), utc_offset_minutes: 0 };
        let s = store.listen_stats(user, all).await.unwrap();
        assert_eq!((s.listens, s.songs, s.artists, s.step), (3, 2, 1, StatsStep::Day));
        assert_eq!((s.over_time.len(), s.over_time[0].listens, s.over_time[1].listens), (91, 1, 1));
        assert_eq!(s.over_time[0].start, "2023-11-24");
        assert_eq!((s.by_hour[22], s.by_hour.iter().sum::<u32>()), (3, 3));
        let east = store.listen_stats(user, StatsQuery { utc_offset_minutes: 120, ..all }).await.unwrap();
        assert_eq!((east.over_time[0].start.as_str(), east.by_hour[0]), ("2023-11-25", 3));
        let year = StatsQuery { until: UnixMs(1_700_000_000_000 + 400 * DAY), ..all };
        let s = store.listen_stats(user, year).await.unwrap();
        assert_eq!((s.step, s.over_time.len(), s.over_time[0].listens), (StatsStep::Month, 14, 2));
        let nobody = tx_user(&store).await;
        assert_eq!(store.listen_stats(nobody, all).await.unwrap().over_time, []);

        let albums = store.heard_albums(user, q).await.unwrap();
        assert_eq!(albums.len(), 1, "both songs are on one album");
        assert_eq!((albums[0].plays, albums[0].last), (3, UnixMs(1_700_000_000_000 + 100 * DAY)));
    }
}
