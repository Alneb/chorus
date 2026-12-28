//! What a person thinks of the songs a shuffled queue or a mix draws from (docs/design/SHUFFLE.md).

use std::collections::{HashMap, HashSet};

use chorus_domain::entity::{Artist, Genre, Track, User};
use chorus_domain::id::{Id, RecordingUid, Uid};
use chorus_domain::queue::{Facts, NoFacts, Queue, QueueOp, TrackFacts};
use chorus_domain::shuffle::{self, Taste};
use chorus_domain::time::UnixMs;

use crate::{Result, Store, WriteTx};

/// The user's taste for a track row, as SQL columns: feeling, the track's, album's and main
/// artist's stars, an inherited star, the shuffle/radio exclusion, then the play statistics:
/// the last counted listen's start, early skips since the window's start, all counted listens, and
/// the same fading ([`shuffle::FOND_HALF_DAYS`]). The query binds the user as `?2`, the window's start as `?4`
/// and the early-skip bound as `?5`, the fading as `?8` to `?10` ([`TasteBinds`]), and names the track `t`, its release `rel` and its main credit part
/// `p`. A macro, so every query that reads taste stays one checked-at-a-glance literal
/// ([`taste_at`] decodes it).
macro_rules! taste_columns {
    () => {
        "(SELECT feeling FROM liked l WHERE l.user_id = ?2 AND l.recording_id = t.recording_id),
         (SELECT stars FROM rating r WHERE r.user_id = ?2 AND r.recording_id = t.recording_id),
         (SELECT stars FROM rating r WHERE r.user_id = ?2 AND r.release_group_id = rel.release_group_id),
         (SELECT stars FROM rating r WHERE r.user_id = ?2 AND r.artist_id = p.artist_id),
         EXISTS (SELECT 1 FROM star s WHERE s.user_id = ?2
                 AND (s.release_group_id = rel.release_group_id OR s.artist_id = p.artist_id)),
         EXISTS (SELECT 1 FROM exclusion x WHERE x.user_id = ?2 AND x.scope = 'shuffle_radio'
                 AND (x.recording_id = t.recording_id OR x.release_group_id = rel.release_group_id
                      OR x.artist_id = p.artist_id)),
         (SELECT MAX(l.listened_at) FROM listen_link k
            JOIN listen l ON l.user_id = k.user_id AND l.messy_key = k.messy_key
           WHERE k.user_id = ?2 AND k.recording_id = t.recording_id),
         (SELECT COUNT(*) FROM play y WHERE y.user_id = ?2 AND y.recording_id = t.recording_id
             AND y.started_at >= ?4 AND y.ended = 'skipped' AND y.heard_ms < ?5),
         (SELECT COUNT(*) FROM listen_link k JOIN listen l ON l.user_id = k.user_id AND l.messy_key = k.messy_key
           WHERE k.user_id = ?2 AND k.recording_id = t.recording_id),
         (SELECT ifnull(SUM(?8 >> min(30, max(0, ?9 - l.listened_at) / ?10)), 0) FROM listen_link k
            JOIN listen l ON l.user_id = k.user_id AND l.messy_key = k.messy_key
           WHERE k.user_id = ?2 AND k.recording_id = t.recording_id)"
    };
}

/// The play statistics' bounds, from the domain's constants and the server's clock ("now" is
/// when the order is computed: it doesn't drift during a pass).
#[derive(Debug, Clone, Copy)]
struct TasteBinds {
    now: i64,
    /// `?4`: skips from here on count for P.
    window_start: i64,
    /// `?5`: a skip with less heard than this is early.
    early_ms: i64,
    /// `?8` to `?10`: what a fresh listen counts, now, and how long until it counts half.
    fading: (i64, i64, i64),
}

impl TasteBinds {
    fn at(now: UnixMs) -> Self {
        let ms = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
        Self {
            now: now.0,
            window_start: now.0.saturating_sub(ms(shuffle::P_WINDOW_MS)),
            early_ms: ms(shuffle::P_EARLY_MS),
            fading: (i64::from(shuffle::FOND_ONE), now.0, i64::from(shuffle::FOND_HALF_DAYS) * 86_400_000),
        }
    }
}

