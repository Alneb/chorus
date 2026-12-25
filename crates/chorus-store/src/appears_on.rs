//! The songs an artist is named on that stand on other people's albums: a guest singer's, or a song on a collection.
//! Their own albums are listed by `browse.rs`.

use chorus_domain::entity::Artist;
use chorus_domain::id::Id;

use crate::browse::TrackRow;
use crate::{Result, Store};

/// More than anybody reads on a page.
const MOST: u32 = 200;

impl Store {
    /// Each song once, those on albums of the library first, then the one added last.
    pub async fn appears_on(&self, artist: Id<Artist>) -> Result<Vec<TrackRow>> {
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT MIN(t.id)
             FROM artist_credit_part p JOIN track t ON t.credit_id = p.credit_id
             JOIN recording rec ON rec.id = t.recording_id AND rec.hidden = 0
             JOIN release r ON r.id = t.release_id AND r.hidden = 0
             WHERE p.artist_id = ?1
               AND NOT EXISTS (SELECT 1 FROM artist_credit_part o WHERE o.credit_id = r.credit_id AND o.artist_id = ?1)
               AND EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND c.playable = 1)
             GROUP BY t.recording_id ORDER BY MAX(r.owned) DESC, MIN(t.id) DESC LIMIT ?2",
        )
        .bind(artist.raw())
        .bind(MOST)
        .fetch_all(self.reader())
        .await?;
        self.track_rows(&ids).await
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use crate::testutil::{add_file, artist, file, store};

    #[tokio::test]
    async fn a_guest_appears_on_the_songs_of_others_and_not_on_their_own_albums() {
        let (store, _dir) = store().await;
        for (path, title, by, album_by) in [
            ("a/1.opus", "Harbour", vec!["Ana Ríos", "Marlow Finch"], "Ana Ríos"),
            ("a/2.opus", "Faro", vec!["Ana Ríos"], "Ana Ríos"),
            ("b/1.opus", "Own Song", vec!["Marlow Finch"], "Marlow Finch"),
        ] {
            let mut f = file(path, title, 1, Codec::Opus);
            f.tags.album = format!("Album by {album_by}");
            f.tags.artists = by.into_iter().map(artist).collect();
            f.tags.album_artists = vec![artist(album_by)];
            add_file(&store, &f).await;
        }
        let mut found = Vec::new();
        for a in store.artists().await.unwrap() {
            let songs = store.appears_on(a.id).await.unwrap();
            found.push((a.name, songs.into_iter().map(|t| t.title).collect::<Vec<_>>()));
        }
        found.sort();
        assert_eq!(found, [("Ana Ríos".to_owned(), vec![]), ("Marlow Finch".to_owned(), vec!["Harbour".to_owned()])]);
    }
}
