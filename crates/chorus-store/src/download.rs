//! Streamed songs on their way into the library as files (`download`, DISCOVERY.md §7 "Owning a
//! song"). One row per song and library, whoever asked; the file itself is indexed by a scan like any other.

use std::collections::{HashMap, HashSet};

use chorus_domain::asset::{OriginBy, Provenance, Service};
use chorus_domain::change::Change;
use chorus_domain::download::DownloadFormat;
use chorus_domain::entity::{Recording, Release};
use chorus_domain::id::{Id, LibraryDirId, LibraryId, UserId};
use chorus_domain::path::LibPath;
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_domain::time::UnixMs;

use crate::catalog::wire;
use crate::{PlaySource, PlayableFile, Result, Store, StoreError, TrackRow, WriteTx};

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
    /// The library it goes into.
    pub library: LibraryId,
    pub recording: Id<Recording>,
    /// How often it was tried.
    pub attempts: u32,
    /// What it is made as; `None`: the server's setting.
    pub format: Option<DownloadFormat>,
}

/// Where a download's file was put, and the service its audio came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiledAt {
    pub dir: LibraryDirId,
    /// In `dir`, as a scan names it: how the file the scan indexed is known to be this one.
    pub file: LibPath,
    /// The whole path, for the history.
    pub path: String,
    /// `None`: it is a copy of another library's file, whose folder says what it is.
    pub service: Option<Service>,
}

/// A download whose file waits for a scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filed {
    pub song: Id<Recording>,
    pub path: String,
    /// The recording a scan made of its file; `None`: not scanned yet.
    pub found: Option<Id<Recording>>,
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

/// What else is known of a listed download.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DownloadFacts {
    /// Where its audio came from, or will.
    pub from: Option<ProviderId>,
    /// Who asked, by name.
    pub by: Option<String>,
    /// The file's bytes, once the library has it.
    pub size: Option<u64>,
}

/// A stored format name; anything else reads as the server's setting.
fn format_of(stored: Option<&str>) -> Option<DownloadFormat> {
    stored.and_then(DownloadFormat::parse)
}

impl WriteTx {
    /// Ask for these songs, made as `format` (`None`: the server's setting when their turn
    /// comes); those with a file here already are left out, failed ones are tried again (at once,
    /// when they waited for another try). How many wait now because of it.
    pub async fn ask_downloads(
        &mut self,
        user: UserId,
        songs: &[Id<Recording>],
        format: Option<DownloadFormat>,
    ) -> Result<u32> {
        let library = self.library_of(user).await?;
        self.ask_downloads_into(library, user, songs, format).await
    }

