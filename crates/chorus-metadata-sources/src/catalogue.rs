//! The Spotify catalogue file as a source (docs/design/CATALOGUE.md): one SQLite file prepared
//! outside chorus, opened read-only, absent on most servers. Its tables, encodings and lookup
//! costs are that document's; this module implements its recommended lookups (§6).
//!
//! * Exact: by ISRC, by Spotify id, an album by UPC with its tracks.
//! * Text: the artist's tracks filtered by title; the full-text index only for an artist the file
//!   doesn't know by that name or one with very many tracks (never `ORDER BY rank`, §6).
//! * Nothing outside the file ever holds its rowids: they change with each snapshot. References are
//!   Spotify ids.

use std::path::Path;
use std::time::Duration;

use chorus_domain::release::PartialDate;
use chorus_domain::retry::RetryClass;
use chorus_metadata::lookup::{
    Capabilities, MetadataSource, Query, Record, Related, RelatedRecord, SourceError, Stated,
};
use chorus_metadata::model::{Facts, FieldId, RecordKind, RecordRef, RecordingField, ReleaseField, Share, Source};
use chorus_metadata::normal::{Length, NameKey, Title};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use tracing::{info, warn};

/// The file format this reader knows (`meta.schema_version`).
const SCHEMA_VERSION: &str = "2";
/// The name-key rules the file's keys must come from (`meta.name_key_fixture_sha256`): with other
/// rules the text lookups miss names, so the file should be rebuilt.
pub const NAME_KEY_FIXTURE: &str = "9afedfe67c3f9b7d51c6a052aebdc2d1e0cc4937a658988c920a8304eee41d00";
/// Above this many credited tracks an artist's walk costs more than the text index.
const HUGE_ARTIST: i64 = 20_000;
/// Rows a text lookup reads before sorting by popularity.
const MAX_ROWS: i64 = 200;

/// The opened file.
#[derive(Debug, Clone)]
pub struct Catalogue {
    db: SqlitePool,
}

