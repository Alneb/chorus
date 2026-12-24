//! Artists that go together when no map and no source says so: those the user plays close together, and those of
//! the same genres (RADIO.md, "Without the map").

use std::collections::HashMap;

use chorus_domain::entity::Artist;
use chorus_domain::id::{Id, UserId};

use crate::{Result, Store};

/// An artist, and how near they are: 0 to 1.
pub type Kin = (Id<Artist>, f64);

/// Two artists, and how near they are.
pub type Pair = (Id<Artist>, Id<Artist>, f64);

/// Genres that nearly every artist here has tell little; this much alike tells something.
const ALIKE_AT_LEAST: f64 = 0.3;

fn best_first(mut kin: Vec<Kin>, most: usize) -> Vec<Kin> {
    kin.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.raw().cmp(&b.0.raw())));
    kin.truncate(most);
    kin
}

fn n(i: i64) -> f64 {
    f64::from(u32::try_from(i).unwrap_or(u32::MAX))
}

impl Store {
    /// The artists `user` played within twenty minutes of `artist`, at least at two times; the nearest first. One
    /// that is played all the time is beside everybody, so it counts less.
    pub async fn artists_beside(&self, user: UserId, artist: Id<Artist>, most: usize) -> Result<Vec<Kin>> {
        let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
            "WITH mine AS (
               SELECT l.listened_at AS at FROM artist_credit_part p JOIN recording r ON r.credit_id = p.credit_id
                 JOIN listen_link k ON k.recording_id = r.id AND k.user_id = ?1
                 JOIN listen l ON l.user_id = ?1 AND l.messy_key = k.messy_key
                WHERE p.artist_id = ?2 AND p.position = 0 ORDER BY 1 DESC LIMIT 400),
             beside AS (
               SELECT p.artist_id AS artist, count(DISTINCT l.id) AS times
                 FROM mine m CROSS JOIN listen l ON l.user_id = ?1 AND l.listened_at BETWEEN m.at - 1200000 AND m.at + 1200000
                 JOIN listen_link k ON k.user_id = ?1 AND k.messy_key = l.messy_key
                 JOIN recording r ON r.id = k.recording_id
                 JOIN artist_credit_part p ON p.credit_id = r.credit_id AND p.position = 0
                WHERE p.artist_id <> ?2 GROUP BY 1 HAVING count(DISTINCT m.at) >= 2 ORDER BY 2 DESC, 1 LIMIT 200)
             SELECT b.artist, b.times,
                    (SELECT count(*) FROM artist_credit_part p JOIN recording r ON r.credit_id = p.credit_id
                       JOIN listen_link k ON k.recording_id = r.id AND k.user_id = ?1
                       JOIN listen l ON l.user_id = ?1 AND l.messy_key = k.messy_key
                      WHERE p.artist_id = b.artist AND p.position = 0)
               FROM beside b",
        )
        .bind(user.raw())
        .bind(artist.raw())
        .fetch_all(self.reader())
        .await?;
        let raw = |times: i64, all: i64| n(times) / n(all.max(1)).sqrt();
        let most_of = rows.iter().map(|(_, t, all)| raw(*t, *all)).fold(0.0, f64::max);
        let kin = rows.into_iter().map(|(a, t, all)| (Id::from_raw(a), raw(t, all) / most_of)).collect();
        Ok(best_first(kin, most))
    }

    /// Pairs of the library's artists whose songs have the same genres: `artist` with the `most` alike to them, and
    /// those and `also` among each other. A genre few have says more than one many have.
    pub async fn artists_alike(&self, artist: Id<Artist>, also: &[Id<Artist>], most: usize) -> Result<Vec<Pair>> {
        let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT p.artist_id, tg.genre_id, count(DISTINCT r.id)
               FROM track_genre tg JOIN track t ON t.id = tg.track_id
               JOIN recording r ON r.id = t.recording_id AND r.hidden = 0
               JOIN artist_credit_part p ON p.credit_id = r.credit_id AND p.position = 0
              GROUP BY 1, 2",
        )
        .fetch_all(self.reader())
        .await?;
        let of = by_genres(&rows);
        let kin = of.keys().filter(|a| **a != artist.raw());
        let kin = kin.map(|a| (Id::from_raw(*a), alike(&of, artist.raw(), *a)));
        let kin = best_first(kin.filter(|k| k.1 >= ALIKE_AT_LEAST).collect(), most);
        let mut all: Vec<Id<Artist>> = vec![artist];
        for a in kin.iter().map(|k| k.0).chain(also.iter().copied()) {
            if !all.contains(&a) {
                all.push(a);
            }
        }
        let pairs = all.iter().enumerate().flat_map(|(i, a)| all[i + 1..].iter().map(move |b| (*a, *b)));
        let pairs = pairs.map(|(a, b)| (a, b, alike(&of, a.raw(), b.raw())));
        Ok(pairs.filter(|p| p.2 >= ALIKE_AT_LEAST).collect())
    }
}