    /// [`Self::ask_downloads`] into `library`, whoever's it is.
    pub async fn ask_downloads_into(
        &mut self,
        library: LibraryId,
        user: UserId,
        songs: &[Id<Recording>],
        format: Option<DownloadFormat>,
    ) -> Result<u32> {
        let library = library.raw();
        let (user, now, format) = (user.raw(), self.now().0, format.map(DownloadFormat::as_str));
        let mut asked = 0;
        for song in songs {
            let song = song.raw();
            let done = sqlx::query(
                "INSERT INTO download (library_id, recording_id, user_id, state, attempts, next_at, asked_at, format)
                 SELECT ?5, id, ?1, 'waiting', 0, ?2, ?2, ?4 FROM recording WHERE id = ?3
                   AND NOT EXISTS (SELECT 1 FROM copy c JOIN file f ON f.id = c.file_id JOIN library_dir d ON d.id = f.dir_id
                                    WHERE c.recording_id = ?3 AND c.kind = 'local' AND c.status = 'present' AND d.library_id = ?5)
                   AND EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = ?3 AND c.kind IN ('remote', 'local') AND c.status = 'present')
                 ON CONFLICT (library_id, recording_id) DO UPDATE SET user_id = excluded.user_id, state = 'waiting', attempts = 0, reason = NULL, path = NULL,
                   dir_id = NULL, file_path = NULL, service = NULL,
                   next_at = excluded.next_at, asked_at = excluded.asked_at, format = excluded.format,
                   finished_at = NULL
                 WHERE state IN ('failed','done') OR (state = 'waiting' AND attempts > 0)",
            )
            .bind(user)
            .bind(now)
            .bind(song)
            .bind(format)
            .bind(library)
            .execute(self.conn())
            .await?;
            asked += u32::try_from(done.rows_affected()).unwrap_or(u32::MAX);
        }
        if asked > 0 {
            self.touch_downloads();
        }
        Ok(asked)
    }

    /// `user` loved this song: own it too, when they chose that (`like_owns`) and may add files.
    pub async fn own_loved(&mut self, user: UserId, song: Id<Recording>) -> Result<()> {
        let u = user.raw();
        let wished: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM user_setting s JOIN user u ON u.id = s.user_id
                            WHERE s.user_id = ? AND s.key = 'like_owns' AND s.value = 'true'
                              AND u.guest = 0 AND u.library_id IS NOT NULL
                              AND (u.is_admin = 1 OR u.curator = 1 OR u.library_id <> (SELECT min(id) FROM library)))",
        )
        .bind(u)
        .fetch_one(self.conn())
        .await?;
        if wished {
            self.ask_downloads(user, &[song], None).await?;
        }
        Ok(())
    }

    /// Its file is in its folder. `false`: nobody waits for it any more (it was taken off the list
    /// while its file was being written), so the caller removes the file.
    pub async fn download_filed(&mut self, song: Id<Recording>, at: &FiledAt) -> Result<bool> {
        let library = self.library().await?.raw();
        let (song, now, service) = (song.raw(), self.now().0, at.service.map(Service::as_str));
        let (dir, file, path) = (at.dir.raw(), crate::library::path_str(&at.file)?, at.path.as_str());
        let done = sqlx::query(
            "UPDATE download SET state = 'filed', path = ?, dir_id = ?, file_path = ?, service = ?, next_at = NULL,
               reason = NULL, finished_at = ?
             WHERE recording_id = ? AND library_id = ? AND state = 'waiting'",
        )
        .bind(path)
        .bind(dir)
        .bind(file)
        .bind(service)
        .bind(now)
        .bind(song)
        .bind(library)
        .execute(self.conn())
        .await?;
        self.touch_downloads();
        Ok(done.rows_affected() > 0)
    }

    /// The library has it. The copy a scan made of its file is a download from the service it
    /// streamed from, whatever its folder's name says, and later scans leave that alone
    /// ([`OriginBy::Download`]); an origin the owner set stays. Where it went stays, for the history.
    pub async fn download_done(&mut self, song: Id<Recording>) -> Result<()> {
        let (library, song) = (self.library().await?.raw(), song.raw());
        let copies: Vec<(i64, i64, String, String)> = sqlx::query_as(
            "SELECT c.id, c.recording_id, c.origin_by, d.service
               FROM download d
               JOIN file f ON f.dir_id = d.dir_id AND f.path = d.file_path
               JOIN copy c ON c.file_id = f.id AND c.segment_start_ms IS NULL
               WHERE d.recording_id = ? AND d.library_id = ? AND d.service IS NOT NULL",
        )
        .bind(song)
        .bind(library)
        .fetch_all(self.conn())
        .await?;
        let (provenance, by) = (Provenance::Download.as_str(), OriginBy::Download.as_str());
        for (id, recording, origin_by, service) in copies {
            if !wire("copy", "origin_by", origin_by, OriginBy::parse)?.yields_to(OriginBy::Download) {
                continue;
            }
            sqlx::query!(
                "UPDATE copy SET provenance = ?, service = coalesce(?, service), origin_by = ? WHERE id = ?",
                provenance,
                service,
                by,
                id
            )
            .execute(self.conn())
            .await?;
            self.record(Change::Assets { recording: Id::from_raw(recording) });
        }
        sqlx::query("UPDATE download SET state = 'done' WHERE recording_id = ? AND library_id = ?")
            .bind(song)
            .bind(library)
            .execute(self.conn())
            .await?;
        self.touch_downloads();
        Ok(())
    }

    /// It didn't work: again at `next`, or never by itself.
    pub async fn download_failed(&mut self, song: Id<Recording>, reason: &str, next: Option<UnixMs>) -> Result<()> {
        let (library, now) = (self.library().await?.raw(), self.now().0);
        sqlx::query(
            "UPDATE download SET state = iif(?1 IS NULL, 'failed', 'waiting'), attempts = attempts + 1, next_at = ?1,
               reason = ?2, finished_at = ?4 WHERE recording_id = ?3 AND library_id = ?5",
        )
        .bind(next.map(|n| n.0))
        .bind(reason)
        .bind(song.raw())
        .bind(now)
        .bind(library)
        .execute(self.conn())
        .await?;
        self.touch_downloads();
        Ok(())
    }

    /// Its provider isn't asked before `until`: it waits, and this was no try.
    pub async fn download_put_off(&mut self, song: Id<Recording>, reason: &str, until: UnixMs) -> Result<()> {
        let library = self.library().await?.raw();
        sqlx::query("UPDATE download SET next_at = ?, reason = ? WHERE recording_id = ? AND library_id = ?")
            .bind(until.0)
            .bind(reason)
            .bind(song.raw())
            .bind(library)
            .execute(self.conn())
            .await?;
        self.touch_downloads();
        Ok(())
    }

    /// Take a download off the list. A file in the library stays. A filed one is refused: without
    /// its row, the scan would take its file for another song.
    pub async fn forget_download(&mut self, song: Id<Recording>) -> Result<()> {
        let library = self.library().await?.raw();
        let state: String = sqlx::query_scalar("SELECT state FROM download WHERE recording_id = ? AND library_id = ?")
            .bind(song.raw())
            .bind(library)
            .fetch_optional(self.conn())
            .await?
            .ok_or(StoreError::NotFound("download"))?;
        if DownloadState::parse(&state) == Some(DownloadState::Filed) {
            return Err(StoreError::Refused(
                "its file is there already and joins the library with the next scan".into(),
            ));
        }
        sqlx::query("DELETE FROM download WHERE recording_id = ? AND library_id = ?")
            .bind(song.raw())
            .bind(library)
            .execute(self.conn())
            .await?;
        self.touch_downloads();
        Ok(())
    }

    /// Take every download in `state` off the list (the history's "Clear"). How many went.
    pub async fn clear_downloads(&mut self, state: DownloadState) -> Result<u32> {
        let library = self.library().await?.raw();
        let done = sqlx::query("DELETE FROM download WHERE state = ? AND library_id = ?")
            .bind(state.as_str())
            .bind(library)
            .execute(self.conn())
            .await?;
        self.touch_downloads();
        Ok(u32::try_from(done.rows_affected()).unwrap_or(u32::MAX))
    }
}

