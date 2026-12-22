//! What the playlist files need from the DB (chorus-services `playlist_files::sync` drives it):
//! the facts a file says about each entry, the files written and their hashes, and applying an
//! edit made to a file outside chorus back onto the entries.

use std::collections::HashMap;
use std::path::PathBuf;

use chorus_domain::change::Op;
use chorus_domain::id::{Id, LibraryDirId, PlaylistEntryId, PlaylistId, RecordingId, UserId};
use chorus_domain::playlist::{EntryHints, FileFormat, FileLocation, FilePlace, SortKey};
use chorus_domain::stream::StreamRef;

use crate::playlist::NewEntry;
use crate::{Result, Store, StoreError, WriteTx};

/// What a file says about a matched recording, beyond the entry's own hints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryFacts {
    pub uuid: String,
    pub mbid: Option<String>,
    pub isrc: Option<String>,
    /// A file to play, absolute on the server: a `Sync/` copy when there is one (devices play
    /// that tree), else any present local copy.
    pub file: Option<PathBuf>,
    /// A provider's stream of it, when it has one.
    pub stream: Option<StreamRef>,
    /// What the library calls it (from that copy's track), for the file's display lines.
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_ms: Option<u64>,
}

impl EntryFacts {
    /// What a new entry of this recording says about it, so files, other players and the
    /// unmatched view can still find the song if the library loses it.
    pub fn hints(&self) -> EntryHints {
        EntryHints {
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            duration_ms: self.duration_ms,
            recording_mbid: self.mbid.clone(),
            isrc: self.isrc.clone(),
            // A stream's URL finds it again; a file's path is the mirror's to write.
            location: self.file.is_none().then(|| self.stream.as_ref().map(StreamRef::location)).flatten(),
        }
    }
}

/// Where a playlist's files go: `Playlists/<owner>/<folders…>/<name>.<ext>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistPlace {
    pub uuid: String,
    pub owner: UserId,
    pub owner_name: String,
    pub folders: Vec<String>,
    pub name: String,
    pub revision: u64,
    /// An external playlist's origin (written back into its files as the playlist identifier).
    pub source_uri: Option<String>,
}

/// A file the DB knows it wrote (or imported).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistFileRow {
    pub location: FileLocation,
    pub playlist: PlaylistId,
    pub format: FileFormat,
    pub hash: [u8; 32],
    pub revision: u64,
}

/// One entry of a playlist as a file now has it, in the file's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Desired {
    /// An entry we wrote (its uuid was in the file).
    Keep(PlaylistEntryId),
    /// An entry added outside chorus, already matched by the caller.
    New(NewEntry),
}

/// What applying a file's edit changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditReport {
    pub added: u32,
    pub removed: u32,
    pub reordered: bool,
}

impl EditReport {
    pub const fn changed(self) -> bool {
        self.added > 0 || self.removed > 0 || self.reordered
    }
}

/// A `playlist_file` row as read.
struct RawFile {
    place: String,
    dir_id: Option<i64>,
    path: String,
    playlist_id: i64,
    format: String,
    hash: Vec<u8>,
    revision: i64,
}

fn file_row(r: RawFile) -> Result<PlaylistFileRow> {
    let bad = |column: &'static str, value: String| StoreError::Corrupt { table: "playlist_file", column, value };
    let RawFile { place, dir_id, path, playlist_id: playlist, format, hash, revision } = r;
    let place = FilePlace::parse(&place).ok_or_else(|| bad("place", place.clone()))?;
    let location = FileLocation::from_parts(place, dir_id.map(Id::from_raw), path.clone())
        .ok_or_else(|| bad("path", format!("{place}: {path}")))?;
    Ok(PlaylistFileRow {
        format: FileFormat::parse(&format).ok_or_else(|| bad("format", format.clone()))?,
        hash: hash.as_slice().try_into().map_err(|_| bad("hash", format!("{} bytes", hash.len())))?,
        location,
        playlist: Id::from_raw(playlist),
        revision: u64::try_from(revision).unwrap_or(0),
    })
}

/// [`Store::playlists_changed_since`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangedPlaylists {
    pub playlists: Vec<PlaylistId>,
    pub folders: bool,
}

