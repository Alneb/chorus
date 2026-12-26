//! The songs of a CD in a computer's own drive [G-485]. They get rows, so that they queue, count as plays and have
//! words like any song; only the computer with the disc can play them, so no list of the library shows them.

use chorus_domain::asset::{CopyKind, Provenance, StreamProvider};
use chorus_domain::audio::Codec;
use chorus_domain::change::Change;
use chorus_domain::credit::AliasSource;
use chorus_domain::entity::Track;
use chorus_domain::id::{Id, RecordingUid, TrackUid};
use chorus_domain::time::DurationMs;

use crate::library::{TagFacts, public_id, release_key};
use crate::{Result, Store, WriteTx};

/// A song of a disc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscSong {
    /// The disc's track.
    pub track: u32,
    pub length: DurationMs,
    pub tags: TagFacts,
}

/// The songs of a disc that have rows ([`Store::disc_songs`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SongsOfDisc {
    /// By the disc's own numbers.
    pub songs: Vec<(u32, Id<Track>)>,
    /// MusicBrainz knows their album.
    pub named: bool,
}

/// `copy.provider_ref` of a song on a disc.
fn at(disc_id: &str, track: u32) -> String {
    format!("{disc_id}:{track}")
}

impl WriteTx {
    /// Give the songs of a disc their places, as the scan of its files would: an album that is here gets another
    /// copy of its songs. Asked again, they stay where they are, unless only now their album is known.
    pub async fn place_disc(&mut self, disc_id: &str, songs: &[DiscSong]) -> Result<()> {
        for song in songs {
            let named: Option<bool> = sqlx::query_scalar(
                "SELECT r.mbid IS NOT NULL FROM copy c JOIN track t ON t.id = c.track_id JOIN release r ON r.id = t.release_id
                 WHERE c.kind = 'cd' AND c.provider_ref = ?",
            )
            .bind(at(disc_id, song.track))
            .fetch_optional(self.conn())
            .await?;
            if named == Some(true) || (named.is_some() && song.tags.release_mbid.is_none()) {
                continue;
            }
            let (tags, length) = (&song.tags, Some(song.length));
            let release = self.resolve_release(tags, None, release_key(tags)).await?;
            let artists = self.resolve_artists_on(release, &tags.artists, AliasSource::FileTag).await?;
            let credit = self.credit_for(&tags.artists, &artists).await?;
            let recording = self.resolve_recording(tags, credit, length).await?;
            let track = self.place_track(tags, length, release, recording, credit).await?;
            let now = self.now().0;
            sqlx::query(
                "INSERT INTO copy (uuid, recording_id, track_id, kind, provider, provider_ref, provenance, codec, codec_known,
                                   sample_rate, bit_depth, channels, duration_ms, added_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1, 44100, 16, 2, ?, ?)
                 ON CONFLICT (provider, provider_ref, ifnull(segment_start_ms, -1)) WHERE file_id IS NULL
                 DO UPDATE SET recording_id = excluded.recording_id, track_id = excluded.track_id",
            )
            .bind(public_id())
            .bind(recording.raw())
            .bind(track)
            .bind(CopyKind::Cd.as_str())
            .bind(StreamProvider::Cd.as_str())
            .bind(at(disc_id, song.track))
            .bind(Provenance::Stream.as_str())
            .bind(Codec::Pcm.as_str())
            .bind(i64::try_from(song.length.0).unwrap_or(i64::MAX))
            .bind(now)
            .execute(self.conn())
            .await?;
            self.record(Change::Assets { recording });
        }
        Ok(())
    }

    /// The song placed at `disc_id` is known by these ids too, which a device gave it before the server heard of it.
    /// As for a merged row's: whatever names them finds the song.
    pub async fn also_known(&mut self, disc_id: &str, track: TrackUid, recording: RecordingUid) -> Result<()> {
        let placed: Option<(i64, i64)> = sqlx::query_as(
            "SELECT t.id, t.recording_id FROM copy c JOIN track t ON t.id = c.track_id
             WHERE c.kind = 'cd' AND c.provider = 'cd' AND c.provider_ref = ?",
        )
        .bind(at(disc_id, 1))
        .fetch_optional(self.conn())
        .await?;
        let Some((to_track, to_recording)) = placed else { return Ok(()) };
        for (entity, uid, to) in
            [("track", track.to_string(), to_track), ("recording", recording.to_string(), to_recording)]
        {
            let leads: Option<i64> = sqlx::query_scalar("SELECT new_id FROM redirect WHERE old_uuid = ?")
                .bind(&uid)
                .fetch_optional(self.conn())
                .await?;
            if leads == Some(to) {
                continue;
            }
            let event = self.own_songs_event().await?;
            // No row was ever merged here, so its number is one no row can have (`WriteTx::clear_redirects_of`).
            sqlx::query(
                "INSERT INTO redirect (entity, old_id, new_id, old_uuid, event_id)
                 VALUES (?, min(0, (SELECT coalesce(min(old_id), 0) FROM redirect)) - 1, ?, ?, ?)
                 ON CONFLICT (old_uuid) DO UPDATE SET new_id = excluded.new_id",
            )
            .bind(entity)
            .bind(to)
            .bind(uid)
            .bind(event)
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }

    /// The one event all of [`Self::also_known`]'s redirects belong to; no journal shows it.
    async fn own_songs_event(&mut self) -> Result<i64> {
        const WHAT: &str = r#"{"own_songs":true}"#;
        let known: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM event WHERE actor = 'auto' AND kind = 'copy_add' AND payload = ? LIMIT 1",
        )
        .bind(WHAT)
        .fetch_optional(self.conn())
        .await?;
        if let Some(id) = known {
            return Ok(id);
        }
        let now = self.now().0;
        Ok(sqlx::query_scalar(
            "INSERT INTO event (uuid, at, actor, kind, payload) VALUES (?, ?, 'auto', 'copy_add', ?) RETURNING id",
        )
        .bind(public_id())
        .bind(now)
        .bind(WHAT)
        .fetch_one(self.conn())
        .await?)
    }
}

