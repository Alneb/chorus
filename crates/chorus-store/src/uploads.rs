//! Songs that play from somebody's upload, and the artist's own stream in its place (owner, 2026-12-26: a mashup
//! played for Mano Negra's song, since the first stream that was found stayed for good).

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::Copy;
use chorus_domain::id::{Id, RecordingId};
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_domain::stream_match::Poster;
use chorus_metadata::model::Source;

use crate::merge::MergeKind;
use crate::remote::by_itself;
use crate::{LookupAnswer, Result, Store, WriteTx};

/// An upload `c` that isn't the artist's own.
const STRANGERS: &str = "(c.kind = 'remote' AND c.poster IS NOT 'artist'
    AND (c.provider IN ('youtube', 'soundcloud') OR (c.provider = 'ytmusic' AND c.poster = 'other')))";

/// Somebody said that `c`, or the song it is of, is the one: they pinned it, linked a listen by hand, or matched an
/// entry of a playlist that chorus wasn't sure of.
const BY_HAND: &str = "(EXISTS (SELECT 1 FROM copy_preference p WHERE p.copy_id = c.id)
    OR EXISTS (SELECT 1 FROM playlist_entry e WHERE e.pinned_copy_id = c.id)
    OR EXISTS (SELECT 1 FROM listen_link l WHERE l.recording_id = c.recording_id AND l.method IN ('manual', 'shared'))
    OR EXISTS (SELECT 1 FROM playlist_entry e JOIN playlist_entry_lookup k ON k.entry_id = e.id
                WHERE e.recording_id = c.recording_id AND k.outcome <> 'found'))";

/// `o` is a service's own stream.
const OWN_STREAM: &str =
    "(o.playable = 1 AND o.kind = 'remote' AND o.provider IN ('ytmusic', 'bandcamp') AND o.poster IS NOT 'other')";

/// An upload that plays a song somebody keeps, and nothing better does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uploaded {
    pub recording: RecordingId,
    pub copy: Id<Copy>,
    pub stream: String,
    /// What it is called there, and the channel; `None`: found before chorus kept that.
    pub said: Option<(String, String)>,
}

#[derive(sqlx::FromRow)]
struct Row {
    recording: i64,
    copy: i64,
    stream: String,
    posted_as: Option<String>,
    posted_by: Option<String>,
}

impl From<Row> for Uploaded {
    fn from(r: Row) -> Self {
        let (recording, copy) = (Id::from_raw(r.recording), Id::from_raw(r.copy));
        Self { recording, copy, stream: r.stream, said: r.posted_as.zip(r.posted_by) }
    }
}

const COLUMNS: &str = "c.recording_id AS recording, c.id AS copy, c.provider || ':' || c.provider_ref AS stream, c.posted_as, c.posted_by";

/// How the search for a song's own stream is remembered (`lookup_cache.query_key`), over restarts.
fn question(uuid: &str) -> String {
    format!("upload:{uuid}")
}

/// The text is this file's own words; every value is bound.
fn audited(sql: String) -> sqlx::AssertSqlSafe<String> {
    sqlx::AssertSqlSafe(sql)
}