/// [`taste_columns`] decoded, starting at column `at`: the taste and whether it's excluded.
fn taste_at(r: &sqlx::sqlite::SqliteRow, at: usize, binds: TasteBinds) -> Result<(Taste, bool)> {
    use sqlx::Row;
    let stars = |v: Option<i64>| v.and_then(|s| u8::try_from(s).ok());
    let count = |v: i64| u32::try_from(v).unwrap_or(u32::MAX);
    let heard: Option<i64> = r.try_get(at + 6)?;
    let feeling: Option<String> = r.try_get(at)?;
    let taste = Taste {
        loved: feeling.as_deref() == Some("love"),
        hated: feeling.as_deref() == Some("hate"),
        stars: stars(r.try_get(at + 1)?),
        album_stars: stars(r.try_get(at + 2)?),
        artist_stars: stars(r.try_get(at + 3)?),
        starred: r.try_get(at + 4)?,
        // A listen stamped after now (a clock ahead elsewhere) counts as just heard.
        heard_ago_ms: heard.map(|h| u64::try_from(binds.now.saturating_sub(h)).unwrap_or(0)),
        skips: count(r.try_get(at + 7)?),
        heard: count(r.try_get(at + 8)?),
        fond: count(r.try_get(at + 9)?),
    };
    Ok((taste, r.try_get(at + 5)?))
}

/// What a person heard and skipped of a song: the part of its [`Taste`] that no app can tell by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SongHistory {
    pub song: RecordingUid,
    pub plays: u32,
    /// `None`: only ever skipped.
    pub last: Option<UnixMs>,
    /// [`Taste::fond`], now.
    pub fond: u32,
    /// [`Taste::skips`].
    pub skips: u32,
}

/// A track a random mix may pick (`Store::mix_candidates`): raw ids, its keys and taste.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MixCandidate {
    pub track: i64,
    /// The main artist; `None` for a track without a credit (it is its own key).
    pub artist: Option<i64>,
    /// The release group (two editions are one album).
    pub album: i64,
    pub recording: i64,
    /// The recording it is a version of, or its own: a list has one of each ([`one_each`]).
    pub song: i64,
    /// It is the song itself, not a version of it.
    pub plain: bool,
    pub taste: Taste,
}

/// One track of each song, in the order given: the song itself before a concert's take or a remix of
/// it, one the user doesn't hate before one they do (owner, 2026-12-22: "it does not register any
/// relation to the original song").
pub fn one_each(all: Vec<MixCandidate>) -> Vec<MixCandidate> {
    one_by(all, |c| c.song)
}

/// One track of each recording, in the order given: what is on an album and on a collection too comes once. A
/// concert's take is a song of its own here.
pub fn one_of_each(all: Vec<MixCandidate>) -> Vec<MixCandidate> {
    one_by(all, |c| c.recording)
}

fn one_by(all: Vec<MixCandidate>, key: impl Fn(&MixCandidate) -> i64) -> Vec<MixCandidate> {
    let rank = |c: &MixCandidate| (!c.taste.hated, c.plain);
    let mut best: HashMap<i64, MixCandidate> = HashMap::with_capacity(all.len());
    for c in &all {
        best.entry(key(c))
            .and_modify(|b| {
                if rank(c) > rank(b) {
                    *b = *c;
                }
            })
            .or_insert(*c);
    }
    all.into_iter().filter(|c| best.get(&key(c)).is_some_and(|b| b.track == c.track)).collect()
}

/// Which years a mix draws from (a release's year; a bound leaves out undated releases).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Years {
    pub from: Option<i32>,
    pub to: Option<i32>,
}

impl Store {
    /// Every track a random mix may pick for `user` [G-246]: playable (as
    /// [`Store::track_rows`] needs), of the user's library as their lists show it (files, loved songs, saved albums), not hidden, released within `years`, of `genre`, and not hidden
    /// from shuffle by the user (song, album or main artist). One query over the library: the
    /// caller shuffles in memory (2,731 tracks on the owner's library).
    pub async fn mix_candidates(
        &self,
        user: Id<User>,
        years: Years,
        genre: Option<Id<Genre>>,
    ) -> Result<Vec<MixCandidate>> {
        self.songs_to_pick(user, years, genre, None).await
    }

