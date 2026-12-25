//! Public ids: turning a [`Uid`] from a request into the row that
//! holds it today, and a row id back into the uuid clients know.
//!
//! A uuid resolves to its own row, or, when that row was merged away, to the survivor through
//! `redirect` (flattened at merge time: one hop always reaches the survivor). A deleted row's
//! uuid is kept in `retired_uid` by triggers, so a `delete` in the change log can still name it.

use std::collections::HashMap;

use chorus_domain::change::Change;
use chorus_domain::entity::{
    Artist, Entity, Event, Playlist, PlaylistEntry, PlaylistFolder, Recording, Release, ReleaseGroup, Review, Track,
};
use chorus_domain::id::{Id, Uid};
use chorus_domain::rating::Target;
use sqlx::SqliteConnection;
use uuid::Uuid;

use crate::{Result, Store, WriteTx};

/// An entity kind with a `uuid` column: its table, and whether merges redirect it.
pub trait HasUid: Entity {
    /// The table (a constant, safe to splice into SQL).
    const TABLE: &'static str;
    /// `redirect.entity` when this kind can be merged away.
    const MERGES: bool;
}

macro_rules! has_uid {
    ($($t:ty => $table:literal, $merges:literal);+ $(;)?) => {$(
        impl HasUid for $t {
            const TABLE: &'static str = $table;
            const MERGES: bool = $merges;
        }
    )+};
}
has_uid!(
    Artist => "artist", true;
    ReleaseGroup => "release_group", true;
    Release => "release", true;
    Recording => "recording", true;
    Track => "track", true;
    chorus_domain::entity::Copy => "copy", false;
    Playlist => "playlist", false;
    PlaylistFolder => "playlist_folder", false;
    PlaylistEntry => "playlist_entry", false;
    Event => "event", false;
    Review => "review_item", false;
    chorus_domain::entity::User => "user", false;
    chorus_domain::entity::Device => "device", false;
    chorus_domain::entity::Listen => "listen", false;
    chorus_domain::entity::CopyRule => "copy_rule", false;
    chorus_domain::entity::Library => "library", false;
    chorus_domain::entity::LibraryDir => "library_dir", false;
    chorus_domain::entity::Genre => "genre", true;
);

/// Where a public id leads. (Manual impls: derives would demand bounds the markers can't meet.)
pub enum Resolved<T> {
    /// Its own row.
    Live(Id<T>),
    /// It was merged into this one (the API answers 308; Subsonic follows it silently).
    Moved { to: Uid<T>, id: Id<T> },
    /// Never issued here, or deleted.
    Unknown,
}

impl<T> Clone for Resolved<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Resolved<T> {}
impl<T> PartialEq for Resolved<T> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Live(a), Self::Live(b)) => a == b,
            (Self::Moved { to: a, id: x }, Self::Moved { to: b, id: y }) => a == b && x == y,
            (Self::Unknown, Self::Unknown) => true,
            _ => false,
        }
    }
}
impl<T> Eq for Resolved<T> {}
impl<T> std::fmt::Debug for Resolved<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Live(id) => write!(f, "Live({id:?})"),
            Self::Moved { to, id } => write!(f, "Moved({to:?}, {id:?})"),
            Self::Unknown => f.write_str("Unknown"),
        }
    }
}

impl<T> Resolved<T> {
    /// The row that holds the id today, wherever it lives.
    pub const fn id(&self) -> Option<Id<T>> {
        match *self {
            Self::Live(id) | Self::Moved { id, .. } => Some(id),
            Self::Unknown => None,
        }
    }
}

impl Store {
    /// Where `uid` leads today (see [`Resolved`]).
    pub async fn resolve_uid<T: HasUid>(&self, uid: Uid<T>) -> Result<Resolved<T>> {
        let mut conn = self.reader().acquire().await?;
        resolve_in(&mut conn, uid).await
    }

