//! Audio CDs the server copied (`disc`, DISCOVERY.md "Audio CDs") [G-483]: one row per disc, one per song's file.

use chorus_domain::asset::{OriginBy, Provenance};
use chorus_domain::change::Change;
use chorus_domain::id::{Id, LibraryDirId, ReleaseUid};
use chorus_domain::path::LibPath;
use chorus_domain::time::UnixMs;

use crate::catalog::wire;
use crate::{Result, Store, StoreError, WriteTx};

chorus_domain::wire_enum! {
    /// Where the copy of a disc stands.
    pub enum DiscState {
        /// Somebody wants it copied again, when it is next in a drive.
        Waiting = "waiting",
        Copying = "copying",
        Done = "done",
        Failed = "failed",
    }
}

/// A disc as its copying begins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDisc {
    /// MusicBrainz's disc id.
    pub disc_id: String,
    pub title: String,
    pub artist: String,
    /// The album it is, where MusicBrainz knows it.
    pub release_mbid: Option<String>,
    /// Where a person can tell MusicBrainz what it is.
    pub link: Option<String>,
    pub tracks: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscRow {
    pub id: i64,
    pub disc: NewDisc,
    pub state: DiscState,
    /// Its songs that came out as other people's copies did.
    pub verified: u32,
    /// The songs with places the drive couldn't read, which no other copy vouches for.
    pub damaged: Vec<u32>,
    pub trouble: Option<String>,
    /// When it was finished, else begun.
    pub at: UnixMs,
    /// Its album in the library.
    pub album: Option<ReleaseUid>,
}

/// The file made of one song.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscFile {
    pub track: u32,
    pub dir: LibraryDirId,
    /// Where it is now.
    pub path: LibPath,
    pub verified: bool,
    pub errors: u32,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    disc_id: String,
    state: String,
    title: String,
    artist: String,
    release_mbid: Option<String>,
    link: Option<String>,
    tracks: i64,
    trouble: Option<String>,
    at: i64,
    verified: i64,
    damaged: Option<String>,
    album: Option<String>,
}

fn count(n: i64) -> u32 {
    u32::try_from(n).unwrap_or(0)
}

impl Row {
    fn read(self) -> Result<DiscRow> {
        let damaged = self.damaged.unwrap_or_default();
        let mut damaged: Vec<u32> = damaged.split(',').filter_map(|n| n.parse().ok()).collect();
        damaged.sort_unstable();
        Ok(DiscRow {
            id: self.id,
            state: wire("disc", "state", self.state, DiscState::parse)?,
            disc: NewDisc {
                disc_id: self.disc_id,
                title: self.title,
                artist: self.artist,
                release_mbid: self.release_mbid,
                link: self.link,
                tracks: count(self.tracks),
            },
            verified: count(self.verified),
            damaged,
            trouble: self.trouble,
            at: UnixMs(self.at),
            album: self.album.map(|u| crate::browse::uid_of("release", u)).transpose()?,
        })
    }
}

const ROWS: &str = "SELECT d.id, d.disc_id, d.state, d.title, d.artist, d.release_mbid, d.link, d.tracks, d.trouble,
       coalesce(d.finished_at, d.started_at) AS at,
       (SELECT count(*) FROM disc_file f WHERE f.disc = d.id AND f.verified = 1) AS verified,
       (SELECT group_concat(f.track) FROM disc_file f WHERE f.disc = d.id AND f.verified = 0 AND f.errors > 0) AS damaged,
       (SELECT r.uuid FROM disc_file f JOIN copy c ON c.file_id = f.file_id JOIN track t ON t.id = c.track_id
        JOIN release r ON r.id = t.release_id WHERE f.disc = d.id ORDER BY f.track LIMIT 1) AS album
     FROM disc d";

