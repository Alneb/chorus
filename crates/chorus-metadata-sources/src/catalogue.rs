//! The Spotify catalogue file as a source (docs/design/CATALOGUE.md): one SQLite file prepared
//! outside chorus, opened read-only, absent on most servers. Its tables, encodings and lookup
//! costs are that document's; this module implements its recommended lookups (§6).
//!
//! * Exact: by ISRC, by Spotify id, an album by UPC with its tracks.
//! * An album with its tracks, and an artist's albums. The file may leave out tracks nobody plays, so
//!   an album can have fewer here than its `track_count` says.
//! * An artist's neighbours: those credited on the same tracks ([`SharedSongs`]), keyed by Spotify id.
//! * Text: the artist's tracks filtered by title; the full-text index only for an artist the file
//!   doesn't know by that name or one with very many tracks, first from 1,000 (never `ORDER BY rank`, §6).
//! * Nothing outside the file ever holds its rowids: they change with each snapshot. References are
//!   Spotify ids.

use std::path::Path;
use std::time::Duration;

use chorus_domain::retry::RetryClass;
use chorus_metadata::lookup::{Capabilities, GenreShare, MetadataSource, Query, Record, SourceError};
use chorus_metadata::model::{RecordKind, RecordRef, Share, Source};
use chorus_metadata::neighbours::{Neighbour, SharedSongs};
use chorus_metadata::normal::{NameKey, Title};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use tracing::{info, warn};

use document::{Document, Row, album_record, isrc_number, spotify_bytes, spotify_id};

mod document;

/// The file format this reader knows (`meta.schema_version`).
const SCHEMA_VERSION: &str = "2";
/// The name-key rules the file's keys must come from (`meta.name_key_fixture_sha256`): with other
/// rules the text lookups miss names, so the file should be rebuilt.
pub const NAME_KEY_FIXTURE: &str = "454dfabeddf91281d3d9feed088ec26ec15e1a1d804c1657ad239e8dbf561b46";
/// Above this many credited tracks an artist's walk costs more than the text index.
const HUGE_ARTIST: i64 = 20_000;
/// And one with more than this is first looked up by words: reading Mozart's took 26 s on a busy disk, the words 1 s
/// (2026-12-24).
const PROLIFIC_ARTIST: i64 = 1_000;
/// Above this many credited tracks an artist shares songs with too many to mean much (a label's
/// house band, "Various Artists"), and counting them costs seconds: such an artist has no neighbours.
const CROWDED_ARTIST: i64 = 5_000;
/// Neighbours by shared songs kept per artist.
const NEIGHBOURS: i64 = 20;
/// Rows a text lookup reads before sorting by popularity.
const MAX_ROWS: i64 = 200;
/// A song's artists that are tried in turn.
const MAX_ARTISTS: usize = 3;

/// The opened file.
#[derive(Debug, Clone)]
pub struct Catalogue {
    db: SqlitePool,
    /// Whether the file carries the image extras (CATALOGUE.md §4).
    images: bool,
}

/// Where the image tables' URLs start (CATALOGUE.md §4).
const IMAGE_PREFIX: &str = "https://i.scdn.co/image/";

/// What an image row belongs to (`image.kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImageOf {
    Album = 0,
    Artist = 1,
}

impl ImageOf {
    const fn table(self) -> &'static str {
        match self {
            Self::Album => "album",
            Self::Artist => "artist",
        }
    }
}

