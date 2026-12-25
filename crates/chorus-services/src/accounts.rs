//! Accounts: users, devices, browser sessions and the credential checks that read them
//! (design/AUTH.md, design/API-ADMIN.md). The checks themselves live in chorus-auth; this area
//! is how adapters reach the ones that need the store, so an adapter never holds the store to
//! pass it on. Who may call what (a person vs a device, admin) stays the adapter's to check.

use std::net::IpAddr;

use chorus_auth::oidc::{Identity, OidcError, OidcPolicy, Resolved, reachable, resolve_user};
use chorus_auth::password::{LoginRefusal, PasswordLogins};
use chorus_auth::{AuthError, NewDevice, device_for_api_key, register_device};
use chorus_domain::device::DeviceKind;
use chorus_domain::entity::{Device, User};
use chorus_domain::id::{DeviceId, Id, Uid};
use chorus_domain::quality::StreamQuality;
use chorus_domain::time::UnixMs;
use chorus_domain::user::UserName;
use chorus_store::{
    DeviceRow, Disabled, Followed, Leaving, PasswordRow, Says, Seen, SessionMethod, SessionRow, UserRow, UserSummary,
};
use chorus_wire::sync::KeptIn;

use crate::error::Result;
use crate::services::{area, pass, write};

area!(
    /// Users, devices and sessions.
    Accounts,
    accounts
);