impl Store {
    /// The strangers' uploads that play songs somebody heard, loves or lists, the most played song first. Left out:
    /// what a person chose, and songs looked for a while ago that no service had.
    pub async fn songs_on_uploads(&self) -> Result<Vec<Uploaded>> {
        let sql = format!(
            "SELECT {COLUMNS} FROM copy c JOIN recording r ON r.id = c.recording_id
              WHERE {STRANGERS} AND c.playable = 1 AND NOT {BY_HAND}
                AND NOT EXISTS (SELECT 1 FROM copy o WHERE o.recording_id = c.recording_id AND {OWN_STREAM})
                AND NOT EXISTS (SELECT 1 FROM copy f WHERE f.recording_id = c.recording_id AND f.playable = 1 AND f.kind = 'local')
                AND (EXISTS (SELECT 1 FROM play p WHERE p.recording_id = r.id)
                  OR EXISTS (SELECT 1 FROM listen_link l WHERE l.recording_id = r.id)
                  OR EXISTS (SELECT 1 FROM liked l WHERE l.recording_id = r.id)
                  OR EXISTS (SELECT 1 FROM playlist_entry e WHERE e.recording_id = r.id))
                AND NOT EXISTS (SELECT 1 FROM lookup_cache k WHERE k.source = ?1 AND k.query_key = 'upload:' || r.uuid
                                 AND (k.outcome <> 'not_found' OR k.check_again_at > ?2))
              ORDER BY (SELECT count(*) FROM play p WHERE p.recording_id = r.id) DESC, r.id, c.id"
        );
        let rows: Vec<Row> = sqlx::query_as(audited(sql))
            .bind(Source::Auto.as_str())
            .bind(crate::now().0)
            .fetch_all(self.reader())
            .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    /// How long `song` is by the listens other players sent and by the lists people brought: the length most of them
    /// say. The one kept for a song an upload plays was read from that upload, and says nothing about the song.
    pub async fn length_told(&self, song: RecordingId) -> Result<Option<u64>> {
        let told: Option<i64> = sqlx::query_scalar(
            "WITH told (ms) AS (
                 SELECT l.duration_ms FROM listen_link k
                   JOIN listen l ON l.user_id = k.user_id AND l.messy_key = k.messy_key
                  WHERE k.recording_id = ?1 AND l.play_id IS NULL AND l.duration_ms > 0
                 UNION ALL
                 SELECT json_extract(e.hints, '$.duration_ms') FROM playlist_entry e
                  WHERE e.recording_id = ?1 AND json_extract(e.hints, '$.duration_ms') > 0
             )
             SELECT CAST(min(ms) AS INTEGER) FROM told GROUP BY ms / 2000 ORDER BY count(*) DESC, ms LIMIT 1",
        )
        .bind(song.raw())
        .fetch_optional(self.reader())
        .await?;
        Ok(told.and_then(|ms| u64::try_from(ms).ok()))
    }

    /// The uploads nobody worked out the poster of: the stream, its channel, and the artist of its song.
    pub async fn uploads_of_nobody(&self) -> Result<Vec<(StreamRef, String, String)>> {
        let rows: Vec<(String, String, String, String)> = sqlx::query_as(
            "SELECT c.provider, c.provider_ref, c.posted_by, a.name FROM copy c JOIN recording r ON r.id = c.recording_id
               JOIN (SELECT p.credit_id, group_concat(p.credited_as || p.join_phrase, '' ORDER BY p.position) AS name
                       FROM artist_credit_part p GROUP BY p.credit_id) a ON a.credit_id = r.credit_id
              WHERE c.kind = 'remote' AND c.poster IS NULL AND c.posted_by IS NOT NULL ORDER BY c.id",
        )
        .fetch_all(self.reader())
        .await?;
        let stream = |provider: &str, key: &str| StreamRef::parse(ProviderId::parse(provider)?, key).ok();
        Ok(rows.into_iter().filter_map(|(at, key, by, artist)| Some((stream(&at, &key)?, by, artist))).collect())
    }
}

