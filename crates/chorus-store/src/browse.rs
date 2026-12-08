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
        let rows = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", ra.text AS "name!: String", r.year, r.created_at AS "created!: i64",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM release_credit c WHERE c.release_id = r.id) AS "artist: String",
                      (SELECT c.artist_id FROM release_credit c WHERE c.release_id = r.id ORDER BY c.position LIMIT 1) AS "artist_id: i64",
                      (SELECT COUNT(*) FROM track t WHERE t.release_id = r.id) AS "songs!: i64",
                      (SELECT COALESCE(SUM(rec.duration_ms), 0) FROM track t JOIN recording rec ON rec.id = t.recording_id WHERE t.release_id = r.id) AS "duration!: i64"
               FROM release r JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               WHERE EXISTS (SELECT 1 FROM release_credit c WHERE c.release_id = r.id AND c.artist_id = ?)
               ORDER BY r.year, ra.text COLLATE NOCASE"#,
            raw
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| AlbumRow {
                id: Id::from_raw(r.id),
                name: r.name,
                artist: r.artist.unwrap_or_default(),
                artist_id: r.artist_id.map(Id::from_raw),
                year: year_of(r.year),
                song_count: u32_of(r.songs),
                duration_ms: u64_of(r.duration),
                created_ms: r.created,
            })
            .collect())
    }

    /// One page of albums in the given order.
    pub async fn albums(&self, order: AlbumOrder, offset: u32, size: u32) -> Result<Vec<AlbumRow>> {
        self.albums_matching(order, None, offset, size).await
    }

    /// Albums whose name (any spelling) or credited artist matches a search, by name.
    pub async fn search_albums(&self, query: &str, limit: u32, offset: u32) -> Result<Vec<AlbumRow>> {
        self.albums_matching(AlbumOrder::AlphabeticalByName, fts_query(query).as_deref(), offset, limit).await
    }

    async fn albums_matching(
        &self,
        order: AlbumOrder,
        fts: Option<&str>,
        offset: u32,
        size: u32,
    ) -> Result<Vec<AlbumRow>> {
        // The order is an enum mapped to a fixed key, so no SQL is assembled from input.
        let key = match order {
            AlbumOrder::Newest => 0_i64,
            AlbumOrder::AlphabeticalByName => 1,
            AlbumOrder::AlphabeticalByArtist => 2,
            AlbumOrder::Random => 3,
        };
        let (offset, size) = (i64::from(offset), i64::from(size));
        let rows = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", ra.text AS "name!: String", r.year, r.created_at AS "created!: i64",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM release_credit c WHERE c.release_id = r.id) AS "artist: String",
                      (SELECT c.artist_id FROM release_credit c WHERE c.release_id = r.id ORDER BY c.position LIMIT 1) AS "artist_id: i64",
                      (SELECT COUNT(*) FROM track t WHERE t.release_id = r.id) AS "songs!: i64",
                      (SELECT COALESCE(SUM(rec.duration_ms), 0) FROM track t JOIN recording rec ON rec.id = t.recording_id WHERE t.release_id = r.id) AS "duration!: i64"
               FROM release r JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               WHERE ?4 IS NULL
                  OR r.id IN (SELECT d.ref FROM name_fts JOIN name_doc d ON d.id = name_fts.rowid
                              WHERE name_fts MATCH ?4 AND d.kind = 'release')
                  OR EXISTS (SELECT 1 FROM release_credit c WHERE c.release_id = r.id AND c.artist_id IN
                              (SELECT d.ref FROM name_fts JOIN name_doc d ON d.id = name_fts.rowid
                               WHERE name_fts MATCH ?4 AND d.kind = 'artist'))
               ORDER BY CASE WHEN ?1 = 0 THEN -r.created_at END,
                        CASE WHEN ?1 = 0 THEN -r.id END,
                        CASE WHEN ?1 = 1 THEN ra.text END COLLATE NOCASE,
                        CASE WHEN ?1 = 2 THEN (SELECT group_concat(c.credited_as, '' ORDER BY c.position) FROM release_credit c WHERE c.release_id = r.id) END COLLATE NOCASE,
                        CASE WHEN ?1 = 3 THEN random() END,
                        r.id
               LIMIT ?2 OFFSET ?3"#,
            key,
            size,
            offset,
            fts
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| AlbumRow {
                id: Id::from_raw(r.id),
                name: r.name,
                artist: r.artist.unwrap_or_default(),
                artist_id: r.artist_id.map(Id::from_raw),
                year: year_of(r.year),
                song_count: u32_of(r.songs),
                duration_ms: u64_of(r.duration),
                created_ms: r.created,
            })
            .collect())
    }

    pub async fn album(&self, id: Id<Release>) -> Result<Option<AlbumRow>> {
        let raw = id.raw();
        let r = sqlx::query!(
            r#"SELECT ra.text AS "name!: String", r.year, r.created_at AS "created!: i64",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM release_credit c WHERE c.release_id = r.id) AS "artist: String",
                      (SELECT c.artist_id FROM release_credit c WHERE c.release_id = r.id ORDER BY c.position LIMIT 1) AS "artist_id: i64",
                      (SELECT COUNT(*) FROM track t WHERE t.release_id = r.id) AS "songs!: i64",
                      (SELECT COALESCE(SUM(rec.duration_ms), 0) FROM track t JOIN recording rec ON rec.id = t.recording_id WHERE t.release_id = r.id) AS "duration!: i64"
               FROM release r JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               WHERE r.id = ?"#,
            raw
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(r.map(|r| AlbumRow {
            id,
            name: r.name,
            artist: r.artist.unwrap_or_default(),
            artist_id: r.artist_id.map(Id::from_raw),
            year: year_of(r.year),
            song_count: u32_of(r.songs),
            duration_ms: u64_of(r.duration),
            created_ms: r.created,
        }))
    }

    /// Tracks of a release (`Some(release)`), one track (`track`), or a title/artist/album search
    /// (`search`), in disc/track order. One query serves all three so the row mapping exists once.
    async fn tracks_where(
        &self,
        release: Option<i64>,
        track: Option<i64>,
        search: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<TrackRow>> {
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
               WHERE (?1 IS NULL OR t.release_id = ?1)
                 AND (?2 IS NULL OR t.id = ?2)
                 AND (?3 IS NULL OR rec.id IN (SELECT rowid FROM recording_fts WHERE recording_fts MATCH ?3))
               ORDER BY r.id, COALESCE(t.disc, 1), COALESCE(t.number, 0), rca.text
               LIMIT ?4 OFFSET ?5"#,
            release,
            track,
            search,
            limit,
            offset
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(TrackRow {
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
                })
            })
            .collect()
    }

    pub async fn album_tracks(&self, id: Id<Release>) -> Result<Vec<TrackRow>> {
        self.tracks_where(Some(id.raw()), None, None, i64::MAX, 0).await
    }

    pub async fn track(&self, id: Id<Track>) -> Result<Option<TrackRow>> {
        Ok(self.tracks_where(None, Some(id.raw()), None, 1, 0).await?.into_iter().next())
    }

    /// Tracks whose title, artist credit or album name contain every word of the query (word
    /// prefixes, accents ignored). An empty query lists every track (Subsonic clients sync so).
    pub async fn search_tracks(&self, query: &str, limit: u32, offset: u32) -> Result<Vec<TrackRow>> {
        self.tracks_where(None, None, fts_query(query).as_deref(), i64::from(limit), i64::from(offset)).await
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
