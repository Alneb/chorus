//! The catalogue reader on a small file with the real file's tables and encodings
//! (catalogue-prepare.py, schema version 2).

use chorus_metadata::lookup::{MetadataSource, Query, Related};
use chorus_metadata::model::{Facts, FieldId, RecordKind, RecordRef, ReleaseGroupField, Source};
use chorus_metadata::normal::{Length, NameKey};
use chorus_metadata_sources::catalogue::{Catalogue, NAME_KEY_FIXTURE};
use sha2::{Digest, Sha256};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool};

const SCHEMA: &str = "
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE track (rowid INTEGER PRIMARY KEY, sp_id BLOB NOT NULL, isrc ANY, name TEXT NOT NULL, name_key TEXT NOT NULL,
  duration_ms INTEGER NOT NULL, album INTEGER NOT NULL, disc INTEGER NOT NULL, number INTEGER NOT NULL,
  popularity INTEGER NOT NULL, explicit INTEGER NOT NULL);
CREATE TABLE album_type (code INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE label (code INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE album (rowid INTEGER PRIMARY KEY, sp_id BLOB NOT NULL, upc ANY, name TEXT NOT NULL, name_key TEXT NOT NULL,
  type INTEGER NOT NULL, release_date ANY NOT NULL, date_precision INTEGER NOT NULL, total_tracks INTEGER NOT NULL,
  label INTEGER, popularity INTEGER NOT NULL);
CREATE TABLE artist (rowid INTEGER PRIMARY KEY, sp_id BLOB NOT NULL, name TEXT NOT NULL, name_key TEXT NOT NULL,
  popularity INTEGER NOT NULL, followers INTEGER NOT NULL);
CREATE TABLE track_artist (track INTEGER NOT NULL, artist INTEGER NOT NULL, position INTEGER NOT NULL,
  PRIMARY KEY (track, position)) WITHOUT ROWID;
CREATE VIRTUAL TABLE track_fts USING fts5(title, artist, content='', detail=column, columnsize=0,
  tokenize='unicode61 remove_diacritics 2');
INSERT INTO album_type VALUES (1, 'album'), (2, 'compilation');
INSERT INTO label VALUES (1, 'Hyperdub');
";

/// GBAYE0601498 as the file stores it.
const ISRC: i64 = 2_147_277_619_081_651_148;

async fn write(path: &std::path::Path, version: &str) {
    let db =
        SqlitePool::connect_with(SqliteConnectOptions::new().filename(path).create_if_missing(true)).await.unwrap();
    sqlx::raw_sql(SCHEMA).execute(&db).await.unwrap();
    for (k, v) in [("schema_version", version), ("name_key_fixture_sha256", NAME_KEY_FIXTURE)] {
        sqlx::query("INSERT INTO meta VALUES (?, ?)").bind(k).bind(v).execute(&db).await.unwrap();
    }
    for (row, upc, name, kind, date, precision) in [
        (1i64, Some(10_666_017_173_023i64), "Untrue", 1i64, 20_071_105i64, 2i64),
        (2, None, "Hyperdub 5", 2, 20_090_000, 0),
    ] {
        sqlx::query("INSERT INTO album VALUES (?, ?, ?, ?, ?, ?, ?, ?, 13, 1, 50)")
            .bind(row)
            .bind(u128::try_from(row).unwrap().to_be_bytes().to_vec())
            .bind(upc)
            .bind(name)
            .bind(NameKey::text(name).as_str())
            .bind(kind)
            .bind(date)
            .bind(precision)
            .execute(&db)
            .await
            .unwrap();
    }
    let artist = |row: i64, name: &'static str| {
        sqlx::query("INSERT INTO artist VALUES (?, ?, ?, ?, 60, 1000)")
            .bind(row)
            .bind(u128::try_from(row).unwrap().to_be_bytes().to_vec())
            .bind(name)
            .bind(NameKey::artist(name).into_string())
    };
    artist(1, "Burial").execute(&db).await.unwrap();
    artist(2, "Four Tet").execute(&db).await.unwrap();
    for (row, name, album, popularity) in
        [(1i64, "Archangel", 1i64, 60i64), (2, "Archangel", 2, 70), (3, "Moth", 2, 40)]
    {
        sqlx::query("INSERT INTO track VALUES (?, ?, ?, ?, ?, 238000, ?, 1, 2, ?, 0)")
            .bind(row)
            .bind(u128::try_from(row).unwrap().to_be_bytes().to_vec())
            .bind((row < 3).then_some(ISRC))
            .bind(name)
            .bind(NameKey::text(name).as_str())
            .bind(album)
            .bind(popularity)
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO track_artist VALUES (?, 1, 0)").bind(row).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO track_fts (rowid, title, artist) VALUES (?, ?, 'burial')")
            .bind(row)
            .bind(NameKey::text(name).as_str())
            .execute(&db)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO track_artist VALUES (3, 2, 1)").execute(&db).await.unwrap();
    db.close().await;
}

fn query(facts: Facts) -> Query {
    Query { kind: RecordKind::Track, facts, tracks: vec![], partial: false }
}

fn song(title: &str, artist: &str) -> Query {
    query(Facts { title: Some(title.into()), artists: vec![artist.into()], ..Facts::default() })
}

#[tokio::test]
async fn songs_are_found_by_isrc_id_and_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalogue.db");
    write(&path, "2").await;
    let c = Catalogue::open(&path).await.unwrap();

    let by_isrc =
        c.candidates(&query(Facts { isrcs: vec!["gbaye0601498".into()], ..Facts::default() }), 10).await.unwrap();
    assert_eq!(by_isrc.len(), 2);
    assert_eq!(by_isrc[0].facts.release_title.as_deref(), Some("Hyperdub 5"), "the most popular copy first");
    assert_eq!(by_isrc[0].facts.date.unwrap().to_string(), "2009");
    let untrue = &by_isrc[1];
    assert_eq!(untrue.facts.isrcs, ["GBAYE0601498"]);
    assert_eq!(untrue.facts.barcode.as_deref(), Some("0666017173023"));
    assert_eq!(untrue.facts.date.unwrap().to_string(), "2007-11-05");
    assert_eq!(untrue.facts.length, Some(Length::millis(238_000)));
    assert_eq!(untrue.reference.external_id(), "0000000000000000000001");

    let same = c.by_id(&untrue.reference).await.unwrap().unwrap();
    assert_eq!(&same, untrue);
    assert_eq!(c.decode(&same.reference, &same.payload).unwrap(), same, "the kept record reads the same");
    let none = RecordRef::new(Source::Catalogue, RecordKind::Track, "not an id").unwrap();
    assert!(c.by_id(&none).await.unwrap().is_none());

    let by_text = c.candidates(&song("Moth (Remastered)", "Burial"), 10).await.unwrap();
    assert_eq!(by_text.len(), 1);
    assert_eq!(by_text[0].facts.artists, ["Burial", "Four Tet"]);
    assert_eq!(by_text[0].related(Related::CreditedArtist).count(), 2);
    // Led by somebody the file doesn't know, and with its name in two scripts.
    for (title, artists) in [("Moth", vec!["Ana Pol", "Burial"]), ("蛾の夜 - Moth", vec!["Burial"])] {
        let artists = artists.into_iter().map(str::to_owned).collect();
        let asked = query(Facts { title: Some(title.into()), artists, ..Facts::default() });
        assert_eq!(c.candidates(&asked, 10).await.unwrap().len(), 1, "{title}");
    }
    // An artist the file knows by another name: the text index answers, and quotes are no syntax.
    assert_eq!(c.candidates(&song("Archangel", "Burial, William"), 10).await.unwrap().len(), 0);
    assert_eq!(c.candidates(&song("\"Archangel\" OR", "burial"), 10).await.unwrap().len(), 0);
}

