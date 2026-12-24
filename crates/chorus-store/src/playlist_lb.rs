//! Playlists at ListenBrainz [G-069]: those their owners put there, and others' that somebody follows here.
//! What is asked of ListenBrainz and when is chorus-services' (`listenbrainz`).
//!
//! A followed one is an external playlist with a `playlist_follow` row: read-only, as it is somebody else's.

use chorus_domain::change::Op;
use chorus_domain::id::{Id, PlaylistFolderId, PlaylistId, ScrobbleAccountId, UserId};
use chorus_domain::playlist::{Access, SortKey};
use chorus_domain::time::UnixMs;

use crate::browse::u32_of;
use crate::{Desired, NewEntry, Result, Store, StoreError, WriteTx};

/// How a playlist stands at ListenBrainz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistOnLb {
    pub playlist: PlaylistId,
    pub account: ScrobbleAccountId,
    /// Its id there.
    pub remote: String,
    pub public: bool,
    /// The hash of the name and songs last sent.
    pub sent: [u8; 32],
    pub sent_at: UnixMs,
    pub songs: u32,
    /// Songs it can't hold, for want of a MusicBrainz recording.
    pub left_out: u32,
    /// It was deleted there.
    pub gone: bool,
    /// How often sending it failed in a row, and why the last time.
    pub failures: u32,
    pub failure: Option<String>,
}

/// How a playlist that is followed stands at its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistFollow {
    pub playlist: PlaylistId,
    pub owner: UserId,
    /// Its address, `playlist.source_uri`.
    pub address: String,
    /// Who made it.
    pub creator: Option<String>,
    /// It is no longer there, or no longer public.
    pub gone: bool,
    pub failures: u32,
}

/// What a look at a followed playlist's source found.
#[derive(Debug, Clone, Copy)]
pub enum ReadAgain<'a> {
    /// Its songs as they are now, and who made it.
    There {
        entries: &'a [Desired],
        creator: Option<&'a str>,
    },
    Gone,
    /// It could not be asked.
    Failed,
}

#[derive(sqlx::FromRow)]
struct RawOnLb {
    playlist_id: i64,
    account_id: i64,
    remote_id: String,
    public: bool,
    sent: Vec<u8>,
    sent_at: i64,
    songs: i64,
    left_out: i64,
    gone: bool,
    failures: i64,
    failure: Option<String>,
}

impl RawOnLb {
    fn into_row(self) -> Result<PlaylistOnLb> {
        let sent = self.sent.as_slice().try_into().map_err(|_| StoreError::Corrupt {
            table: "playlist_on_lb",
            column: "sent",
            value: format!("{} bytes", self.sent.len()),
        })?;
        Ok(PlaylistOnLb {
            playlist: Id::from_raw(self.playlist_id),
            account: Id::from_raw(self.account_id),
            remote: self.remote_id,
            public: self.public,
            sent,
            sent_at: UnixMs(self.sent_at),
            songs: u32_of(self.songs),
            left_out: u32_of(self.left_out),
            gone: self.gone,
            failures: u32_of(self.failures),
            failure: self.failure,
        })
    }
}

#[derive(sqlx::FromRow)]
struct RawFollow {
    playlist_id: i64,
    owner_id: i64,
    source_uri: String,
    creator: Option<String>,
    gone: bool,
    failures: i64,
}

impl RawFollow {
    fn into_row(self) -> PlaylistFollow {
        PlaylistFollow {
            playlist: Id::from_raw(self.playlist_id),
            owner: Id::from_raw(self.owner_id),
            address: self.source_uri,
            creator: self.creator,
            gone: self.gone,
            failures: u32_of(self.failures),
        }
    }
}

impl Store {
    /// How a playlist stands at ListenBrainz; `None` for one that isn't put there.
    pub async fn playlist_on_lb(&self, playlist: PlaylistId) -> Result<Option<PlaylistOnLb>> {
        let row: Option<RawOnLb> = sqlx::query_as("SELECT * FROM playlist_on_lb WHERE playlist_id = ?")
            .bind(playlist.raw())
            .fetch_optional(self.reader())
            .await?;
        row.map(RawOnLb::into_row).transpose()
    }