impl Catalogue {
    /// Open the file read-only and check its format.
    pub async fn open(path: &Path) -> Result<Self, SourceError> {
        let options = SqliteConnectOptions::new().filename(path).read_only(true).busy_timeout(Duration::from_secs(5));
        let db = SqlitePoolOptions::new().max_connections(4).connect_with(options).await.map_err(|e| failed(&e))?;
        let mut c = Self { db, images: false };
        c.images = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name IN ('image', 'image_head', 'image_raw', 'image_url')",
        )
        .fetch_one(&c.db)
        .await
        .map_err(|e| failed(&e))?
            == 4;
        let version = c.meta("schema_version").await?.unwrap_or_default();
        if version != SCHEMA_VERSION {
            return Err(refused(format!(
                "the catalogue file has format {version:?}, this chorus reads {SCHEMA_VERSION}"
            )));
        }
        if c.meta("name_key_fixture_sha256").await?.as_deref() != Some(NAME_KEY_FIXTURE) {
            warn!(
                "the catalogue was prepared with other name rules: rebuild it with catalogue-prepare.py (ids still work)"
            );
        }
        let tracks = c.meta("count_track").await?.unwrap_or_default();
        info!(path = %path.display(), tracks, images = c.images, "Spotify catalogue opened");
        Ok(c)
    }

    async fn meta(&self, key: &str) -> Result<Option<String>, SourceError> {
        sqlx::query_scalar("SELECT value FROM meta WHERE key = ?")
            .bind(key)
            .fetch_optional(&self.db)
            .await
            .map_err(|e| failed(&e))
    }

    /// Tracks with this ISRC, the most popular first (one recording is on several albums).
    async fn by_isrc(&self, isrc: &str) -> Result<Vec<Document>, SourceError> {
        let isrc = isrc.trim().to_uppercase();
        let tail = "WHERE t.isrc = ? ORDER BY t.popularity DESC, t.rowid";
        match isrc_number(&isrc) {
            Some(n) => self.tracks(tail, |q| q.bind(n)).await,
            None => self.tracks(tail, |q| q.bind(isrc.clone())).await,
        }
    }

    /// Tracks by a tail whose one parameter is a Spotify id.
    async fn by_spotify_id(&self, tail: &str, id: &str) -> Result<Vec<Document>, SourceError> {
        match spotify_bytes(id) {
            Some(b) => self.tracks(tail, |q| q.bind(b.to_vec())).await,
            None => self.tracks(tail, |q| q.bind(id.to_owned())).await,
        }
    }

    async fn album(&self, id: &str) -> Result<Option<Record>, SourceError> {
        const TAIL: &str =
            "WHERE t.album = (SELECT rowid FROM album WHERE sp_id = ?) ORDER BY t.disc, t.number, t.rowid";
        Ok(album_record(self.by_spotify_id(TAIL, id).await?))
    }

    /// The artist's own albums, the latest first, each read from one of its tracks: those where they
    /// are the main artist of half the tracks or more. On others they only appear.
    async fn albums_of(&self, artist: &str) -> Result<Vec<Document>, SourceError> {
        let tail = format!(
            "WHERE t.rowid IN (
               SELECT min(o.rowid) FROM (SELECT track FROM track_artist WHERE position = 0
                   AND artist = (SELECT rowid FROM artist WHERE sp_id = ?) LIMIT {HUGE_ARTIST}) x
               JOIN track o ON o.rowid = x.track GROUP BY o.album
               HAVING count(*) * 2 >= (SELECT count(*) FROM track p WHERE p.album = o.album))"
        );
        let mut albums = self.by_spotify_id(&tail, artist).await?;
        albums.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.album_id.cmp(&b.album_id)));
        Ok(albums)
    }

    /// The tracks this artist leads, the most popular first. Chosen before anything else of them is
    /// read: 0.4 s for Bach's 20,000, and most have a tenth of that (2026-12-16).
    async fn songs_of(&self, artist: &str, limit: usize) -> Result<Vec<Document>, SourceError> {
        let tail = format!(
            "WHERE t.rowid IN (
               SELECT o.rowid FROM track o WHERE o.rowid IN (SELECT track FROM track_artist WHERE position = 0
                   AND artist = (SELECT rowid FROM artist WHERE sp_id = ?) LIMIT {HUGE_ARTIST})
               ORDER BY o.popularity DESC, o.rowid LIMIT {limit})
             ORDER BY t.popularity DESC, t.rowid"
        );
        self.by_spotify_id(&tail, artist).await
    }

    /// The artists credited on the same tracks as this one, the most shared first; `None` when the
    /// file doesn't have the artist.
    async fn shared_songs(&self, artist: &str) -> Result<Option<SharedSongs>, SourceError> {
        let Some(id) = spotify_bytes(artist) else { return Ok(None) };
        let rowid: Option<i64> = sqlx::query_scalar("SELECT rowid FROM artist WHERE sp_id = ?")
            .bind(id.to_vec())
            .fetch_optional(&self.db)
            .await
            .map_err(|e| failed(&e))?;
        let Some(rowid) = rowid else { return Ok(None) };
        let credits: i64 =
            sqlx::query_scalar("SELECT count(*) FROM (SELECT 1 FROM track_artist WHERE artist = ? LIMIT ?)")
                .bind(rowid)
                .bind(CROWDED_ARTIST + 1)
                .fetch_one(&self.db)
                .await
                .map_err(|e| failed(&e))?;
        let mut songs =
            SharedSongs { spotify: artist.to_owned(), credits: u32::try_from(credits).unwrap_or(0), near: Vec::new() };
        if credits > CROWDED_ARTIST {
            return Ok(Some(songs));
        }
        let sql = format!(
            "SELECT {id}, a.name, count(*) AS shared
             FROM track_artist m JOIN track_artist x ON x.track = m.track AND x.artist <> m.artist
             JOIN artist a ON a.rowid = x.artist
             WHERE m.artist = ? GROUP BY x.artist ORDER BY shared DESC, a.popularity DESC, a.rowid LIMIT {NEIGHBOURS}",
            id = typed("a.sp_id"),
        );
        let rows: Vec<(String, String, i64)> =
            sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(rowid).fetch_all(&self.db).await.map_err(|e| failed(&e))?;
        songs.near = rows
            .into_iter()
            .map(|(id, name, shared)| Neighbour {
                id: spotify_id(&id),
                name,
                shared: u32::try_from(shared).unwrap_or(0),
            })
            .collect();
        Ok(Some(songs))
    }

    /// Tracks called so, by the first of these artists that has any here: whom the catalogue credits needn't be whom
    /// we name first. A title in two scripts is looked for by either name, as the catalogue has only one of them.
    async fn by_names(&self, title: &str, artists: &[String]) -> Result<Vec<Document>, SourceError> {
        let title = Title::parse(title);
        for artist in artists.iter().take(MAX_ARTISTS) {
            let mut found: Vec<Document> = Vec::new();
            for name in title.searched() {
                found.extend(self.by_text(name, artist).await?);
            }
            if !found.is_empty() {
                return Ok(found);
            }
        }
        Ok(Vec::new())
    }

    /// Tracks that may be this song: artist first, the text index as the fallback (module docs).
    async fn by_text(&self, title: &str, artist: &str) -> Result<Vec<Document>, SourceError> {
        let words: Vec<String> = NameKey::text(Title::parse(title).core())
            .as_str()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let key = NameKey::artist(artist);
        let credited: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM (SELECT 1 FROM artist a JOIN track_artist x ON x.artist = a.rowid WHERE a.name_key = ? LIMIT ?)",
        )
        .bind(key.as_str())
        .bind(HUGE_ARTIST + 1)
        .fetch_one(&self.db)
        .await
        .map_err(|e| failed(&e))?;
        // Of somebody with many tracks the word index is asked first: each track is a place of its own on the
        // disk. It knows only who leads a track, so without an answer their tracks are read after all.
        if !(1..=PROLIFIC_ARTIST).contains(&credited) {
            let found = self.by_words(&words, &key, credited > 0).await?;
            if !found.is_empty() || !(1..=HUGE_ARTIST).contains(&credited) {
                return Ok(found);
            }
        }
        // Every title word inside the key; `instr` needs no escaping.
        let words = serde_json::to_string(&words).unwrap_or_default();
        let tail = format!(
            "WHERE t.rowid IN (SELECT x.track FROM artist a JOIN track_artist x ON x.artist = a.rowid WHERE a.name_key = ?)
               AND NOT EXISTS (SELECT 1 FROM json_each(?) w WHERE instr(t.name_key, w.value) = 0)
             ORDER BY t.popularity DESC, t.rowid LIMIT {MAX_ROWS}"
        );
        self.tracks(&tail, |q| q.bind(key.as_str().to_owned()).bind(words.clone())).await
    }

    /// Tracks with these words in the title, by an artist with the words of this name. `exact`: credited to that
    /// very name.
    async fn by_words(&self, title: &[String], artist: &NameKey, exact: bool) -> Result<Vec<Document>, SourceError> {
        // Words quoted: none is an operator.
        let quoted = |words: &[String]| words.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(" ");
        let artist_words: Vec<String> = artist
            .as_str()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_owned)
            .collect();
        let mut asked = format!("title : ({})", quoted(title));
        if !artist_words.is_empty() {
            asked = format!("{asked} AND artist : ({})", quoted(&artist_words));
        }
        let tail = format!(
            "WHERE t.rowid IN (SELECT f.rowid FROM track_fts f WHERE track_fts MATCH ?1
                 AND (?2 IS NULL OR EXISTS (SELECT 1 FROM track_artist x JOIN artist a ON a.rowid = x.artist
                                            WHERE x.track = f.rowid AND a.name_key = ?2)) LIMIT {MAX_ROWS})
             ORDER BY t.popularity DESC, t.rowid"
        );
        self.tracks(&tail, |q| q.bind(asked.clone()).bind(exact.then(|| artist.as_str().to_owned()))).await
    }

    /// Tracks by a `WHERE …` of this module's own text (never data), with everything a record shows.
    async fn tracks<'q>(
        &self,
        tail: &str,
        bind: impl FnOnce(Statement<'q>) -> Statement<'q>,
    ) -> Result<Vec<Document>, SourceError> {
        let sql = format!(
            "SELECT {id}, {isrc}, t.name, t.duration_ms, t.disc, t.number, t.popularity, {album_id}, b.name, {upc}, {date},
                    b.date_precision, b.total_tracks, (SELECT name FROM album_type WHERE code = b.type),
                    (SELECT name FROM label WHERE code = b.label),
                    (SELECT json_group_array(json_array({artist_id}, a.name) ORDER BY x.position)
                       FROM track_artist x JOIN artist a ON a.rowid = x.artist WHERE x.track = t.rowid)
             FROM track t JOIN album b ON b.rowid = t.album {tail}",
            id = typed("t.sp_id"),
            isrc = typed("t.isrc"),
            album_id = typed("b.sp_id"),
            upc = typed("b.upc"),
            date = typed("b.release_date"),
            artist_id = typed("a.sp_id"),
        );
        let rows = bind(sqlx::query_as(sqlx::AssertSqlSafe(sql))).fetch_all(&self.db).await.map_err(|e| failed(&e))?;
        Ok(rows.into_iter().map(Document::read).collect())
    }
}