impl ChangedPlaylists {
    pub const fn is_empty(&self) -> bool {
        self.playlists.is_empty() && !self.folders
    }
}

impl Store {
    /// The facts for each matched recording (missing ones are simply absent).
    pub async fn entry_facts(&self, recordings: &[RecordingId]) -> Result<HashMap<RecordingId, EntryFacts>> {
        let mut tracks = self.playable_tracks(recordings).await?;
        let ids: Vec<i64> = recordings.iter().map(|r| r.raw()).collect();
        let ids = crate::browse::id_list(&ids)?;
        let rows = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", r.uuid AS "uuid!: String",
                 (SELECT value FROM external_id WHERE recording_id = r.id AND namespace = 'mb' ORDER BY id LIMIT 1) AS "mbid?: String",
                 (SELECT value FROM external_id WHERE recording_id = r.id AND namespace = 'isrc' ORDER BY id LIMIT 1) AS "isrc?: String",
                 -- The file a playlist file names: a `Sync/` one first, deliberately unlike the
                 -- streaming pick (`copy.pick_rank`): devices get the Sync tree, and the playlist
                 -- file must name a file that exists there.
                 (SELECT d.path || '/' || f.path FROM track t JOIN copy c ON c.track_id = t.id JOIN file f ON f.id = c.file_id
                   JOIN library_dir d ON d.id = f.dir_id
                   WHERE t.recording_id = r.id AND c.kind = 'local' AND c.status = 'present' AND c.segment_start_ms IS NULL
                   ORDER BY (f.path LIKE 'Sync/%') DESC, c.bitrate_kbps DESC, c.id LIMIT 1) AS "path?: String",
                 (SELECT c.provider || ':' || c.provider_ref FROM copy c WHERE c.recording_id = r.id AND c.kind = 'remote' AND c.playable = 1
                   ORDER BY c.pick_rank DESC, c.id LIMIT 1) AS "stream?: String"
               FROM recording r WHERE r.id IN (SELECT value FROM json_each(?1))"#,
            ids
        )
        .fetch_all(self.reader())
        .await?;
        let facts = rows.into_iter().map(|row| {
            let recording = Id::from_raw(row.id);
            let (mut facts, track) = (
                EntryFacts {
                    uuid: row.uuid,
                    mbid: row.mbid,
                    isrc: row.isrc,
                    file: row.path.map(PathBuf::from),
                    stream: row.stream.and_then(|s| s.parse().ok()),
                    title: None,
                    artist: None,
                    album: None,
                    duration_ms: None,
                },
                tracks.remove(&recording),
            );
            if let Some(t) = track {
                facts.duration_ms = t.duration_ms;
                (facts.title, facts.artist, facts.album) = (Some(t.title), Some(t.artist), Some(t.album));
            }
            (recording, facts)
        });
        Ok(facts.collect())
    }

    pub async fn recording_by_uuid(&self, uuid: &str) -> Result<Option<RecordingId>> {
        let id = sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM recording WHERE uuid = ?"#, uuid)
            .fetch_optional(self.reader())
            .await?;
        Ok(id.map(Id::from_raw))
    }

    /// The recording a library file (`path` in directory `dir`) holds, when it holds exactly one
    /// (a whole-file copy). A path that names no file exactly is tried without (ASCII) case, when
    /// that finds one file only: playlists made on a phone's FAT card often differ from the
    /// library in case.
    pub async fn recording_at_path(&self, dir: LibraryDirId, path: &str) -> Result<Option<RecordingId>> {
        let dir = dir.raw();
        let exact = sqlx::query!(
            r#"SELECT f.id AS "file!: i64", t.recording_id AS "r!: i64" FROM file f JOIN copy c ON c.file_id = f.id JOIN track t ON t.id = c.track_id
               WHERE f.dir_id = ? AND f.path = ? LIMIT 2"#,
            dir,
            path
        )
        .fetch_all(self.reader())
        .await?;
        let rows: Vec<(i64, i64)> = if exact.is_empty() {
            sqlx::query!(
                r#"SELECT f.id AS "file!: i64", t.recording_id AS "r!: i64" FROM file f JOIN copy c ON c.file_id = f.id JOIN track t ON t.id = c.track_id
                   WHERE f.dir_id = ? AND f.path = ? COLLATE NOCASE LIMIT 2"#,
                dir,
                path
            )
            .fetch_all(self.reader())
            .await?
            .into_iter()
            .map(|r| (r.file, r.r))
            .collect()
        } else {
            exact.into_iter().map(|r| (r.file, r.r)).collect()
        };
        Ok(match rows.as_slice() {
            [(_, r)] => Some(Id::from_raw(*r)),
            _ => None,
        })
    }

    /// Where a playlist's files go, and its revision; `None` for no such playlist.
    pub async fn playlist_place(&self, playlist: PlaylistId) -> Result<Option<PlaylistPlace>> {
        let p = playlist.raw();
        let Some(row) = sqlx::query!(
            r#"SELECT p.uuid, p.owner_id, u.name AS owner_name, p.folder_id, p.name, p.revision, p.source_uri
               FROM playlist p JOIN user u ON u.id = p.owner_id WHERE p.id = ?"#,
            p
        )
        .fetch_optional(self.reader())
        .await?
        else {
            return Ok(None);
        };
        let mut folders = Vec::new();
        let mut at = row.folder_id;
        while let Some(f) = at {
            let r = sqlx::query!("SELECT parent_id, name FROM playlist_folder WHERE id = ?", f)
                .fetch_one(self.reader())
                .await?;
            folders.push(r.name);
            at = r.parent_id;
        }
        folders.reverse();
        Ok(Some(PlaylistPlace {
            uuid: row.uuid,
            owner: Id::from_raw(row.owner_id),
            owner_name: row.owner_name,
            folders,
            name: row.name,
            revision: u64::try_from(row.revision).unwrap_or(0),
            source_uri: row.source_uri,
        }))
    }

    /// The playlist whose own file is at this path in the playlist folder, compared without
    /// case (FAT phones fold it).
    pub async fn mirror_at_path_nocase(&self, path: &str) -> Result<Option<PlaylistId>> {
        let id = sqlx::query_scalar!(
            r#"SELECT playlist_id AS "id!: i64" FROM playlist_file
               WHERE place = 'playlist_dir' AND path = ? COLLATE NOCASE LIMIT 1"#,
            path
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(id.map(Id::from_raw))
    }

    /// `owner`'s external playlist from this source, if imported before.
    pub async fn playlist_by_source(&self, owner: UserId, source_uri: &str) -> Result<Option<PlaylistId>> {
        let o = owner.raw();
        let id = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM playlist WHERE owner_id = ? AND source_uri = ? ORDER BY id LIMIT 1"#,
            o,
            source_uri
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(id.map(Id::from_raw))
    }

    /// Every playlist that is also a file (the writer's sweep): not a guest's, who writes nothing to the
    /// library (design/GUESTS.md).
    pub async fn all_playlist_ids(&self) -> Result<Vec<PlaylistId>> {
        let ids = sqlx::query_scalar!(r#"SELECT p.id AS "id!: i64" FROM playlist p JOIN user u ON u.id = p.owner_id WHERE u.guest = 0 ORDER BY p.id"#)
            .fetch_all(self.reader())
            .await?;
        Ok(ids.into_iter().map(Id::from_raw).collect())
    }

    /// The playlists changed since `since` (a change number) that are also files. A change of their folders
    /// names none and may move any.
    pub async fn playlists_changed_since(&self, since: i64) -> Result<ChangedPlaylists> {
        let rows = sqlx::query!(
            // `+entity`: walk the change log from the cursor.
            r#"SELECT c.uid, p.id AS "id?: i64", u.guest AS "guest?: bool"
               FROM change c LEFT JOIN playlist p ON p.uuid = c.uid LEFT JOIN user u ON u.id = p.owner_id
               WHERE c.seq > ? AND +c.entity = 'playlist' GROUP BY c.uid"#,
            since
        )
        .fetch_all(self.reader())
        .await?;
        Ok(ChangedPlaylists {
            folders: rows.iter().any(|r| r.uid.is_none()),
            playlists: rows.iter().filter(|r| r.guest != Some(true)).filter_map(|r| r.id.map(Id::from_raw)).collect(),
        })
    }

    /// Whether a song, album or artist changed since `since` (a change number): the names and files
    /// playlist files tell may have.
    pub async fn library_changed_since(&self, since: i64) -> Result<bool> {
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM change WHERE seq > ? AND entity IN ('artist', 'release', 'recording', 'assets')) AS "b!: bool""#,
            since
        )
        .fetch_one(self.reader())
        .await?)
    }

    /// Every file chorus wrote, of every playlist.
    pub async fn mirror_files(&self) -> Result<Vec<PlaylistFileRow>> {
        let rows = sqlx::query_as!(
            RawFile,
            "SELECT place, dir_id, path, playlist_id, format, hash, revision FROM playlist_file ORDER BY playlist_id, path"
        )
        .fetch_all(self.reader())
        .await?;
        let rows: Vec<PlaylistFileRow> = rows.into_iter().map(file_row).collect::<Result<_>>()?;
        Ok(rows.into_iter().filter(|r| r.location.is_mirror()).collect())
    }

    /// The files written for one playlist.
    pub async fn playlist_files(&self, playlist: PlaylistId) -> Result<Vec<PlaylistFileRow>> {
        let p = playlist.raw();
        let rows = sqlx::query_as!(
            RawFile,
            r#"SELECT place, dir_id, path, playlist_id, format, hash, revision FROM playlist_file
               WHERE playlist_id = ? ORDER BY place, dir_id, path"#,
            p
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(file_row).collect()
    }

    /// The file recorded at a location, if any.
    pub async fn playlist_file_at(&self, at: &FileLocation) -> Result<Option<PlaylistFileRow>> {
        let (place, dir, path) = (at.place().as_str(), at.dir().map(Id::raw), at.path());
        let row = sqlx::query_as!(
            RawFile,
            r#"SELECT place, dir_id, path, playlist_id, format, hash, revision FROM playlist_file
               WHERE place = ? AND dir_id IS ? AND path = ?"#,
            place,
            dir,
            path
        )
        .fetch_optional(self.reader())
        .await?;
        row.map(file_row).transpose()
    }
}

