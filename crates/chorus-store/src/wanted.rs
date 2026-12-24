//! What a person wants to have [G-035] (`wanted`, `wanted_artist`), and how much of an album is here as files.

use std::cmp::Reverse;
use std::collections::HashMap;

use chorus_domain::entity::{Artist, Release};
use chorus_domain::id::{ArtistUid, Id, Mbid, UserId};
use chorus_domain::time::UnixMs;

use crate::holes::Edition;
use crate::{Result, Store, WriteTx};

/// An album somebody wants, as it is written down.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewWanted {
    /// Its page's address.
    pub at: String,
    /// It is here, and wanted in better quality.
    pub better: bool,
    pub title: String,
    pub artist: String,
    pub date: Option<String>,
    pub songs: Option<u32>,
    /// Where its picture is, as JSON.
    pub picture: Option<String>,
    /// It comes from an artist they follow.
    pub followed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantedRow {
    pub id: i64,
    pub album: NewWanted,
    pub added: UnixMs,
}

/// An artist whose new albums somebody wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantedArtistRow {
    pub id: i64,
    pub name: String,
    pub mbid: Option<Mbid<Artist>>,
    /// The one here with that MusicBrainz id.
    pub here: Option<ArtistUid>,
}

/// How much of an album is here, by the edition with most of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AlbumFiles {
    /// Its songs with a file.
    pub have: u32,
    /// Those it is known to lack.
    pub missing: u32,
    /// Every file's song is here lossless.
    pub lossless: bool,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    at: String,
    better: bool,
    title: String,
    artist: String,
    date: Option<String>,
    songs: Option<i64>,
    picture: Option<String>,
    followed: bool,
    added_at: i64,
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl WriteTx {
    /// Put an album on the user's list. One that is there is written again; one that comes by itself changes
    /// nothing that is there or was taken off. Whether the list has another row to show.
    pub async fn want_album(&mut self, user: UserId, album: &NewWanted) -> Result<bool> {
        let done = sqlx::query(
            "INSERT INTO wanted (user_id, at, better, title, artist, date, songs, picture, followed, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (user_id, at) DO UPDATE SET
                better = excluded.better, title = excluded.title, artist = excluded.artist, date = excluded.date,
                songs = excluded.songs, picture = excluded.picture, followed = 0, dropped = 0,
                added_at = excluded.added_at
             WHERE excluded.followed = 0",
        )
        .bind(user.raw())
        .bind(&album.at)
        .bind(album.better)
        .bind(&album.title)
        .bind(&album.artist)
        .bind(&album.date)
        .bind(album.songs.filter(|n| *n > 0).map(i64::from))
        .bind(&album.picture)
        .bind(album.followed)
        .bind(self.now().0)
        .execute(self.conn())
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Take an album off. Whether it was there.
    pub async fn unwant_album(&mut self, user: UserId, id: i64) -> Result<bool> {
        let kept =
            sqlx::query("UPDATE wanted SET dropped = 1 WHERE id = ? AND user_id = ? AND followed = 1 AND dropped = 0")
                .bind(id)
                .bind(user.raw())
                .execute(self.conn())
                .await?;
        if kept.rows_affected() > 0 {
            return Ok(true);
        }
        let gone = sqlx::query("DELETE FROM wanted WHERE id = ? AND user_id = ? AND followed = 0")
            .bind(id)
            .bind(user.raw())
            .execute(self.conn())
            .await?;
        Ok(gone.rows_affected() > 0)
    }

    /// Follow an artist: `who` tells them from every other (their MusicBrainz id, else their name's key).
    pub async fn want_artist(&mut self, user: UserId, who: &str, name: &str, mbid: Option<Mbid<Artist>>) -> Result<()> {
        sqlx::query(
            "INSERT INTO wanted_artist (user_id, who, name, mbid, added_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (user_id, who) DO UPDATE SET name = excluded.name",
        )
        .bind(user.raw())
        .bind(who)
        .bind(name)
        .bind(mbid.map(|m| m.to_string()))
        .bind(self.now().0)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Whether they were followed.
    pub async fn unwant_artist(&mut self, user: UserId, id: i64) -> Result<bool> {
        let gone = sqlx::query("DELETE FROM wanted_artist WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(user.raw())
            .execute(self.conn())
            .await?;
        Ok(gone.rows_affected() > 0)
    }
}

impl Store {
    /// The user's list, the last one added first.
    pub async fn wanted_albums(&self, user: UserId) -> Result<Vec<WantedRow>> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT id, at, better, title, artist, date, songs, picture, followed, added_at FROM wanted
             WHERE user_id = ? AND dropped = 0 ORDER BY added_at DESC, id DESC",
        )
        .bind(user.raw())
        .fetch_all(self.reader())
        .await?;
        let row = |r: Row| WantedRow {
            id: r.id,
            album: NewWanted {
                at: r.at,
                better: r.better,
                title: r.title,
                artist: r.artist,
                date: r.date,
                songs: r.songs.and_then(|n| u32::try_from(n).ok()),
                picture: r.picture,
                followed: r.followed,
            },
            added: UnixMs(r.added_at),
        };
        Ok(rows.into_iter().map(row).collect())
    }

    /// The artists whose new albums the user wants, by name.
    pub async fn wanted_artists(&self, user: UserId) -> Result<Vec<WantedArtistRow>> {
        let rows: Vec<(i64, String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT w.id, w.name, w.mbid, a.uuid FROM wanted_artist w LEFT JOIN artist a ON a.mbid = w.mbid AND a.hidden = 0
             WHERE w.user_id = ? ORDER BY w.name COLLATE NOCASE, w.id",
        )
        .bind(user.raw())
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|(id, name, mbid, here)| {
                Ok(WantedArtistRow {
                    id,
                    name,
                    mbid: mbid.map(|m| crate::artist_graph::mbid("wanted_artist", &m)).transpose()?,
                    here: here.map(|u| crate::browse::uid_of("artist", u)).transpose()?,
                })
            })
            .collect()
    }

    /// How much of the albums these releases are of is here as files. One with none is left out.
    pub async fn files_of_albums(&self, releases: &[Id<Release>]) -> Result<HashMap<Id<Release>, AlbumFiles>> {
        if releases.is_empty() {
            return Ok(HashMap::new());
        }
        let raw: Vec<i64> = releases.iter().map(|r| r.raw()).collect();
        let album_of: Vec<(i64, i64)> =
            sqlx::query_as("SELECT id, release_group_id FROM release WHERE id IN (SELECT value FROM json_each(?))")
                .bind(crate::browse::id_list(&raw)?)
                .fetch_all(self.reader())
                .await?;
        let albums: Vec<i64> = album_of.iter().map(|(_, album)| *album).collect();
        let mut best: HashMap<i64, Edition> = HashMap::new();
        let rank = |e: &Edition| (e.have, Reverse(e.holes.len()), e.lossless, Reverse(e.id));
        for one in self.filed_editions(Some(&albums), 1).await? {
            if best.get(&one.album).is_none_or(|b| rank(&one) > rank(b)) {
                best.insert(one.album, one);
            }
        }
        let files =
            |e: &Edition| AlbumFiles { have: count(e.have), missing: count(e.holes.len()), lossless: e.lossless };
        Ok(album_of.iter().filter_map(|(r, album)| Some((Id::from_raw(*r), files(best.get(album)?)))).collect())
    }

    /// The MusicBrainz ids of the albums these releases are of, where they have one.
    pub async fn album_mbids(&self, releases: &[Id<Release>]) -> Result<HashMap<Id<Release>, String>> {
        let raw: Vec<i64> = releases.iter().map(|r| r.raw()).collect();
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT r.id, g.mbid FROM release r JOIN release_group g ON g.id = r.release_group_id
             WHERE g.mbid IS NOT NULL AND r.id IN (SELECT value FROM json_each(?))",
        )
        .bind(crate::browse::id_list(&raw)?)
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|(id, mbid)| (Id::from_raw(id), mbid)).collect())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::user::UserName;

    use super::*;
    use crate::testutil::{add_file, file, store};

    async fn me(store: &Store) -> UserId {
        let mut tx = store.write().await.unwrap();
        let me = tx.create_user(&UserName::parse("me").unwrap(), false).await.unwrap();
        tx.commit().await.unwrap();
        me
    }

    fn album(at: &str, followed: bool) -> NewWanted {
        NewWanted { at: at.into(), title: "T".into(), artist: "A".into(), followed, ..NewWanted::default() }
    }

    #[tokio::test]
    async fn what_was_taken_off_does_not_come_back_by_itself() {
        let (store, _dir) = store().await;
        let me = me(&store).await;
        let mut tx = store.write().await.unwrap();
        assert!(tx.want_album(me, &album("musicbrainz:1", true)).await.unwrap());
        assert!(tx.want_album(me, &album("musicbrainz:2", false)).await.unwrap());
        tx.commit().await.unwrap();
        let ids: Vec<i64> = store.wanted_albums(me).await.unwrap().iter().map(|w| w.id).collect();
        assert_eq!(ids.len(), 2);

        let mut tx = store.write().await.unwrap();
        for id in &ids {
            assert!(tx.unwant_album(me, *id).await.unwrap());
            assert!(!tx.unwant_album(me, *id).await.unwrap());
        }
        assert!(!tx.want_album(me, &album("musicbrainz:1", true)).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(store.wanted_albums(me).await.unwrap(), []);

        // By hand it does.
        let mut tx = store.write().await.unwrap();
        assert!(tx.want_album(me, &album("musicbrainz:1", false)).await.unwrap());
        tx.commit().await.unwrap();
        let back = store.wanted_albums(me).await.unwrap();
        assert_eq!(back.iter().map(|w| w.album.followed).collect::<Vec<_>>(), [false]);
    }

    #[tokio::test]
    async fn an_artist_is_followed_once() {
        let (store, _dir) = store().await;
        let me = me(&store).await;
        let mut tx = store.write().await.unwrap();
        for name in ["Burial", "burial"] {
            tx.want_artist(me, "burial", name, None).await.unwrap();
        }
        tx.commit().await.unwrap();
        let all = store.wanted_artists(me).await.unwrap();
        assert_eq!(all.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["burial"]);
        let mut tx = store.write().await.unwrap();
        assert!(tx.unwant_artist(me, all[0].id).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(store.wanted_artists(me).await.unwrap(), []);
    }

    #[tokio::test]
    async fn an_album_says_how_much_of_it_is_here() {
        let (store, _dir) = store().await;
        for (name, codec, numbers) in [
            ("Whole", Codec::Flac, vec![1, 2, 3]),
            ("Holed", Codec::Opus, vec![1, 4]),
            ("One song", Codec::Mp3, vec![1]),
        ] {
            for n in numbers {
                let mut song = file(&format!("Sync/{name}/{n}"), &format!("{name} {n}"), n, codec);
                song.tags.album = name.into();
                add_file(&store, &song).await;
            }
        }
        let mut found = Vec::new();
        for name in ["Whole", "Holed", "One song"] {
            let sql = "SELECT release_id FROM release_alias WHERE text = ?";
            let id: i64 = sqlx::query_scalar(sql).bind(name).fetch_one(store.reader()).await.unwrap();
            let id = Id::from_raw(id);
            let files = store.files_of_albums(&[id]).await.unwrap()[&id];
            found.push((files.have, files.missing, files.lossless));
        }
        assert_eq!(found, [(3, 0, true), (2, 2, false), (1, 0, false)]);
    }
}
