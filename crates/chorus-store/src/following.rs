//! Rights that follow a person's groups at the identity provider (docs/design/AUTH.md §"Groups"): applied at each
//! sign-in, and only to what the groups decide. chorus hears of a change there at the next sign-in, so with a
//! guest group everybody signs in anew every few days ([`WriteTx::pause_unseen`]): until they do, their browsers
//! and apps are refused; afterwards the same ones go on. Nobody waits while the provider can't be reached
//! ([`WriteTx::let_go_on`]).

use chorus_domain::change::Change;
use chorus_domain::id::{Id, UserId};
use chorus_domain::time::UnixMs;
use chorus_domain::user::Standing;

use crate::{Result, Store, WriteTx};

/// What a person's groups decide; `None`: nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Says {
    pub admin: Option<bool>,
    pub guest: Option<bool>,
}

/// Whether they are an admin, a curator and a guest, and what their groups said last of the first and the last.
type Rights = (bool, bool, bool, Option<bool>, Option<bool>);

/// A person's rights after a sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts of an account")]
pub struct Followed {
    pub admin: bool,
    pub curator: bool,
    pub standing: Standing,
    /// Something is different now.
    pub changed: bool,
    /// They were a member until now.
    pub became_guest: bool,
}

/// Which rights this server takes from groups (its settings, as it starts).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Follows<'a> {
    pub admin: bool,
    pub guest: bool,
    /// People of this issuer sign in anew every few days.
    pub again_at: Option<&'a str>,
}

impl Store {
    /// Whether anybody waits, or would have to: who the provider last let in at `before` or earlier.
    pub async fn sign_ins_due(&self, before: UnixMs) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM user
                            WHERE paused_at IS NOT NULL OR (confirmed_at <= ? AND disabled_at IS NULL))",
        )
        .bind(before.0)
        .fetch_one(self.reader())
        .await?)
    }
}

impl WriteTx {
    /// Give `user` the rights their groups say: an administrator is never a guest, and a guest tidies nothing.
    /// `says`: `None` when nobody named the groups (all stays as it is). `signed_in`: the provider let them in
    /// just now, so their apps go on. `None`: no such user.
    pub async fn follow_groups(
        &mut self,
        user: UserId,
        says: Option<Says>,
        signed_in: bool,
    ) -> Result<Option<Followed>> {
        let was: Option<Rights> =
            sqlx::query_as("SELECT is_admin, curator, guest, said_admin, said_guest FROM user WHERE id = ?")
                .bind(user.raw())
                .fetch_optional(self.conn())
                .await?;
        let Some((was_admin, was_curator, was_guest, said_admin, said_guest)) = was else { return Ok(None) };
        let said = says.unwrap_or(Says { admin: said_admin, guest: said_guest });
        let decided = says.unwrap_or_default();
        let admin = decided.admin.unwrap_or(was_admin);
        let guest = !admin && decided.guest.unwrap_or(was_guest);
        let curator = was_curator && !guest;
        let now = self.now().0;
        sqlx::query(
            "UPDATE user SET is_admin = ?1, curator = ?2, guest = ?3, said_admin = ?4, said_guest = ?5,
                             confirmed_at = iif(?6, ?7, confirmed_at), paused_at = iif(?6, NULL, paused_at)
             WHERE id = ?8",
        )
        .bind(admin)
        .bind(curator)
        .bind(guest)
        .bind(said.admin)
        .bind(said.guest)
        .bind(signed_in)
        .bind(now)
        .bind(user.raw())
        .execute(self.conn())
        .await?;
        let changed = (admin, curator, guest) != (was_admin, was_curator, was_guest);
        if changed {
            // Their devices ask again what they may hold.
            self.record(Change::Settings { user });
            self.carry_guest_albums(user).await?;
        }
        Ok(Some(Followed { admin, curator, standing: Standing::of(guest), changed, became_guest: guest && !was_guest }))
    }

