//! Files that could go [G-135]: a song's lossy file where the same song is here in a lossless one. Only told, folder
//! by folder, as people keep files: nothing is deleted by chorus.

use std::collections::BTreeMap;

use chorus_domain::id::LibraryDirId;

use crate::browse::u32_of;
use crate::{Result, Store};

/// Two files whose lengths differ by more are not surely the same recording, whatever they were taken for.
const SAME_LENGTH_MS: i64 = 3_000;

/// A lossy file, and the lossless one that plays in its place.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SpareFile {
    #[sqlx(skip)]
    pub name: String,
    pub path: String,
    pub codec: String,
    pub bitrate_kbps: Option<i64>,
    pub size: i64,
    pub kept: String,
    pub kept_codec: String,
    dir: i64,
}

/// A folder with such files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpareFolder {
    pub folder: String,
    pub bytes: u64,
    /// Every sound file in it could go.
    pub whole: bool,
    pub files: Vec<SpareFile>,
}

/// What could go in all, and the folders it is most of.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Spares {
    pub files: u32,
    pub bytes: u64,
    pub folders: Vec<SpareFolder>,
}

impl Store {
    /// The lossy files whose song is here in a lossless file too, of the same length. One that somebody pinned,
    /// for a song or in a playlist, is wanted and left out. The `limit` folders that take most room, those that
    /// could go whole first.
    pub async fn spare_files(&self, limit: u32) -> Result<Spares> {
        let rows: Vec<SpareFile> = sqlx::query_as(
            "WITH filed AS MATERIALIZED (
               SELECT c.id, c.recording_id AS song, c.lossless, c.codec, c.bitrate_kbps, c.duration_ms, c.pick_rank,
                      f.dir_id AS dir, f.path, f.size
               FROM copy c JOIN file f ON f.id = c.file_id JOIN library_dir d ON d.id = f.dir_id
               WHERE c.kind = 'local' AND c.status = 'present' AND c.media = 'audio' AND c.segment_start_ms IS NULL
                 AND c.stream_index IS NULL AND d.role = 'library'),
             kept AS (
               SELECT *, row_number() OVER (PARTITION BY song ORDER BY pick_rank DESC, id) AS n
               FROM filed WHERE lossless = 1)
             SELECT s.dir, s.path, s.codec, s.bitrate_kbps, s.size, k.path AS kept, k.codec AS kept_codec
             FROM filed s JOIN kept k ON k.song = s.song AND k.n = 1
             WHERE s.lossless = 0 AND abs(s.duration_ms - k.duration_ms) <= ?1
               AND NOT EXISTS (SELECT 1 FROM copy_preference p WHERE p.copy_id = s.id)
               AND NOT EXISTS (SELECT 1 FROM playlist_entry e WHERE e.pinned_copy_id = s.id)
             ORDER BY s.dir, s.path",
        )
        .bind(SAME_LENGTH_MS)
        .fetch_all(self.reader())
        .await?;
        let mut found = Spares { files: u32::try_from(rows.len()).unwrap_or(u32::MAX), ..Spares::default() };
        let mut folders: BTreeMap<(i64, String), SpareFolder> = BTreeMap::new();
        for mut file in rows {
            let (folder, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
            let (folder, name) = (folder.to_owned(), name.to_owned());
            file.name = name;
            let bytes = u64::try_from(file.size).unwrap_or(0);
            found.bytes += bytes;
            let into = folders.entry((file.dir, folder.clone())).or_insert_with(|| SpareFolder {
                folder,
                bytes: 0,
                whole: false,
                files: Vec::new(),
            });
            into.bytes += bytes;
            into.files.push(file);
        }
        for ((dir, _), folder) in &mut folders {
            folder.whole =
                self.sounds_in(LibraryDirId::from_raw(*dir), &folder.folder).await? == u32_of_len(&folder.files);
        }
        found.folders = folders.into_values().collect();
        found.folders.sort_by_key(|f| (!f.whole, std::cmp::Reverse(f.bytes)));
        found.folders.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        Ok(found)
    }

    /// How many sound files lie in `folder` or under it.
    async fn sounds_in(&self, dir: LibraryDirId, folder: &str) -> Result<u32> {
        // '0' is the character after '/'.
        let (from, to) = if folder.is_empty() {
            (String::new(), "\u{10ffff}".to_owned())
        } else {
            (format!("{folder}/"), format!("{folder}0"))
        };
        let n: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM file WHERE dir_id = ? AND path >= ? AND path < ? AND kind = 'audio'
               AND missing_since IS NULL",
        )
        .bind(dir.raw())
        .bind(from)
        .bind(to)
        .fetch_one(self.reader())
        .await?;
        Ok(u32_of(n))
    }
}

fn u32_of_len(files: &[SpareFile]) -> u32 {
    u32::try_from(files.len()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::time::DurationMs;

    use crate::Store;
    use crate::testutil::{add_file, file, store};

    async fn add(store: &Store, path: &str, codec: Codec, secs: u64) -> i64 {
        let mut song = file(path, path, 1, codec);
        song.duration = Some(DurationMs(secs * 1000));
        add_file(store, &song).await.0.raw()
    }

    #[tokio::test]
    async fn a_lossy_file_beside_a_lossless_one_of_the_same_length_could_go() {
        let (store, _dir) = store().await;
        let kept = add(&store, "Flac/1.flac", Codec::Flac, 200).await;
        let same = add(&store, "Old/1.mp3", Codec::Mp3, 201).await;
        let mixed = add(&store, "Mixed/1.mp3", Codec::Mp3, 200).await;
        add(&store, "Mixed/only here.mp3", Codec::Mp3, 200).await;
        let longer = add(&store, "Longer/1.mp3", Codec::Mp3, 260).await;
        let pinned = add(&store, "Pinned/1.mp3", Codec::Mp3, 200).await;
        let mut tx = store.write().await.unwrap();
        let me = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), true).await.unwrap();
        for song in [same, mixed, longer, pinned] {
            sqlx::query("UPDATE copy SET recording_id = ?, track_id = NULL WHERE recording_id = ?")
                .bind(kept)
                .bind(song)
                .execute(tx.conn())
                .await
                .unwrap();
        }
        sqlx::query(
            "INSERT INTO copy_preference (user_id, recording_id, copy_id)
             SELECT ?, c.recording_id, c.id FROM copy c JOIN file f ON f.id = c.file_id WHERE f.path = 'Pinned/1.mp3'",
        )
        .bind(me.raw())
        .execute(tx.conn())
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let told = store.spare_files(10).await.unwrap();
        assert_eq!((told.files, told.bytes), (2, 2000));
        let folders: Vec<_> = told.folders.iter().map(|f| (f.folder.as_str(), f.whole, f.files.len())).collect();
        assert_eq!(folders, [("Old", true, 1), ("Mixed", false, 1)]);
        assert_eq!(
            (told.folders[0].files[0].name.as_str(), told.folders[0].files[0].kept.as_str()),
            ("1.mp3", "Flac/1.flac")
        );
        assert_eq!(store.spare_files(1).await.unwrap().folders.len(), 1);
    }
}
