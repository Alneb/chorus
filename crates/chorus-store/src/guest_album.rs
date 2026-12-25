//! The albums guests saved before they had everybody's library (`guest_album`): migration 0086 has them looked for as any
//! saved album (`album_save`), and each leaves once it has its place.

use chorus_domain::id::UserId;

use crate::{Result, Store, WriteTx};

impl Store {
    /// Whether `user` saved it as a guest, and it has no place among their albums yet.
    pub async fn has_guest_album(&self, user: UserId, at: &str) -> Result<bool> {
        let there = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM guest_album WHERE user_id = ? AND at = ?)");
        Ok(there.bind(user.raw()).bind(at).fetch_one(self.reader()).await?)
    }
}

impl WriteTx {
    pub async fn remove_guest_album(&mut self, user: UserId, at: &str) -> Result<()> {
        let gone = sqlx::query("DELETE FROM guest_album WHERE user_id = ? AND at = ?");
        gone.bind(user.raw()).bind(at).execute(self.conn()).await?;
        Ok(())
    }
}
