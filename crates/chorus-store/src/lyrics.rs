//! Lyrics versions (`lyrics`), as the scan and the providers write them (docs/design/LYRICS.md).
//!
//! Local versions hang off a `file` row: an **embedded** version off its audio file (replaced
//! whenever the file is re-read), a **sidecar** version off the `.lrc` file's own row of kind
//! `lyrics` (replaced when the sidecar or its song is re-read, deleted with the row when a
//! complete walk no longer sees it). Fetched versions (LRCLIB) hang off the recording only.
//! The stored body is the source's normalised text; `sync` and `format` come from
//! [`Version`], so they always agree with it. Every write records `Assets` for the recording:
//! its lyrics are part of what a client caches about it.

use std::collections::{BTreeSet, HashSet};

use chorus_domain::asset::FileKind;
use chorus_domain::change::Change;
use chorus_domain::entity::Recording;
use chorus_domain::id::Id;
use chorus_domain::lyrics::{Language, LookupOutcome, LyricsKind, LyricsSource, Version};
use chorus_domain::path::LibPath;
use chorus_domain::time::UnixMs;

use crate::library::{FileFingerprint, path_str, public_id};
use crate::scan::ScanId;
use crate::{Result, Store, StoreError, WriteTx};

/// One stored version, as read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredLyrics {
    /// Its public id.
    pub uuid: String,
    pub kind: LyricsKind,
    pub language: Option<Language>,
    pub source: LyricsSource,
    /// An adjustment on top of the text's own `[offset:]` (0 from every source today).
    pub offset_ms: i64,
    /// The normalised source text; parse it with `chorus_domain::lyrics::parse`.
    pub body: String,
    pub fetched_at: UnixMs,
}

/// What a sidecar attaches to: the audio file it belongs to, and the version it gives it.
#[derive(Debug, Clone)]
pub struct SidecarVersion {
    pub audio: LibPath,
    /// Where the song begins in it, in milliseconds, if it is one of several in the file.
    pub start: Option<i64>,
    pub version: Version,
}

fn corrupt(column: &'static str, value: String) -> StoreError {
    StoreError::Corrupt { table: "lyrics", column, value }
}

impl WriteTx {
    /// The recording a scanned audio file of this scan's directory is a copy of; of a divided one, the song that begins
    /// at `start`.
    async fn audio_recording(&mut self, scan: ScanId, audio: &str, start: Option<i64>) -> Result<Option<(i64, i64)>> {
        Ok(sqlx::query_as(
            "SELECT f.id, c.recording_id FROM file f JOIN copy c ON c.file_id = f.id
              WHERE f.dir_id = (SELECT dir_id FROM scan WHERE id = ?) AND f.path = ? AND f.kind = 'audio'
                AND c.segment_start_ms IS ?",
        )
        .bind(scan.raw())
        .bind(audio)
        .bind(start)
        .fetch_optional(self.conn())
        .await?)
    }

    /// Insert versions best first; a second version with the same (recording, source, kind,
    /// language, file) is the same slot and is left out (the unique index decides).
    async fn insert_versions(
        &mut self,
        recording: i64,
        source: LyricsSource,
        file: Option<i64>,
        versions: &[&Version],
    ) -> Result<u64> {
        let mut sorted: Vec<&Version> = versions.to_vec();
        sorted.sort_by_key(|v| v.precedence(source));
        let (src, now) = (source.as_str(), self.now().0);
        let mut added = 0;
        for v in sorted {
            let (uuid, kind, sync, format) = (public_id(), v.kind().as_str(), v.sync().as_str(), v.format().as_str());
            let lang = v.language().map(Language::as_str);
            let body = v.body();
            added += sqlx::query!(
                "INSERT INTO lyrics (uuid, recording_id, language, kind, sync, format, body, source, file_id, fetched_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT DO NOTHING",
                uuid,
                recording,
                lang,
                kind,
                sync,
                format,
                body,
                src,
                file,
                now
            )
            .execute(self.conn())
            .await?
            .rows_affected();
        }
        Ok(added)
    }

