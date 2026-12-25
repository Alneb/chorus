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

    pub async fn remove_guest_album(&mut self, user: UserId, at: &str) -> Result<()> {
        let gone = sqlx::query("DELETE FROM guest_album WHERE user_id = ? AND at = ?");
        gone.bind(user.raw()).bind(at).execute(self.conn()).await?;
        Ok(())
    }
}
