//! What a user listens to and thinks of, artist by artist, in MusicBrainz ids: the taste suggestions are
//! made from. An artist counts by the recording a listen is linked
//! to (a person may have corrected it), else by the one the listen names itself: so artists the library
//! doesn't have count too.

use chorus_domain::entity::Artist;
use chorus_domain::id::{Mbid, UserId};
use chorus_domain::rating::ExclusionScope;
use chorus_domain::time::UnixMs;

use crate::artist_graph::mbid;
use crate::{Result, Store, WriteTx};

/// The length of the periods [`Store::artists_heard`] counts in: fine enough for a taste that fades
/// over half a year, coarse enough to stay one row per artist and season.
pub const HEARD_PERIOD_MS: i64 = HEARD_PERIOD_DAYS * DAY_MS;
const HEARD_PERIOD_DAYS: i64 = 90;
/// Songs of an artist that count on one day: an evening with them says more than one song, not ten times more.
pub const COUNTED_A_DAY: i64 = 3;
const DAY_MS: i64 = 86_400_000;

/// How often a user played an artist in one period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistHeard {
    pub artist: Mbid<Artist>,
    /// Periods of [`HEARD_PERIOD_MS`] ago; 0 is the current one.
    pub periods_ago: u32,
    pub listens: u32,
    /// On how many days (of 24 hours, back from now).
    pub days: u32,
    /// The listens, no more than [`COUNTED_A_DAY`] of one day.
    pub counted: u32,
}

/// A song a user played, by the names its listens came with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongHeard {
    pub title: String,
    pub artist: Mbid<Artist>,
    pub plays: u32,
}

/// What a user said about an artist of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistMarks {
    pub artist: Mbid<Artist>,
    pub loved_songs: u32,
    pub stars: Option<u8>,
    pub starred: bool,
    /// Left out of recommendations.
    pub excluded: bool,
}

impl WriteTx {
    /// Remember, or forget, that the user doesn't want this artist suggested.
    pub async fn dismiss_artist(&mut self, user: UserId, artist: Mbid<Artist>, on: bool) -> Result<bool> {
        let (user, artist, now) = (user.raw(), artist.to_string(), self.now().0);
        let done = if on {
            sqlx::query!(
                "INSERT OR IGNORE INTO dismissed_artist (user_id, mbid, dismissed_at) VALUES (?, ?, ?)",
                user,
                artist,
                now
            )
            .execute(self.conn())
            .await?
        } else {
            sqlx::query!("DELETE FROM dismissed_artist WHERE user_id = ? AND mbid = ?", user, artist)
                .execute(self.conn())
                .await?
        };
        Ok(done.rows_affected() > 0)
    }
}