    /// [`Self::mix_candidates`] of these main artists, the songs that only stream too: what a radio draws from.
    pub async fn radio_candidates(&self, user: Id<User>, artists: &[Id<Artist>]) -> Result<Vec<MixCandidate>> {
        let ids: Vec<i64> = artists.iter().map(|a| a.raw()).collect();
        self.songs_to_pick(user, Years::default(), None, Some(&ids)).await
    }

    /// Every song `user` heard, or skipped early of late: for an app to sort and to shuffle by.
    pub async fn plays_by_song(&self, user: Id<User>) -> Result<Vec<SongHistory>> {
        let binds = TasteBinds::at(crate::now());
        let rows: Vec<(String, i64, Option<i64>, i64, i64)> = sqlx::query_as(
            "WITH keyed AS MATERIALIZED (
                 SELECT messy_key, count(*) AS plays, max(listened_at) AS last,
                        sum(?4 >> min(30, max(0, ?5 - listened_at) / ?6)) AS fond
                 FROM listen WHERE user_id = ?1 GROUP BY messy_key),
               heard AS MATERIALIZED (
                 SELECT k.recording_id, sum(l.plays) AS plays, max(l.last) AS last, sum(l.fond) AS fond
                 FROM keyed l JOIN listen_link k ON k.user_id = ?1 AND k.messy_key = l.messy_key GROUP BY k.recording_id),
               skipped AS MATERIALIZED (
                 SELECT recording_id, count(*) AS n FROM play
                 WHERE user_id = ?1 AND started_at >= ?2 AND ended = 'skipped' AND heard_ms < ?3 GROUP BY recording_id)
             SELECT c.uuid, ifnull(h.plays, 0), h.last, ifnull(h.fond, 0), ifnull(s.n, 0)
             FROM (SELECT recording_id FROM heard UNION SELECT recording_id FROM skipped) any
             JOIN recording c ON c.id = any.recording_id AND c.hidden = 0
             LEFT JOIN heard h ON h.recording_id = c.id LEFT JOIN skipped s ON s.recording_id = c.id",
        )
        .bind(user.raw())
        .bind(binds.window_start)
        .bind(binds.early_ms)
        .bind(binds.fading.0)
        .bind(binds.fading.1)
        .bind(binds.fading.2)
        .fetch_all(self.reader())
        .await?;
        let count = |v: i64| u32::try_from(v).unwrap_or(u32::MAX);
        rows.into_iter()
            .map(|(uuid, plays, last, fond, skips)| {
                let song = crate::browse::uid_of("recording", uuid)?;
                Ok(SongHistory {
                    song,
                    plays: count(plays),
                    last: last.map(UnixMs),
                    fond: count(fond),
                    skips: count(skips),
                })
            })
            .collect()
    }

    async fn songs_to_pick(
        &self,
        user: Id<User>,
        years: Years,
        genre: Option<Id<Genre>>,
        of: Option<&[i64]>,
    ) -> Result<Vec<MixCandidate>> {
        let binds = TasteBinds::at(crate::now());
        let rows = sqlx::query(concat!(
            "SELECT t.id, p.artist_id, rel.release_group_id, t.recording_id,
                    (SELECT MIN(x.to_recording) FROM recording_relation x WHERE x.from_recording = t.recording_id AND x.kind = 'version_of'), ",
            taste_columns!(),
            " FROM track t
             JOIN recording rec ON rec.id = t.recording_id
             JOIN release rel ON rel.id = t.release_id
             LEFT JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
             WHERE rec.hidden = 0 AND rel.hidden = 0
               AND (rec.owned = 1 OR ?7 IS NOT NULL
                    OR EXISTS (SELECT 1 FROM liked l WHERE l.user_id = ?2 AND l.recording_id = rec.id AND l.feeling = 'love')
                    OR EXISTS (SELECT 1 FROM star s WHERE s.user_id = ?2 AND s.release_group_id = rel.release_group_id))
               AND (?1 IS NULL OR rel.date_year >= ?1) AND (?3 IS NULL OR rel.date_year <= ?3)
               AND (?6 IS NULL OR t.id IN (SELECT g.track_id FROM track_genre g WHERE g.genre_id = ?6))
               AND (?7 IS NULL OR t.credit_id IN (SELECT o.credit_id FROM artist_credit_part o
                    WHERE o.position = 0 AND o.artist_id IN (SELECT value FROM json_each(?7))))
               AND EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND c.playable = 1)
             ORDER BY t.id"
        ))
        .bind(years.from)
        .bind(user.raw())
        .bind(years.to)
        .bind(binds.window_start)
        .bind(binds.early_ms)
        .bind(genre.map(Id::raw))
        .bind(of.map(|ids| serde_json::to_string(ids).unwrap_or_else(|_| "[]".to_owned())))
        .bind(binds.fading.0)
        .bind(binds.fading.1)
        .bind(binds.fading.2)
        .fetch_all(self.reader())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            use sqlx::Row;
            let (taste, excluded) = taste_at(&r, 5, binds)?;
            let (own, of): (i64, Option<i64>) = (r.try_get(3)?, r.try_get(4)?);
            if !excluded {
                out.push(MixCandidate {
                    track: r.try_get(0)?,
                    artist: r.try_get(1)?,
                    album: r.try_get(2)?,
                    recording: own,
                    song: of.unwrap_or(own),
                    plain: of.is_none(),
                    taste,
                });
            }
        }
        Ok(out)
    }
}

