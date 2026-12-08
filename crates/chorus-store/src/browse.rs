//! Read models for browsing: what every adapter (OpenSubsonic first, the native API next) shows.
//!
//! These are *views*, not domain entities: flat rows with the display strings already derived
//! (credits are concatenated in SQL from their ordered parts, never stored). They are built for
//! the read pool and never take the writer.
//!
//! A "song" in Subsonic terms is a [`TrackRow`]: a recording as it appears on a release. Which
//! file plays is decided by [`Store::best_file`] (several files can back one track: the Spotify
//! and YT copies of one album).

use chorus_domain::audio::Codec;
use chorus_domain::entity::{Artist, Release, Track};
use chorus_domain::id::Id;
use chorus_domain::path::LibPath;

use crate::{Result, Store, StoreError};

/// An artist with how many releases credit them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistRow {
    pub id: Id<Artist>,
    pub name: String,
    pub album_count: u32,
}

/// A release as listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumRow {
    pub id: Id<Release>,
    pub name: String,
    /// The derived credit display ("Daft Punk feat. Pharrell Williams").
    pub artist: String,
    /// The first credited artist (Subsonic has a single `artistId`).
    pub artist_id: Option<Id<Artist>>,
    pub year: Option<i32>,
    pub song_count: u32,
    pub duration_ms: u64,
    pub created_ms: i64,
}

/// A track ("song") as listed, with its best file's technical facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackRow {
    pub id: Id<Track>,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<Id<Artist>>,
    pub album: String,
    pub album_id: Id<Release>,
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub year: Option<i32>,
    pub duration_ms: Option<u64>,
    pub codec: Codec,
    pub size: u64,
    pub bitrate_kbps: Option<u32>,
    pub path: String,
}

/// The order of an album list (Subsonic `getAlbumList2` types that chorus supports).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumOrder {
    /// Recently added first.
    Newest,
    AlphabeticalByName,
    AlphabeticalByArtist,
    Random,
}

/// The file chosen to play a track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayableFile {
    pub path: LibPath,
    pub codec: Codec,
    pub size: u64,
    /// With path and size, identifies this exact version of the file (transcode cache key).
    pub mtime_ms: i64,
    pub bitrate_kbps: Option<u32>,
}

/// Turn what a person typed into an FTS5 query: every word must match as a prefix
/// (`"beyon"* "halo"*`). Words are quoted, so FTS5 operators and punctuation in the input
/// (`AND`, `-`, `"`, `*`) are plain text, never syntax. `None` when nothing searchable remains,
/// which callers treat as "no filter".
pub fn fts_query(input: &str) -> Option<String> {
    let words: Vec<String> =
        input.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"*")).collect();
    if words.is_empty() { None } else { Some(words.join(" ")) }
}

fn u32_of(v: i64) -> u32 {
    u32::try_from(v).unwrap_or(0)
}
fn u64_of(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}
fn year_of(v: Option<i64>) -> Option<i32> {
    v.and_then(|y| i32::try_from(y).ok())
}

/// Ids as a JSON array, for `IN (SELECT value FROM json_each(?))`: one bound parameter however
/// many ids, so the hydrating queries stay static (and compile-time checked).
fn id_list(ids: &[i64]) -> Result<String> {
    serde_json::to_string(ids).map_err(|e| StoreError::Db(sqlx::Error::Encode(Box::new(e))))
}

/// Put hydrated rows back in the order their ids were selected in (SQL `IN` has no order).
/// Ids with no row are skipped; a repeated id gets its row each time.
fn in_order<T: Clone>(ids: &[i64], rows: impl IntoIterator<Item = (i64, T)>) -> Vec<T> {
    let by_id: std::collections::HashMap<i64, T> = rows.into_iter().collect();
    ids.iter().filter_map(|id| by_id.get(id).cloned()).collect()
}
fn codec_of(s: String) -> Result<Codec> {
    Codec::parse(&s).ok_or(StoreError::Corrupt { table: "local_file", column: "codec", value: s })
}

