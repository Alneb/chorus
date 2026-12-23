//! Which copy of a song plays: pins, rules and the stream quality of a device, and how its stream does.

use chorus_domain::id::DeviceUid;
use chorus_wire::accounts::DeviceStreamQuality;
use reqwest::Method;

use super::{Api, Failure};

impl Api {
    /// The user's copy pins (which copy of a recording plays for them).
    pub async fn copy_pins(&self) -> Result<Vec<chorus_wire::per_user::CopyPinDto>, Failure> {
        self.get("api/copy-pins").await
    }

    /// Pin (`Some`) or unpin which copy of `recording` plays, on `edition` or (`None`) on every
    /// edition; answers its copy list.
    pub async fn set_copy_pin(
        &self,
        recording: chorus_domain::id::RecordingUid,
        edition: Option<chorus_domain::id::ReleaseUid>,
        copy: Option<chorus_domain::id::CopyUid>,
    ) -> Result<chorus_wire::catalog::CopyList, Failure> {
        let path = format!("api/copy-pins/{recording}");
        if let Some(copy) = copy {
            self.send(Method::PUT, &path, Some(&chorus_wire::per_user::CopyPinIn { copy, edition })).await
        } else {
            let path = edition.map_or(path.clone(), |e| format!("{path}?edition={e}"));
            self.send::<(), _>(Method::DELETE, &path, None).await
        }
    }

    /// The user's copy rules (which copy plays, by format, source or stream; COPY-RULES.md).
    pub async fn copy_rules(&self) -> Result<Vec<chorus_wire::per_user::CopyRuleDto>, Failure> {
        self.get("api/copy-rules").await
    }

    /// Set the rule for a target on a network (replacing the one there); answers it.
    pub async fn set_copy_rule(
        &self,
        rule: &chorus_wire::per_user::CopyRuleIn,
    ) -> Result<chorus_wire::per_user::CopyRuleDto, Failure> {
        self.send(Method::PUT, "api/copy-rules", Some(rule)).await
    }

    /// Delete one of the user's copy rules.
    pub async fn delete_copy_rule(&self, id: chorus_domain::id::CopyRuleUid) -> Result<(), Failure> {
        self.send_empty::<()>(Method::DELETE, &format!("api/copy-rules/{id}"), None).await
    }

    /// A device's stream-quality override (`None` inside: it follows the account's setting). A
    /// device key reads its OWN device's only (owner, session 012).
    pub async fn device_stream_quality(&self, device: DeviceUid) -> Result<DeviceStreamQuality, Failure> {
        self.get(&format!("api/devices/{device}/stream-quality")).await
    }

    /// Set (or, with `None`, clear) a device's stream-quality override; this device's only.
    pub async fn set_device_stream_quality(
        &self,
        device: DeviceUid,
        quality: Option<chorus_domain::quality::StreamQuality>,
    ) -> Result<DeviceStreamQuality, Failure> {
        let body = DeviceStreamQuality { quality };
        self.send(Method::PUT, &format!("api/devices/{device}/stream-quality"), Some(&body)).await
    }

    /// What each playing stream is doing now: resolving at its provider, fetching its bytes,
    /// or why it failed (the player's waiting words).
    pub async fn streams(&self) -> Result<chorus_wire::streams::StreamsDto, Failure> {
        self.get("api/streams").await
    }
}
