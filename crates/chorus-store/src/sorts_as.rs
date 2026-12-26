//! What names in other scripts are sorted by: their readings in Latin letters (`sorts_as` in migration 0055;
//! docs/design/METADATA.md). The lists order by `ifnull(sorts_as, name)`, so they take each page from an index; the
//! readings are written here, for whatever a transaction left without one.

use chorus_domain::key::{KeyKind, sort_key};
use chorus_readings::reading;
use sqlx::{SqliteConnection, SqlitePool};

use crate::Result;

/// Names read at a time: a first scan can leave thousands.
const AT_ONCE: usize = 1_000;

/// The names with no reading yet, and how to write one, of titles and printed credits. The conditions are the partial
/// indexes' own, so that a look at a library with nothing to read costs nothing.
const PLAIN: [(&str, &str); 3] = [
    (
        "SELECT release_id, text FROM release_alias INDEXED BY release_alias_unread
         WHERE sorts_as IS NULL AND is_primary = 1 AND text GLOB '*[^ -ɏ]*' LIMIT ?",
        "UPDATE release_alias SET sorts_as = ? WHERE release_id = ? AND is_primary = 1",
    ),
    (
        "SELECT id, title FROM track INDEXED BY track_unread WHERE sorts_as IS NULL AND title GLOB '*[^ -ɏ]*' LIMIT ?",
        "UPDATE track SET sorts_as = ? WHERE id = ?",
    ),
    (
        "SELECT credit_id, credited_as FROM artist_credit_part INDEXED BY artist_credit_part_unread
         WHERE sorts_as IS NULL AND position = 0 AND credited_as GLOB '*[^ -ɏ]*' LIMIT ?",
        "UPDATE artist_credit_part SET sorts_as = ? WHERE credit_id = ? AND position = 0",
    ),
];

/// Read every name that has no reading (the first start after the migration: all of them).
pub(crate) async fn fill(writer: &SqlitePool) -> Result<()> {
    let mut tx = writer.begin().await?;
    read(&mut tx).await?;
    tx.commit().await?;
    Ok(())
}

/// Read the names this transaction left without a reading. One that turns out to need none (it only has a curly
/// quote) gets itself, so nobody looks at it again.
pub(crate) async fn read(conn: &mut SqliteConnection) -> Result<()> {
    for (unread, write) in PLAIN {
        loop {
            let names: Vec<(i64, String)> = sqlx::query_as(unread).bind(at_once()).fetch_all(&mut *conn).await?;
            for (id, name) in &names {
                sqlx::query(write).bind(reading(name, []).into_owned()).bind(id).execute(&mut *conn).await?;
            }
            if names.len() < AT_ONCE {
                break;
            }
        }
    }
    read_artists(conn).await
}

/// An artist's sort name and romanised alias are somebody's word, and go before a reading.
async fn read_artists(conn: &mut SqliteConnection) -> Result<()> {
    loop {
        let artists: Vec<(i64, String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT al.artist_id, al.text, a.sort_name,
                    (SELECT r.text FROM artist_alias r WHERE r.artist_id = al.artist_id AND r.kind = 'romanised'
                     ORDER BY r.is_primary DESC, r.sort_key, r.text LIMIT 1)
             FROM artist_alias al INDEXED BY artist_alias_unread JOIN artist a ON a.id = al.artist_id
             WHERE al.sorts_as IS NULL AND al.is_primary = 1 AND al.text GLOB '*[^ -ɏ]*' LIMIT ?",
        )
        .bind(at_once())
        .fetch_all(&mut *conn)
        .await?;
        for (id, name, sort_name, romanised) in &artists {
            let known = [sort_name.as_deref(), romanised.as_deref()].into_iter().flatten();
            sqlx::query("UPDATE artist_alias SET sorts_as = ? WHERE artist_id = ? AND is_primary = 1")
                .bind(sort_key(&reading(name, known), KeyKind::Artist))
                .bind(id)
                .execute(&mut *conn)
                .await?;
        }
        if artists.len() < AT_ONCE {
            return Ok(());
        }
    }
}

fn at_once() -> i64 {
    i64::try_from(AT_ONCE).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use crate::testutil::{add_file, artist, file, store};
    use crate::{AlbumOrder, Editions, Store, TrackOrder};

    /// A store with an artist, an album and a song of each of these names.
    async fn library(names: &[&str]) -> (Store, tempfile::TempDir) {
        let (store, dir) = store().await;
        for (n, name) in names.iter().enumerate() {
            let mut f = file(&format!("{n}/1.opus"), name, u32::try_from(n).unwrap() + 1, Codec::Opus);
            f.tags.album = (*name).to_owned();
            f.tags.artists = vec![artist(name)];
            f.tags.album_artists = vec![artist(name)];
            add_file(&store, &f).await;
        }
        (store, dir)
    }

    async fn artists(store: &Store) -> Vec<String> {
        store.artists().await.unwrap().into_iter().map(|a| a.name).collect()
    }

    #[tokio::test]
    async fn lists_place_other_scripts_by_their_reading() {
        let (store, _dir) = library(&["Zebra", "Волна", "Umber", "Wren\u{2019}s Nest", "Amber"]).await;
        let by_name = ["Amber", "Umber", "Волна", "Wren\u{2019}s Nest", "Zebra"];
        assert_eq!(artists(&store).await, by_name);
        for order in [AlbumOrder::AlphabeticalByName, AlbumOrder::AlphabeticalByArtist] {
            let albums = store.albums(order, Editions::Every, 0, 10).await.unwrap();
            assert_eq!(albums.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), by_name);
        }
        for order in [TrackOrder::ByTitle, TrackOrder::ByArtist] {
            let songs = store.tracks_ordered(order, 10, 0).await.unwrap();
            assert_eq!(songs.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), by_name);
        }
    }

    #[tokio::test]
    async fn a_given_name_goes_before_the_reading_and_a_new_title_is_read_anew() {
        let (store, _dir) = library(&["Волна", "Birch", "Zebra"]).await;
        assert_eq!(artists(&store).await, ["Birch", "Волна", "Zebra"]);
        let id = store.artists().await.unwrap()[1].id.raw();

        let mut tx = store.write().await.unwrap();
        for sql in [
            "INSERT INTO artist_alias (artist_id, text, key, sort_key, kind, source, is_primary)
             VALUES (?, 'Zzyva', 'zzyva', 'zzyva', 'romanised', 'musicbrainz', 0)",
            "UPDATE track SET title = 'Арка' WHERE title = 'Zebra' AND ? > 0",
        ] {
            sqlx::query(sql).bind(id).execute(tx.conn()).await.unwrap();
        }
        super::read(tx.conn()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(artists(&store).await, ["Birch", "Zebra", "Волна"]);
        let songs = store.tracks_ordered(TrackOrder::ByTitle, 10, 0).await.unwrap();
        assert_eq!(songs.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Арка", "Birch", "Волна"]);

        // The owner's sort name is the last word.
        let mut tx = store.write().await.unwrap();
        sqlx::query("UPDATE artist SET sort_name = 'Alder' WHERE id = ?").bind(id).execute(tx.conn()).await.unwrap();
        super::read(tx.conn()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(artists(&store).await, ["Волна", "Birch", "Zebra"]);
    }
}