#[tokio::test]
async fn a_song_of_somebody_with_very_many_is_found_by_its_words() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalogue.db");
    write(&path, "2").await;
    let db = SqlitePool::connect_with(SqliteConnectOptions::new().filename(&path)).await.unwrap();
    // 1,100 more they only play on, led by the other; one of a namesake with their words in the name.
    sqlx::raw_sql(
        "INSERT INTO artist VALUES (3, zeroblob(16), 'Burial Choir', 'burial choir', 1, 1);
         WITH RECURSIVE n(i) AS (SELECT 100 UNION ALL SELECT i + 1 FROM n WHERE i < 1200)
         INSERT INTO track SELECT i, zeroblob(16), NULL, 'Piece ' || i, 'piece ' || i, 1000, 2, 1, i, 1, 0 FROM n;
         INSERT INTO track_artist SELECT rowid, 2, 0 FROM track WHERE rowid >= 100;
         INSERT INTO track_artist SELECT rowid, 1, 1 FROM track WHERE rowid >= 100;
         INSERT INTO track_fts (rowid, title, artist) SELECT rowid, name_key, 'four tet' FROM track WHERE rowid >= 100;
         INSERT INTO track VALUES (9, zeroblob(16), NULL, 'Moth', 'moth', 1000, 2, 1, 9, 99, 0);
         INSERT INTO track_artist VALUES (9, 3, 0);
         INSERT INTO track_fts (rowid, title, artist) VALUES (9, 'moth', 'burial choir');",
    )
    .execute(&db)
    .await
    .unwrap();
    db.close().await;
    let c = Catalogue::open(&path).await.unwrap();
    let found = c.candidates(&song("Moth", "Burial"), 10).await.unwrap();
    assert_eq!(found.iter().map(|r| r.facts.artists.clone()).collect::<Vec<_>>(), [["Burial", "Four Tet"]]);
    // One they don't lead is found as well.
    assert_eq!(c.candidates(&song("Piece 700", "Burial"), 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn an_album_has_its_tracks_and_an_artist_their_own_albums() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalogue.db");
    write(&path, "2").await;
    let c = Catalogue::open(&path).await.unwrap();
    let of = |kind, n: u8| RecordRef::new(Source::Catalogue, kind, format!("{n:022}")).unwrap();

    let sampler = c.by_id(&of(RecordKind::Album, 2)).await.unwrap().unwrap();
    let titles: Vec<_> = sampler.tracks.iter().map(|t| t.title.as_deref().unwrap()).collect();
    assert_eq!(titles, ["Archangel", "Moth"]);
    assert_eq!(sampler.tracks[1].artists, ["Burial", "Four Tet"]);
    assert_eq!(sampler.tracks[0].mbid.as_deref(), Some("0000000000000000000002"), "its own id there");
    assert_eq!(sampler.facts.track_count, Some(13), "the file has two of them");
    assert_eq!(sampler.facts.artists, ["Burial"], "who leads its tracks");
    let kinds: Vec<_> = sampler.values(FieldId::ReleaseGroup(ReleaseGroupField::SecondaryType)).collect();
    assert_eq!(kinds, ["compilation"]);
    assert_eq!(c.decode(&sampler.reference, &sampler.payload).unwrap(), sampler, "the kept record reads the same");
    assert!(c.by_id(&of(RecordKind::Album, 9)).await.unwrap().is_none());

    let albums = c.contents(&of(RecordKind::Artist, 1), 10).await.unwrap();
    let names: Vec<_> = albums.iter().map(|a| a.facts.title.as_deref().unwrap()).collect();
    assert_eq!(names, ["Hyperdub 5", "Untrue"], "the latest first");
    assert!(albums.iter().all(|a| a.tracks.is_empty() && a.payload.is_empty()), "only listed");
    assert!(c.contents(&of(RecordKind::Artist, 2), 10).await.unwrap().is_empty(), "they only appear on one");
}

#[tokio::test]
async fn an_artists_best_known_songs_are_those_they_lead() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalogue.db");
    write(&path, "2").await;
    let c = Catalogue::open(&path).await.unwrap();
    let of = |n: u8| RecordRef::new(Source::Catalogue, RecordKind::Artist, format!("{n:022}")).unwrap();
    let songs = c.best_known(&of(1), 2).await.unwrap();
    let names: Vec<_> =
        songs.iter().map(|s| (s.facts.title.as_deref().unwrap(), s.facts.release_title.as_deref().unwrap())).collect();
    assert_eq!(names, [("Archangel", "Hyperdub 5"), ("Archangel", "Untrue")], "the most popular first");
    assert_eq!(c.best_known(&of(1), 10).await.unwrap().len(), 3);
    assert!(c.best_known(&of(2), 10).await.unwrap().is_empty(), "only a guest");
}