    /// The playlists to keep up to date at ListenBrainz, whose turn it is: not of a closed or a guest account, nor
    /// through a scrobble account that is off or whose token is refused.
    pub async fn playlists_on_lb_due(&self, now: UnixMs) -> Result<Vec<PlaylistOnLb>> {
        let rows: Vec<RawOnLb> = sqlx::query_as(
            "SELECT o.* FROM playlist_on_lb o
             JOIN playlist p ON p.id = o.playlist_id
             JOIN user u ON u.id = p.owner_id AND u.disabled_at IS NULL AND u.guest = 0
             JOIN scrobble_account a ON a.id = o.account_id AND a.enabled = 1 AND a.state = 'active'
             WHERE o.gone = 0 AND o.due_at <= ? ORDER BY o.due_at, o.playlist_id",
        )
        .bind(now.0)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(RawOnLb::into_row).collect()
    }

    /// The MusicBrainz recording of each entry of a playlist, in order: its song's, or the one the entry names.
    pub async fn playlist_mbids(&self, playlist: PlaylistId) -> Result<Vec<Option<String>>> {
        Ok(sqlx::query_scalar(
            "SELECT coalesce((SELECT x.value FROM external_id x WHERE x.recording_id = e.recording_id AND x.namespace = 'mb'
                              ORDER BY x.id LIMIT 1), e.hints ->> 'recording_mbid')
             FROM playlist_entry e WHERE e.playlist_id = ? ORDER BY e.sort_key, e.id",
        )
        .bind(playlist.raw())
        .fetch_all(self.reader())
        .await?)
    }

    /// Where a followed playlist comes from; `None` for any other.
    pub async fn playlist_follow(&self, playlist: PlaylistId) -> Result<Option<PlaylistFollow>> {
        Ok(self.playlist_follows(&[playlist]).await?.pop())
    }

    /// Those of these playlists that are followed.
    pub async fn playlist_follows(&self, playlists: &[PlaylistId]) -> Result<Vec<PlaylistFollow>> {
        let ids: Vec<i64> = playlists.iter().map(|p| p.raw()).collect();
        let rows: Vec<RawFollow> = sqlx::query_as(
            "SELECT f.playlist_id, p.owner_id, p.source_uri, f.creator, f.gone, f.failures
             FROM playlist_follow f JOIN playlist p ON p.id = f.playlist_id
             WHERE f.playlist_id IN (SELECT value FROM json_each(?))",
        )
        .bind(crate::browse::id_list(&ids)?)
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(RawFollow::into_row).collect())
    }

    /// The followed playlists to read again, whose turn it is, at most `limit`.
    pub async fn playlist_follows_due(&self, now: UnixMs, limit: u32) -> Result<Vec<PlaylistFollow>> {
        let rows: Vec<RawFollow> = sqlx::query_as(
            "SELECT f.playlist_id, p.owner_id, p.source_uri, f.creator, f.gone, f.failures
             FROM playlist_follow f JOIN playlist p ON p.id = f.playlist_id
             JOIN user u ON u.id = p.owner_id AND u.disabled_at IS NULL AND u.guest = 0
             WHERE f.due_at <= ? ORDER BY f.due_at, f.playlist_id LIMIT ?",
        )
        .bind(now.0)
        .bind(i64::from(limit))
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(RawFollow::into_row).collect())
    }

    /// Whether `owner` has a playlist from this address in their lists.
    pub async fn has_playlist_from(&self, owner: UserId, address: &str) -> Result<bool> {
        Ok(sqlx::query_scalar(HAS_FROM).bind(owner.raw()).bind(address).fetch_one(self.reader()).await?)
    }
}

/// One that left the lists (a week's) doesn't count.
const HAS_FROM: &str = "SELECT EXISTS (SELECT 1 FROM playlist WHERE owner_id = ? AND source_uri = ? AND retired = 0)";