impl WriteTx {
    /// The songs of `queue` the user keeps out of shuffle and radio.
    pub async fn kept_out(&mut self, user: Id<User>, queue: &Queue) -> Result<HashSet<Uid<Track>>> {
        let facts = self.shuffle_facts(user, queue, &QueueOp::ClearUserQueue).await?;
        Ok(facts.0.into_iter().filter(|(_, f)| f.excluded).map(|(t, _)| t).collect())
    }

    /// Artist, album and taste of every track the queue holds or the op names (SHUFFLE.md
    /// §Weighted-shuffle inputs). One query over a JSON list (unchecked: `json_each`, as below).
    pub(crate) async fn shuffle_facts(&mut self, user: Id<User>, queue: &Queue, op: &QueueOp) -> Result<ShuffleFacts> {
        let mut tracks: Vec<Uid<Track>> = queue.tracks().collect();
        if let QueueOp::PlayContext { tracks: t, .. } | QueueOp::Replace { tracks: t, .. } = op {
            tracks.extend(t.iter().copied());
        }
        tracks.sort_unstable();
        tracks.dedup();
        let binds = TasteBinds::at(self.now());
        let ids = serde_json::to_string(&tracks).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let rows = sqlx::query(concat!(
            "SELECT t.uuid, a.uuid, rg.uuid, ",
            taste_columns!(),
            " FROM json_each(?1) j JOIN track t ON t.uuid = j.value
             JOIN release rel ON rel.id = t.release_id
             JOIN release_group rg ON rg.id = rel.release_group_id
             LEFT JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
             LEFT JOIN artist a ON a.id = p.artist_id"
        ))
        .bind(ids)
        .bind(user.raw())
        .bind(None::<i64>) // ?3: unused here (the mix's upper year)
        .bind(binds.window_start)
        .bind(binds.early_ms)
        .bind(None::<i64>) // ?6, ?7: the mix's genre and artists
        .bind(None::<i64>)
        .bind(binds.fading.0)
        .bind(binds.fading.1)
        .bind(binds.fading.2)
        .fetch_all(self.conn())
        .await?;
        let mut out = std::collections::HashMap::with_capacity(rows.len());
        for r in rows {
            use sqlx::Row;
            let track = crate::browse::uid_of("track", r.try_get::<String, _>(0)?)?;
            let artist = r.try_get::<Option<String>, _>(1)?.map(|u| crate::browse::uid_of("artist", u)).transpose()?;
            let album = crate::browse::uid_of("release_group", r.try_get::<String, _>(2)?)?;
            let (taste, excluded) = taste_at(&r, 3, binds)?;
            out.insert(track, TrackFacts { artist, album: Some(album), taste, excluded });
        }
        Ok(ShuffleFacts(out))
    }
}

