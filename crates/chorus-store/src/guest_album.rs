//! The albums a guest saved (`guest_album`, design/GUESTS.md), as the provider they found them at names them. They are
//! no rows of the library: nothing says whether it has the same album.

use chorus_domain::id::UserId;

use crate::{Result, Store, WriteTx};

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct GuestAlbum {
    /// Where its page is, as `/api/discover/album` takes it.
    pub at: String,
    pub title: String,
    #[sqlx(json)]
    pub artists: Vec<String>,
    pub year: Option<i32>,
    /// Its picture, in the caller's own words.
    pub picture: Option<String>,
}

impl Store {
    /// The last one saved first.
    pub async fn guest_albums(&self, user: UserId) -> Result<Vec<GuestAlbum>> {
        let albums = sqlx::query_as(
            "SELECT at, title, artists, year, picture FROM guest_album WHERE user_id = ? ORDER BY saved_at DESC, at",
        );
        Ok(albums.bind(user.raw()).fetch_all(self.reader()).await?)
    }

    /// Whether `user` saved it as a guest, and it has no place among a member's albums yet.
    pub async fn has_guest_album(&self, user: UserId, at: &str) -> Result<bool> {
        let there = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM guest_album WHERE user_id = ? AND at = ?)");
        Ok(there.bind(user.raw()).bind(at).fetch_one(self.reader()).await?)
    }
}

impl WriteTx {
    /// Saved again, it keeps its place and takes the names it has now.
    pub async fn add_guest_album(&mut self, user: UserId, album: &GuestAlbum) -> Result<()> {
        let now = self.now().0;
        sqlx::query(
            "INSERT INTO guest_album (user_id, at, title, artists, year, picture, saved_at) VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (user_id, at) DO UPDATE SET title = excluded.title, artists = excluded.artists,
                 year = excluded.year, picture = excluded.picture",
        )
        .bind(user.raw())
        .bind(&album.at)
        .bind(&album.title)
        .bind(sqlx::types::Json(&album.artists))
        .bind(album.year)
        .bind(&album.picture)
        .bind(now)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Somebody who was a guest is a member now: what they saved is looked for as an album a member saves
    /// (`album_save`), and stays here until it has its place.
    pub(crate) async fn carry_guest_albums(&mut self, user: UserId) -> Result<()> {
        let now = self.now().0;
        sqlx::query(
            "INSERT INTO album_save (user_id, at, state, attempts, next_at)
             SELECT g.user_id, g.at, 'looking', 0, ?2 FROM guest_album g JOIN user u ON u.id = g.user_id
             WHERE g.user_id = ?1 AND u.guest = 0
             ON CONFLICT (user_id, at) DO NOTHING",
        )
        .bind(user.raw())
        .bind(now)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    pub async fn remove_guest_album(&mut self, user: UserId, at: &str) -> Result<()> {
        let gone = sqlx::query("DELETE FROM guest_album WHERE user_id = ? AND at = ?");
        gone.bind(user.raw()).bind(at).execute(self.conn()).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::UnixMs;
    use chorus_domain::user::UserName;

    use super::*;
    use crate::testutil::store;

    #[tokio::test]
    async fn a_guests_albums_are_looked_for_once_they_are_a_member() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let ann = tx.create_user(&UserName::parse("ann").unwrap(), false).await.unwrap();
        tx.set_guest(ann, true).await.unwrap();
        let album = GuestAlbum {
            at: "ytmusic:MPREb_1".into(),
            title: "Untrue".into(),
            artists: vec!["Burial".into()],
            year: None,
            picture: None,
        };
        tx.add_guest_album(ann, &album).await.unwrap();
        tx.carry_guest_albums(ann).await.unwrap();
        tx.commit().await.unwrap();
        let far = UnixMs(i64::MAX);
        assert_eq!(store.next_album_save(far).await.unwrap(), None, "still a guest");

        let mut tx = store.write().await.unwrap();
        tx.set_guest(ann, false).await.unwrap();
        tx.commit().await.unwrap();
        let next = store.next_album_save(far).await.unwrap().unwrap();
        assert_eq!((next.user, next.at.as_str()), (ann, "ytmusic:MPREb_1"));
        assert!(store.has_guest_album(ann, "ytmusic:MPREb_1").await.unwrap(), "until it has its place");
    }
}