impl Accounts<'_> {
    pass! {
        fn user_by_id(user: Id<User>) -> Option<UserRow>;
        fn user_by_uid(user: Uid<User>) -> Option<UserRow>;
        fn user_by_name(name: &str) -> Option<UserRow>;
        /// Every user, as the admin page lists them.
        fn users() -> Vec<UserSummary>;
        fn password_by_name(name: &str) -> Option<PasswordRow>;
        fn device(id: Id<Device>) -> Option<DeviceRow>;
        fn device_by_uid(device: Uid<Device>) -> Option<DeviceRow>;
        /// Every user's devices.
        fn devices() -> Vec<DeviceRow>;
        fn devices_of(user: Id<User>) -> Vec<DeviceRow>;
        fn device_stream_quality(device: DeviceId) -> Option<StreamQuality>;
        /// The live session with this token hash, created after `created_after`.
        fn session(hash: &[u8; 32], now_ms: i64, created_after: i64) -> Option<SessionRow>;
    }

    /// Record that `device` just authenticated (never fails the request; see the store).
    pub async fn note_device_seen(&self, device: &DeviceRow) -> Seen {
        self.store.note_device_seen(device).await
    }

    /// The device behind an API key (recorded as seen), if any.
    pub async fn device_for_api_key(&self, key: &str) -> Result<Option<DeviceRow>> {
        Ok(device_for_api_key(self.store, key).await?)
    }

    /// Register a device for `user` with its kind's defaults and a fresh API key.
    pub async fn register_device(&self, user: Id<User>, name: &str, kind: DeviceKind) -> Result<NewDevice, AuthError> {
        register_device(self.store, user, name, kind).await
    }

    /// The user an IdP identity maps to, under `policy` (linking or creating as it allows), with the rights
    /// their groups say.
    pub async fn resolve_oidc_user(&self, policy: &OidcPolicy, identity: &Identity) -> Result<Resolved, OidcError> {
        resolve_user(self.store, policy, identity).await
    }

    /// Give a user the rights their groups say, as the proxy named them; `None` if there is no such user.
    pub async fn follow_groups(&self, user: Id<User>, says: Says) -> Result<Option<Followed>> {
        write(self.store, async |tx| tx.follow_groups(user, Some(says), false).await).await
    }

    /// Have everybody the identity provider let in at `before` or earlier sign in there again: until then their
    /// sessions and apps are refused. Only while `issuer` answers this server; while it doesn't, whoever waits goes
    /// on (owner, 2026-12-13: chorus works while the sign-in service is down). Whether anything changed.
    pub async fn ask_to_sign_in_again(&self, issuer: &str, before: UnixMs) -> Result<bool> {
        if !self.store.sign_ins_due(before).await? {
            return Ok(false);
        }
        if let Err(e) = reachable(issuer).await {
            let waited = write(self.store, async |tx| tx.let_go_on().await).await?;
            tracing::info!(error = %e, people = waited, "nobody must sign in again while the sign-in service is down");
            return Ok(waited > 0);
        }
        let paused = write(self.store, async |tx| tx.pause_unseen(before).await).await?;
        if !paused.is_empty() {
            tracing::info!(people = paused.len(), "must sign in at the identity provider again");
        }
        Ok(!paused.is_empty())
    }

    /// Check a username and password (rate limited per username and peer by `logins`).
    pub async fn password_login(
        &self,
        logins: &PasswordLogins,
        username: &str,
        password: &str,
        peer: Option<IpAddr>,
    ) -> Result<Result<UserRow, LoginRefusal>, AuthError> {
        logins.login(self.store, username, password, peer).await
    }

    /// Create a user with a library of their own, and a first password hash when given, in one transaction (a refused name
    /// creates nothing). A taken name is a unique violation ([`crate::ServiceError::is_unique_violation`]).
    pub async fn create_user(
        &self,
        name: &UserName,
        is_admin: bool,
        guest: bool,
        phc: Option<&str>,
    ) -> Result<Id<User>> {
        write(self.store, async |tx| {
            let id = tx.new_account(name, is_admin).await?;
            if guest {
                tx.set_guest(id, true).await?;
            }
            if let Some(phc) = phc {
                tx.set_password_hash(id, Some(phc)).await?;
            }
            Ok(id)
        })
        .await
    }

    /// Set (or clear) a password hash; `false` if there is no such user.
    pub async fn set_password_hash(&self, user: Id<User>, phc: Option<&str>) -> Result<bool> {
        write(self.store, async |tx| tx.set_password_hash(user, phc).await).await
    }

    /// `false` if there is no such user.
    pub async fn change_admin(&self, user: Id<User>, is_admin: bool) -> Result<bool> {
        write(self.store, async |tx| tx.change_admin(user, is_admin).await).await
    }

    /// Grant or withdraw `curate`; `false` if there is no such user.
    pub async fn set_curator(&self, user: Id<User>, curator: bool) -> Result<bool> {
        write(self.store, async |tx| tx.set_curator(user, curator).await).await
    }

    /// Make a guest, or a member again; `false` if there is no such user.
    pub async fn set_guest(&self, user: Id<User>, guest: bool) -> Result<bool> {
        write(self.store, async |tx| tx.set_guest(user, guest).await).await
    }

    /// Disable (sessions ended, devices revoked) or enable a user; `None` if there is none.
    pub async fn set_disabled(&self, user: Id<User>, disabled: bool) -> Result<Option<Disabled>> {
        write(self.store, async |tx| tx.set_disabled(user, disabled).await).await
    }

    /// Delete an account: off now, erased in 30 days; `None` if there is no such user.
    pub async fn start_leaving(&self, user: Id<User>) -> Result<Option<Leaving>> {
        write(self.store, async |tx| tx.start_leaving(user).await).await
    }

    /// Bring a deleted account back as it was; `false` if it wasn't leaving.
    pub async fn stop_leaving(&self, user: Id<User>) -> Result<bool> {
        write(self.store, async |tx| tx.stop_leaving(user).await).await
    }

    /// The device `user`'s browser plays count under, made with the first one.
    pub async fn browser_device(&self, user: Id<User>) -> Result<Id<Device>> {
        match self.store.browser_device(user).await? {
            Some(id) => Ok(id),
            None => write(self.store, async |tx| tx.ensure_browser_device(user).await).await,
        }
    }

    /// Let a device manage the server, or stop it. The caller checks who may grant it.
    pub async fn set_device_admin(&self, device: Id<Device>, admin: bool) -> Result<bool> {
        write(self.store, async |tx| tx.set_device_admin(device, admin).await).await
    }

    /// [`Self::register_device`], with `admin` granted when asked and the user is an admin (a
    /// sign-in asking to manage the server). The scope is in the answer's device row. A name the user
    /// already has gets a suffix (" (2)" …): an app installed again signs in under its old name, and
    /// the person at a sign-in has done nothing wrong.
    pub async fn register_device_asking(
        &self,
        user: &UserRow,
        name: &str,
        kind: DeviceKind,
        admin: bool,
    ) -> Result<NewDevice, AuthError> {
        let mut n = 1;
        let mut new = loop {
            let this = if n == 1 { name.to_owned() } else { format!("{} ({n})", name.trim()) };
            match register_device(self.store, user.id, &this, kind).await {
                Err(AuthError::DeviceNameTaken(_)) if n < 9 => n += 1,
                Err(AuthError::DeviceNameTaken(_)) => return Err(AuthError::DeviceNameTaken(name.to_owned())),
                done => break done?,
            }
        };
        if admin && user.is_admin {
            let mut tx = self.store.write().await?;
            tx.set_device_admin(new.device.id, true).await?;
            tx.commit().await?;
            new.device.scopes.push(chorus_domain::scope::Scope::Admin);
        }
        Ok(new)
    }

    pub async fn revoke_device(&self, device: Id<Device>) -> Result<bool> {
        write(self.store, async |tx| tx.revoke_device(device).await).await
    }

    /// Set (`Some`) or clear a device's stream quality override.
    pub async fn set_device_stream_quality(&self, device: DeviceId, quality: Option<StreamQuality>) -> Result<bool> {
        write(self.store, async |tx| tx.set_device_stream_quality(device, quality).await).await
    }

    /// Take down what `device` says it keeps for listening without the server.
    pub async fn set_device_keeps(&self, device: DeviceId, kept: &KeptIn) -> Result<()> {
        let KeptIn { tracks, albums, artists } = kept;
        let ids: Vec<String> = (tracks.iter().map(ToString::to_string))
            .chain(albums.iter().map(ToString::to_string))
            .chain(artists.iter().map(ToString::to_string))
            .collect();
        write(self.store, async |tx| tx.set_device_keeps(device, &ids).await).await
    }

    /// End every session of `user`; how many, or `None` if there is no such user.
    pub async fn logout_user(&self, user: Id<User>) -> Result<Option<u64>> {
        write(self.store, async |tx| tx.logout_user(user).await).await
    }

    /// Start a browser session (by token hash).
    pub async fn create_session(
        &self,
        hash: &[u8; 32],
        user: Id<User>,
        method: SessionMethod,
        expires_ms: i64,
    ) -> Result<()> {
        write(self.store, async |tx| tx.create_session(hash, user, method, expires_ms).await).await
    }

    /// Slide a session's expiry.
    pub async fn touch_session(&self, hash: &[u8; 32], expires_ms: i64) -> Result<()> {
        write(self.store, async |tx| tx.touch_session(hash, expires_ms).await).await
    }

    /// End one session (idempotent).
    pub async fn delete_session(&self, hash: &[u8; 32]) -> Result<()> {
        write(self.store, async |tx| tx.delete_session(hash).await).await
    }
}