impl Catalogue {
    /// Whether the file has pictures to give.
    pub const fn has_images(&self) -> bool {
        self.images
    }

    /// The URLs of an album's or artist's pictures (by Spotify id), the widest first. Only
    /// addresses: nothing is fetched here. Empty for any other kind of record.
    pub async fn picture_urls(&self, kind: RecordKind, sp_id: &str) -> Result<Vec<String>, SourceError> {
        let of = match kind {
            RecordKind::Album => ImageOf::Album,
            RecordKind::Artist => ImageOf::Artist,
            _ => return Ok(Vec::new()),
        };
        let Some(id) = spotify_bytes(sp_id).filter(|_| self.images) else { return Ok(Vec::new()) };
        let sql = format!(
            "WITH owner(o) AS (SELECT rowid FROM {table} WHERE sp_id = ?1)
             SELECT '{IMAGE_PREFIX}' || h.head || lower(hex(i.id)) AS url, h.width AS w
               FROM image i JOIN image_head h ON (i.heads >> h.code) & 1
               WHERE i.kind = ?2 AND i.owner = (SELECT o FROM owner)
             UNION ALL
             SELECT '{IMAGE_PREFIX}' || lower(hex(r.hash)), r.width FROM image_raw r
               WHERE r.kind = ?2 AND r.owner = (SELECT o FROM owner)
             UNION ALL
             SELECT u.url, u.width FROM image_url u WHERE u.kind = ?2 AND u.owner = (SELECT o FROM owner)
             ORDER BY w DESC",
            table = of.table(),
        );
        sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(sql))
            .bind(id.to_vec())
            .bind(of as i64)
            .fetch_all(&self.db)
            .await
            .map_err(|e| failed(&e))
    }
}