/// [`TrackFacts`] read from the library and the user's marks; a track not found is neutral.
#[derive(Debug, Default)]
pub(crate) struct ShuffleFacts(std::collections::HashMap<Uid<Track>, TrackFacts>);

impl Facts for ShuffleFacts {
    fn facts(&self, track: Uid<Track>) -> TrackFacts {
        self.0.get(&track).copied().unwrap_or_else(|| NoFacts.facts(track))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::tests::two_tracks;
    use crate::testutil::store;

    /// G-246: a mix draws from playable tracks within the years asked, never one hidden from
    /// shuffle.
    #[tokio::test]
    async fn mix_candidates_leave_out_the_hidden_and_keep_to_the_years() {
        let (store, _dir) = store().await;
        let (user, _, b) = two_tracks(&store).await;
        let ids = |c: Vec<MixCandidate>| c.into_iter().map(|c| c.track).collect::<Vec<_>>();
        let all = ids(store.mix_candidates(user, Years::default(), None).await.unwrap());
        assert_eq!(all.len(), 2);
        let year: Option<i64> =
            sqlx::query_scalar("SELECT date_year FROM release").fetch_one(store.reader()).await.unwrap();
        let year = i32::try_from(year.expect("the fixture's album is dated")).unwrap();
        let within = Years { from: Some(year), to: Some(year) };
        assert_eq!(ids(store.mix_candidates(user, within, None).await.unwrap()), all);
        let after = Years { from: Some(year + 1), to: None };
        assert_eq!(store.mix_candidates(user, after, None).await.unwrap(), Vec::new());

        let rec: i64 = sqlx::query_scalar("SELECT recording_id FROM track WHERE uuid = ?")
            .bind(b.to_string())
            .fetch_one(store.reader())
            .await
            .unwrap();
        let mut tx = store.write().await.unwrap();
        let scope = chorus_domain::rating::ExclusionScope::ShuffleRadio;
        tx.set_exclusion(user, scope, chorus_domain::rating::Target::Recording(Id::from_raw(rec)), true).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(
            ids(store.mix_candidates(user, Years::default(), None).await.unwrap()),
            all[..1],
            "the hidden song is left out"
        );
    }

    /// A shuffle of the library is of what its lists show: a loved song that streams is in it beside any number of files,
    /// one that was only found isn't.
    #[tokio::test]
    async fn a_loved_stream_is_shuffled_with_a_library_of_files() {
        use chorus_domain::stream::{ProviderId, StreamRef};
        let (store, _dir) = store().await;
        let (user, ..) = two_tracks(&store).await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        for n in 3..=60 {
            let f = crate::testutil::file(
                &format!("Sync/{n}.opus"),
                &format!("Song {n}"),
                n,
                chorus_domain::audio::Codec::Opus,
            );
            tx.upsert_local_file(&f, scan).await.unwrap();
        }
        let mut streams = Vec::new();
        for (id, title) in [("4IJI6soiQhI", "Loved"), ("4IJI6soiQhJ", "Found")] {
            let new = crate::NewStream {
                stream: StreamRef::parse(ProviderId::YtMusic, id).unwrap(),
                title: title.into(),
                artists: vec![crate::testutil::artist("Kode9")],
                album: None,
                year: None,
                duration: None,
                place: crate::TrackPlace::default(),
                explicit: false,
            };
            streams.push(tx.materialise_stream(&new).await.unwrap().recording);
        }
        let key = crate::LikeKey { recording: Some(streams[0]), text: None, recording_mbid: None };
        tx.set_like(user, &key, Some(chorus_domain::like::Feeling::Love)).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        let drawn = store.mix_candidates(user, Years::default(), None).await.unwrap();
        let has = |song: chorus_domain::id::RecordingId| drawn.iter().any(|c| c.recording == song.raw());
        assert_eq!((drawn.len(), has(streams[0]), has(streams[1])), (61, true, false));
    }
}