    /// Delete the versions hanging off a file; records `Assets` for the recordings that lost one.
    pub(crate) async fn clear_file_lyrics(&mut self, file: i64) -> Result<()> {
        let recs =
            sqlx::query_scalar!(r#"DELETE FROM lyrics WHERE file_id = ? RETURNING recording_id AS "rec!: i64""#, file)
                .fetch_all(self.conn())
                .await?;
        for rec in recs.into_iter().collect::<BTreeSet<_>>() {
            self.record(Change::Assets { recording: Id::from_raw(rec) });
        }
        Ok(())
    }

    /// Replace the embedded versions of a just-indexed audio file (call after
    /// [`WriteTx::upsert_local_file`] in the same scan). `versions` empty: the tags no longer hold
    /// lyrics, and the old ones go.
    pub async fn replace_embedded_lyrics(&mut self, scan: ScanId, audio: &LibPath, versions: &[Version]) -> Result<()> {
        let Some((file, rec)) = self.audio_recording(scan, path_str(audio)?, None).await? else {
            return Ok(());
        };
        self.clear_file_lyrics(file).await?;
        if !versions.is_empty() {
            self.insert_versions(rec, LyricsSource::Embedded, Some(file), &versions.iter().collect::<Vec<_>>()).await?;
            self.record(Change::Assets { recording: Id::from_raw(rec) });
        }
        Ok(())
    }

    /// The embedded versions of the song that begins at `start` in a divided file, whose tags hold the words of all its
    /// songs. After [`WriteTx::upsert_file_parts`] in the same scan, which took the old ones away.
    pub async fn add_part_lyrics(
        &mut self,
        scan: ScanId,
        audio: &LibPath,
        start: i64,
        versions: &[Version],
    ) -> Result<()> {
        if versions.is_empty() {
            return Ok(());
        }
        let Some((file, rec)) = self.audio_recording(scan, path_str(audio)?, Some(start)).await? else {
            return Ok(());
        };
        self.insert_versions(rec, LyricsSource::Embedded, Some(file), &versions.iter().collect::<Vec<_>>()).await?;
        self.record(Change::Assets { recording: Id::from_raw(rec) });
        Ok(())
    }

    /// Index a sidecar `.lrc`: its own `file` row (kind `lyrics`, seen by this scan) and its
    /// versions, one per audio file it matched. An audio file not in the index (unreadable) is
    /// skipped. Returns how many audio files it was attached to.
    pub async fn upsert_sidecar(
        &mut self,
        scan: ScanId,
        path: &LibPath,
        fp: FileFingerprint,
        attach: &[SidecarVersion],
    ) -> Result<u64> {
        let dir = self.scan_dir(scan).await?;
        let root = self.ensure_root(dir, path).await?.map(|r| r.0);
        let file = self.upsert_file(FileKind::Lyrics, path, fp, (dir, root), scan).await?;
        self.clear_file_lyrics(file).await?;
        let mut attached = 0;
        for a in attach {
            let Some((_, rec)) = self.audio_recording(scan, path_str(&a.audio)?, a.start).await? else { continue };
            self.insert_versions(rec, LyricsSource::File, Some(file), &[&a.version]).await?;
            self.record(Change::Assets { recording: Id::from_raw(rec) });
            attached += 1;
        }
        Ok(attached)
    }

    /// After a complete walk: delete the sidecars it did not see, and their versions with them
    /// (a sidecar that returns is new again). Call before [`WriteTx::mark_missing`], which
    /// would otherwise only mark them missing. Returns how many went.
    pub async fn drop_unseen_sidecars(&mut self, scan: ScanId) -> Result<u64> {
        let id = scan.raw();
        let gone = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM file
               WHERE dir_id = (SELECT dir_id FROM scan WHERE id = ?1) AND kind = 'lyrics' AND seen_scan <> ?1"#,
            id
        )
        .fetch_all(self.conn())
        .await?;
        for file in &gone {
            self.clear_file_lyrics(*file).await?;
            sqlx::query!("DELETE FROM file WHERE id = ?", file).execute(self.conn()).await?;
        }
        Ok(gone.len() as u64)
    }