#[tokio::test]
async fn a_file_of_another_format_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalogue.db");
    write(&path, "3").await;
    assert!(Catalogue::open(&path).await.unwrap_err().message.contains("format \"3\""));
    assert!(Catalogue::open(&dir.path().join("missing.db")).await.is_err(), "never created");
}

/// The constant follows the fixture both sides check their name keys with.
#[test]
fn the_name_rules_hash_is_todays() {
    let fixture = include_bytes!("../../../chorus-domain/tests/fixtures/name-keys.jsonl");
    let hash = Sha256::digest(fixture).iter().fold(String::new(), |mut s, b| {
        use std::fmt::Write;
        let _ = write!(s, "{b:02x}");
        s
    });
    assert_eq!(hash, NAME_KEY_FIXTURE, "name rules changed: update the constant, and catalogue files need a rebuild");
}

/// The image extras (CATALOGUE.md §4) give each album its pictures' addresses, the widest first,
/// rebuilt from the dictionary, the raw hashes and the verbatim rows alike.
#[tokio::test]
async fn an_albums_pictures_are_rebuilt_from_the_image_tables() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.db");
    write(&path, "2").await;
    let plain = Catalogue::open(&path).await.unwrap();
    assert!(!plain.has_images());
    let one = "0000000000000000000001";
    assert_eq!(plain.picture_urls(RecordKind::Album, one).await.unwrap(), Vec::<String>::new());
    drop(plain);
    let db = SqlitePool::connect_with(SqliteConnectOptions::new().filename(&path)).await.unwrap();
    sqlx::raw_sql(
        "CREATE TABLE image_head (code INTEGER PRIMARY KEY, head TEXT NOT NULL, width INTEGER, height INTEGER);
         CREATE TABLE image (kind INTEGER NOT NULL, owner INTEGER NOT NULL, id BLOB NOT NULL, heads INTEGER NOT NULL,
           PRIMARY KEY (kind, owner, id)) WITHOUT ROWID;
         CREATE TABLE image_raw (kind INTEGER NOT NULL, owner INTEGER NOT NULL, hash BLOB NOT NULL, width INTEGER,
           height INTEGER, PRIMARY KEY (kind, owner, hash)) WITHOUT ROWID;
         CREATE TABLE image_url (kind INTEGER NOT NULL, owner INTEGER NOT NULL, url TEXT NOT NULL, width INTEGER,
           height INTEGER, PRIMARY KEY (kind, owner, url)) WITHOUT ROWID;
         INSERT INTO image_head VALUES (0, 'ab67616d0000b273', 640, 640), (1, 'ab67616d00001e02', 300, 300);
         INSERT INTO image VALUES (0, 1, x'0102030405060708090a0b0c', 3), (1, 1, x'ffffffffffffffffffffffff', 1);
         INSERT INTO image_raw VALUES (0, 1, x'00112233445566778899aabbccddeeff00112233', 64, 64);
         INSERT INTO image_url VALUES (0, 2, 'https://i.scdn.co/image/other', 100, 100);",
    )
    .execute(&db)
    .await
    .unwrap();
    db.close().await;
    let file = Catalogue::open(&path).await.unwrap();
    assert!(file.has_images());
    assert_eq!(
        file.picture_urls(RecordKind::Album, one).await.unwrap(),
        [
            "https://i.scdn.co/image/ab67616d0000b2730102030405060708090a0b0c",
            "https://i.scdn.co/image/ab67616d00001e020102030405060708090a0b0c",
            "https://i.scdn.co/image/00112233445566778899aabbccddeeff00112233",
        ],
        "an artist's row (kind 1) with the same owner is not the album's"
    );
    assert_eq!(
        file.picture_urls(RecordKind::Album, "0000000000000000000002").await.unwrap(),
        ["https://i.scdn.co/image/other"]
    );
    assert_eq!(file.picture_urls(RecordKind::Track, one).await.unwrap(), Vec::<String>::new());
}
