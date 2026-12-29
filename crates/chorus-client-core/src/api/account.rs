//! The user's own settings, what needs them now, and signing this app out.

use chorus_wire::alerts::Alerts;
use chorus_wire::login::Me;
use chorus_wire::reports::NewReport;
use chorus_wire::settings::{UserSettingsDto, UserSettingsPatch};
use reqwest::Method;

use super::{Api, Failure};

impl Api {
    /// Who the key is, and what kind of account it has (`Me.standing`).
    pub async fn me(&self) -> Result<Me, Failure> {
        self.get("api/me").await
    }

    /// The user's own settings (shared by all their devices).
    pub async fn my_settings(&self) -> Result<UserSettingsDto, Failure> {
        self.get("api/me/settings").await
    }

    /// Change some of the user's settings; answers all of them.
    pub async fn set_my_settings(&self, patch: &UserSettingsPatch) -> Result<UserSettingsDto, Failure> {
        self.send(Method::PATCH, "api/me/settings", Some(patch)).await
    }

    /// What needs the user now (online only; a `Change::Alerts` says when to ask again) [G-033].
    pub async fn alerts(&self) -> Result<Alerts, Failure> {
        self.get("api/alerts").await
    }

    /// Which outside services work, now and over the last day.
    pub async fn services(&self) -> Result<chorus_wire::uptime::Services, Failure> {
        self.get("api/services").await
    }

    /// Tell the server that something went wrong here.
    pub async fn report(&self, new: &NewReport) -> Result<(), Failure> {
        self.send_empty(Method::POST, "api/reports", Some(new)).await
    }

    /// Sign this app out: the server revokes the key it calls with.
    pub async fn sign_out(&self) -> Result<(), Failure> {
        self.send_empty::<()>(Method::POST, "api/device/sign-out", None).await
    }
}