impl WriteTx {
    /// Who put `stream` there, and what an upload is called (its title and channel).
    pub async fn keep_poster(&mut self, stream: &StreamRef, poster: Poster, said: Option<(&str, &str)>) -> Result<()> {
        sqlx::query(
            "UPDATE copy SET poster = ?1, posted_as = coalesce(?2, posted_as), posted_by = coalesce(?3, posted_by)
              WHERE provider = ?4 AND provider_ref = ?5 AND file_id IS NULL",
        )
        .bind(poster.as_str())
        .bind(said.map(|s| s.0))
        .bind(said.map(|s| s.1))
        .bind(stream.provider().as_str())
        .bind(stream.key())
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// `song`, which an upload plays, is the one `official` that a service has as the artist's: what people did with
    /// it follows. Nothing when MusicBrainz knows the two as different recordings.
    pub async fn same_as_official(&mut self, song: RecordingId, official: RecordingId) -> Result<bool> {
        let known: i64 =
            sqlx::query_scalar("SELECT count(DISTINCT mbid) FROM recording WHERE id IN (?1, ?2) AND mbid IS NOT NULL")
                .bind(song.raw())
                .bind(official.raw())
                .fetch_one(self.conn())
                .await?;
        if song == official || known > 1 {
            return Ok(false);
        }
        self.merge(MergeKind::Recording, song.raw(), official.raw(), &by_itself()).await?;
        Ok(true)
    }

    /// Strangers' uploads beside a service's own stream play no more, unless a person chose one. `of`: of this song
    /// only. Returns them.
    pub async fn retire_uploads(&mut self, of: Option<RecordingId>) -> Result<Vec<Uploaded>> {
        self.retire(
            &format!("EXISTS (SELECT 1 FROM copy o WHERE o.recording_id = c.recording_id AND {OWN_STREAM}) AND (?1 IS NULL OR c.recording_id = ?1)"),
            of,
        )
        .await
    }

    /// Songs that kept the length of an upload that plays no more are as long as the service's own stream. `of`: this
    /// song only. How many changed.
    pub async fn take_own_lengths(&mut self, of: Option<RecordingId>) -> Result<usize> {
        let songs: Vec<(i64, i64, i64)> = sqlx::query_as(audited(format!(
            "SELECT r.id, r.duration_ms,
                    (SELECT o.duration_ms FROM copy o
                      WHERE o.recording_id = r.id AND {OWN_STREAM} AND o.duration_ms > 0 ORDER BY o.pick_rank DESC, o.id LIMIT 1) AS own
               FROM recording r
              WHERE r.owned = 0 AND r.mbid IS NULL AND (?1 IS NULL OR r.id = ?1) AND own IS NOT NULL
                AND abs(own - r.duration_ms) > 2000
                AND EXISTS (SELECT 1 FROM copy u WHERE u.recording_id = r.id AND u.status = 'retired'
                             AND abs(u.duration_ms - r.duration_ms) <= 2000)"
        )))
        .bind(of.map(Id::raw))
        .fetch_all(self.conn())
        .await?;
        for (song, was, own) in &songs {
            sqlx::query("UPDATE recording SET duration_ms = ?2 WHERE id = ?1")
                .bind(song)
                .bind(own)
                .execute(self.conn())
                .await?;
            sqlx::query("UPDATE track SET duration_ms = ?3 WHERE recording_id = ?1 AND abs(duration_ms - ?2) <= 2000")
                .bind(song)
                .bind(was)
                .bind(own)
                .execute(self.conn())
                .await?;
            self.record(Change::Recording { id: Id::from_raw(*song), op: Op::Upsert });
        }
        Ok(songs.len())
    }

    /// This upload isn't the song it was taken for: it plays no more, unless a person chose it. Whether it did until now.
    pub async fn retire_upload(&mut self, copy: Id<Copy>) -> Result<bool> {
        Ok(!self.retire("c.id = ?1", Some(copy)).await?.is_empty())
    }

    async fn retire<T>(&mut self, which: &str, id: Option<Id<T>>) -> Result<Vec<Uploaded>> {
        let found = format!(
            "SELECT {COLUMNS} FROM copy c WHERE {STRANGERS} AND c.status = 'present' AND NOT {BY_HAND} AND {which}"
        );
        let rows: Vec<Row> = sqlx::query_as(audited(found)).bind(id.map(Id::raw)).fetch_all(self.conn()).await?;
        for row in &rows {
            sqlx::query("UPDATE copy SET status = 'retired' WHERE id = ?").bind(row.copy).execute(self.conn()).await?;
            self.record(Change::Assets { recording: Id::from_raw(row.recording) });
        }
        Ok(rows.into_iter().map(Into::into).collect())
    }

    /// A person picked `copy`: an upload that was retired plays again when nothing else plays its song, and stays.
    pub async fn play_again(&mut self, copy: Id<Copy>) -> Result<()> {
        let song: Option<i64> = sqlx::query_scalar(
            "UPDATE copy SET status = 'present' WHERE id = ?1 AND status = 'retired' AND kind = 'remote'
                AND NOT EXISTS (SELECT 1 FROM copy o WHERE o.recording_id = copy.recording_id AND o.playable = 1)
             RETURNING recording_id",
        )
        .bind(copy.raw())
        .fetch_optional(self.conn())
        .await?;
        let Some(song) = song.map(Id::from_raw) else { return Ok(()) };
        self.record(Change::Assets { recording: song });
        self.note_upload_lookup(song, LookupAnswer::Linked).await
    }

    /// Remember how the search for the song's own stream went: nothing found is due again after a week, then later.
    pub async fn note_upload_lookup(&mut self, song: RecordingId, answer: LookupAnswer) -> Result<()> {
        let uuid: Option<String> = sqlx::query_scalar("SELECT uuid FROM recording WHERE id = ?")
            .bind(song.raw())
            .fetch_optional(self.conn())
            .await?;
        match uuid {
            Some(uuid) => self.put_lookup(Source::Auto, &question(&uuid), answer).await,
            None => Ok(()),
        }
    }

    /// The pictures `song`'s singles have from an upload: they may be of something else.
    pub async fn drop_upload_pictures(&mut self, song: RecordingId) -> Result<()> {
        sqlx::query(
            "DELETE FROM release_image WHERE source IN ('youtube', 'soundcloud')
                AND release_id IN (SELECT t.release_id FROM track t JOIN release r ON r.id = t.release_id
                                    WHERE t.recording_id = ? AND r.owned = 0)",
        )
        .bind(song.raw())
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::link::{Link, LinkMethod};
    use chorus_domain::listen::ListenText;
    use chorus_domain::time::DurationMs;

    use super::*;
    use crate::testutil::{artist, owner, store};
    use crate::{NewStream, TrackPlace};

    const OWN: (ProviderId, &str) = (ProviderId::YtMusic, "4IJI6soiQhI");
    const CLOUD: (ProviderId, &str) = (ProviderId::SoundCloud, "1705");

    fn stream((provider, id): (ProviderId, &str)) -> NewStream {
        NewStream {
            stream: StreamRef::parse(provider, id).unwrap(),
            title: "Night Forest".into(),
            artists: vec![artist("Kite")],
            album: None,
            year: None,
            duration: Some(DurationMs(174_000)),
            place: TrackPlace::default(),
            explicit: false,
        }
    }

    /// A song only a stranger's upload plays, which somebody heard: found by chorus, or linked by hand.
    async fn heard(store: &Store, method: LinkMethod) -> RecordingId {
        let user = owner(store).await;
        let mut tx = store.write().await.unwrap();
        let song = tx.materialise_stream(&stream(CLOUD)).await.unwrap().recording;
        let key = ListenText::new("Kite", "Night Forest", None).unwrap().key();
        tx.link_key(user, &key, &Link::new(song, method, "found").unwrap()).await.unwrap();
        tx.commit().await.unwrap();
        song
    }

    async fn playing(store: &Store) -> Vec<String> {
        sqlx::query_scalar("SELECT provider FROM copy WHERE playable = 1 ORDER BY pick_rank DESC, id")
            .fetch_all(store.reader())
            .await
            .unwrap()
    }

    async fn due(store: &Store) -> Vec<RecordingId> {
        store.songs_on_uploads().await.unwrap().into_iter().map(|u| u.recording).collect()
    }

    #[tokio::test]
    async fn an_upload_gives_way_to_the_artists_own_stream() {
        let (store, _dir) = store().await;
        let song = heard(&store, LinkMethod::Provider).await;
        assert_eq!(due(&store).await, [song]);

        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.retire_uploads(None).await.unwrap(), [], "nothing else plays it");
        let own = tx.stream_known(&stream(OWN), song).await.unwrap();
        tx.commit().await.unwrap();
        // It counts first even before its codec is known, which SoundCloud's is.
        store.note_stream_quality(&stream(CLOUD).stream, chorus_domain::audio::Codec::Aac, Some(160)).await.unwrap();
        assert_eq!((own.recording, playing(&store).await), (song, vec!["ytmusic".into(), "soundcloud".into()]));

        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.retire_uploads(Some(song)).await.unwrap().len(), 1);
        tx.commit().await.unwrap();
        assert_eq!(playing(&store).await, ["ytmusic"]);
        assert_eq!(due(&store).await, []);
    }