    /// The uuids of these live rows, for turning store rows into wire rows in one query. A
    /// row id with no row is left out.
    pub async fn uids_of<T: HasUid>(&self, ids: &[Id<T>]) -> Result<HashMap<Id<T>, Uid<T>>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let raw: Vec<i64> = ids.iter().map(|i| i.raw()).collect();
        let list = crate::browse::id_list(&raw)?;
        let rows: Vec<(i64, String)> = sqlx::query_as(audited(format!(
            "SELECT id, uuid FROM {} WHERE id IN (SELECT value FROM json_each(?))",
            T::TABLE
        )))
        .bind(list)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|(id, u)| Ok((Id::from_raw(id), crate::browse::uid_of(T::TABLE, u)?))).collect()
    }

    /// The uuid of a live row.
    pub async fn uid_of<T: HasUid>(&self, id: Id<T>) -> Result<Option<Uid<T>>> {
        let mut conn = self.reader().acquire().await?;
        let uuid = live_uuid(&mut conn, T::TABLE, id.raw()).await?;
        Ok(uuid.map(Uid::from_uuid))
    }
}

/// [`Store::resolve_uid`] on any connection (a write transaction's too).
pub(crate) async fn resolve_in<T: HasUid>(conn: &mut SqliteConnection, uid: Uid<T>) -> Result<Resolved<T>> {
    let text = uid.to_string();
    let own: Option<i64> = sqlx::query_scalar(audited(format!("SELECT id FROM {} WHERE uuid = ?", T::TABLE)))
        .bind(&text)
        .fetch_optional(&mut *conn)
        .await?;
    if let Some(id) = own {
        return Ok(Resolved::Live(Id::from_raw(id)));
    }
    if !T::MERGES {
        return Ok(Resolved::Unknown);
    }
    let survivor: Option<i64> = sqlx::query_scalar("SELECT new_id FROM redirect WHERE entity = ? AND old_uuid = ?")
        .bind(T::TABLE)
        .bind(&text)
        .fetch_optional(&mut *conn)
        .await?;
    let Some(new_id) = survivor else { return Ok(Resolved::Unknown) };
    // The survivor may itself be gone since (deleted, not merged): then nothing holds the id.
    Ok(match live_uuid(conn, T::TABLE, new_id).await? {
        Some(to) => Resolved::Moved { to: Uid::from_uuid(to), id: Id::from_raw(new_id) },
        None => Resolved::Unknown,
    })
}

/// SQL whose only spliced part is a [`HasUid::TABLE`] constant.
fn audited(sql: String) -> sqlx::AssertSqlSafe<String> {
    sqlx::AssertSqlSafe(sql)
}

async fn live_uuid(conn: &mut SqliteConnection, table: &'static str, id: i64) -> Result<Option<Uuid>> {
    let text: Option<String> = sqlx::query_scalar(audited(format!("SELECT uuid FROM {table} WHERE id = ?")))
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?;
    Ok(text.and_then(|t| Uuid::parse_str(&t).ok()))
}

/// The entity a change is about, as (table, row id); `None` for per-user rows that have no uuid
/// (the queue, requests, settings, copy rules). Devices and listens have one (named by the API).
pub(crate) const fn change_subject(change: &Change) -> Option<(&'static str, i64)> {
    const fn target(t: Target) -> (&'static str, i64) {
        match t {
            Target::Recording(id) => (Recording::TABLE, id.raw()),
            Target::ReleaseGroup(id) => (ReleaseGroup::TABLE, id.raw()),
            Target::Artist(id) => (Artist::TABLE, id.raw()),
        }
    }
    Some(match *change {
        Change::Artist { id, .. } | Change::ArtistStar { artist: id, .. } => (Artist::TABLE, id.raw()),
        Change::Release { id, .. } => (Release::TABLE, id.raw()),
        Change::Recording { id, .. }
        | Change::Assets { recording: id }
        | Change::Like { recording: id, .. }
        | Change::CopyPin { recording: id, .. } => (Recording::TABLE, id.raw()),
        Change::AlbumStar { group, .. } => (ReleaseGroup::TABLE, group.raw()),
        Change::Playlist { id, .. } => (Playlist::TABLE, id.raw()),
        Change::Rating { target: t, .. } | Change::Exclusion { target: t, .. } => target(t),
        Change::Device { id, .. } => (chorus_domain::entity::Device::TABLE, id.raw()),
        Change::Listen { id, .. } => (chorus_domain::entity::Listen::TABLE, id.raw()),
        Change::Queue { .. }
        | Change::Request { .. }
        | Change::Settings { .. }
        | Change::CopyRules { .. }
        | Change::Alerts { .. } => {
            return None;
        }
    })
}