// The album column list is repeated in each query on purpose: sqlx checks every literal at
// compile time, and a string-built query would lose that.
impl Store {
    /// Every artist credited on a release, alphabetically by primary name.
    pub async fn artists(&self) -> Result<Vec<ArtistRow>> {
        self.artists_matching(None, i64::MAX, 0).await
    }

    /// Artists whose any spelling matches a search (see [`fts_query`]).
    pub async fn search_artists(&self, query: &str, limit: u32, offset: u32) -> Result<Vec<ArtistRow>> {
        self.artists_matching(fts_query(query).as_deref(), i64::from(limit), i64::from(offset)).await
    }

    async fn artists_matching(&self, fts: Option<&str>, limit: i64, offset: i64) -> Result<Vec<ArtistRow>> {
        let rows = sqlx::query!(
            r#"SELECT a.id AS "id!: i64", al.text AS "name!: String",
                      (SELECT COUNT(DISTINCT c.release_id) FROM release_credit c WHERE c.artist_id = a.id) AS "albums!: i64"
               FROM artist a JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
               WHERE EXISTS (SELECT 1 FROM release_credit c WHERE c.artist_id = a.id)
                 AND (?1 IS NULL OR a.id IN (SELECT d.ref FROM name_fts JOIN name_doc d ON d.id = name_fts.rowid
                                              WHERE name_fts MATCH ?1 AND d.kind = 'artist'))
               ORDER BY al.text COLLATE NOCASE
               LIMIT ?2 OFFSET ?3"#,
            fts,
            limit,
            offset
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| ArtistRow { id: Id::from_raw(r.id), name: r.name, album_count: u32_of(r.albums) })
            .collect())
    }

    pub async fn artist(&self, id: Id<Artist>) -> Result<Option<ArtistRow>> {
        let raw = id.raw();
        let row = sqlx::query!(
            r#"SELECT al.text AS "name!: String",
                      (SELECT COUNT(DISTINCT c.release_id) FROM release_credit c WHERE c.artist_id = ?1) AS "albums!: i64"
               FROM artist_alias al WHERE al.artist_id = ?1 AND al.is_primary = 1"#,
            raw
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(row.map(|r| ArtistRow { id, name: r.name, album_count: u32_of(r.albums) }))
    }

    /// Releases crediting an artist, oldest first.
    pub async fn albums_by_artist(&self, id: Id<Artist>) -> Result<Vec<AlbumRow>> {
        let raw = id.raw();
        let ids = sqlx::query_scalar!(
            r#"SELECT r.id AS "id!: i64" FROM release r
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               WHERE r.id IN (SELECT c.release_id FROM release_credit c WHERE c.artist_id = ?)
               ORDER BY r.year, ra.text COLLATE NOCASE, r.id"#,
            raw
        )
        .fetch_all(self.reader())
        .await?;
        self.album_rows(&ids).await
    }

    /// One page of albums in the given order.
    ///
    /// Ids first, then [`Self::album_rows`] for just that page. Each order is its own static
    /// query so SQLite can walk an index (migration 0006) instead of sorting every release with
    /// its computed columns (docs/design/PERF.md).
    pub async fn albums(&self, order: AlbumOrder, offset: u32, size: u32) -> Result<Vec<AlbumRow>> {
        let (offset, size) = (i64::from(offset), i64::from(size));
        let ids = match order {
            AlbumOrder::Newest => {
                sqlx::query_scalar!(
                    r#"SELECT id AS "id!: i64" FROM release ORDER BY created_at DESC, id DESC LIMIT ? OFFSET ?"#,
                    size,
                    offset
                )
                .fetch_all(self.reader())
                .await?
            }
            AlbumOrder::AlphabeticalByName => {
                sqlx::query_scalar!(
                    r#"SELECT release_id AS "id!: i64" FROM release_alias WHERE is_primary = 1
                       ORDER BY text COLLATE NOCASE, release_id LIMIT ? OFFSET ?"#,
                    size,
                    offset
                )
                .fetch_all(self.reader())
                .await?
            }
            AlbumOrder::AlphabeticalByArtist => {
                // By the first credited artist, walking a partial index (migration 0006). Every
                // release has a first credit (the store refuses uncredited files), so none is
                // missing from this order.
                sqlx::query_scalar!(
                    r#"SELECT release_id AS "id!: i64" FROM release_credit WHERE position = 0
                       ORDER BY credited_as COLLATE NOCASE, release_id LIMIT ? OFFSET ?"#,
                    size,
                    offset
                )
                .fetch_all(self.reader())
                .await?
            }
            AlbumOrder::Random => {
                sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM release ORDER BY random() LIMIT ?"#, size)
                    .fetch_all(self.reader())
                    .await?
            }
        };
        self.album_rows(&ids).await
    }

    /// Albums whose name (any spelling) or credited artist matches a search, by name.
    pub async fn search_albums(&self, query: &str, limit: u32, offset: u32) -> Result<Vec<AlbumRow>> {
        let Some(fts) = fts_query(query) else {
            return self.albums(AlbumOrder::AlphabeticalByName, offset, limit).await;
        };
        let (limit, offset) = (i64::from(limit), i64::from(offset));
        let ids = sqlx::query_scalar!(
            r#"SELECT ra.release_id AS "id!: i64" FROM release_alias ra
               WHERE ra.is_primary = 1 AND ra.release_id IN (
                   SELECT d.ref FROM name_fts JOIN name_doc d ON d.id = name_fts.rowid
                   WHERE name_fts MATCH ?1 AND d.kind = 'release'
                   UNION
                   SELECT c.release_id FROM release_credit c WHERE c.artist_id IN
                       (SELECT d.ref FROM name_fts JOIN name_doc d ON d.id = name_fts.rowid
                        WHERE name_fts MATCH ?1 AND d.kind = 'artist'))
               ORDER BY ra.text COLLATE NOCASE, ra.release_id
               LIMIT ?2 OFFSET ?3"#,
            fts,
            limit,
            offset
        )
        .fetch_all(self.reader())
        .await?;
        self.album_rows(&ids).await
    }

    pub async fn album(&self, id: Id<Release>) -> Result<Option<AlbumRow>> {
        Ok(self.album_rows(&[id.raw()]).await?.into_iter().next())
    }

    /// The full rows of these releases, in the order given (unknown ids are skipped). The one
    /// place the album columns are computed, so every list pays for its page only.
    async fn album_rows(&self, ids: &[i64]) -> Result<Vec<AlbumRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let list = id_list(ids)?;
        let rows = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", ra.text AS "name!: String", r.year, r.created_at AS "created!: i64",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM release_credit c WHERE c.release_id = r.id) AS "artist: String",
                      (SELECT c.artist_id FROM release_credit c WHERE c.release_id = r.id ORDER BY c.position LIMIT 1) AS "artist_id: i64",
                      (SELECT COUNT(*) FROM track t WHERE t.release_id = r.id) AS "songs!: i64",
                      (SELECT COALESCE(SUM(rec.duration_ms), 0) FROM track t JOIN recording rec ON rec.id = t.recording_id WHERE t.release_id = r.id) AS "duration!: i64"
               FROM release r JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               WHERE r.id IN (SELECT value FROM json_each(?1))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let rows = rows.into_iter().map(|r| {
            let row = AlbumRow {
                id: Id::from_raw(r.id),
                name: r.name,
                artist: r.artist.unwrap_or_default(),
                artist_id: r.artist_id.map(Id::from_raw),
                year: year_of(r.year),
                song_count: u32_of(r.songs),
                duration_ms: u64_of(r.duration),
                created_ms: r.created,
            };
            (r.id, row)
        });
        Ok(in_order(ids, rows))
    }

    /// The full rows of these tracks, in the order given (unknown ids are skipped). The one place
    /// the track columns are computed; callers pick ids with a query that can use its index.
    async fn track_rows(&self, ids: &[i64]) -> Result<Vec<TrackRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let list = id_list(ids)?;
        let rows = sqlx::query!(
            r#"SELECT t.id AS "id!: i64", t.disc, t.number, ra.text AS "album!: String", r.id AS "album_id!: i64", r.year,
                      rca.text AS "title!: String", rec.duration_ms,
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM recording_credit c WHERE c.recording_id = rec.id) AS "artist: String",
                      (SELECT c.artist_id FROM recording_credit c WHERE c.recording_id = rec.id ORDER BY c.position LIMIT 1) AS "artist_id: i64",
                      f.codec AS "codec!: String", f.size AS "size!: i64", f.bitrate_kbps, f.path AS "path!: String"
               FROM track t
               JOIN release r ON r.id = t.release_id
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               JOIN recording rec ON rec.id = t.recording_id
               JOIN recording_alias rca ON rca.recording_id = rec.id AND rca.is_primary = 1
               JOIN local_file f ON f.id = (SELECT f2.id FROM local_file f2 WHERE f2.track_id = t.id ORDER BY f2.bitrate_kbps DESC, f2.id LIMIT 1)
               WHERE t.id IN (SELECT value FROM json_each(?1))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let row = TrackRow {
                id: Id::from_raw(r.id),
                title: r.title,
                artist: r.artist.unwrap_or_default(),
                artist_id: r.artist_id.map(Id::from_raw),
                album: r.album,
                album_id: Id::from_raw(r.album_id),
                disc: r.disc.map(u32_of),
                number: r.number.map(u32_of),
                year: year_of(r.year),
                duration_ms: r.duration_ms.map(u64_of),
                codec: codec_of(r.codec)?,
                size: u64_of(r.size),
                bitrate_kbps: r.bitrate_kbps.map(u32_of),
                path: r.path,
            };
            out.push((r.id, row));
        }
        Ok(in_order(ids, out))
    }

    /// A release's tracks in disc/track order.
    pub async fn album_tracks(&self, id: Id<Release>) -> Result<Vec<TrackRow>> {
        let raw = id.raw();
        let ids = sqlx::query_scalar!(
            r#"SELECT t.id AS "id!: i64" FROM track t
               JOIN recording_alias rca ON rca.recording_id = t.recording_id AND rca.is_primary = 1
               WHERE t.release_id = ?
               ORDER BY COALESCE(t.disc, 1), COALESCE(t.number, 0), rca.text, t.id"#,
            raw
        )
        .fetch_all(self.reader())
        .await?;
        self.track_rows(&ids).await
    }

    pub async fn track(&self, id: Id<Track>) -> Result<Option<TrackRow>> {
        Ok(self.track_rows(&[id.raw()]).await?.into_iter().next())
    }

    /// Tracks whose title, artist credit or album name contain every word of the query (word
    /// prefixes, accents ignored), in id order. An empty query lists every track, by id
    /// (Subsonic clients sync so).
    ///
    /// Not ranked by relevance on purpose: bm25 over a common word's matches (16k for "night"
    /// at 100k tracks) cost 16 ms, while reading the first page of matches costs under 1 ms
    /// (docs/design/PERF.md). Paging is by matching recording; a recording on two releases
    /// yields both tracks.
    pub async fn search_tracks(&self, query: &str, limit: u32, offset: u32) -> Result<Vec<TrackRow>> {
        let (limit, offset) = (i64::from(limit), i64::from(offset));
        let ids = match fts_query(query) {
            Some(fts) => {
                sqlx::query_scalar!(
                    r#"SELECT t.id AS "id!: i64" FROM track t
                       JOIN (SELECT rowid AS rec FROM recording_fts WHERE recording_fts MATCH ?1 ORDER BY rowid LIMIT ?2 OFFSET ?3) m
                         ON t.recording_id = m.rec
                       ORDER BY m.rec, t.id"#,
                    fts,
                    limit,
                    offset
                )
                .fetch_all(self.reader())
                .await?
            }
            None => {
                sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM track ORDER BY id LIMIT ?1 OFFSET ?2"#, limit, offset)
                    .fetch_all(self.reader())
                    .await?
            }
        };
        self.track_rows(&ids).await
    }

    /// The file to play for a track: highest bitrate first (deterministic on ties).
    pub async fn best_file(&self, id: Id<Track>) -> Result<Option<PlayableFile>> {
        let raw = id.raw();
        let r = sqlx::query!(
            r#"SELECT path AS "path!: String", codec AS "codec!: String", size AS "size!: i64", mtime_ms AS "mtime!: i64", bitrate_kbps FROM local_file
               WHERE track_id = ? ORDER BY bitrate_kbps DESC, id LIMIT 1"#,
            raw
        )
        .fetch_optional(self.reader())
        .await?;
        let Some(r) = r else { return Ok(None) };
        let path = LibPath::existing(&r.path).map_err(|_| StoreError::Corrupt {
            table: "local_file",
            column: "path",
            value: r.path.clone(),
        })?;
        Ok(Some(PlayableFile {
            path,
            codec: codec_of(r.codec)?,
            size: u64_of(r.size),
            mtime_ms: r.mtime,
            bitrate_kbps: r.bitrate_kbps.map(u32_of),
        }))
    }

    /// One file of a release (its folder is where cover art lives).
    pub async fn release_folder_file(&self, id: Id<Release>) -> Result<Option<LibPath>> {
        let raw = id.raw();
        let p = sqlx::query_scalar!(
            r#"SELECT f.path AS "path!: String" FROM local_file f JOIN track t ON t.id = f.track_id
               WHERE t.release_id = ? ORDER BY f.id LIMIT 1"#,
            raw
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(p.and_then(|p| LibPath::existing(p).ok()))
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::{DurationMs, UnixMs};

    #[test]
    fn hydrated_rows_come_back_in_selection_order() {
        let rows = vec![(3, "c"), (1, "a"), (2, "b")];
        assert_eq!(in_order(&[2, 9, 3, 1, 2], rows), vec!["b", "c", "a", "b"]);
    }

    /// Each order is its own query now (ids first, then hydration): every one must list every
    /// album exactly once, and in its own order.
    #[tokio::test]
    async fn every_album_order_lists_every_album_once() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan().await.unwrap();
        let mut tx = store.write().await.unwrap();
        for (artist, album) in [("zola", "Alpha"), ("Abba", "zeta"), ("Mika", "Mid")] {
            let mut f = file(&format!("Sync/{artist}/{album}/01.opus"), "Song", 1, 128);
            f.tags.album = album.into();
            f.tags.artists = vec![TagArtist { name: artist.into(), join: String::new(), mbid: None }];
            f.tags.album_artists = f.tags.artists.clone();
            tx.upsert_local_file(&f, scan).await.unwrap();
        }
        tx.commit().await.unwrap();
        let names = |rows: Vec<AlbumRow>| rows.into_iter().map(|r| r.name).collect::<Vec<_>>();
        let by_name = names(store.albums(AlbumOrder::AlphabeticalByName, 0, 10).await.unwrap());
        assert_eq!(by_name, ["Alpha", "Mid", "zeta"], "case-insensitive");
        let by_artist = names(store.albums(AlbumOrder::AlphabeticalByArtist, 0, 10).await.unwrap());
        assert_eq!(by_artist, ["zeta", "Mid", "Alpha"], "Abba, Mika, zola");
        let newest = names(store.albums(AlbumOrder::Newest, 0, 10).await.unwrap());
        assert_eq!(newest.len(), 3);
        let mut random = names(store.albums(AlbumOrder::Random, 0, 10).await.unwrap());
        random.sort();
        assert_eq!(random, ["Alpha", "Mid", "zeta"]);
        assert_eq!(names(store.albums(AlbumOrder::AlphabeticalByName, 1, 1).await.unwrap()), ["Mid"], "paging");
    }

    #[test]
    fn fts_queries_quote_every_word() {
        assert_eq!(super::fts_query("Beyoncé  halo!").as_deref(), Some(r#""Beyoncé"* "halo"*"#));
        assert_eq!(super::fts_query(r#"a"b OR c"#).as_deref(), Some(r#""a"* "b"* "OR"* "c"*"#));
        assert_eq!(super::fts_query(" -*- "), None);
    }

    #[tokio::test]
    async fn accents_are_ignored_both_ways() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan().await.unwrap();
        let mut tx = store.write().await.unwrap();
        let mut f = file("Sync/x.opus", "Lágrima", 1, 128);
        f.tags.artists = vec![TagArtist { name: "Ángel Stanich".into(), join: String::new(), mbid: None }];
        f.tags.album_artists = f.tags.artists.clone();
        tx.upsert_local_file(&f, scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.search_tracks("lagrima angel", 10, 0).await.unwrap().len(), 1);
        assert_eq!(store.search_artists("ángel", 10, 0).await.unwrap().len(), 1);
        assert_eq!(store.search_artists("angel", 10, 0).await.unwrap().len(), 1);
    }

    use super::*;
    use crate::library::{NewLocalFile, TagArtist, TagFacts};
    use crate::testutil::store;

    fn file(path: &str, title: &str, track: u32, bitrate: u32) -> NewLocalFile {
        let a = vec![
            TagArtist { name: "Metric".into(), join: " feat. ".into(), mbid: None },
            TagArtist { name: "Brie Larson".into(), join: String::new(), mbid: None },
        ];
        NewLocalFile {
            path: LibPath::existing(path).unwrap(),
            codec: Codec::Opus,
            size: 10,
            mtime: UnixMs(1),
            duration: Some(DurationMs(180_000)),
            bitrate_kbps: Some(bitrate),
            sample_rate: None,
            channels: None,
            has_lrc: false,
            tags: TagFacts {
                title: title.into(),
                artists: a.clone(),
                album: "Scott Pilgrim".into(),
                album_artists: a,
                disc: None,
                track: Some(track),
                year: Some(2010),
                recording_mbid: None,
                release_mbid: None,
                isrc: None,
            },
        }
    }

    #[tokio::test]
    async fn browse_album_tracks_search_and_best_file() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan().await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&file("Sync/b.opus", "Black Sheep", 2, 128), scan).await.unwrap();
        tx.upsert_local_file(&file("Sync/a.opus", "Intro", 1, 128), scan).await.unwrap();
        tx.upsert_local_file(&file("Sync/b-hq.opus", "Black Sheep", 2, 256), scan).await.unwrap();
        tx.commit().await.unwrap();

        let albums = store.albums(AlbumOrder::AlphabeticalByName, 0, 10).await.unwrap();
        assert_eq!(albums.len(), 1);
        let album = &albums[0];
        assert_eq!(album.artist, "Metric feat. Brie Larson"); // derived from ordered parts
        assert_eq!((album.song_count, album.duration_ms), (2, 360_000));

        let tracks = store.album_tracks(album.id).await.unwrap();
        let titles: Vec<_> = tracks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["Intro", "Black Sheep"]); // track order, not insertion order
        assert_eq!(tracks[1].path, "Sync/b-hq.opus"); // the better copy is the one listed

        let best = store.best_file(tracks[1].id).await.unwrap().unwrap();
        assert_eq!(best.path.as_path(), std::path::Path::new("Sync/b-hq.opus"));

        assert_eq!(store.search_tracks("sheep", 10, 0).await.unwrap().len(), 1);
        assert_eq!(store.search_tracks("brie", 10, 0).await.unwrap().len(), 2);
        assert_eq!(store.search_tracks("100%", 10, 0).await.unwrap().len(), 0);
        // Words may come from different fields (artist + title), as prefixes, in any order.
        assert_eq!(store.search_tracks("sheep metr", 10, 0).await.unwrap().len(), 1);
        // FTS syntax in the input is plain text, never an operator or an error.
        assert_eq!(store.search_tracks("\"black\" AND NOT* (", 10, 0).await.unwrap().len(), 0);
        assert_eq!(store.search_tracks("!!!", 10, 0).await.unwrap().len(), 2); // nothing searchable = all
        assert_eq!(store.search_albums("scott", 10, 0).await.unwrap().len(), 1);
        assert_eq!(store.search_albums("larson", 10, 0).await.unwrap().len(), 1); // via the credited artist
        assert_eq!(store.search_artists("BRI", 10, 0).await.unwrap().len(), 1);
        let artists = store.artists().await.unwrap();
        assert_eq!(artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Brie Larson", "Metric"]);
    }
}