impl Catalogue {
    /// Open the file read-only and check its format.
    pub async fn open(path: &Path) -> Result<Self, SourceError> {
        let options = SqliteConnectOptions::new().filename(path).read_only(true).busy_timeout(Duration::from_secs(5));
        let db = SqlitePoolOptions::new().max_connections(4).connect_with(options).await.map_err(|e| failed(&e))?;
        let c = Self { db };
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
        info!(path = %path.display(), tracks, "Spotify catalogue opened");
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

    async fn by_spotify_id(&self, id: &str) -> Result<Vec<Document>, SourceError> {
        let tail = "WHERE t.sp_id = ?";
        match spotify_bytes(id) {
            Some(b) => self.tracks(tail, |q| q.bind(b.to_vec())).await,
            None => self.tracks(tail, |q| q.bind(id.to_owned())).await,
        }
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
        if (1..=HUGE_ARTIST).contains(&credited) {
            // Every title word inside the key; `instr` needs no escaping.
            let words = serde_json::to_string(&words).unwrap_or_default();
            let tail = format!(
                "WHERE t.rowid IN (SELECT x.track FROM artist a JOIN track_artist x ON x.artist = a.rowid WHERE a.name_key = ?)
                   AND NOT EXISTS (SELECT 1 FROM json_each(?) w WHERE instr(t.name_key, w.value) = 0)
                 ORDER BY t.popularity DESC, t.rowid LIMIT {MAX_ROWS}"
            );
            return self.tracks(&tail, |q| q.bind(key.as_str().to_owned()).bind(words.clone())).await;
        }
        // Words quoted: none is an operator.
        let quoted = |words: &[String]| words.iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(" ");
        let artist_words: Vec<String> =
            key.as_str().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect();
        let mut asked = format!("title : ({})", quoted(&words));
        if !artist_words.is_empty() {
            asked = format!("{asked} AND artist : ({})", quoted(&artist_words));
        }
        let tail = format!(
            "WHERE t.rowid IN (SELECT rowid FROM track_fts WHERE track_fts MATCH ? LIMIT {MAX_ROWS})
             ORDER BY t.popularity DESC, t.rowid"
        );
        self.tracks(&tail, |q| q.bind(asked.clone())).await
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

type Statement<'q> = sqlx::query::QueryAs<'q, sqlx::Sqlite, Row, sqlx::sqlite::SqliteArguments>;

#[derive(sqlx::FromRow)]
struct Row(
    String,
    Option<String>,
    String,
    i64,
    i64,
    i64,
    i64,
    String,
    String,
    Option<String>,
    String,
    i64,
    i64,
    Option<String>,
    Option<String>,
    String,
);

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

// ───────────────────────────── encodings (CATALOGUE.md §3) ─────────────────────────────

const BASE62: &[u8; 62] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

fn spotify_bytes(id: &str) -> Option<[u8; 16]> {
    if id.len() != 22 {
        return None;
    }
    id.bytes()
        .try_fold(0u128, |n, c| {
            let digit = BASE62.iter().position(|b| *b == c)?;
            n.checked_mul(62)?.checked_add(u128::try_from(digit).ok()?)
        })
        .map(u128::to_be_bytes)
}

fn spotify_text(mut n: u128) -> String {
    let mut out = [b'0'; 22];
    for c in out.iter_mut().rev() {
        *c = BASE62[usize::try_from(n % 62).unwrap_or_default()];
        n /= 62;
    }
    out.iter().map(|b| char::from(*b)).collect()
}

/// An ISRC as the file's base-36 number; `None` for another shape (kept as text there).
fn isrc_number(isrc: &str) -> Option<i64> {
    let plain = isrc.len() == 12 && isrc.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase());
    plain.then(|| i64::from_str_radix(isrc, 36).ok()).flatten()
}

fn isrc_text(mut n: u64) -> String {
    let mut out = [b'0'; 12];
    for c in out.iter_mut().rev() {
        *c = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"[usize::try_from(n % 36).unwrap_or_default()];
        n /= 36;
    }
    out.iter().map(|b| char::from(*b)).collect()
}

/// A [`typed`] value as text, its number decoded by `decode`.
fn read(cell: &str, decode: impl Fn(u64) -> String) -> String {
    match cell.split_once(':') {
        Some(("integer", n)) => n.parse().map_or_else(|_| n.to_owned(), decode),
        Some(("blob", hex)) => u128::from_str_radix(hex, 16).map_or_else(|_| hex.to_owned(), spotify_text),
        Some((_, text)) => text.to_owned(),
        None => String::new(),
    }
}

// ───────────────────────────── records ─────────────────────────────

/// A catalogue track with its album, as kept in `source_record`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Document {
    id: String,
    isrc: Option<String>,
    name: String,
    duration_ms: u64,
    disc: u32,
    number: u32,
    popularity: i64,
    album_id: String,
    album: String,
    upc: Option<String>,
    date: Option<String>,
    total_tracks: u32,
    album_type: Option<String>,
    label: Option<String>,
    /// `(Spotify id, name)`, the main artist first.
    artists: Vec<(String, String)>,
}

impl Document {
    fn read(r: Row) -> Self {
        let artists: Vec<(String, String)> = serde_json::from_str(&r.15).unwrap_or_default();
        let small = |n: i64| u32::try_from(n).unwrap_or(0);
        let date = read(&r.10, |n| format!("{:04}-{:02}-{:02}", n / 10_000, n / 100 % 100, n % 100));
        // Precision 0 is a year, 1 a month, 2 a day.
        let shown = match r.11 {
            0 => date.get(..4),
            1 => date.get(..7),
            _ => Some(date.as_str()),
        };
        Self {
            id: read(&r.0, |n| n.to_string()),
            isrc: r.1.map(|i| read(&i, isrc_text)).filter(|i| !i.is_empty()),
            name: r.2,
            duration_ms: u64::try_from(r.3).unwrap_or(0),
            disc: small(r.4),
            number: small(r.5),
            popularity: r.6,
            album_id: read(&r.7, |n| n.to_string()),
            album: r.8,
            // Stored with a leading 1, so its own zeros survive.
            upc: r.9.map(|u| read(&u, |n| n.to_string().split_off(1))).filter(|u| !u.is_empty()),
            date: shown.and_then(PartialDate::parse).map(|d| d.to_string()),
            total_tracks: small(r.12),
            album_type: r.13,
            label: r.14,
            artists: artists.into_iter().map(|(id, name)| (read(&id, |n| n.to_string()), name)).collect(),
        }
    }

