//! Streamed songs on their way into the library as files (`download`, DISCOVERY.md §7 "Owning a
//! song"). One row per song, whoever asked; the file itself is indexed by a scan like any other.

use chorus_domain::asset::Service;
use chorus_domain::download::DownloadFormat;
use chorus_domain::entity::Recording;
use chorus_domain::id::{Id, UserId};
use chorus_domain::time::UnixMs;

use crate::{Result, Store, StoreError, WriteTx};

chorus_domain::wire_enum! {
    /// Where a download stands.
    pub enum DownloadState {
        /// Its turn comes, or it is being fetched now.
        Waiting = "waiting",
        /// The file is in its folder; the next scan adds it to the library.
        Filed = "filed",
        /// The library has it.
        Done = "done",
        Failed = "failed",
    }
}

/// A song to fetch now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub recording: Id<Recording>,
    /// How often it was tried.
    pub attempts: u32,
    /// What it is made as; `None`: the server's setting.
    pub format: Option<DownloadFormat>,
}

/// A download as listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRow {
    pub recording: Id<Recording>,
    pub state: DownloadState,
    /// Why the last try failed.
    pub reason: Option<String>,
    pub asked: UnixMs,
    /// When the last try ended.
    pub finished: Option<UnixMs>,
    /// Where the file went (absolute).
    pub path: Option<String>,
    pub format: Option<DownloadFormat>,
    pub attempts: u32,
    /// A waiting one's turn; a failed try waits for it.
    pub next: Option<UnixMs>,
}

/// A stored format name; anything else reads as the server's setting.
fn format_of(stored: Option<&str>) -> Option<DownloadFormat> {
    stored.and_then(DownloadFormat::parse)
}