/// The uuid a change names: the live row's, else the one its deleted row left in `retired_uid`.
pub(crate) async fn change_uid(conn: &mut SqliteConnection, change: &Change) -> Result<Option<String>> {
    let Some((table, id)) = change_subject(change) else { return Ok(None) };
    if let Some(u) = live_uuid(conn, table, id).await? {
        return Ok(Some(u.to_string()));
    }
    Ok(sqlx::query_scalar("SELECT uuid FROM retired_uid WHERE entity = ? AND id = ?")
        .bind(table)
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?)
}

impl WriteTx {
    /// The id of a row just added to `table`, that nothing points at yet: another one when a deleted row had
    /// it. SQLite hands the highest id out again, and a merge's redirect, its undo and the journal still mean
    /// the old row by it.
    pub(crate) async fn own_id(&mut self, table: &'static str, id: i64) -> Result<i64> {
        let own: Option<i64> = sqlx::query_scalar(
            "SELECT 1 + max(?2, (SELECT max(id) FROM retired_uid WHERE entity = ?1))
             WHERE EXISTS (SELECT 1 FROM retired_uid WHERE entity = ?1 AND id = ?2)",
        )
        .bind(table)
        .bind(id)
        .fetch_optional(self.conn())
        .await?;
        let Some(own) = own else { return Ok(id) };
        sqlx::query(sqlx::AssertSqlSafe(format!("UPDATE {table} SET id = ? WHERE id = ?")))
            .bind(own)
            .bind(id)
            .execute(self.conn())
            .await?;
        Ok(own)
    }