    /// Store versions a provider found for a recording, replacing that provider's earlier ones.
    pub async fn replace_fetched_lyrics(
        &mut self,
        recording: Id<Recording>,
        source: LyricsSource,
        versions: &[Version],
    ) -> Result<u64> {
        if source.is_local() {
            return Err(StoreError::Refused(format!("{} lyrics come from the scan", source.as_str())));
        }
        if !self.still_here(recording).await? {
            return Ok(0);
        }
        let (rec, src) = (recording.raw(), source.as_str());
        sqlx::query!("DELETE FROM lyrics WHERE recording_id = ? AND source = ?", rec, src).execute(self.conn()).await?;
        let added = self.insert_versions(rec, source, None, &versions.iter().collect::<Vec<_>>()).await?;
        self.record(Change::Assets { recording });
        Ok(added)
    }

    /// A provider takes seconds to answer, and the song may be merged into another meanwhile (the
    /// live server, 2026-12-16): its answer is then nobody's, and no error.
    async fn still_here(&mut self, recording: Id<Recording>) -> Result<bool> {
        let rec = recording.raw();
        let found =
            sqlx::query_scalar!("SELECT id FROM recording WHERE id = ?", rec).fetch_optional(self.conn()).await?;
        Ok(found.is_some())
    }

    /// Remember what a provider answered about a recording (replacing its earlier answer).
    pub async fn record_lyrics_lookup(
        &mut self,
        recording: Id<Recording>,
        source: LyricsSource,
        outcome: LookupOutcome,
    ) -> Result<()> {
        if !self.still_here(recording).await? {
            return Ok(());
        }
        let (rec, src, out, now) = (recording.raw(), source.as_str(), outcome.as_str(), self.now().0);
        sqlx::query!(
            "INSERT INTO lyrics_lookup (recording_id, source, outcome, looked_up_at) VALUES (?, ?, ?, ?)
             ON CONFLICT (recording_id, source) DO UPDATE SET outcome = excluded.outcome, looked_up_at = excluded.looked_up_at",
            rec,
            src,
            out,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

impl Store {
    /// The versions of a recording that are in files of the library whoever is asking uses.
    pub async fn own_file_lyrics(&self, recording: Id<Recording>) -> Result<HashSet<String>> {
        let own =
            sqlx::query_scalar("SELECT l.uuid FROM lyrics l JOIN file f ON f.id = l.file_id WHERE l.recording_id = ?");
        Ok(own.bind(recording.raw()).fetch_all(self.reader()).await?.into_iter().collect())
    }

    /// Every version of a recording whose source file is present, in no particular order (the
    /// order is `chorus_domain::lyrics::precedence`, applied by the caller after parsing).
    pub async fn lyrics_of(&self, recording: Id<Recording>) -> Result<Vec<StoredLyrics>> {
        let rec = recording.raw();
        let rows = sqlx::query!(
            r#"SELECT l.uuid, l.kind, l.language, l.source, l.offset_ms, l.body, l.fetched_at
               FROM lyrics l LEFT JOIN file f ON f.id = l.file_id
               WHERE l.recording_id = ? AND (l.file_id IS NULL OR f.missing_since IS NULL)
               ORDER BY l.id"#,
            rec
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let language = match r.language {
                    None => None,
                    Some(l) => Some(Language::parse(&l).ok_or_else(|| corrupt("language", l))?),
                };
                Ok(StoredLyrics {
                    uuid: r.uuid,
                    kind: LyricsKind::parse(&r.kind).ok_or_else(|| corrupt("kind", r.kind.clone()))?,
                    language,
                    source: LyricsSource::parse(&r.source).ok_or_else(|| corrupt("source", r.source.clone()))?,
                    offset_ms: r.offset_ms,
                    body: r.body,
                    fetched_at: UnixMs(r.fetched_at),
                })
            })
            .collect()
    }

    /// Recordings a provider should be asked about: not hidden, with a present copy, no **synced**
    /// version and no instrumental verdict, and no answer from `source` since `asked_before`.
    /// Songs with no words at all come first, then those with only plain text (owner,
    /// 2026-12-11: "fetch synced too"; a provider's synced version then ranks above the plain
    /// file, LYRICS.md §6), each oldest first.
    ///
    /// The instrumental verdict is recognised by shape (a short unsynced body saying
    /// "instrumental", the forms `chorus_domain::lyrics::parse` reads as the verdict), since the
    /// table stores the text, not the parse; a short plain lyric made of that word alone would be
    /// skipped too, which is the same answer.
    pub async fn lyrics_candidates(
        &self,
        source: LyricsSource,
        asked_before: UnixMs,
        limit: u32,
    ) -> Result<Vec<Id<Recording>>> {
        let (src, before) = (source.as_str(), asked_before.0);
        let ids = sqlx::query_scalar!(
            r#"SELECT r.id AS "id!: i64" FROM recording r
               WHERE r.hidden = 0
                 AND r.duration_ms > 0
                 AND EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = r.id AND c.playable = 1)
                 AND NOT EXISTS (SELECT 1 FROM lyrics l WHERE l.recording_id = r.id
                                 AND (l.sync <> 'none'
                                      OR (length(l.body) < 64 AND lower(l.body) LIKE '%instrumental%')))
                 AND NOT EXISTS (SELECT 1 FROM lyrics_lookup k WHERE k.recording_id = r.id AND k.source = ?1
                                 AND k.looked_up_at >= ?2)
               ORDER BY r.owned DESC, EXISTS (SELECT 1 FROM lyrics l WHERE l.recording_id = r.id), r.id LIMIT ?3"#,
            src,
            before,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        Ok(ids.into_iter().map(Id::from_raw).collect())
    }

    /// `source`'s last answer about the recording and when it came, if any.
    pub async fn lyrics_lookup(
        &self,
        recording: Id<Recording>,
        source: LyricsSource,
    ) -> Result<Option<(LookupOutcome, UnixMs)>> {
        let (rec, src) = (recording.raw(), source.as_str());
        let row = sqlx::query!(
            r#"SELECT outcome, looked_up_at FROM lyrics_lookup WHERE recording_id = ? AND source = ?"#,
            rec,
            src
        )
        .fetch_optional(self.reader())
        .await?;
        row.map(|r| {
            let outcome = LookupOutcome::parse(&r.outcome).ok_or_else(|| corrupt("outcome", r.outcome.clone()))?;
            Ok((outcome, UnixMs(r.looked_up_at)))
        })
        .transpose()
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::lyrics::{LyricsKind, LyricsSync};
    use chorus_domain::time::UnixMs;

    use super::*;
    use crate::testutil::{DIR, file, store};

    fn v(text: &str) -> Version {
        Version::from_text(text, LyricsKind::Original, None).unwrap()
    }

    fn path(p: &str) -> LibPath {
        LibPath::existing(p).unwrap()
    }

    /// The recording of the test file titled `title` (each test titles its files by path).
    async fn rec_of(store: &Store, title: &str) -> Id<Recording> {
        let path = match title {
            "Archangel" => "Sync/a/1.opus",
            "Near Dark" => "Sync/a/2.opus",
            "Ghost Hardware" => "Sync/a/3.opus",
            "Untrue" => "Sync/a/4.opus",
            "Etched Headplate" => "Sync/a/5.opus",
            other => panic!("no test file titled {other}"),
        };
        let id: i64 =
            sqlx::query_scalar("SELECT c.recording_id FROM copy c JOIN file f ON f.id = c.file_id WHERE f.path = ?")
                .bind(path)
                .fetch_one(store.reader())
                .await
                .unwrap();
        Id::from_raw(id)
    }

    #[tokio::test]
    async fn embedded_versions_follow_their_file_and_are_replaced_on_reread() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let f = file("Sync/a/1.opus", "Archangel", 1, Codec::Opus);
        tx.upsert_local_file(&f, scan).await.unwrap();
        // A synced and a plain original without a language share a slot: the synced one wins.
        tx.replace_embedded_lyrics(scan, &f.path, &[v("plain words"), v("[00:01.00] timed words")]).await.unwrap();
        tx.commit().await.unwrap();
        let rec = rec_of(&store, "Archangel").await;
        let got = store.lyrics_of(rec).await.unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].source, LyricsSource::Embedded);
        assert!(got[0].body.starts_with("[00:01.00]"));

        // Re-read without lyrics: they go.
        let mut tx = store.write().await.unwrap();
        tx.replace_embedded_lyrics(scan, &f.path, &[]).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.lyrics_of(rec).await.unwrap(), Vec::new());
    }

    #[tokio::test]
    async fn a_sidecar_is_its_own_file_and_goes_when_the_walk_misses_it() {
        let (store, _dir) = store().await;
        let first = store.begin_scan(DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let f = file("Sync/a/1.opus", "Archangel", 1, Codec::Opus);
        tx.upsert_local_file(&f, first).await.unwrap();
        let fp = FileFingerprint { size: 10, mtime: UnixMs(1) };
        let attach = [SidecarVersion { audio: f.path.clone(), start: None, version: v("[00:01.00] a") }];
        assert_eq!(tx.upsert_sidecar(first, &path("Sync/a/1.lrc"), fp, &attach).await.unwrap(), 1);
        // A sidecar whose song is not indexed keeps its row and attaches to nothing.
        let orphan = [SidecarVersion { audio: path("Sync/a/9.opus"), start: None, version: v("x") }];
        assert_eq!(tx.upsert_sidecar(first, &path("Sync/a/9.lrc"), fp, &orphan).await.unwrap(), 0);
        tx.commit().await.unwrap();
        let rec = rec_of(&store, "Archangel").await;
        let got = store.lyrics_of(rec).await.unwrap();
        assert_eq!((got.len(), got[0].source), (1, LyricsSource::File));
        // Sidecars are not audio: the library counts stay the same.
        assert_eq!(store.counts().await.unwrap().files, 1);

        // The next complete walk sees the song but not the sidecar.
        let second = store.begin_scan(DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.touch_files(second, &["Sync/a/1.opus".into()]).await.unwrap();
        assert_eq!(tx.drop_unseen_sidecars(second).await.unwrap(), 2);
        assert_eq!(tx.mark_missing(second).await.unwrap(), 0);
        tx.commit().await.unwrap();
        assert_eq!(store.lyrics_of(rec).await.unwrap(), Vec::new());
    }

    #[tokio::test]
    async fn a_missing_audio_file_hides_its_embedded_lyrics() {
        let (store, _dir) = store().await;
        let first = store.begin_scan(DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let f = file("Sync/a/1.opus", "Archangel", 1, Codec::Opus);
        tx.upsert_local_file(&f, first).await.unwrap();
        tx.replace_embedded_lyrics(first, &f.path, &[v("[00:01.00] a")]).await.unwrap();
        tx.commit().await.unwrap();
        let rec = rec_of(&store, "Archangel").await;
        let second = store.begin_scan(DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.mark_missing(second).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.lyrics_of(rec).await.unwrap(), Vec::new());
    }

    #[tokio::test]
    async fn fetched_versions_replace_their_providers_and_never_a_local_one() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&file("Sync/a/1.opus", "Archangel", 1, Codec::Opus), scan).await.unwrap();
        tx.commit().await.unwrap();
        let rec = rec_of(&store, "Archangel").await;
        let mut tx = store.write().await.unwrap();
        tx.replace_fetched_lyrics(rec, LyricsSource::Lrclib, &[v("old")]).await.unwrap();
        tx.replace_fetched_lyrics(rec, LyricsSource::Lrclib, &[v("[00:02.00] new")]).await.unwrap();
        assert!(tx.replace_fetched_lyrics(rec, LyricsSource::File, &[v("x")]).await.is_err());
        let gone = Id::from_raw(999_999);
        assert_eq!(tx.replace_fetched_lyrics(gone, LyricsSource::Lrclib, &[v("x")]).await.unwrap(), 0, "merged away");
        tx.record_lyrics_lookup(gone, LyricsSource::Lrclib, LookupOutcome::Found).await.unwrap();
        tx.commit().await.unwrap();
        let got = store.lyrics_of(rec).await.unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(chorus_domain::lyrics::parse(&got[0].body).lyrics.unwrap().sync(), LyricsSync::Line);
    }

    #[tokio::test]
    async fn candidates_are_songs_without_synced_lyrics_not_asked_lately() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let with = file("Sync/a/1.opus", "Archangel", 1, Codec::Opus);
        tx.upsert_local_file(&with, scan).await.unwrap();
        tx.replace_embedded_lyrics(scan, &with.path, &[v("[au: instrumental]")]).await.unwrap();
        tx.upsert_local_file(&file("Sync/a/2.opus", "Near Dark", 2, Codec::Opus), scan).await.unwrap();
        tx.upsert_local_file(&file("Sync/a/3.opus", "Ghost Hardware", 3, Codec::Opus), scan).await.unwrap();
        let plain = file("Sync/a/4.opus", "Untrue", 4, Codec::Opus);
        tx.upsert_local_file(&plain, scan).await.unwrap();
        tx.replace_embedded_lyrics(scan, &plain.path, &[v("words without stamps")]).await.unwrap();
        let synced = file("Sync/a/5.opus", "Etched Headplate", 5, Codec::Opus);
        tx.upsert_local_file(&synced, scan).await.unwrap();
        tx.replace_embedded_lyrics(scan, &synced.path, &[v("[00:01.00] stamped")]).await.unwrap();
        tx.commit().await.unwrap();
        let (near, ghost) = (rec_of(&store, "Near Dark").await, rec_of(&store, "Ghost Hardware").await);
        let untrue = rec_of(&store, "Untrue").await;
        let all = store.lyrics_candidates(LyricsSource::Lrclib, UnixMs(0), 10).await.unwrap();
        assert_eq!(
            all,
            [near, ghost, untrue],
            "no words first, then plain only; an instrumental verdict or a synced version is enough"
        );

        let mut tx = store.write().await.unwrap();
        tx.record_lyrics_lookup(near, LyricsSource::Lrclib, LookupOutcome::NotFound).await.unwrap();
        tx.commit().await.unwrap();
        let recent = store.lyrics_candidates(LyricsSource::Lrclib, UnixMs(0), 10).await.unwrap();
        assert_eq!(recent, [ghost, untrue], "asked lately");
        let later = store.lyrics_candidates(LyricsSource::Lrclib, UnixMs(i64::MAX), 10).await.unwrap();
        assert_eq!(later, [near, ghost, untrue], "an old answer is asked again");
        let (outcome, _) = store.lyrics_lookup(near, LyricsSource::Lrclib).await.unwrap().unwrap();
        assert_eq!(outcome, LookupOutcome::NotFound);
        assert_eq!(store.lyrics_lookup(ghost, LyricsSource::Lrclib).await.unwrap(), None);
    }
}