impl WriteTx {
    /// Note a file as written (or read) at this revision with these bytes.
    pub async fn record_playlist_file(
        &mut self,
        at: &FileLocation,
        playlist: PlaylistId,
        format: FileFormat,
        hash: &[u8; 32],
        revision: u64,
    ) -> Result<()> {
        let (p, f, h, rev, now) = (
            playlist.raw(),
            format.as_str(),
            hash.as_slice(),
            i64::try_from(revision).unwrap_or(i64::MAX),
            self.now().0,
        );
        let (place, dir, path) = (at.place().as_str(), at.dir().map(Id::raw), at.path());
        // An update, then an insert: the unique key is an expression index (`ifnull(dir_id, 0)`).
        let updated = sqlx::query!(
            "UPDATE playlist_file SET playlist_id = ?1, format = ?2, hash = ?3, revision = ?4, synced_at = ?5
             WHERE place = ?6 AND dir_id IS ?7 AND path = ?8",
            p,
            f,
            h,
            rev,
            now,
            place,
            dir,
            path
        )
        .execute(self.conn())
        .await?;
        if updated.rows_affected() == 0 {
            sqlx::query!(
                "INSERT INTO playlist_file (place, dir_id, path, playlist_id, format, hash, revision, synced_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                place,
                dir,
                path,
                p,
                f,
                h,
                rev,
                now
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }

    /// Forget a file (it was removed, or the playlist moved and it was renamed away).
    pub async fn forget_playlist_file(&mut self, at: &FileLocation) -> Result<()> {
        let (place, dir, path) = (at.place().as_str(), at.dir().map(Id::raw), at.path());
        sqlx::query!("DELETE FROM playlist_file WHERE place = ? AND dir_id IS ? AND path = ?", place, dir, path)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// Make a playlist's entries what a file edited outside chorus says, as the owner: entries
    /// not named are removed, new ones added, and the order is the file's. Keys are rewritten
    /// only when the order changed, so an untouched file changes nothing.
    pub async fn apply_file_edit(&mut self, playlist: PlaylistId, desired: &[Desired]) -> Result<EditReport> {
        let p = playlist.raw();
        let owner: UserId = Id::from_raw(
            sqlx::query_scalar!("SELECT owner_id FROM playlist WHERE id = ?", p)
                .fetch_optional(self.conn())
                .await?
                .ok_or(StoreError::NotFound("playlist"))?,
        );
        let current = sqlx::query!(
            r#"SELECT id AS "id!: i64", sort_key FROM playlist_entry WHERE playlist_id = ? ORDER BY sort_key, id"#,
            p
        )
        .fetch_all(self.conn())
        .await?;
        let kept: std::collections::HashSet<i64> = desired
            .iter()
            .filter_map(|d| match d {
                Desired::Keep(e) => Some(e.raw()),
                Desired::New(_) => None,
            })
            .collect();
        let mut report = EditReport::default();
        let gone: Vec<PlaylistEntryId> =
            current.iter().filter(|r| !kept.contains(&r.id)).map(|r| Id::from_raw(r.id)).collect();
        report.removed = u32::try_from(self.remove_playlist_entries(owner, playlist, &gone).await?).unwrap_or(u32::MAX);
        // The order the file wants, against the order the kept entries already have.
        let before: Vec<i64> = current.iter().map(|r| r.id).filter(|id| kept.contains(id)).collect();
        let wanted: Vec<i64> = desired
            .iter()
            .filter_map(|d| match d {
                Desired::Keep(e) if kept.contains(&e.raw()) => Some(e.raw()),
                _ => None,
            })
            .collect();
        let has_new = desired.iter().any(|d| matches!(d, Desired::New(_)));
        if before == wanted && !has_new {
            return Ok(report);
        }
        report.reordered = before != wanted;
        // Rewrite every key in file order: simplest correct answer, and outside edits are rare.
        let keys = SortKey::run_after(None, desired.len());
        let (u, now) = (owner.raw(), self.now().0);
        let mut seen = std::collections::HashSet::new();
        for (d, key) in desired.iter().zip(&keys) {
            let k = key.as_str();
            match d {
                Desired::Keep(e) => {
                    let e = e.raw();
                    if seen.insert(e) {
                        sqlx::query!(
                            "UPDATE playlist_entry SET sort_key = ? WHERE id = ? AND playlist_id = ?",
                            k,
                            e,
                            p
                        )
                        .execute(self.conn())
                        .await?;
                    }
                }
                Desired::New(n) => {
                    let (uuid, rec, res) = (
                        crate::library::public_id(),
                        n.matched.recording().map(Id::raw),
                        n.matched.resolution().as_str(),
                    );
                    let hints = serde_json::to_string(&n.hints).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
                    sqlx::query!(
                        "INSERT INTO playlist_entry (uuid, playlist_id, sort_key, recording_id, hints, resolution, added_at, added_by)
                         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                        uuid,
                        p,
                        k,
                        rec,
                        hints,
                        res,
                        now,
                        u
                    )
                    .execute(self.conn())
                    .await?;
                    report.added += 1;
                }
            }
        }
        self.touched(playlist, Op::Upsert).await?;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::playlist::{EntryHints, EntryMatch};

    use super::*;
    use crate::playlist::Place;
    use crate::testutil::{DIR, add_file, file, store};

    #[tokio::test]
    async fn an_outside_edit_reorders_removes_and_adds_and_a_no_op_changes_nothing() {
        let (store, dir) = store().await;
        let mut recs = Vec::new();
        for (i, t) in ["A", "B", "C"].iter().enumerate() {
            recs.push(
                add_file(&store, &file(&format!("Sync/{i}.opus"), t, u32::try_from(i).unwrap() + 1, Codec::Opus))
                    .await
                    .0,
            );
        }
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let p = tx.create_playlist(owner, None, "Edited").await.unwrap();
        let new = |r| NewEntry { matched: EntryMatch::Resolved(r), hints: EntryHints::default() };
        let ids =
            tx.add_playlist_entries(owner, p, Place::End, &[new(recs[0]), new(recs[1]), new(recs[2])]).await.unwrap();
        tx.commit().await.unwrap();
        let rev = store.playlist_place(p).await.unwrap().unwrap().revision;

        let mut tx = store.write().await.unwrap();
        let same = [Desired::Keep(ids[0]), Desired::Keep(ids[1]), Desired::Keep(ids[2])];
        assert!(!tx.apply_file_edit(p, &same).await.unwrap().changed());
        tx.commit().await.unwrap();
        assert_eq!(store.playlist_place(p).await.unwrap().unwrap().revision, rev, "an untouched file is no edit");

        let hints = EntryHints { title: Some("Not in the library".into()), ..EntryHints::default() };
        let edit = [
            Desired::Keep(ids[2]),
            Desired::New(NewEntry { matched: EntryMatch::Unresolved, hints: hints.clone() }),
            Desired::Keep(ids[0]),
        ];
        let mut tx = store.write().await.unwrap();
        let report = tx.apply_file_edit(p, &edit).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(report, EditReport { added: 1, removed: 1, reordered: true });
        let got: Vec<_> =
            store.playlist_entries(owner, p).await.unwrap().into_iter().map(|e| (e.matched, e.hints)).collect();
        assert_eq!(
            got,
            [
                (EntryMatch::Resolved(recs[2]), EntryHints::default()),
                (EntryMatch::Unresolved, hints),
                (EntryMatch::Resolved(recs[0]), EntryHints::default()),
            ]
        );
        let facts = store.entry_facts(&recs).await.unwrap();
        assert_eq!(facts[&recs[0]].file, Some(dir.path().join("Sync/0.opus")), "absolute, in its directory");
        assert_eq!(store.recording_at_path(DIR, "Sync/1.opus").await.unwrap(), Some(recs[1]));
        let elsewhere = store.seed_library_dir("/elsewhere").await.unwrap();
        assert_eq!(store.recording_at_path(elsewhere, "Sync/1.opus").await.unwrap(), None, "scoped by directory");
        assert_eq!(store.recording_by_uuid(&facts[&recs[2]].uuid).await.unwrap(), Some(recs[2]));
    }

    #[tokio::test]
    async fn files_are_recorded_and_placed() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let f = tx.create_playlist_folder(owner, None, "Moods").await.unwrap();
        let sub = tx.create_playlist_folder(owner, Some(f), "Night").await.unwrap();
        let p = tx.create_playlist(owner, Some(sub), "Late").await.unwrap();
        let at = FileLocation::PlaylistDir("owner/Moods/Night/Late.m3u8".into());
        tx.record_playlist_file(&at, p, FileFormat::M3u8, &[7; 32], 0).await.unwrap();
        // The same path in a library folder is another file; recording again updates in place.
        let in_dir = FileLocation::LibraryDir(DIR, "owner/Moods/Night/Late.m3u8".into());
        tx.record_playlist_file(&in_dir, p, FileFormat::M3u8, &[8; 32], 0).await.unwrap();
        tx.record_playlist_file(&in_dir, p, FileFormat::M3u8, &[9; 32], 1).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.playlist_files(p).await.unwrap().len(), 2);
        assert_eq!(store.playlist_file_at(&in_dir).await.unwrap().map(|r| (r.hash, r.revision)), Some(([9; 32], 1)));
        assert_eq!(store.mirror_at_path_nocase("OWNER/moods/night/late.m3u8").await.unwrap(), Some(p));
        let place = store.playlist_place(p).await.unwrap().unwrap();
        assert_eq!(
            (place.owner_name.as_str(), place.folders.as_slice(), place.name.as_str()),
            ("owner", &["Moods".to_owned(), "Night".to_owned()][..], "Late")
        );
        let row = store.playlist_file_at(&at).await.unwrap().unwrap();
        assert_eq!((row.playlist, row.format, row.hash, row.revision), (p, FileFormat::M3u8, [7; 32], 0));
        let mut tx = store.write().await.unwrap();
        tx.delete_playlist(owner, p).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.playlist_file_at(&at).await.unwrap(), None, "files go with the playlist");
    }
}