/// The catalogue's album and artist pictures (owner, 2026-12-14): the file names them, Spotify's
/// image server has them. Only the picture's address goes out, nothing about the person.
#[derive(Debug)]
pub struct CataloguePictures {
    file: Catalogue,
    web: crate::web::Web,
}

impl CataloguePictures {
    pub fn new(
        file: Catalogue,
        agent: &str,
        interval: Duration,
    ) -> Result<Self, chorus_providers::http::ProviderError> {
        let web = crate::web::Web::new(Source::Catalogue, "Spotify's image server", agent, interval)?
            .at_once(crate::web::PICTURE_LANES);
        Ok(Self { file, web })
    }
}

impl chorus_metadata::picture::PictureSource for CataloguePictures {
    fn source(&self) -> Source {
        Source::Catalogue
    }

    fn pictures(&self, r: &RecordRef) -> bool {
        self.file.images
            && matches!(r.source, Source::Catalogue | Source::Spotify)
            && matches!(r.kind, RecordKind::Album | RecordKind::Artist)
    }

    async fn front(&self, r: &RecordRef) -> Result<Option<chorus_metadata::picture::Picture>, SourceError> {
        // Only Spotify's image host: a verbatim `image_url` row could name any address.
        for url in
            self.file.picture_urls(r.kind, r.external_id()).await?.into_iter().filter(|u| u.starts_with(IMAGE_PREFIX))
        {
            if let Some(bytes) = self.web.image(&url).await? {
                let page = r.web_url();
                return Ok(Some(chorus_metadata::picture::Picture { bytes, page, credit: None, licence: None }));
            }
        }
        Ok(None)
    }
}

