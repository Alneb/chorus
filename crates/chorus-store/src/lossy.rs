//! Albums that are here in lossy files alone [G-176]: what is worth ripping or buying again, the most played first.

use std::collections::{HashMap, HashSet};

use chorus_domain::entity::Release;
use chorus_domain::id::{Id, UserId};

use crate::browse::u32_of;
use crate::{AlbumRow, Result, Store};

/// Fewer than this are songs somebody picked, not an album.
const FEWEST: i64 = 3;

/// An album none of whose files is lossless, in any of its editions.
#[derive(Debug, Clone, PartialEq)]
pub struct LossyAlbum {
    pub album: AlbumRow,
    /// How many of its songs have a file.
    pub songs: u32,
    /// The lowest bitrate among them, where the files say one.
    pub kbps: Option<u32>,
    /// How often the user played its songs.
    pub plays: u32,
}

#[derive(sqlx::FromRow)]
struct Edition {
    id: i64,
    album: i64,
    songs: i64,
    lossless: bool,
    kbps: Option<i64>,
    plays: i64,
}

impl Store {
    /// The albums that are here in lossy files alone, each by the edition with most of them: those `user` plays
    /// most first, then the lowest bitrate.
    pub async fn lossy_albums(&self, user: UserId, limit: u32) -> Result<Vec<LossyAlbum>> {
        let editions: Vec<Edition> = sqlx::query_as(
            "WITH heard AS MATERIALIZED (
               SELECT messy_key, count(*) AS plays FROM listen WHERE user_id = ?1 GROUP BY messy_key),
             played AS MATERIALIZED (
               SELECT k.recording_id AS song, sum(h.plays) AS plays
               FROM heard h JOIN listen_link k ON k.user_id = ?1 AND k.messy_key = h.messy_key GROUP BY 1),
             filed AS MATERIALIZED (
               SELECT recording_id AS song, max(lossless) AS lossless, max(bitrate_kbps) AS kbps
               FROM copy WHERE kind = 'local' AND status = 'present' GROUP BY 1),
             printed AS (
               SELECT DISTINCT r.id, r.release_group_id AS album, t.recording_id AS song
               FROM track t JOIN release r ON r.id = t.release_id WHERE r.hidden = 0)
             SELECT p.id, p.album, count(*) AS songs, max(f.lossless) AS lossless, min(f.kbps) AS kbps,
                    coalesce(sum(l.plays), 0) AS plays
             FROM printed p JOIN filed f ON f.song = p.song LEFT JOIN played l ON l.song = p.song GROUP BY p.id",
        )
        .bind(user.raw())
        .fetch_all(self.reader())
        .await?;
        let better: HashSet<i64> = editions.iter().filter(|e| e.lossless).map(|e| e.album).collect();
        let mut best: HashMap<i64, Edition> = HashMap::new();
        for e in editions.into_iter().filter(|e| e.songs >= FEWEST && !better.contains(&e.album)) {
            if best.get(&e.album).is_none_or(|b| (b.songs, e.id) < (e.songs, b.id)) {
                best.insert(e.album, e);
            }
        }
        let mut found: Vec<Edition> = best.into_values().collect();
        found.sort_by_key(|e| (-e.plays, e.kbps.unwrap_or(i64::MAX), e.id));
        found.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        let ids: Vec<i64> = found.iter().map(|e| e.id).collect();
        let mut rows: HashMap<Id<Release>, AlbumRow> =
            self.album_rows(&ids).await?.into_iter().map(|a| (a.id, a)).collect();
        let full = |e: Edition| {
            let album = rows.remove(&Id::from_raw(e.id))?;
            Some(LossyAlbum { album, songs: u32_of(e.songs), kbps: e.kbps.map(u32_of), plays: u32_of(e.plays) })
        };
        Ok(found.into_iter().filter_map(full).collect())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::user::UserName;

    use crate::Store;
    use crate::testutil::{add_file, file, store};

    async fn album(store: &Store, name: &str, codecs: &[Codec]) {
        for (n, codec) in (1..).zip(codecs) {
            let mut song = file(&format!("Sync/{name}/{n}.{}", codec.as_str()), &format!("{name} {n}"), n, *codec);
            song.tags.album = name.into();
            add_file(store, &song).await;
        }
    }

    #[tokio::test]
    async fn only_albums_with_no_lossless_file_are_told() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let me = tx.create_user(&UserName::parse("me").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        album(&store, "All lossy", &[Codec::Mp3, Codec::Opus, Codec::Mp3]).await;
        album(&store, "One is not", &[Codec::Mp3, Codec::Mp3, Codec::Flac]).await;
        album(&store, "Two songs", &[Codec::Mp3, Codec::Mp3]).await;
        album(&store, "All lossless", &[Codec::Flac, Codec::Flac, Codec::Flac]).await;
        let told = store.lossy_albums(me, 10).await.unwrap();
        let told: Vec<_> = told.iter().map(|a| (a.album.name.as_str(), a.songs, a.plays)).collect();
        assert_eq!(told, [("All lossy", 3, 0)]);
        assert!(store.lossy_albums(me, 0).await.unwrap().is_empty());
    }
}