impl WriteTx {
    /// Ask for these songs, made as `format` (`None`: the server's setting when their turn
    /// comes); those with a file here already are left out, failed ones are tried again. How many
    /// wait now because of it.
    pub async fn ask_downloads(
        &mut self,
        user: UserId,
        songs: &[Id<Recording>],
        format: Option<DownloadFormat>,
    ) -> Result<u32> {
        let (user, now, format) = (user.raw(), self.now().0, format.map(DownloadFormat::as_str));
        let mut asked = 0;
        for song in songs {
            let song = song.raw();
            let done = sqlx::query!(
                "INSERT INTO download (recording_id, user_id, state, attempts, next_at, asked_at, format)
                 SELECT id, ?1, 'waiting', 0, ?2, ?2, ?4 FROM recording WHERE id = ?3
                   AND NOT EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = ?3 AND c.kind = 'local' AND c.status = 'present')
                   AND EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = ?3 AND c.kind = 'remote' AND c.status = 'present')
                 ON CONFLICT (recording_id) DO UPDATE SET state = 'waiting', attempts = 0, reason = NULL, path = NULL,
                   next_at = excluded.next_at, asked_at = excluded.asked_at, format = excluded.format,
                   finished_at = NULL
                 WHERE state IN ('failed','done')",
                user,
                now,
                song,
                format
            )
            .execute(self.conn())
            .await?;
            asked += u32::try_from(done.rows_affected()).unwrap_or(u32::MAX);
        }
        Ok(asked)
    }

    /// `user` loved this song: own it too, when they chose that (`like_owns`) and may add files.
    pub async fn own_loved(&mut self, user: UserId, song: Id<Recording>) -> Result<()> {
        let u = user.raw();
        let wished = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM user_setting s JOIN user u ON u.id = s.user_id
                              WHERE s.user_id = ? AND s.key = 'like_owns' AND s.value = 'true'
                                AND (u.is_admin = 1 OR u.curator = 1)) AS "wished!: bool""#,
            u
        )
        .fetch_one(self.conn())
        .await?;
        if wished {
            self.ask_downloads(user, &[song], None).await?;
        }
        Ok(())
    }

    /// Its file is in its folder, at `path`, downloaded from `service`.
    pub async fn download_filed(&mut self, song: Id<Recording>, path: &str, service: Service) -> Result<()> {
        let (song, now, service) = (song.raw(), self.now().0, service.as_str());
        sqlx::query!(
            "UPDATE download SET state = 'filed', path = ?, service = ?, next_at = NULL, reason = NULL, finished_at = ?
             WHERE recording_id = ?",
            path,
            service,
            now,
            song
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The library has it. The copy a scan made of its file is a download from the service it
    /// streamed from: its folder (`Downloads/`) names none. A service a folder named, or an origin
    /// the owner set, stays. Where it went stays, for the history.
    pub async fn download_done(&mut self, song: Id<Recording>) -> Result<()> {
        let song_raw = song.raw();
        sqlx::query!(
            "UPDATE copy SET provenance = 'download', service = (SELECT service FROM download WHERE recording_id = ?1)
             WHERE segment_start_ms IS NULL AND provenance IN ('download', 'unknown') AND service IS NULL
               AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'copy' AND o.id = copy.id AND o.field = 'provenance')
               AND file_id = (SELECT f.id FROM download d
                              JOIN library_dir l ON substr(d.path, 1, length(l.path) + 1) = l.path || '/'
                              JOIN file f ON f.dir_id = l.id AND f.path = substr(d.path, length(l.path) + 2)
                              WHERE d.recording_id = ?1)",
            song_raw
        )
        .execute(self.conn())
        .await?;
        sqlx::query!("UPDATE download SET state = 'done' WHERE recording_id = ?", song_raw)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// It didn't work: again at `next`, or never by itself.
    pub async fn download_failed(&mut self, song: Id<Recording>, reason: &str, next: Option<UnixMs>) -> Result<()> {
        let (song, next, now) = (song.raw(), next.map(|n| n.0), self.now().0);
        sqlx::query!(
            "UPDATE download SET state = iif(?1 IS NULL, 'failed', 'waiting'), attempts = attempts + 1, next_at = ?1,
               reason = ?2, finished_at = ?4 WHERE recording_id = ?3",
            next,
            reason,
            song,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Take a download off the list. A file it already wrote stays.
    pub async fn forget_download(&mut self, song: Id<Recording>) -> Result<()> {
        let song = song.raw();
        let done = sqlx::query!("DELETE FROM download WHERE recording_id = ?", song).execute(self.conn()).await?;
        if done.rows_affected() == 0 { Err(StoreError::NotFound("download")) } else { Ok(()) }
    }

    /// Take every download in `state` off the list (the history's "Clear"). How many went.
    pub async fn clear_downloads(&mut self, state: DownloadState) -> Result<u32> {
        let state = state.as_str();
        let done = sqlx::query!("DELETE FROM download WHERE state = ?", state).execute(self.conn()).await?;
        Ok(u32::try_from(done.rows_affected()).unwrap_or(u32::MAX))
    }
}

impl Store {
    /// The song whose turn it is, the longest waiting first.
    pub async fn next_download(&self, now: UnixMs) -> Result<Option<Download>> {
        let row = sqlx::query!(
            r#"SELECT recording_id AS "song!: i64", attempts AS "attempts!: i64", format
               FROM download WHERE next_at <= ? ORDER BY next_at, id LIMIT 1"#,
            now.0
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(row.map(|r| Download {
            recording: Id::from_raw(r.song),
            attempts: u32::try_from(r.attempts).unwrap_or(u32::MAX),
            format: format_of(r.format.as_deref()),
        }))
    }

    /// The filed songs, each with the recording a scan made of its file (`None`: not scanned yet).
    pub async fn filed_downloads(&self) -> Result<Vec<(Id<Recording>, Option<Id<Recording>>)>> {
        let rows = sqlx::query!(
            r#"SELECT d.recording_id AS "song!: i64",
                      (SELECT c.recording_id FROM library_dir l
                       JOIN file f ON f.dir_id = l.id AND f.path = substr(d.path, length(l.path) + 2)
                       JOIN copy c ON c.file_id = f.id
                       WHERE substr(d.path, 1, length(l.path) + 1) = l.path || '/') AS "found: i64"
               FROM download d WHERE d.state = 'filed'"#
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|r| (Id::from_raw(r.song), r.found.map(Id::from_raw))).collect())
    }

    /// The downloads: those waiting in their turn's order, then the rest, the last ended first.
    pub async fn downloads(&self, limit: u32) -> Result<Vec<DownloadRow>> {
        let limit = i64::from(limit);
        let rows = sqlx::query!(
            r#"SELECT d.recording_id AS "song!: i64", d.state AS "state!: String", d.reason, d.asked_at AS "asked!: i64",
                      d.finished_at, d.path, d.format, d.attempts AS "attempts!: i64", d.next_at
               FROM download d
               ORDER BY d.state <> 'waiting', iif(d.state = 'waiting', d.next_at, -coalesce(d.finished_at, d.asked_at)), d.id
               LIMIT ?"#,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let bad = StoreError::Corrupt { table: "download", column: "state", value: r.state.clone() };
                Ok(DownloadRow {
                    recording: Id::from_raw(r.song),
                    state: DownloadState::parse(&r.state).ok_or(bad)?,
                    reason: r.reason,
                    asked: UnixMs(r.asked),
                    finished: r.finished_at.map(UnixMs),
                    path: r.path,
                    format: format_of(r.format.as_deref()),
                    attempts: u32::try_from(r.attempts).unwrap_or(u32::MAX),
                    next: r.next_at.map(UnixMs),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, artist, file, store};

    #[tokio::test]
    async fn only_songs_without_a_file_are_fetched_and_a_failed_one_can_be_asked_again() {
        let (store, _dir) = store().await;
        let (owned, _) = add_file(&store, &file("A/1.opus", "Here", 1, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        let streamed = tx
            .materialise_stream(&crate::NewStream {
                stream: "ytmusic:4IJI6soiQhI".parse().unwrap(),
                title: "Near Dark".into(),
                artists: vec![artist("Burial")],
                album: Some("Untrue".into()),
                year: None,
                duration: None,
                place: crate::TrackPlace::default(),
            })
            .await
            .unwrap()
            .recording;
        tx.own_loved(user, streamed).await.unwrap();
        assert_eq!(tx.ask_downloads(user, &[owned, streamed], None).await.unwrap(), 1, "a love alone didn't ask");
        assert_eq!(tx.ask_downloads(user, &[streamed], None).await.unwrap(), 0, "it waits already");
        tx.download_failed(streamed, "gone", None).await.unwrap();
        tx.commit().await.unwrap();
        let far = UnixMs(i64::MAX);
        assert_eq!(store.next_download(far).await.unwrap(), None);
        let row = store.downloads(10).await.unwrap().remove(0);
        assert_eq!((row.state, row.reason.as_deref()), (DownloadState::Failed, Some("gone")));
        assert!(row.finished.is_some() && row.attempts == 1, "{row:?}");

        let mut tx = store.write().await.unwrap();
        let opus = Some(DownloadFormat::Opus);
        assert_eq!(tx.ask_downloads(user, &[streamed], opus).await.unwrap(), 1, "asked again");
        tx.commit().await.unwrap();
        let again = Download { recording: streamed, attempts: 0, format: opus };
        assert_eq!(store.next_download(far).await.unwrap(), Some(again));
        let mut tx = store.write().await.unwrap();
        let path = format!("{}/A/1.opus", store.library_dirs().await.unwrap()[0].path);
        tx.download_filed(streamed, &path, Service::YouTubeMusic).await.unwrap();
        assert_eq!(tx.ask_downloads(user, &[streamed], None).await.unwrap(), 0, "its file is there already");
        tx.commit().await.unwrap();
        assert_eq!(store.filed_downloads().await.unwrap(), [(streamed, Some(owned))]);
        let mut tx = store.write().await.unwrap();
        tx.download_done(streamed).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.filed_downloads().await.unwrap(), []);
        // Its file's copy says where it came from (the owner, 2026-12-14: "the origin flag").
        let o = owned.raw();
        let came = sqlx::query!(
            r#"SELECT provenance AS "p!: String", service FROM copy WHERE recording_id = ? AND kind = 'local'"#,
            o
        )
        .fetch_one(store.reader())
        .await
        .unwrap();
        assert_eq!((came.p.as_str(), came.service.as_deref()), ("download", Some("ytmusic")));
        let row = store.downloads(10).await.unwrap().remove(0);
        assert_eq!((row.state, row.path.as_deref()), (DownloadState::Done, Some(path.as_str())), "where it went stays");
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.clear_downloads(DownloadState::Failed).await.unwrap(), 0);
        tx.commit().await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.forget_download(streamed).await.unwrap();
        assert!(tx.forget_download(streamed).await.is_err());
        tx.commit().await.unwrap();
    }
}