    /// The redirects that rows once left under these ids, now that other rows have them (see [`Self::own_id`]):
    /// they go on by their uuids, under an id no row can have.
    pub(crate) async fn clear_redirects_of(&mut self, entity: &str, ids: [i64; 2]) -> Result<()> {
        for id in ids {
            sqlx::query(
                "UPDATE redirect SET old_id = min(0, (SELECT min(old_id) FROM redirect)) - 1
                 WHERE entity = ? AND old_id = ?",
            )
            .bind(entity)
            .bind(id)
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }
}

/// Whether `uuid` named a row of `entity` that was deleted.
pub(crate) async fn is_retired(conn: &mut SqliteConnection, entity: &str, uuid: Uuid) -> Result<bool> {
    let found: Option<i64> = sqlx::query_scalar("SELECT 1 FROM retired_uid WHERE entity = ? AND uuid = ?")
        .bind(entity)
        .bind(uuid.to_string())
        .fetch_optional(conn)
        .await?;
    Ok(found.is_some())
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::change::Op;

    use super::*;
    use crate::merge::{Actor, Decision, MergeKind};
    use crate::testutil::{add_file, file, store};

    fn by_hand() -> Decision {
        Decision { actor: Actor::Scan, evidence: vec![], confidence: None, scorer: None, features: None }
    }

    #[tokio::test]
    async fn a_merged_away_uid_leads_to_the_survivor_and_its_delete_still_names_it() {
        let (store, _dir) = store().await;
        let (a, _) = add_file(&store, &file("Sync/A/x/1.opus", "One", 1, Codec::Opus)).await;
        let (b, _) = add_file(&store, &file("Sync/B/y/1.opus", "Two", 1, Codec::Opus)).await;
        let (c, _) = add_file(&store, &file("Sync/C/z/1.opus", "Three", 1, Codec::Opus)).await;
        let pa = store.uid_of(a).await.unwrap().unwrap();
        let pb = store.uid_of(b).await.unwrap().unwrap();
        let pc = store.uid_of(c).await.unwrap().unwrap();
        assert_eq!(store.resolve_uid(pa).await.unwrap(), Resolved::Live(a));

        let seq = store.sync_window().await.unwrap().latest;
        // b into a, then a into c: b's uuid must reach c in one lookup (redirects are flattened).
        for (from, into) in [(b, a), (a, c)] {
            let mut tx = store.write().await.unwrap();
            tx.merge(MergeKind::Recording, from.raw(), into.raw(), &by_hand()).await.unwrap();
            tx.commit().await.unwrap();
        }
        for old in [pa, pb] {
            assert_eq!(store.resolve_uid(old).await.unwrap(), Resolved::Moved { to: pc, id: c }, "{old}");
        }
        assert_eq!(store.resolve_uid(Uid::<Recording>::from_u128(0x7e57_0009)).await.unwrap(), Resolved::Unknown);
        // A uid of one kind never resolves as another: playlists don't merge, and this one is no playlist.
        assert_eq!(store.resolve_uid(pc.cast::<Playlist>()).await.unwrap(), Resolved::Unknown);

        // The deletes the merges logged carry the uuids clients know, though the rows are gone.
        let user = {
            let mut tx = store.write().await.unwrap();
            let u = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
            tx.commit().await.unwrap();
            u
        };
        let deleted: Vec<_> = store
            .changes_since(user, seq, 100)
            .await
            .unwrap()
            .into_iter()
            .filter(|e| matches!(e.change, Change::Recording { op: Op::Delete, .. }))
            .map(|e| e.uid)
            .collect();
        assert_eq!(deleted, [Some(pb.uuid()), Some(pa.uuid())]);
    }

    /// The newest song goes into another, and the next one that comes too: each keeps its own row id, which the
    /// redirect, the undo and the journal name it by.
    #[tokio::test]
    async fn a_row_id_a_merge_freed_is_not_given_to_the_next_song() {
        let (store, _dir) = store().await;
        let (a, _) = add_file(&store, &file("Sync/A/x/1.opus", "One", 1, Codec::Opus)).await;
        let mut events = Vec::new();
        let mut uids = Vec::new();
        for (path, title) in [("Sync/B/y/1.opus", "Two"), ("Sync/C/z/1.opus", "Three")] {
            let (new, _) = add_file(&store, &file(path, title, 1, Codec::Opus)).await;
            uids.push(store.uid_of(new).await.unwrap().unwrap());
            let mut tx = store.write().await.unwrap();
            events.push(tx.merge(MergeKind::Recording, new.raw(), a.raw(), &by_hand()).await.unwrap());
            tx.commit().await.unwrap();
        }
        for uid in &uids {
            assert_eq!(store.resolve_uid(*uid).await.unwrap().id(), Some(a), "{uid}");
        }
        for (event, uid) in events.into_iter().zip(&uids) {
            let mut tx = store.write().await.unwrap();
            tx.undo_event(event, &Actor::Scan).await.unwrap();
            tx.commit().await.unwrap();
            assert!(matches!(store.resolve_uid(*uid).await.unwrap(), Resolved::Live(_)));
        }
    }

    /// The same for artists: the next one, from a file or from a credit rule, isn't given a freed id.
    #[tokio::test]
    async fn an_artist_merged_away_keeps_its_id_for_the_undo() {
        let (store, _dir) = store().await;
        let ids = async || -> Vec<i64> {
            sqlx::query_scalar("SELECT id FROM artist ORDER BY id").fetch_all(store.reader()).await.unwrap()
        };
        let mut events = Vec::new();
        for (n, name) in ["Ana", "Berta", "Carla"].into_iter().enumerate() {
            let mut song = file(&format!("Sync/{name}/x/1.opus"), name, 1, Codec::Opus);
            for artist in song.tags.artists.iter_mut().chain(&mut song.tags.album_artists) {
                name.clone_into(&mut artist.name);
            }
            let known = ids().await;
            add_file(&store, &song).await;
            let new = ids().await.into_iter().find(|id| !known.contains(id)).unwrap();
            if n > 0 {
                let mut tx = store.write().await.unwrap();
                events.push(tx.merge(MergeKind::Artist, new, known[0], &by_hand()).await.unwrap());
                tx.commit().await.unwrap();
            }
        }
        for event in events {
            let mut tx = store.write().await.unwrap();
            tx.undo_event(event, &Actor::Scan).await.unwrap();
            tx.commit().await.unwrap();
        }
        assert_eq!(ids().await.len(), 3);
    }

    /// A library where a new song already has the id of one merged away: both still go their way.
    #[tokio::test]
    async fn a_song_with_the_id_of_one_merged_away_can_be_merged_too() {
        let (store, _dir) = store().await;
        let (a, _) = add_file(&store, &file("Sync/A/x/1.opus", "One", 1, Codec::Opus)).await;
        let (b, _) = add_file(&store, &file("Sync/B/y/1.opus", "Two", 1, Codec::Opus)).await;
        let gone = store.uid_of(b).await.unwrap().unwrap();
        let mut tx = store.write().await.unwrap();
        tx.merge(MergeKind::Recording, b.raw(), a.raw(), &by_hand()).await.unwrap();
        sqlx::query("DELETE FROM retired_uid").execute(tx.conn()).await.unwrap();
        tx.commit().await.unwrap();
        let (same, _) = add_file(&store, &file("Sync/C/z/1.opus", "Three", 1, Codec::Opus)).await;
        assert_eq!(same, b, "the id is given out again");
        let mut tx = store.write().await.unwrap();
        let event = tx.merge(MergeKind::Recording, same.raw(), a.raw(), &by_hand()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.resolve_uid(gone).await.unwrap().id(), Some(a));
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Scan).await.unwrap();
        tx.merge(MergeKind::Recording, a.raw(), same.raw(), &by_hand()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.resolve_uid(gone).await.unwrap().id(), Some(same));
    }