    #[tokio::test]
    async fn what_a_person_chose_and_the_artists_own_channel_stay() {
        let (store, _dir) = store().await;
        let song = heard(&store, LinkMethod::Manual).await;
        assert_eq!(due(&store).await, []);
        let mut tx = store.write().await.unwrap();
        tx.stream_known(&stream(OWN), song).await.unwrap();
        assert_eq!(tx.retire_uploads(None).await.unwrap(), []);
        sqlx::query("DELETE FROM listen_link").execute(tx.conn()).await.unwrap();
        let cloud = stream(CLOUD).stream;
        tx.keep_poster(&cloud, Poster::Artist, None).await.unwrap();
        assert_eq!(tx.retire_uploads(None).await.unwrap(), []);
        tx.keep_poster(&cloud, Poster::Other, Some(("Kite Vs Moth - Night Forest", "DJ Somebody"))).await.unwrap();
        let gone = tx.retire_uploads(None).await.unwrap();
        assert_eq!(gone[0].said, Some(("Kite Vs Moth - Night Forest".into(), "DJ Somebody".into())));
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn a_song_no_service_has_is_left_a_while_and_a_picked_upload_plays_again() {
        let (store, _dir) = store().await;
        let song = heard(&store, LinkMethod::Provider).await;
        let copy = store.songs_on_uploads().await.unwrap()[0].copy;
        let mut tx = store.write().await.unwrap();
        tx.note_upload_lookup(song, LookupAnswer::NotFound).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(due(&store).await, [], "remembered over a restart");

        let mut tx = store.write().await.unwrap();
        assert!(tx.retire_upload(copy).await.unwrap() && !tx.retire_upload(copy).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(playing(&store).await, [] as [String; 0]);
        let mut tx = store.write().await.unwrap();
        tx.play_again(copy).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!((playing(&store).await, due(&store).await), (vec!["soundcloud".to_owned()], vec![]));
    }

    /// Bandcamp and YouTube Music, the artist's own channel, other videos, SoundCloud.
    #[tokio::test]
    async fn streams_go_by_who_put_them_there() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let song = tx.materialise_stream(&stream(CLOUD)).await.unwrap().recording;
        let video = |id| stream((ProviderId::YouTube, id));
        for (s, poster) in [
            (video("aaaaaaaaaaa"), Poster::Other),
            (video("bbbbbbbbbbb"), Poster::Artist),
            (stream((ProviderId::YtMusic, "ccccccccccc")), Poster::Other),
            (stream(OWN), Poster::Service),
        ] {
            tx.stream_known(&s, song).await.unwrap();
            tx.keep_poster(&s.stream, poster, None).await.unwrap();
        }
        tx.commit().await.unwrap();
        let order: Vec<String> = sqlx::query_scalar("SELECT provider_ref FROM copy ORDER BY pick_rank DESC, id")
            .fetch_all(store.reader())
            .await
            .unwrap();
        assert_eq!(order, ["4IJI6soiQhI", "bbbbbbbbbbb", "aaaaaaaaaaa", "ccccccccccc", "1705"]);
    }
}