impl Store {
    /// How often the user played each artist, by period (module docs). A listen counts for the
    /// first artist it credits. The listens are counted per song and day first, so the four
    /// joins run once per song heard rather than once per listen (a slow statement on the
    /// Discover home with a long imported history).
    pub async fn artists_heard(&self, user: UserId, now: UnixMs) -> Result<Vec<ArtistHeard>> {
        let user = user.raw();
        let rows = sqlx::query!(
            r#"WITH heard AS (
                   SELECT messy_key, artist_mbids ->> 0 AS listed, max(0, ?2 - listened_at) / ?3 AS day,
                          count(*) AS n
                   FROM listen WHERE user_id = ?1 GROUP BY 1, 2, 3),
               by_day AS (
               SELECT coalesce(a.mbid, h.listed) AS mbid, h.day AS day, sum(h.n) AS n
               FROM heard h
               LEFT JOIN listen_link k ON k.user_id = ?1 AND k.messy_key = h.messy_key
               LEFT JOIN recording c ON c.id = k.recording_id
               LEFT JOIN artist_credit_part p ON p.credit_id = c.credit_id AND p.position = 0
               LEFT JOIN artist a ON a.id = p.artist_id
               GROUP BY 1, 2)
               SELECT mbid AS "mbid: String", day / ?4 AS "ago!: i64", sum(n) AS "listens!: i64",
                      count(*) AS "days!: i64", sum(min(n, ?5)) AS "counted!: i64"
               FROM by_day GROUP BY 1, 2"#,
            user,
            now.0,
            DAY_MS,
            HEARD_PERIOD_DAYS,
            COUNTED_A_DAY
        )
        .fetch_all(self.reader())
        .await?;
        let count = |n: i64| u32::try_from(n).unwrap_or(u32::MAX);
        // What a client submitted is kept as it came: ids that aren't are no artist.
        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let artist = Mbid::parse(r.mbid?.as_str()).ok()?;
                Some(ArtistHeard {
                    artist,
                    periods_ago: count(r.ago),
                    listens: count(r.listens),
                    days: count(r.days),
                    counted: count(r.counted),
                })
            })
            .collect())
    }

    /// The songs the user played at least twice, the most played first, whether the library has them or not. A song is
    /// there once for each way its listens name it.
    pub async fn songs_heard(&self, user: UserId, most: u32) -> Result<Vec<SongHeard>> {
        let rows: Vec<(String, Option<String>, i64)> = sqlx::query_as(
            "WITH heard AS (
                 SELECT messy_key, title, artist_mbids ->> 0 AS listed, count(*) AS n
                 FROM listen WHERE user_id = ?1 GROUP BY messy_key HAVING count(*) > 1)
             SELECT h.title, coalesce(
                 (SELECT a.mbid FROM listen_link k JOIN recording c ON c.id = k.recording_id
                    JOIN artist_credit_part p ON p.credit_id = c.credit_id AND p.position = 0
                    JOIN artist a ON a.id = p.artist_id
                   WHERE k.user_id = ?1 AND k.messy_key = h.messy_key), h.listed), h.n
             FROM heard h
             ORDER BY h.n DESC, h.messy_key LIMIT ?2",
        )
        .bind(user.raw())
        .bind(most)
        .fetch_all(self.reader())
        .await?;
        let song = |(title, artist, n): (String, Option<String>, i64)| {
            let artist = Mbid::parse(artist?.as_str()).ok()?;
            Some(SongHeard { title, artist, plays: u32::try_from(n).unwrap_or(u32::MAX) })
        };
        Ok(rows.into_iter().filter_map(song).collect())
    }

    /// The user's marks on artists of the library that have any.
    pub async fn artist_marks(&self, user: UserId) -> Result<Vec<ArtistMarks>> {
        let (user, scope) = (user.raw(), ExclusionScope::Recommendations.as_str());
        sqlx::query!(
            r#"WITH loved AS MATERIALIZED (
                   SELECT p.artist_id AS artist, count(*) AS n FROM liked k JOIN recording c ON c.id = k.recording_id
                   JOIN artist_credit_part p ON p.credit_id = c.credit_id AND p.position = 0
                   WHERE k.user_id = ?1 AND k.feeling = 'love' GROUP BY 1)
               SELECT a.mbid AS "mbid!: String", ifnull(l.n, 0) AS "loved!: i64",
                      (SELECT stars FROM rating r WHERE r.user_id = ?1 AND r.artist_id = a.id) AS "stars?: i64",
                      EXISTS (SELECT 1 FROM star s WHERE s.user_id = ?1 AND s.artist_id = a.id) AS "starred!: bool",
                      EXISTS (SELECT 1 FROM exclusion x WHERE x.user_id = ?1 AND x.artist_id = a.id AND x.scope = ?2)
                        AS "excluded!: bool"
               FROM artist a LEFT JOIN loved l ON l.artist = a.id
               WHERE a.mbid IS NOT NULL AND (l.n IS NOT NULL
                  OR a.id IN (SELECT artist_id FROM rating WHERE user_id = ?1)
                  OR a.id IN (SELECT artist_id FROM star WHERE user_id = ?1)
                  OR a.id IN (SELECT artist_id FROM exclusion WHERE user_id = ?1))"#,
            user,
            scope
        )
        .fetch_all(self.reader())
        .await?
        .into_iter()
        .map(|r| {
            Ok(ArtistMarks {
                artist: mbid("artist", &r.mbid)?,
                loved_songs: u32::try_from(r.loved).unwrap_or(u32::MAX),
                stars: r.stars.and_then(|s| u8::try_from(s).ok()),
                starred: r.starred,
                excluded: r.excluded,
            })
        })
        .collect()
    }

    /// The artists the user doesn't want suggested.
    pub async fn dismissed_artists(&self, user: UserId) -> Result<Vec<Mbid<Artist>>> {
        let user = user.raw();
        let dismissed = sqlx::query_scalar!("SELECT mbid FROM dismissed_artist WHERE user_id = ?", user)
            .fetch_all(self.reader())
            .await?;
        // An id that is none (all zeros was taken until 2026-12-23) mustn't end every suggestion.
        Ok(dismissed.iter().filter_map(|m| Mbid::parse(m).ok()).collect())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::id::{DeviceId, RecordingId};
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
    use chorus_metadata::model::Source;

    use super::*;
    use crate::artist_graph::tests::{ACTRESS, BURIAL, KODE9, id, says};
    use crate::testutil::{add_file, file, scrobbler, store};

    async fn listen(
        tx: &mut WriteTx,
        (user, client): (UserId, DeviceId),
        title: &str,
        recording: Option<RecordingId>,
        named: Option<&str>,
        at: i64,
    ) {
        let mut text = ListenText::new("as the client wrote it", title, None).unwrap();
        text.artist_mbids = named.map(id).into_iter().collect();
        let l = NewListen { user, at: UnixMs(at), text, origin: ListenOrigin::External { client }, recording };
        tx.insert_listen(&l, None, None).await.unwrap();
    }

    /// An artist nobody here has is placed by the library's own whose lists name them.
    #[tokio::test]
    async fn an_unknown_artist_is_near_those_of_ours_that_name_them() {
        let (store, _dir) = store().await;
        let mut f = file("Sync/a.opus", "Archangel", 1, Codec::Opus);
        for a in f.tags.artists.iter_mut().chain(&mut f.tags.album_artists) {
            a.mbid = Some(id(BURIAL));
        }
        add_file(&store, &f).await;
        let mut tx = store.write().await.unwrap();
        tx.put_record(&says(Source::ListenBrainz, &[(KODE9, 100), (ACTRESS, 30)])).await.unwrap();
        tx.commit().await.unwrap();
        let near = store.ours_near(id(KODE9), 5).await.unwrap();
        assert_eq!(near.iter().map(|(m, k)| (*m, k.name.as_str())).collect::<Vec<_>>(), [(id(BURIAL), "Burial")]);
        assert_eq!(store.ours_near(id(BURIAL), 5).await.unwrap(), [], "nobody names them");
        let named = format!("Artist {KODE9}");
        assert_eq!(store.neighbour_named(&named).await.unwrap(), Some(id(KODE9)), "however it is written");
        assert_eq!(store.neighbour_named("Nobody").await.unwrap(), None);
        let mut tx = store.write().await.unwrap();
        let mut two = says(Source::Catalogue, &[(KODE9, 100), (ACTRESS, 30)]);
        for r in &mut two.related {
            r.name.clone_from(&named);
        }
        tx.put_record(&two).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.neighbour_named(&named).await.unwrap(), None, "two artists of one name");
        assert_eq!(store.ours_near(id(KODE9), 5).await.unwrap().len(), 1, "two lists, one artist");
    }

    #[tokio::test]
    async fn listens_count_for_the_linked_artist_or_the_one_they_name() {
        let (store, _dir) = store().await;
        let mut f = file("Sync/a.opus", "Archangel", 1, Codec::Opus);
        for a in f.tags.artists.iter_mut().chain(&mut f.tags.album_artists) {
            a.mbid = Some(id(BURIAL));
        }
        let (recording, _) = add_file(&store, &f).await;
        let mut tx = store.write().await.unwrap();
        let who = scrobbler(&mut tx).await;
        let (user, now) = (who.0, UnixMs(1_700_000_000_000));
        // The library's song, though the client named somebody else; then an artist it doesn't have,
        // four times on one day long ago; then nobody known.
        listen(&mut tx, who, "Archangel", Some(recording), Some(ACTRESS), now.0 - 1_000).await;
        listen(&mut tx, who, "9 Samurai", None, Some(KODE9), now.0 - HEARD_PERIOD_MS * 2 - 5).await;
        for n in 1..4 {
            listen(&mut tx, who, "Black Sun", None, Some(KODE9), now.0 - HEARD_PERIOD_MS * 2 - 5 - n * 600_000).await;
        }
        listen(&mut tx, who, "Nothing", None, None, now.0 - 5).await;
        tx.commit().await.unwrap();

        let mut heard = store.artists_heard(user, now).await.unwrap();
        heard.sort_by_key(|h| h.periods_ago);
        let heard: Vec<_> =
            heard.into_iter().map(|h| (h.artist, h.periods_ago, h.listens, h.days, h.counted)).collect();
        assert_eq!(heard, [(id(BURIAL), 0, 1, 1, 1), (id(KODE9), 2, 4, 1, 3)]);
        assert_eq!(
            store.artists_to_relate(Source::ListenBrainz, now, 9).await.unwrap(),
            [id(BURIAL)],
            "four listens are not enough"
        );
        let mut tx = store.write().await.unwrap();
        // Ten minutes apart: closer ones are one listen.
        for n in 0..3 {
            listen(&mut tx, who, "Ghosts", None, Some(KODE9), now.0 - n * 600_000).await;
        }
        tx.commit().await.unwrap();
        let mut both = [id(BURIAL), id(KODE9)];
        both.sort_by_key(ToString::to_string);
        let asked = store.artists_to_relate(Source::ListenBrainz, now, 9).await.unwrap();
        assert_eq!(asked, both, "an artist the library lacks, played often");
        let known = store.known_artists(&[id(BURIAL), id(KODE9)]).await.unwrap();
        assert_eq!((known.len(), known[&id(BURIAL)].name.as_str()), (1, "Burial"));

        let mut tx = store.write().await.unwrap();
        assert!(tx.dismiss_artist(user, id(KODE9), true).await.unwrap());
        assert!(!tx.dismiss_artist(user, id(KODE9), true).await.unwrap(), "already");
        tx.commit().await.unwrap();
        assert_eq!(store.dismissed_artists(user).await.unwrap(), [id(KODE9)]);
    }
}