impl Store {
    /// How many discs an edition has, as far as the library knows: the highest one a track of it is on.
    pub async fn disc_count(&self, release: Id<Release>) -> Result<Option<u32>> {
        let id = release.raw();
        let last = sqlx::query_scalar!(r#"SELECT MAX(position) AS "n: i64" FROM medium WHERE release_id = ?"#, id)
            .fetch_one(self.reader())
            .await?;
        Ok(last.and_then(|n| u32::try_from(n).ok()))
    }

    /// Where the downloads of an album are, in any of its editions: those here, and those a scan has yet to
    /// see.
    pub async fn album_downloads(&self, release: Id<Release>) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "WITH album AS (SELECT t.id, t.recording_id FROM release a
                            JOIN release r ON r.release_group_id = a.release_group_id
                            JOIN track t ON t.release_id = r.id WHERE a.id = ?1)
             SELECT f.path FROM album t JOIN copy c ON c.track_id = t.id AND c.origin_by = 'download'
               JOIN file f ON f.id = c.file_id WHERE f.missing_since IS NULL
             UNION
             SELECT d.file_path FROM album t JOIN download d ON d.recording_id = t.recording_id
               WHERE d.state = 'filed' AND d.file_path IS NOT NULL",
        )
        .bind(release.raw())
        .fetch_all(self.reader())
        .await?)
    }

    /// The files chorus downloaded itself.
    pub async fn downloaded_files(&self) -> Result<HashSet<i64>> {
        let files: Vec<i64> =
            sqlx::query_scalar("SELECT file_id FROM copy WHERE origin_by = 'download' AND file_id IS NOT NULL")
                .fetch_all(self.reader())
                .await?;
        Ok(files.into_iter().collect())
    }

    /// The song a file is, on its album.
    pub async fn track_of_file(&self, file: i64) -> Result<Option<TrackRow>> {
        let track: Option<i64> = sqlx::query_scalar(
            "SELECT track_id FROM copy WHERE file_id = ? AND segment_start_ms IS NULL AND track_id IS NOT NULL LIMIT 1",
        )
        .bind(file)
        .fetch_optional(self.reader())
        .await?;
        let Some(track) = track else { return Ok(None) };
        Ok(self.track_rows(&[track]).await?.pop())
    }

    /// The name a person gave a song, which its tracks don't say.
    pub async fn title_by_hand(&self, song: Id<Recording>) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT text FROM recording_alias WHERE recording_id = ? AND is_primary = 1 AND source = 'user' LIMIT 1",
        )
        .bind(song.raw())
        .fetch_optional(self.reader())
        .await?)
    }

    /// Whether the index has a file at this path, missing ones too.
    pub async fn knows_file(&self, dir: LibraryDirId, file: &LibPath) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM file WHERE dir_id = ? AND path = ?)")
            .bind(dir.raw())
            .bind(crate::library::path_str(file)?)
            .fetch_one(self.reader())
            .await?)
    }

    /// The streams a song has here, the one that plays first.
    pub async fn streams_of_song(&self, song: Id<Recording>) -> Result<Vec<StreamRef>> {
        let copies: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM copy WHERE recording_id = ? AND kind = 'remote' AND playable = 1 ORDER BY pick_rank DESC, id",
        )
        .bind(song.raw())
        .fetch_all(self.reader())
        .await?;
        let mut out = Vec::new();
        for copy in copies {
            if let Some(PlaySource::Stream(s)) = self.copy_source(Id::from_raw(copy)).await? {
                out.push(s.stream);
            }
        }
        Ok(out)
    }

    /// The song whose turn it is, the longest waiting first.
    pub async fn next_download(&self, now: UnixMs) -> Result<Option<Download>> {
        let row: Option<(i64, i64, i64, Option<String>)> = sqlx::query_as(
            "SELECT library_id, recording_id, attempts, format
             FROM download WHERE next_at <= ? ORDER BY next_at, id LIMIT 1",
        )
        .bind(now.0)
        .fetch_optional(self.reader())
        .await?;
        Ok(row.map(|(library, song, attempts, format)| Download {
            library: Id::from_raw(library),
            recording: Id::from_raw(song),
            attempts: u32::try_from(attempts).unwrap_or(u32::MAX),
            format: format_of(format.as_deref()),
        }))
    }

    /// The files other libraries than the one reads are kept to here have of a song, whole ones, the best first, each
    /// with its length.
    pub async fn files_elsewhere(&self, song: Id<Recording>) -> Result<Vec<(PlayableFile, Option<u64>)>> {
        let Some(library) = crate::current_library() else { return Ok(Vec::new()) };
        crate::own_library::over_all(async {
            let copies: Vec<(i64, Option<i64>)> = sqlx::query_as(
                "SELECT c.id, c.duration_ms FROM copy c JOIN file f ON f.id = c.file_id JOIN library_dir d ON d.id = f.dir_id
                 WHERE c.recording_id = ? AND c.kind = 'local' AND c.playable = 1 AND c.segment_start_ms IS NULL
                   AND d.library_id <> ? ORDER BY c.pick_rank DESC, c.id",
            )
            .bind(song.raw())
            .bind(library.raw())
            .fetch_all(self.reader())
            .await?;
            let mut out = Vec::new();
            for (copy, ms) in copies {
                if let Some(PlaySource::File(file)) = self.copy_source(Id::from_raw(copy)).await? {
                    out.push((file, ms.and_then(|ms| u64::try_from(ms).ok())));
                }
            }
            Ok(out)
        })
        .await
    }

    /// A song as its tracks name it, whoever has it: to name a file that is being made of it.
    pub async fn track_anywhere(&self, song: Id<Recording>) -> Result<Option<TrackRow>> {
        Ok(crate::own_library::over_all(self.playable_tracks(&[song])).await?.remove(&song))
    }

    /// Whether this song is on the list of downloads.
    pub async fn is_downloading(&self, song: Id<Recording>) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM download WHERE recording_id = ?)")
            .bind(song.raw())
            .fetch_one(self.reader())
            .await?)
    }

    /// The downloads whose file waits for a scan, or was just found by one.
    pub async fn filed_downloads(&self) -> Result<Vec<Filed>> {
        let rows = sqlx::query!(
            r#"SELECT d.recording_id AS "song!: i64", d.path AS "path!: String",
                      (SELECT c.recording_id FROM file f JOIN copy c ON c.file_id = f.id
                       WHERE f.dir_id = d.dir_id AND f.path = d.file_path) AS "found: i64"
               FROM download d WHERE d.state = 'filed'"#
        )
        .fetch_all(self.reader())
        .await?;
        let filed = rows.into_iter().map(|r| Filed {
            song: Id::from_raw(r.song),
            path: r.path,
            found: r.found.map(Id::from_raw),
        });
        Ok(filed.collect())
    }

    /// [`DownloadFacts`] of the downloads on the list.
    pub async fn download_facts(&self) -> Result<HashMap<Id<Recording>, DownloadFacts>> {
        type Row = (i64, Option<String>, Option<String>, Option<i64>);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT d.recording_id,
                    coalesce(d.service, (SELECT c.provider FROM copy c WHERE c.recording_id = d.recording_id
                       AND c.kind = 'remote' AND c.status = 'present' ORDER BY c.pick_rank DESC, c.id LIMIT 1)),
                    u.name, f.size
             FROM download d
             LEFT JOIN user u ON u.id = d.user_id
             LEFT JOIN file f ON f.dir_id = d.dir_id AND f.path = d.file_path",
        )
        .fetch_all(self.reader())
        .await?;
        let facts = rows.into_iter().map(|(song, from, by, size)| {
            let from = from.as_deref().and_then(ProviderId::parse);
            (Id::from_raw(song), DownloadFacts { from, by, size: size.and_then(|s| u64::try_from(s).ok()) })
        });
        Ok(facts.collect())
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
    use crate::testutil::{DIR, add_file, artist, file, store};

    #[tokio::test]
    async fn an_editions_discs_are_counted_by_its_last() {
        let (store, _dir) = store().await;
        for (path, disc) in [("A/1.opus", 1), ("A/2.opus", 2)] {
            let mut f = file(path, path, 1, Codec::Opus);
            f.tags.disc = Some(disc);
            let (song, _) = add_file(&store, &f).await;
            let album = store.playable_tracks(&[song]).await.unwrap()[&song].album_id;
            assert_eq!(store.disc_count(album).await.unwrap(), Some(disc));
        }
        assert_eq!(store.disc_count(Id::from_raw(999)).await.unwrap(), None);
    }

    /// An album's downloads are found before and after a scan; the owner's own files are none.
    #[tokio::test]
    async fn an_albums_downloads_are_known() {
        let (store, _dir) = store().await;
        let (song, track) = add_file(&store, &file("YTMusic/U/Untrue/1.opus", "One", 1, Codec::Opus)).await;
        let (other, _) = add_file(&store, &file("Rips/U/2.opus", "Two", 2, Codec::Opus)).await;
        let album = store.track(track).await.unwrap().unwrap().album_id;
        assert_eq!(store.album_downloads(album).await.unwrap(), Vec::<String>::new());
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap().raw();
        for song in [song, other] {
            sqlx::query(
                "INSERT INTO download (recording_id, user_id, state, next_at, asked_at) VALUES (?, ?, 'waiting', 0, 0)",
            )
            .bind(song.raw())
            .bind(user)
            .execute(tx.conn())
            .await
            .unwrap();
        }
        assert!(tx.download_filed(song, &filed_at("YTMusic/U/Untrue/1.opus", Service::YouTubeMusic)).await.unwrap());
        tx.download_done(song).await.unwrap();
        assert!(tx.download_filed(other, &filed_at("YouTube/U/Untrue/2.opus", Service::YouTube)).await.unwrap());
        tx.commit().await.unwrap();
        let mut at = store.album_downloads(album).await.unwrap();
        at.sort();
        assert_eq!(at, ["YTMusic/U/Untrue/1.opus", "YouTube/U/Untrue/2.opus"]);
        let mine = store.downloaded_files().await.unwrap();
        assert_eq!(mine.len(), 1);
        for f in mine {
            assert_eq!(store.track_of_file(f).await.unwrap().unwrap().recording, song);
        }
        assert!(store.knows_file(DIR, &LibPath::existing("Rips/U/2.opus").unwrap()).await.unwrap());
        assert!(!store.knows_file(DIR, &LibPath::existing("Rips/U/3.opus").unwrap()).await.unwrap());
    }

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
                explicit: false,
            })
            .await
            .unwrap()
            .recording;
        tx.own_loved(user, streamed).await.unwrap();
        assert_eq!(tx.ask_downloads(user, &[owned, streamed], None).await.unwrap(), 1, "a love alone didn't ask");
        assert_eq!(tx.ask_downloads(user, &[streamed], None).await.unwrap(), 0, "it waits already");
        tx.download_failed(streamed, "busy", Some(UnixMs(i64::MAX))).await.unwrap();
        assert_eq!(tx.ask_downloads(user, &[streamed], None).await.unwrap(), 1, "tried at once when asked");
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
        let by = async || store.download_facts().await.unwrap().remove(&streamed).unwrap().by;
        assert_eq!(by().await.as_deref(), Some("me"));
        let mut tx = store.write().await.unwrap();
        let other = tx.create_user(&chorus_domain::user::UserName::parse("other").unwrap(), false).await.unwrap();
        assert_eq!(tx.ask_downloads(other, &[streamed], opus).await.unwrap(), 0, "it waits already");
        tx.commit().await.unwrap();
        assert_eq!(by().await.as_deref(), Some("me"), "who asked first");
        let mut tx = store.write().await.unwrap();
        tx.download_failed(streamed, "gone", None).await.unwrap();
        assert_eq!(tx.ask_downloads(other, &[streamed], opus).await.unwrap(), 1);
        tx.commit().await.unwrap();
        assert_eq!(by().await.as_deref(), Some("other"), "who asked again after it failed");
        let again = Download { library: Id::from_raw(1), recording: streamed, attempts: 0, format: opus };
        assert_eq!(store.next_download(far).await.unwrap(), Some(again));
        let mut tx = store.write().await.unwrap();
        let at = filed_at("A/1.opus", Service::YouTubeMusic);
        assert!(tx.download_filed(streamed, &at).await.unwrap());
        assert!(tx.forget_download(streamed).await.is_err(), "its file waits for the scan");
        assert_eq!(tx.ask_downloads(user, &[streamed], None).await.unwrap(), 0, "its file is there already");
        tx.commit().await.unwrap();
        let filed = Filed { song: streamed, path: at.path.clone(), found: Some(owned) };
        assert_eq!(store.filed_downloads().await.unwrap(), [filed]);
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
        assert_eq!(
            (row.state, row.path.as_deref()),
            (DownloadState::Done, Some(at.path.as_str())),
            "where it went stays"
        );
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.clear_downloads(DownloadState::Failed).await.unwrap(), 0);
        tx.commit().await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.forget_download(streamed).await.unwrap();
        assert!(tx.forget_download(streamed).await.is_err());
        assert!(!tx.download_filed(streamed, &at).await.unwrap(), "cancelled meanwhile: its file is nobody's");
        tx.commit().await.unwrap();
    }

    /// `file` in the test store's library; `path` is spelled as through a link to it: the match must
    /// not depend on that text.
    fn filed_at(file: &str, service: Service) -> FiledAt {
        FiledAt {
            dir: DIR,
            file: LibPath::existing(file).unwrap(),
            path: format!("/linked/{file}"),
            service: Some(service),
        }
    }

    /// Review 2026-12-15 (watcher-origin B1, R4, R5): a stream downloaded into a folder that reads
    /// as a purchase is a download, stays one over later scans, and clients hear of it; an origin
    /// the owner set is not touched.
    #[tokio::test]
    async fn a_downloads_origin_is_its_own_record_and_no_scan_takes_it_back() {
        let (store, _dir) = store().await;
        let (song, _) = add_file(&store, &file("Bandcamp/A/B/1.mp3", "One", 1, Codec::Mp3)).await;
        let raw = song.raw();
        let origin = async || {
            let r = sqlx::query!(
                r#"SELECT id AS "id!: i64", provenance AS "p!: String", service, origin_by AS "by!: String"
                   FROM copy WHERE recording_id = ?"#,
                raw
            )
            .fetch_one(store.reader())
            .await
            .unwrap();
            (r.id, r.p, r.service, r.by)
        };
        let (copy, p, ..) = origin().await;
        assert_eq!(p, "purchase", "what the folder alone says");

        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap().raw();
        sqlx::query!(
            "INSERT INTO download (recording_id, user_id, state, next_at, asked_at) VALUES (?, ?, 'waiting', 0, 0)",
            raw,
            user
        )
        .execute(tx.conn())
        .await
        .unwrap();
        assert!(tx.download_filed(song, &filed_at("Bandcamp/A/B/1.mp3", Service::Bandcamp)).await.unwrap());
        tx.commit().await.unwrap();
        let me = UserId::from_raw(user);
        let before = *store.subscribe().borrow();
        let mut tx = store.write().await.unwrap();
        tx.download_done(song).await.unwrap();
        tx.commit().await.unwrap();
        assert_ne!(store.waiting_since(me, before).await.unwrap(), crate::Waiting::Nothing, "synced clients are told");
        let downloaded = (copy, "download".to_owned(), Some("bandcamp".to_owned()), "download".to_owned());
        assert_eq!(origin().await, downloaded);
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.settle_origins(DIR).await.unwrap(), 0);
        tx.commit().await.unwrap();
        assert_eq!(origin().await, downloaded, "a later scan leaves it");

        let mut tx = store.write().await.unwrap();
        let edit = crate::Edit::CopyService(Id::from_raw(copy), Some(Service::Qobuz));
        tx.edit(&edit, &crate::Actor::Auto).await.unwrap();
        tx.download_done(song).await.unwrap();
        tx.settle_origins(DIR).await.unwrap();
        tx.commit().await.unwrap();
        let (_, _, service, by) = origin().await;
        assert_eq!((service.as_deref(), by.as_str()), (Some("qobuz"), "owner"), "the owner's word beats both");
    }
}