    /// Bring the marks in line with the server's settings: what no group decides any more is forgotten, nobody
    /// waits when nobody must sign in anew, and who is counted for the first time is counted from now.
    pub async fn start_following(&mut self, follows: Follows<'_>) -> Result<()> {
        if !follows.admin {
            sqlx::query("UPDATE user SET said_admin = NULL WHERE said_admin IS NOT NULL").execute(self.conn()).await?;
        }
        if !follows.guest {
            sqlx::query("UPDATE user SET said_guest = NULL WHERE said_guest IS NOT NULL").execute(self.conn()).await?;
        }
        let Some(issuer) = follows.again_at else {
            sqlx::query(
                "UPDATE user SET confirmed_at = NULL, paused_at = NULL
                 WHERE confirmed_at IS NOT NULL OR paused_at IS NOT NULL",
            )
            .execute(self.conn())
            .await?;
            return Ok(());
        };
        let now = self.now().0;
        sqlx::query(
            "UPDATE user SET confirmed_at = ?1
             WHERE confirmed_at IS NULL AND id IN (SELECT user_id FROM oidc_identity WHERE issuer = ?2)",
        )
        .bind(now)
        .bind(issuer)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Who the provider last let in at `before` or earlier waits until they sign in again. Nothing is deleted or
    /// revoked: sessions and keys are refused meanwhile, and addresses signed for their sessions die.
    pub async fn pause_unseen(&mut self, before: UnixMs) -> Result<Vec<UserId>> {
        let now = self.now().0;
        let ids: Vec<i64> = sqlx::query_scalar(
            "UPDATE user SET paused_at = ?1, generation = generation + 1
             WHERE confirmed_at <= ?2 AND paused_at IS NULL AND disabled_at IS NULL RETURNING id",
        )
        .bind(now)
        .bind(before.0)
        .fetch_all(self.conn())
        .await?;
        Ok(ids.into_iter().map(Id::from_raw).collect())
    }

    /// The provider can't be reached, so nobody could sign in: whoever waits goes on, with the sessions and apps
    /// they had. An account an administrator locked out stays out. How many waited.
    pub async fn let_go_on(&mut self) -> Result<u64> {
        let done =
            sqlx::query("UPDATE user SET paused_at = NULL WHERE paused_at IS NOT NULL").execute(self.conn()).await?;
        Ok(done.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::device::DeviceKind;
    use chorus_domain::user::UserName;

    use super::*;
    use crate::testutil::store;
    use crate::{SessionMethod, Store};

    async fn person(store: &Store, name: &str, admin: bool) -> UserId {
        let mut tx = store.write().await.unwrap();
        let id = tx.create_user(&UserName::parse(name).unwrap(), admin).await.unwrap();
        tx.link_identity("https://auth.test", name, id).await.unwrap();
        tx.commit().await.unwrap();
        id
    }

    async fn follow(store: &Store, user: UserId, admin: Option<bool>, guest: Option<bool>) -> Followed {
        let mut tx = store.write().await.unwrap();
        let done = tx.follow_groups(user, Some(Says { admin, guest }), true).await.unwrap().unwrap();
        tx.commit().await.unwrap();
        done
    }

    #[tokio::test]
    async fn groups_change_only_what_they_decide() {
        let (store, _dir) = store().await;
        let friend = person(&store, "friend", false).await;
        let mut tx = store.write().await.unwrap();
        tx.set_curator(friend, true).await.unwrap();
        tx.commit().await.unwrap();

        let same = follow(&store, friend, None, None).await;
        assert!(!same.changed && same.curator && !same.standing.is_guest(), "in no group: nothing changes");
        let guest = follow(&store, friend, Some(false), Some(true)).await;
        assert!(guest.became_guest && guest.standing.is_guest() && !guest.curator, "a guest tidies nothing");
        assert!(!follow(&store, friend, Some(false), Some(true)).await.became_guest, "only once");
        let row = store.users().await.unwrap().pop().unwrap();
        assert_eq!((row.says.admin, row.says.guest), (Some(false), Some(true)));
        // Nobody named the groups: all stays, and so does what they said before.
        let mut tx = store.write().await.unwrap();
        assert!(!tx.follow_groups(friend, None, true).await.unwrap().unwrap().changed);
        assert_eq!(tx.follow_groups(Id::from_raw(99), None, true).await.unwrap(), None);
        tx.commit().await.unwrap();
        assert_eq!(store.users().await.unwrap().pop().unwrap().says.guest, Some(true));
        // An administrator is no guest, whatever else the groups say.
        let admin = follow(&store, friend, Some(true), Some(true)).await;
        assert!(admin.admin && !admin.standing.is_guest());
        // Taken out of the settings, the marks go.
        let mut tx = store.write().await.unwrap();
        tx.start_following(Follows::default()).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.users().await.unwrap().pop().unwrap().says, Says::default());
    }

    #[tokio::test]
    async fn who_was_not_seen_for_long_waits_and_goes_on_after_signing_in() {
        let (store, _dir) = store().await;
        let friend = person(&store, "friend", false).await;
        let mut tx = store.write().await.unwrap();
        // An account the provider doesn't know never waits.
        let local = tx.create_user(&UserName::parse("local").unwrap(), true).await.unwrap();
        let k = DeviceKind::ChorusApp;
        let phone = tx.create_device(friend, "phone", k, k.default_scopes(), true).await.unwrap();
        tx.add_api_key(phone, &[7; 32]).await.unwrap();
        tx.create_session(&[1; 32], friend, SessionMethod::Oidc, i64::MAX).await.unwrap();
        tx.create_session(&[2; 32], local, SessionMethod::Oidc, i64::MAX).await.unwrap();
        let follows = Follows { admin: true, guest: true, again_at: Some("https://auth.test") };
        tx.start_following(follows).await.unwrap();
        assert!(tx.pause_unseen(UnixMs(crate::now().0 - 60_000)).await.unwrap().is_empty(), "counted from today");
        tx.commit().await.unwrap();
        assert!(store.device_by_key_hash(&[7; 32]).await.unwrap().is_some());

        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.pause_unseen(UnixMs(i64::MAX)).await.unwrap(), [friend]);
        assert!(tx.pause_unseen(UnixMs(i64::MAX)).await.unwrap().is_empty(), "once");
        tx.commit().await.unwrap();
        assert!(store.session(&[1; 32], 0, i64::MIN).await.unwrap().is_none());
        assert!(store.session(&[2; 32], 0, i64::MIN).await.unwrap().is_some());
        assert!(store.device_by_key_hash(&[7; 32]).await.unwrap().is_none());
        assert_eq!(store.legacy_devices("friend").await.unwrap().len(), 0);
        assert!(store.device(phone).await.unwrap().unwrap().user.disabled, "signed addresses stop, too");
        assert!(!store.user_by_id(friend).await.unwrap().unwrap().disabled, "but they may sign in");
        assert!(store.users().await.unwrap().iter().any(|u| u.user.id == friend && u.paused));

        follow(&store, friend, None, Some(false)).await;
        assert!(store.device_by_key_hash(&[7; 32]).await.unwrap().is_some(), "the same app goes on");
        assert!(store.session(&[1; 32], 0, i64::MIN).await.unwrap().is_some(), "and the same browser");
        assert!(!store.sign_ins_due(UnixMs(0)).await.unwrap());

        // Waiting while the provider goes down: let on, all but who is locked out.
        let mut tx = store.write().await.unwrap();
        tx.pause_unseen(UnixMs(i64::MAX)).await.unwrap();
        tx.commit().await.unwrap();
        assert!(store.sign_ins_due(UnixMs(0)).await.unwrap(), "somebody waits");
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.let_go_on().await.unwrap(), 1);
        tx.commit().await.unwrap();
        assert!(store.device_by_key_hash(&[7; 32]).await.unwrap().is_some());
        let mut tx = store.write().await.unwrap();
        tx.pause_unseen(UnixMs(i64::MAX)).await.unwrap();
        tx.set_disabled(friend, true).await.unwrap();
        tx.let_go_on().await.unwrap();
        tx.commit().await.unwrap();
        assert!(store.user_by_id(friend).await.unwrap().unwrap().disabled, "locked out stays locked out");
        assert!(store.session(&[1; 32], 0, i64::MIN).await.unwrap().is_none());
    }
}