/// The genres of each artist of `(artist, genre, songs)`, as a direction of length one.
fn by_genres(rows: &[(i64, i64, i64)]) -> HashMap<i64, HashMap<i64, f64>> {
    let mut has: HashMap<i64, i64> = HashMap::new();
    let mut top: HashMap<i64, i64> = HashMap::new();
    for (artist, genre, songs) in rows {
        *has.entry(*genre).or_default() += 1;
        let t = top.entry(*artist).or_default();
        *t = (*t).max(*songs);
    }
    let all = n(i64::try_from(top.len()).unwrap_or(i64::MAX));
    let mut of: HashMap<i64, HashMap<i64, f64>> = HashMap::new();
    for (artist, genre, songs) in rows {
        let weight = n(*songs) / n(top[artist]) * (all / n(has[genre])).ln();
        of.entry(*artist).or_default().insert(*genre, weight);
    }
    for genres in of.values_mut() {
        let length = genres.values().map(|w| w * w).sum::<f64>().sqrt();
        // A genre everybody has says nothing.
        genres.retain(|_, w| *w > 0.0);
        for w in genres.values_mut() {
            *w /= length;
        }
    }
    of
}

fn alike(of: &HashMap<i64, HashMap<i64, f64>>, a: i64, b: i64) -> f64 {
    let (Some(a), Some(b)) = (of.get(&a), of.get(&b)) else { return 0.0 };
    a.iter().filter_map(|(genre, w)| Some(w * b.get(genre)?)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{add_file, artist, file, store};
    use chorus_domain::audio::Codec;
    use chorus_domain::user::UserName;

    #[test]
    fn a_rare_genre_makes_two_artists_more_alike_than_a_common_one() {
        // 1 plays rock (10) and zeuhl (11); 2 zeuhl too, 3 to 6 only rock, 7 something else.
        let rock = (3..=6).map(|a| (a, 10, 5));
        let rows: Vec<_> =
            [(1, 10, 4), (1, 11, 4), (2, 11, 9), (2, 10, 1), (7, 12, 5)].into_iter().chain(rock).collect();
        let of = by_genres(&rows);
        assert!(alike(&of, 1, 2) > 0.9);
        assert!(alike(&of, 1, 3) < 0.5 && alike(&of, 1, 3) > 0.0);
        assert!((alike(&of, 3, 4) - 1.0).abs() < 1e-9);
        assert_eq!((alike(&of, 1, 7), alike(&of, 1, 99)), (0.0, 0.0));
        // One genre that all have.
        assert_eq!(alike(&by_genres(&[(1, 10, 5), (2, 10, 5)]), 1, 2), 0.0);
    }

    #[tokio::test]
    async fn artists_played_close_together_go_together() {
        const MINUTE: i64 = 60_000;
        let (store, _dir) = store().await;
        for name in ["Alder", "Birch", "Cedar", "Dogwood"] {
            let mut f = file(&format!("Sync/{name}/1.opus"), name, 1, Codec::Opus);
            f.tags.artists = vec![artist(name)];
            f.tags.album_artists = vec![artist(name)];
            f.tags.album = format!("{name} Rings");
            add_file(&store, &f).await;
        }
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&UserName::parse("ada").unwrap(), false).await.unwrap();
        // Birch beside Alder twice, Cedar once, Dogwood hours later.
        let day = 24 * 60;
        let played = [
            ("Alder", 0),
            ("Birch", 5),
            ("Cedar", 9),
            ("Dogwood", 300),
            ("Alder", day),
            ("Birch", day + 4),
            ("Dogwood", day + 300),
        ];
        for (i, (name, at)) in played.into_iter().enumerate() {
            sqlx::query(
                "INSERT INTO listen (uuid, user_id, listened_at, messy_key, artist, title, origin, import_source, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5, 'imported', 'csv', 0)",
            )
            .bind(format!("{i:036}"))
            .bind(user.raw())
            .bind(at * MINUTE)
            .bind(format!("{name:0<32}"))
            .bind(name)
            .execute(tx.conn())
            .await
            .unwrap();
            sqlx::query(
                "INSERT OR IGNORE INTO listen_link (user_id, messy_key, recording_id, method, confidence, why, linked_at)
                 SELECT ?1, ?2, r.id, 'library', 1.0, 'test', 0 FROM recording r JOIN artist_credit_part p ON p.credit_id = r.credit_id
                   JOIN artist_alias l ON l.artist_id = p.artist_id WHERE l.text = ?3",
            )
            .bind(user.raw())
            .bind(format!("{name:0<32}"))
            .bind(name)
            .execute(tx.conn())
            .await
            .unwrap();
        }
        tx.commit().await.unwrap();
        let id = async |name: &str| {
            let id: i64 = sqlx::query_scalar("SELECT artist_id FROM artist_alias WHERE text = ?")
                .bind(name)
                .fetch_one(store.reader())
                .await
                .unwrap();
            Id::<Artist>::from_raw(id)
        };
        let (alder, birch) = (id("Alder").await, id("Birch").await);
        assert_eq!(store.artists_beside(user, alder, 9).await.unwrap(), [(birch, 1.0)]);
        assert_eq!(store.artists_beside(user, id("Dogwood").await, 9).await.unwrap(), []);
    }
}