impl WriteTx {
    /// Keep how a playlist stands at ListenBrainz now, next looked at from `due` on. `false`: it was deleted or
    /// given away meanwhile, or the account is gone.
    pub async fn put_playlist_on_lb(&mut self, on: &PlaylistOnLb, due: UnixMs) -> Result<bool> {
        let done = sqlx::query(
            "INSERT OR REPLACE INTO playlist_on_lb (playlist_id, account_id, remote_id, public, sent, sent_at, songs, left_out,
                                                    gone, failures, failure, due_at)
             SELECT p.id, a.id, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12
             FROM playlist p JOIN scrobble_account a ON a.user_id = p.owner_id WHERE p.id = ?1 AND a.id = ?2",
        )
        .bind(on.playlist.raw())
        .bind(on.account.raw())
        .bind(&on.remote)
        .bind(on.public)
        .bind(on.sent.as_slice())
        .bind(on.sent_at.0)
        .bind(on.songs)
        .bind(on.left_out)
        .bind(on.gone)
        .bind(on.failures)
        .bind(&on.failure)
        .bind(due.0)
        .execute(self.conn())
        .await?;
        if done.rows_affected() > 0 {
            self.tell_everyone(on.playlist, Op::Upsert).await?;
        }
        Ok(done.rows_affected() > 0)
    }

    /// A playlist is no longer kept at ListenBrainz (owner only). Whether it was.
    pub async fn forget_playlist_on_lb(&mut self, user: UserId, playlist: PlaylistId) -> Result<bool> {
        self.require(user, playlist, Access::manages).await?;
        let done = sqlx::query("DELETE FROM playlist_on_lb WHERE playlist_id = ?")
            .bind(playlist.raw())
            .execute(self.conn())
            .await?;
        if done.rows_affected() > 0 {
            self.tell_everyone(playlist, Op::Upsert).await?;
        }
        Ok(done.rows_affected() > 0)
    }

    /// A playlist of `owner`'s that follows the one at `address`, with these songs; read again from `due` on.
    pub async fn follow_playlist(
        &mut self,
        owner: UserId,
        folder: Option<PlaylistFolderId>,
        (address, creator): (&str, Option<&str>),
        name: &str,
        entries: &[NewEntry],
        due: UnixMs,
    ) -> Result<PlaylistId> {
        let there: bool = sqlx::query_scalar(HAS_FROM).bind(owner.raw()).bind(address).fetch_one(self.conn()).await?;
        if there {
            return Err(StoreError::Conflict("You have this playlist already.".into()));
        }
        // Asked for again: a deletion of before is over.
        self.restore_deleted_import(owner, address).await?;
        let playlist = self.create_external_playlist(owner, folder, name, address).await?;
        sqlx::query("INSERT INTO playlist_follow (playlist_id, creator, due_at) VALUES (?, ?, ?)")
            .bind(playlist.raw())
            .bind(creator)
            .bind(due.0)
            .execute(self.conn())
            .await?;
        for (key, e) in SortKey::run_after(None, entries.len()).iter().zip(entries) {
            self.insert_entry(playlist, key, e, &crate::library::public_id(), owner).await?;
        }
        self.touched(playlist, Op::Upsert).await?;
        Ok(playlist)
    }

    /// Note what a look at a followed playlist's source found; the next one is from `due` on. Whether anything
    /// people see changed.
    pub async fn refresh_followed(&mut self, of: &PlaylistFollow, found: ReadAgain<'_>, due: UnixMs) -> Result<bool> {
        let (gone, creator, failures) = match found {
            ReadAgain::There { creator, .. } => (false, creator, 0),
            ReadAgain::Gone => (true, of.creator.as_deref(), 0),
            ReadAgain::Failed => (of.gone, of.creator.as_deref(), of.failures.saturating_add(1)),
        };
        let done = sqlx::query(
            "UPDATE playlist_follow SET gone = ?, creator = ?, failures = ?, due_at = ? WHERE playlist_id = ?",
        )
        .bind(gone)
        .bind(creator)
        .bind(failures)
        .bind(due.0)
        .bind(of.playlist.raw())
        .execute(self.conn())
        .await?;
        if done.rows_affected() == 0 {
            return Ok(false);
        }
        if let ReadAgain::There { entries, .. } = found
            && self.put_followed(of, entries).await?
        {
            self.touched(of.playlist, Op::Upsert).await?;
            return Ok(true);
        }
        let changed = gone != of.gone || creator != of.creator.as_deref();
        if changed {
            self.tell_everyone(of.playlist, Op::Upsert).await?;
        }
        Ok(changed)
    }

    /// Make a followed playlist's entries these; `false`: they are already.
    async fn put_followed(&mut self, of: &PlaylistFollow, entries: &[Desired]) -> Result<bool> {
        let p = of.playlist.raw();
        let now: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM playlist_entry WHERE playlist_id = ? ORDER BY sort_key, id")
                .bind(p)
                .fetch_all(self.conn())
                .await?;
        let kept: Vec<i64> =
            entries.iter().filter_map(|d| if let Desired::Keep(e) = d { Some(e.raw()) } else { None }).collect();
        if kept == now && kept.len() == entries.len() {
            return Ok(false);
        }
        for gone in now.iter().filter(|e| !kept.contains(e)) {
            sqlx::query("DELETE FROM playlist_entry WHERE id = ?").bind(gone).execute(self.conn()).await?;
        }
        for (key, e) in SortKey::run_after(None, entries.len()).iter().zip(entries) {
            match e {
                Desired::Keep(e) => {
                    sqlx::query("UPDATE playlist_entry SET sort_key = ? WHERE id = ? AND playlist_id = ?")
                        .bind(key.as_str())
                        .bind(e.raw())
                        .bind(p)
                        .execute(self.conn())
                        .await?;
                }
                Desired::New(e) => {
                    self.insert_entry(of.playlist, key, e, &crate::library::public_id(), of.owner).await?;
                }
            }
        }
        Ok(true)
    }

    /// Whether a playlist is followed.
    pub(crate) async fn is_followed(&mut self, playlist: PlaylistId) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM playlist_follow WHERE playlist_id = ?)")
            .bind(playlist.raw())
            .fetch_one(self.conn())
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::outbox::Sink;
    use chorus_domain::playlist::{EntryHints, EntryMatch};

    use super::*;
    use crate::playlist::testing::{World, entry, order, world};
    use crate::sink_test_support::add_account;
    use crate::{Place, TransferBy};

    const FROM: &str = "https://listenbrainz.org/playlist/32eb8dad-da2e-4f70-bddf-be573556ae6c";

    async fn follow(w: &World, songs: &[NewEntry]) -> PlaylistId {
        let mut tx = w.store.write().await.unwrap();
        let p = tx.follow_playlist(w.owner, None, (FROM, Some("rob")), "Rain", songs, UnixMs(100)).await.unwrap();
        tx.commit().await.unwrap();
        p
    }

    async fn on_lb(w: &World) -> (PlaylistId, PlaylistOnLb) {
        let mut tx = w.store.write().await.unwrap();
        let account = add_account(&mut tx, w.owner, Sink::ListenBrainz).await;
        let playlist = tx.create_playlist(w.owner, None, "Night").await.unwrap();
        let on = PlaylistOnLb {
            playlist,
            account,
            remote: "32eb8dad-da2e-4f70-bddf-be573556ae6c".into(),
            public: false,
            sent: [7; 32],
            sent_at: UnixMs(5),
            songs: 3,
            left_out: 1,
            gone: false,
            failures: 0,
            failure: None,
        };
        assert!(tx.put_playlist_on_lb(&on, UnixMs(10)).await.unwrap());
        tx.commit().await.unwrap();
        (playlist, on)
    }

    #[tokio::test]
    async fn a_followed_playlist_is_read_only_and_refreshed_in_place() {
        let w = world().await;
        let r = &w.recs;
        let p = follow(&w, &[entry(r[0]), entry(r[1])]).await;
        let said = w.store.playlist_follow(p).await.unwrap().unwrap();
        assert_eq!((said.address.as_str(), said.creator.as_deref(), said.gone), (FROM, Some("rob"), false));
        assert!(w.store.has_playlist_from(w.owner, FROM).await.unwrap());
        assert!(!w.store.has_playlist_from(w.friend, FROM).await.unwrap());

        let mut tx = w.store.write().await.unwrap();
        let refused = tx.add_playlist_entries(w.owner, p, Place::End, &[entry(r[2])]).await;
        assert!(matches!(refused, Err(StoreError::Forbidden(_))), "{refused:?}");
        let again = tx.follow_playlist(w.owner, None, (FROM, None), "Rain", &[], UnixMs(0)).await;
        assert!(matches!(again, Err(StoreError::Conflict(_))), "{again:?}");
        // Its name here is its owner's.
        tx.rename_playlist(w.owner, p, "For work").await.unwrap();
        tx.commit().await.unwrap();

        assert_eq!(w.store.playlist_follows_due(UnixMs(99), 10).await.unwrap(), []);
        assert_eq!(w.store.playlist_follows_due(UnixMs(100), 10).await.unwrap(), std::slice::from_ref(&said));
        let before = w.store.playlist_entries(w.owner, p).await.unwrap();
        let revision = w.store.playlist(w.owner, p).await.unwrap().revision;
        let now = [Desired::Keep(before[1].id), Desired::New(entry(r[3]))];
        let mut tx = w.store.write().await.unwrap();
        let there = ReadAgain::There { entries: &now, creator: Some("rob") };
        assert!(tx.refresh_followed(&said, there, UnixMs(200)).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await, [Some(r[1]), Some(r[3])]);
        let after = w.store.playlist(w.owner, p).await.unwrap();
        assert_eq!((after.name.as_str(), after.revision), ("For work", revision + 1));

        // The same again changes nothing; gone, its songs stay.
        let entries = w.store.playlist_entries(w.owner, p).await.unwrap();
        let same: Vec<_> = entries.iter().map(|e| Desired::Keep(e.id)).collect();
        let mut tx = w.store.write().await.unwrap();
        let there = ReadAgain::There { entries: &same, creator: Some("rob") };
        assert!(!tx.refresh_followed(&said, there, UnixMs(300)).await.unwrap());
        assert!(tx.refresh_followed(&said, ReadAgain::Gone, UnixMs(400)).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(order(&w, p).await.len(), 2);
        let said = w.store.playlist_follow(p).await.unwrap().unwrap();
        assert!(said.gone);
        let mut tx = w.store.write().await.unwrap();
        assert!(!tx.refresh_followed(&said, ReadAgain::Failed, UnixMs(500)).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(w.store.playlist_follow(p).await.unwrap().unwrap().failures, 1);
        assert_eq!(w.store.playlist(w.owner, p).await.unwrap().revision, revision + 1);
    }

    #[tokio::test]
    async fn both_come_back_with_a_deleted_playlist() {
        let w = world().await;
        let followed = follow(&w, &[entry(w.recs[0])]).await;
        let (sent, on) = on_lb(&w).await;
        for p in [followed, sent] {
            let uid = w.store.playlist(w.owner, p).await.unwrap().uid;
            let mut tx = w.store.write().await.unwrap();
            tx.delete_playlist(w.owner, p).await.unwrap();
            tx.commit().await.unwrap();
            let mut tx = w.store.write().await.unwrap();
            assert_eq!(tx.restore_playlist(w.owner, uid).await.unwrap(), p);
            tx.commit().await.unwrap();
        }
        assert_eq!(w.store.playlist_on_lb(sent).await.unwrap(), Some(on));
        assert_eq!(w.store.playlist_follow(followed).await.unwrap().unwrap().creator.as_deref(), Some("rob"));
        assert!(w.store.playlist_on_lb(followed).await.unwrap().is_none());

        // Deleted and followed anew: importing no longer skips it.
        let mut tx = w.store.write().await.unwrap();
        tx.delete_playlist(w.owner, followed).await.unwrap();
        tx.commit().await.unwrap();
        assert!(w.store.import_deleted(w.owner, &[FROM]).await.unwrap());
        follow(&w, &[]).await;
        assert!(!w.store.import_deleted(w.owner, &[FROM]).await.unwrap());
    }

    #[tokio::test]
    async fn what_is_on_listenbrainz_is_due_while_its_account_is_on() {
        let w = world().await;
        let (p, on) = on_lb(&w).await;
        let due = async |at: i64| w.store.playlists_on_lb_due(UnixMs(at)).await.unwrap().len();
        assert_eq!((due(9).await, due(10).await), (0, 1));
        let mut tx = w.store.write().await.unwrap();
        tx.disable_sink_account(on.account).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(due(10).await, 0);
        let mut tx = w.store.write().await.unwrap();
        tx.enable_sink_account(on.account).await.unwrap();
        tx.put_playlist_on_lb(&PlaylistOnLb { gone: true, ..on.clone() }, UnixMs(10)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(due(10).await, 0, "deleted there: until it is put there again");

        let mut tx = w.store.write().await.unwrap();
        let refused = tx.forget_playlist_on_lb(w.stranger, p).await;
        assert!(matches!(refused, Err(StoreError::NotFound(_))), "{refused:?}");
        // Another owner's account is not this one's.
        tx.transfer_playlist(TransferBy::Owner(w.owner), p, w.friend).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(w.store.playlist_on_lb(p).await.unwrap(), None);
        let mut tx = w.store.write().await.unwrap();
        assert!(!tx.put_playlist_on_lb(&on, UnixMs(10)).await.unwrap(), "an answer that came too late");
    }

    #[tokio::test]
    async fn the_recordings_of_a_playlist_are_its_songs_or_what_an_entry_names() {
        let w = world().await;
        let named = |mbid: Option<&str>| NewEntry {
            matched: EntryMatch::Unresolved,
            hints: EntryHints {
                title: Some("Raver".into()),
                recording_mbid: mbid.map(str::to_owned),
                ..EntryHints::default()
            },
        };
        let mut tx = w.store.write().await.unwrap();
        let p = tx.create_playlist(w.owner, None, "Night").await.unwrap();
        sqlx::query(
            "INSERT INTO external_id (recording_id, namespace, value, source) VALUES (?, 'mb', 'of-the-song', 'user')",
        )
        .bind(w.recs[0].raw())
        .execute(tx.conn())
        .await
        .unwrap();
        let songs = [entry(w.recs[1]), named(Some("of-the-entry")), entry(w.recs[0]), named(None)];
        tx.add_playlist_entries(w.owner, p, Place::End, &songs).await.unwrap();
        tx.commit().await.unwrap();
        let ids = w.store.playlist_mbids(p).await.unwrap();
        assert_eq!(ids, [None, Some("of-the-entry".to_owned()), Some("of-the-song".to_owned()), None]);
    }
}