    fn record(self) -> Option<Record> {
        let reference = RecordRef::new(Source::Catalogue, RecordKind::Track, self.id.clone()).ok()?;
        let names: Vec<String> = self.artists.iter().map(|(_, n)| n.clone()).collect();
        let credit = (!names.is_empty()).then(|| names.join(", "));
        let mut stated = Vec::new();
        let mut say = |field, value: Option<String>| {
            stated.extend(value.map(|value| Stated { field, value, share: Share::FULL }));
        };
        say(FieldId::Recording(RecordingField::Title), Some(self.name.clone()));
        say(FieldId::Recording(RecordingField::Credit), credit.clone());
        say(FieldId::Recording(RecordingField::Length), Some(self.duration_ms.to_string()));
        say(FieldId::Recording(RecordingField::Isrc), self.isrc.clone());
        say(FieldId::Release(ReleaseField::Title), Some(self.album.clone()));
        say(FieldId::Release(ReleaseField::Date), self.date.clone());
        say(FieldId::Release(ReleaseField::Barcode), self.upc.clone());
        say(FieldId::Release(ReleaseField::Label), self.label.clone());
        let artist = |(id, name): &(String, String)| {
            let reference = RecordRef::new(Source::Catalogue, RecordKind::Artist, id.clone()).ok()?;
            Some(RelatedRecord {
                relation: Related::CreditedArtist,
                reference,
                name: name.clone(),
                credited_as: None,
                share: Share::FULL,
            })
        };
        let album = RecordRef::new(Source::Catalogue, RecordKind::Album, self.album_id.clone()).ok();
        let album = album.map(|reference| RelatedRecord {
            relation: Related::Group,
            reference,
            name: self.album.clone(),
            credited_as: None,
            share: Share::FULL,
        });
        let related = self.artists.iter().filter_map(artist).chain(album).collect();
        let payload = serde_json::to_string(&self).ok()?;
        let facts = Facts {
            title: Some(self.name),
            credit,
            artists: names,
            release_title: Some(self.album),
            isrcs: self.isrc.into_iter().collect(),
            length: Some(Length::millis(self.duration_ms)),
            disc: Some(self.disc),
            track_position: Some(self.number),
            track_count: Some(self.total_tracks),
            date: self.date.as_deref().and_then(PartialDate::parse),
            barcode: self.upc,
            ..Facts::default()
        };
        Some(Record { reference, facts, tracks: Vec::new(), stated, related, payload })
    }
}

impl MetadataSource for Catalogue {
    fn source(&self) -> Source {
        Source::Catalogue
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: &[RecordKind::Track], by_isrc: true, by_barcode: false, text_search: true }
    }

    async fn by_id(&self, reference: &RecordRef) -> Result<Option<Record>, SourceError> {
        if reference.kind != RecordKind::Track {
            return Err(refused(format!("{} records aren't looked up in the catalogue", reference.kind)));
        }
        Ok(self.by_spotify_id(reference.external_id()).await?.into_iter().next().and_then(Document::record))
    }

    fn decode(&self, _: &RecordRef, payload: &str) -> Result<Record, SourceError> {
        let document: Document =
            serde_json::from_str(payload).map_err(|e| refused(format!("unreadable record: {e}")))?;
        document.record().ok_or_else(|| refused("a record without an id".to_owned()))
    }

    async fn candidates(&self, query: &Query, limit: usize) -> Result<Vec<Record>, SourceError> {
        let f = &query.facts;
        let found = if let Some(isrc) = f.isrcs.first() {
            self.by_isrc(isrc).await?
        } else if let (Some(title), Some(artist)) = (&f.title, f.artists.first()) {
            self.by_text(title, artist).await?
        } else {
            Vec::new()
        };
        Ok(found.into_iter().take(limit).filter_map(Document::record).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_codes_round_trip() {
        for id in ["4uLU6hMCjMI75M1A2tKUQC", "0000000000000000000001", "7ouMYWpwJ422jRcDASZB7P"] {
            assert_eq!(spotify_text(u128::from_be_bytes(spotify_bytes(id).unwrap())), id);
        }
        assert_eq!(spotify_bytes("short"), None);
        assert_eq!(spotify_bytes("ZZZZZZZZZZZZZZZZZZZZZZ"), None, "over 128 bits: kept as text");
        let n = isrc_number("GBAYE0601498").unwrap();
        assert_eq!(isrc_text(u64::try_from(n).unwrap()), "GBAYE0601498");
        assert_eq!(isrc_number("GB-AYE-06-01"), None);
        assert_eq!(read("integer:10094631", |n| n.to_string().split_off(1)), "0094631");
    }
}