impl Store {
    /// The songs of a disc that was looked at before, by the disc's own numbers.
    pub async fn disc_songs(&self, disc_id: &str) -> Result<SongsOfDisc> {
        let rows: Vec<(String, i64, bool)> = sqlx::query_as(
            "SELECT c.provider_ref, t.id, r.mbid IS NOT NULL FROM copy c
             JOIN track t ON t.id = c.track_id JOIN release r ON r.id = t.release_id
             WHERE c.kind = 'cd' AND c.provider = 'cd' AND c.file_id IS NULL
               AND c.provider_ref > ?1 || ':' AND c.provider_ref < ?1 || ';'",
        )
        .bind(disc_id)
        .fetch_all(self.reader())
        .await?;
        let number = |at: &str| at.rsplit_once(':')?.1.parse().ok();
        let mut songs: Vec<(u32, Id<Track>)> =
            rows.iter().filter_map(|(at, track, _)| Some((number(at)?, Id::from_raw(*track)))).collect();
        songs.sort_unstable_by_key(|(n, _)| *n);
        Ok(SongsOfDisc { songs, named: rows.iter().any(|r| r.2) })
    }

    /// How many albums and copied discs here have a name that begins so.
    pub async fn albums_named_like(&self, start: &str) -> Result<u32> {
        let n: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM (
                 SELECT text FROM release_alias WHERE is_primary = 1 AND substr(text, 1, length(?1)) = ?1
                 UNION SELECT title FROM disc WHERE substr(title, 1, length(?1)) = ?1)",
        )
        .bind(start)
        .fetch_one(self.reader())
        .await?;
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{add_file, file, store};

    fn songs(titles: &[&str]) -> Vec<DiscSong> {
        titles
            .iter()
            .zip(1..)
            .map(|(title, n)| DiscSong {
                track: n,
                length: DurationMs(200_000),
                tags: file(&format!("CDs/0{n}.flac"), title, n, Codec::Flac).tags,
            })
            .collect()
    }

    #[tokio::test]
    async fn a_disc_joins_the_album_that_is_here_and_stays_where_it_was_put() {
        let (store, _dir) = store().await;
        add_file(&store, &file("Sync/a.flac", "Archangel", 1, Codec::Flac)).await;
        for _ in 0..2 {
            let mut tx = store.write().await.unwrap();
            tx.place_disc("abc-", &songs(&["Archangel", "Near Dark"])).await.unwrap();
            tx.commit().await.unwrap();
        }
        let placed = store.disc_songs("abc-").await.unwrap().songs;
        assert_eq!(placed.iter().map(|s| s.0).collect::<Vec<_>>(), [1, 2]);
        assert!(store.disc_songs("abc").await.unwrap().songs.is_empty(), "another disc");
        let copies: Vec<(i64, i64)> =
            sqlx::query_as("SELECT count(*), sum(kind = 'cd') FROM copy GROUP BY recording_id ORDER BY count(*) DESC")
                .fetch_all(store.reader())
                .await
                .unwrap();
        assert_eq!(copies, [(2, 1), (1, 1)], "the owned song has its file and the disc; the other only the disc");
        let releases: i64 = sqlx::query_scalar("SELECT count(*) FROM release").fetch_one(store.reader()).await.unwrap();
        assert_eq!(releases, 1);

        let row = store.track(placed[1].1).await.unwrap().unwrap();
        assert_eq!((row.source, row.duration_ms), (crate::RowSource::Disc, Some(200_000)), "it can stand in a queue");
        let owned = store.track(placed[0].1).await.unwrap().unwrap();
        assert!(matches!(owned.source, crate::RowSource::File { .. }));
        let listed = store.album_tracks(row.album_id).await.unwrap();
        assert_eq!(listed.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Archangel"]);
    }
}