    /// A file gone for good: the ids of its track and its copy can still be named.
    #[tokio::test]
    async fn deleted_tracks_and_copies_leave_their_uids() {
        let (store, _dir) = store().await;
        add_file(&store, &file("Sync/A/x/1.opus", "One", 1, Codec::Opus)).await;
        let uids = "SELECT uuid FROM track UNION ALL SELECT uuid FROM copy";
        let before: Vec<String> = sqlx::query_scalar(uids).fetch_all(store.reader()).await.unwrap();
        let mut tx = store.write().await.unwrap();
        // The copy goes with its file, the track with its last copy.
        sqlx::query("DELETE FROM file").execute(tx.conn()).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        let retired: Vec<String> =
            sqlx::query_scalar("SELECT uuid FROM retired_uid WHERE entity IN ('track', 'copy') ORDER BY entity DESC")
                .fetch_all(store.reader())
                .await
                .unwrap();
        assert_eq!((retired.len(), retired), (2, before));
    }

    /// Copies have public ids too (the format selector and the copy pin name them); they never merge.
    #[tokio::test]
    async fn a_copy_uid_resolves_to_its_row() {
        use chorus_domain::entity::Copy;
        let (store, _dir) = store().await;
        add_file(&store, &file("Sync/A/x/1.opus", "One", 1, Codec::Opus)).await;
        let id: Id<Copy> =
            Id::from_raw(sqlx::query_scalar("SELECT id FROM copy").fetch_one(store.reader()).await.unwrap());
        let uid = store.uid_of(id).await.unwrap().unwrap();
        assert_eq!(store.resolve_uid(uid).await.unwrap(), Resolved::Live(id));
        assert_eq!(store.resolve_uid(Uid::<Copy>::from_u128(0x7e57_000a)).await.unwrap(), Resolved::Unknown);
    }
}