impl WriteTx<'_> {
    /// A disc is being copied, for the first time or again. Its row.
    pub async fn disc_begun(&mut self, disc: &NewDisc) -> Result<i64> {
        let now = self.now().0;
        Ok(sqlx::query_scalar(
            "INSERT INTO disc (disc_id, state, title, artist, release_mbid, link, tracks, started_at)
             VALUES (?1, 'copying', ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (disc_id) DO UPDATE SET state = 'copying', title = excluded.title, artist = excluded.artist,
               release_mbid = excluded.release_mbid, link = excluded.link, tracks = excluded.tracks, trouble = NULL,
               started_at = excluded.started_at, finished_at = NULL
             RETURNING id",
        )
        .bind(&disc.disc_id)
        .bind(&disc.title)
        .bind(&disc.artist)
        .bind(&disc.release_mbid)
        .bind(&disc.link)
        .bind(i64::from(disc.tracks))
        .bind(now)
        .fetch_one(self.conn())
        .await?)
    }

    /// One of its songs is in its folder.
    pub async fn disc_filed(&mut self, disc: i64, file: &DiscFile) -> Result<()> {
        sqlx::query(
            "INSERT INTO disc_file (disc, track, dir_id, path, verified, errors) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (disc, track) DO UPDATE SET dir_id = excluded.dir_id, path = excluded.path,
               verified = excluded.verified, errors = excluded.errors, known = 0, file_id = NULL",
        )
        .bind(disc)
        .bind(i64::from(file.track))
        .bind(file.dir.raw())
        .bind(file.path.as_path().to_string_lossy().into_owned())
        .bind(file.verified)
        .bind(i64::from(file.errors))
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// It is copied, or `trouble` says why not.
    pub async fn disc_ended(&mut self, disc: i64, trouble: Option<&str>) -> Result<()> {
        sqlx::query(
            "UPDATE disc SET state = iif(?1 IS NULL, 'done', 'failed'), trouble = ?1, finished_at = ?2 WHERE id = ?3",
        )
        .bind(trouble)
        .bind(self.now().0)
        .bind(disc)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// The server stopped amid these: they wait to be in a drive again.
    pub async fn discs_broken_off(&mut self) -> Result<()> {
        sqlx::query("UPDATE disc SET state = 'waiting' WHERE state = 'copying'").execute(self.conn()).await?;
        Ok(())
    }

    /// Copy it once more when it is next in a drive. `false`: there is no such disc, or it is being copied now.
    pub async fn disc_again(&mut self, disc: i64) -> Result<bool> {
        let done = sqlx::query("UPDATE disc SET state = 'waiting' WHERE id = ? AND state <> 'copying'")
            .bind(disc)
            .execute(self.conn())
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Write down of the files scans have seen since that they are copies of a CD. How many there were.
    pub async fn disc_files_seen(&mut self) -> Result<u32> {
        let seen: Vec<(i64, i64, i64, bool)> = sqlx::query_as(
            "SELECT d.disc, d.track, f.id, d.verified FROM disc_file d
             JOIN file f ON f.dir_id = d.dir_id AND f.path = d.path WHERE d.known = 0",
        )
        .fetch_all(self.conn())
        .await?;
        for (disc, track, file, verified) in &seen {
            sqlx::query("UPDATE disc_file SET known = 1, file_id = ? WHERE disc = ? AND track = ?")
                .bind(file)
                .bind(disc)
                .bind(track)
                .execute(self.conn())
                .await?;
            let is = if *verified { Provenance::RipVerified } else { Provenance::Rip };
            let songs: Vec<i64> = sqlx::query_scalar(
                "UPDATE copy SET provenance = ?1, origin_by = ?2 WHERE file_id = ?3 AND origin_by <> ?4
                 RETURNING recording_id",
            )
            .bind(is.as_str())
            .bind(OriginBy::Download.as_str())
            .bind(file)
            .bind(OriginBy::Owner.as_str())
            .fetch_all(self.conn())
            .await?;
            for song in songs {
                self.record(Change::Assets { recording: Id::from_raw(song) });
            }
        }
        Ok(u32::try_from(seen.len()).unwrap_or(u32::MAX))
    }

    /// Remember how far off this kind of drive reads.
    pub async fn set_drive_offset(&mut self, model: &str, offset: i32) -> Result<()> {
        sqlx::query(
            "INSERT INTO disc_drive (model, samples) VALUES (?, ?)
             ON CONFLICT (model) DO UPDATE SET samples = excluded.samples",
        )
        .bind(model)
        .bind(offset)
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

impl Store {
    /// The discs copied, the last one first.
    pub async fn discs(&self, limit: u32) -> Result<Vec<DiscRow>> {
        let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{ROWS} ORDER BY at DESC, d.id DESC LIMIT ?")))
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?;
        rows.into_iter().map(Row::read).collect()
    }

    /// The disc with this MusicBrainz disc id, if it was ever copied here.
    pub async fn disc(&self, disc_id: &str) -> Result<Option<DiscRow>> {
        let row: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{ROWS} WHERE d.disc_id = ?")))
            .bind(disc_id)
            .fetch_optional(self.reader())
            .await?;
        row.map(Row::read).transpose()
    }

    /// The files made of a disc, where they are now.
    pub async fn disc_files(&self, disc: i64) -> Result<Vec<DiscFile>> {
        let rows: Vec<(i64, i64, String, bool, i64)> = sqlx::query_as(
            "SELECT d.track, coalesce(f.dir_id, d.dir_id), coalesce(f.path, d.path), d.verified, d.errors
             FROM disc_file d LEFT JOIN file f ON f.id = d.file_id WHERE d.disc = ? ORDER BY d.track",
        )
        .bind(disc)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|(track, dir, path, verified, errors)| {
                let bad = |_| StoreError::Corrupt { table: "disc_file", column: "path", value: path.clone() };
                Ok(DiscFile {
                    track: count(track),
                    dir: LibraryDirId::from_raw(dir),
                    path: LibPath::existing(&path).map_err(bad)?,
                    verified,
                    errors: count(errors),
                })
            })
            .collect()
    }

    /// Whether files of discs wait for a scan to see them, and whether one has.
    pub async fn disc_files_waiting(&self) -> Result<(bool, bool)> {
        Ok(sqlx::query_as(
            "SELECT count(*) > 0, count(f.id) > 0 FROM disc_file d
             LEFT JOIN file f ON f.dir_id = d.dir_id AND f.path = d.path WHERE d.known = 0",
        )
        .fetch_one(self.reader())
        .await?)
    }

    /// How far off this kind of drive reads, once it was found out.
    pub async fn drive_offset(&self, model: &str) -> Result<Option<i32>> {
        Ok(sqlx::query_scalar("SELECT samples FROM disc_drive WHERE model = ?")
            .bind(model)
            .fetch_optional(self.reader())
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{DIR, add_file, file, store};

    fn disc(id: char) -> NewDisc {
        NewDisc {
            disc_id: id.to_string().repeat(28),
            title: "Untrue".into(),
            artist: "Burial".into(),
            release_mbid: None,
            link: None,
            tracks: 2,
        }
    }

    fn song(track: u32, path: &str, verified: bool, errors: u32) -> DiscFile {
        DiscFile { track, dir: DIR, path: LibPath::existing(path).unwrap(), verified, errors }
    }

    #[tokio::test]
    async fn a_copied_disc_says_how_well_it_came_out() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let id = tx.disc_begun(&disc('a')).await.unwrap();
        tx.disc_filed(id, &song(1, "CDs/B/1.flac", true, 3)).await.unwrap();
        tx.disc_filed(id, &song(2, "CDs/B/2.flac", false, 1)).await.unwrap();
        assert!(!tx.disc_again(id).await.unwrap(), "it is being copied");
        tx.disc_ended(id, None).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.disc_files_waiting().await.unwrap(), (true, false));

        let (first, _) = add_file(&store, &file("CDs/B/1.flac", "Archangel", 1, Codec::Flac)).await;
        assert_eq!(store.disc_files_waiting().await.unwrap(), (true, true));
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.disc_files_seen().await.unwrap(), 1);
        tx.commit().await.unwrap();
        let is: (String, String) = sqlx::query_as("SELECT provenance, origin_by FROM copy WHERE recording_id = ?")
            .bind(first.raw())
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!((is.0.as_str(), is.1.as_str()), ("rip_verified", "download"));

        let kept = store.disc(&"a".repeat(28)).await.unwrap().unwrap();
        assert_eq!((kept.state, kept.verified, kept.damaged.as_slice()), (DiscState::Done, 1, &[2][..]));
        assert!(kept.album.is_some(), "the album the scan made of it");
        assert_eq!(store.disc_files(id).await.unwrap().len(), 2);

        // Copied again: the same row, and the old files are known until they are replaced.
        let mut tx = store.write().await.unwrap();
        assert!(tx.disc_again(id).await.unwrap());
        assert_eq!(tx.disc_begun(&disc('a')).await.unwrap(), id);
        tx.disc_ended(id, Some("the drive went away")).await.unwrap();
        tx.commit().await.unwrap();
        let all = store.discs(10).await.unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].state, all[0].trouble.as_deref()), (DiscState::Failed, Some("the drive went away")));
    }

    #[tokio::test]
    async fn a_disc_the_server_stopped_amid_waits_to_be_put_in_again() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let (left, done) = (tx.disc_begun(&disc('a')).await.unwrap(), tx.disc_begun(&disc('b')).await.unwrap());
        tx.disc_ended(done, None).await.unwrap();
        tx.discs_broken_off().await.unwrap();
        tx.commit().await.unwrap();
        let states: Vec<_> = store.discs(9).await.unwrap().iter().map(|d| (d.id, d.state)).collect();
        assert!(
            states.contains(&(left, DiscState::Waiting)) && states.contains(&(done, DiscState::Done)),
            "{states:?}"
        );
    }

    #[tokio::test]
    async fn a_drives_offset_is_kept_by_its_model() {
        let (store, _dir) = store().await;
        assert_eq!(store.drive_offset("BU40N").await.unwrap(), None);
        for offset in [6, -30] {
            let mut tx = store.write().await.unwrap();
            tx.set_drive_offset("BU40N", offset).await.unwrap();
            tx.commit().await.unwrap();
            assert_eq!(store.drive_offset("BU40N").await.unwrap(), Some(offset));
        }
    }
}