type Statement<'q> = sqlx::query::QueryAs<'q, sqlx::Sqlite, Row, sqlx::sqlite::SqliteArguments>;

/// A value with its SQLite type ("blob:1F…", "integer:12"): the encodings tell rows apart by type
/// (CATALOGUE.md §3).
fn typed(column: &str) -> String {
    format!("typeof({column}) || ':' || iif(typeof({column}) = 'blob', hex({column}), {column})")
}

fn failed(e: &sqlx::Error) -> SourceError {
    SourceError { origin: Source::Catalogue, class: RetryClass::Permanent, message: format!("catalogue file: {e}") }
}

fn refused(message: String) -> SourceError {
    SourceError { origin: Source::Catalogue, class: RetryClass::Permanent, message }
}

impl MetadataSource for Catalogue {
    fn source(&self) -> Source {
        Source::Catalogue
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            kinds: &[RecordKind::Track, RecordKind::Album, RecordKind::Artist],
            by_isrc: true,
            by_barcode: false,
            text_search: true,
        }
    }

    async fn by_id(&self, reference: &RecordRef) -> Result<Option<Record>, SourceError> {
        let id = reference.external_id();
        match reference.kind {
            RecordKind::Track => {
                let found = self.by_spotify_id("WHERE t.sp_id = ?", id).await?;
                Ok(found.into_iter().next().and_then(Document::record))
            }
            RecordKind::Album => self.album(id).await,
            RecordKind::Artist => Ok(self.shared_songs(id).await?.map(|s| s.record(reference.clone()))),
            other => Err(refused(format!("{other} records aren't looked up in the catalogue"))),
        }
    }

    fn decode(&self, reference: &RecordRef, payload: &str) -> Result<Record, SourceError> {
        let unreadable = |e: serde_json::Error| refused(format!("unreadable record: {e}"));
        let record = if reference.kind == RecordKind::Artist {
            Some(SharedSongs::read(payload).map_err(unreadable)?.record(reference.clone()))
        } else if reference.kind == RecordKind::Album {
            album_record(serde_json::from_str(payload).map_err(unreadable)?)
        } else {
            serde_json::from_str::<Document>(payload).map_err(unreadable)?.record()
        };
        record.ok_or_else(|| refused("a record without an id".to_owned()))
    }

    async fn contents(&self, of: &RecordRef, limit: usize) -> Result<Vec<Record>, SourceError> {
        if of.kind != RecordKind::Artist {
            return Err(refused(format!("a {} holds no albums", of.kind)));
        }
        let albums = self.albums_of(of.external_id()).await?;
        // Read from one track each: no list of tracks, and nothing to keep.
        let partial = |r: Record| Record { tracks: Vec::new(), payload: String::new(), ..r };
        Ok(albums.into_iter().take(limit).filter_map(|d| album_record(vec![d])).map(partial).collect())
    }

    async fn best_known(&self, artist: &RecordRef, limit: usize) -> Result<Vec<Record>, SourceError> {
        if artist.kind != RecordKind::Artist {
            return Err(refused(format!("a {} has no songs people know", artist.kind)));
        }
        let songs = self.songs_of(artist.external_id(), limit).await?;
        Ok(songs.into_iter().filter_map(Document::record).collect())
    }

    async fn candidates(&self, query: &Query, limit: usize) -> Result<Vec<Record>, SourceError> {
        let f = &query.facts;
        let found = if let Some(isrc) = f.isrcs.first() {
            self.by_isrc(isrc).await?
        } else if let Some(title) = &f.title {
            self.by_names(title, &f.artists).await?
        } else {
            Vec::new()
        };
        Ok(found.into_iter().take(limit).filter_map(Document::record).collect())
    }

    async fn genres(&self, kind: RecordKind, ids: &[String]) -> Result<Vec<(String, Vec<GenreShare>)>, SourceError> {
        if kind != RecordKind::Artist {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for id in ids {
            let Some(bytes) = spotify_bytes(id) else { continue };
            let names = sqlx::query_scalar::<_, String>(
                "SELECT g.name FROM artist_genre a JOIN genre g ON g.code = a.genre
                 WHERE a.artist = (SELECT rowid FROM artist WHERE sp_id = ?) ORDER BY g.name",
            )
            .bind(bytes.to_vec())
            .fetch_all(&self.db)
            .await
            .map_err(|e| failed(&e))?;
            // It lists them without votes.
            out.push((id.clone(), names.into_iter().map(|n| (n, Share::FULL)).collect()));
        }
        Ok(out)
    }
}
