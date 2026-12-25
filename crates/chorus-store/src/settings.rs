//! A user's own settings (design/SETTINGS.md): one `user_setting` row per key set, read back
//! into the typed `UserSettings` (a missing row is the default).

use chorus_domain::change::Change;
use chorus_domain::id::{DeviceId, Id, UserId};
use chorus_domain::quality::StreamQuality;
use chorus_domain::settings::{SettingKey, SettingsPatch, UserSettings};
use serde_json::Value;

use crate::{Result, Store, StoreError, WriteTx};

fn fill(settings: &mut UserSettings, key: &str, value: &str) -> Result<()> {
    let bad = || StoreError::Corrupt { table: "user_setting", column: "value", value: format!("{key}={value}") };
    let parsed: Value = serde_json::from_str(value).map_err(|_| bad())?;
    match SettingKey::parse(key).ok_or_else(bad)? {
        SettingKey::ShowHidden => settings.show_hidden = parsed.as_bool().ok_or_else(bad)?,
        SettingKey::LbWeeklies => settings.lb_weeklies = parsed.as_bool().ok_or_else(bad)?,
        SettingKey::LikeOwns => settings.like_owns = parsed.as_bool().ok_or_else(bad)?,
        SettingKey::KeepPlaying => settings.keep_playing = parsed.as_bool().ok_or_else(bad)?,
        SettingKey::StreamQuality => settings.stream_quality = serde_json::from_value(parsed).map_err(|_| bad())?,
        SettingKey::ShuffleAlgorithm => {
            settings.shuffle_algorithm = serde_json::from_value(parsed).map_err(|_| bad())?;
        }
        SettingKey::SongsToTry => settings.songs_to_try = serde_json::from_value(parsed).map_err(|_| bad())?,
        SettingKey::Reviewers => settings.reviewers = serde_json::from_value(parsed).map_err(|_| bad())?,
    }
    Ok(())
}

impl Store {
    /// `user`'s settings, defaults filled in.
    pub async fn user_settings(&self, user: UserId) -> Result<UserSettings> {
        let u = user.raw();
        let rows = sqlx::query!(r#"SELECT key AS "key!: String", value FROM user_setting WHERE user_id = ?"#, u)
            .fetch_all(self.reader())
            .await?;
        let mut out = UserSettings::default();
        for r in rows {
            fill(&mut out, &r.key, &r.value)?;
        }
        Ok(out)
    }
}

impl WriteTx {
    /// Change some of `user`'s settings; returns them all. A change is synced to the user's
    /// devices (`Change::Settings`); setting a value it already has changes nothing.
    pub async fn set_user_settings(&mut self, user: UserId, patch: SettingsPatch) -> Result<UserSettings> {
        let (u, now) = (user.raw(), self.now().0);
        let rows = sqlx::query!(r#"SELECT key AS "key!: String", value FROM user_setting WHERE user_id = ?"#, u)
            .fetch_all(self.conn())
            .await?;
        let mut current = UserSettings::default();
        for r in rows {
            fill(&mut current, &r.key, &r.value)?;
        }
        let mut writes: Vec<(SettingKey, Value)> = Vec::new();
        for (key, wish, now) in [
            (SettingKey::ShowHidden, patch.show_hidden, &mut current.show_hidden),
            (SettingKey::LbWeeklies, patch.lb_weeklies, &mut current.lb_weeklies),
            (SettingKey::LikeOwns, patch.like_owns, &mut current.like_owns),
            (SettingKey::KeepPlaying, patch.keep_playing, &mut current.keep_playing),
        ] {
            if let Some(v) = wish.filter(|v| v != now) {
                *now = v;
                writes.push((key, Value::Bool(v)));
            }
        }
        if let Some(v) = patch.stream_quality.filter(|v| *v != current.stream_quality) {
            current.stream_quality = v;
            writes.push((
                SettingKey::StreamQuality,
                serde_json::to_value(v).map_err(|e| sqlx::Error::Encode(Box::new(e)))?,
            ));
        }
        if let Some(v) = patch.shuffle_algorithm.filter(|v| *v != current.shuffle_algorithm) {
            current.shuffle_algorithm = v;
            writes.push((
                SettingKey::ShuffleAlgorithm,
                serde_json::to_value(v).map_err(|e| sqlx::Error::Encode(Box::new(e)))?,
            ));
        }
        if let Some(v) = patch.songs_to_try.filter(|v| *v != current.songs_to_try) {
            current.songs_to_try = v;
            writes.push((SettingKey::SongsToTry, Value::from(v.as_str())));
        }
        if let Some(v) = patch.reviewers.filter(|v| *v != current.reviewers) {
            current.reviewers = v;
            writes.push((SettingKey::Reviewers, v.iter().map(chorus_domain::review::Reviewer::as_str).collect()));
        }
        for (key, value) in &writes {
            let (key, value) = (key.as_str(), value.to_string());
            sqlx::query!(
                "INSERT INTO user_setting (user_id, key, value, updated_at) VALUES (?, ?, ?, ?)
                 ON CONFLICT (user_id, key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                u,
                key,
                value,
                now
            )
            .execute(self.conn())
            .await?;
        }
        if !writes.is_empty() {
            self.record(Change::Settings { user });
        }
        Ok(current)
    }
}

/// The one per-device setting today (`device_setting.key`).
const DEVICE_STREAM_QUALITY: &str = SettingKey::StreamQuality.as_str();

fn quality_of(value: &str) -> Result<StreamQuality> {
    serde_json::from_str(value).map_err(|_| StoreError::Corrupt {
        table: "device_setting",
        column: "value",
        value: value.to_owned(),
    })
}

impl Store {
    /// A device's own stream quality, if it overrides its user's.
    pub async fn device_stream_quality(&self, device: DeviceId) -> Result<Option<StreamQuality>> {
        let d = device.raw();
        let value = sqlx::query_scalar!(
            "SELECT value FROM device_setting WHERE device_id = ? AND key = ?",
            d,
            DEVICE_STREAM_QUALITY
        )
        .fetch_optional(self.reader())
        .await?;
        value.as_deref().map(quality_of).transpose()
    }

    /// The stream quality that applies: the device's override, else the user's setting.
    pub async fn stream_quality(&self, user: UserId, device: Option<DeviceId>) -> Result<StreamQuality> {
        if let Some(d) = device
            && let Some(q) = self.device_stream_quality(d).await?
        {
            return Ok(q);
        }
        Ok(self.user_settings(user).await?.stream_quality)
    }
}

impl WriteTx {
    /// Set (`Some`) or clear (`None`) a device's stream quality override. `false`: nothing
    /// changed. A change reaches the user's devices like any settings change.
    pub async fn set_device_stream_quality(
        &mut self,
        device: DeviceId,
        quality: Option<StreamQuality>,
    ) -> Result<bool> {
        let (d, now) = (device.raw(), self.now().0);
        let changed = match quality {
            Some(q) => {
                let value = serde_json::to_string(&q).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
                sqlx::query!(
                    "INSERT INTO device_setting (device_id, key, value, updated_at) VALUES (?, ?, ?, ?)
                     ON CONFLICT (device_id, key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at
                     WHERE value <> excluded.value",
                    d,
                    DEVICE_STREAM_QUALITY,
                    value,
                    now
                )
                .execute(self.conn())
                .await?
                .rows_affected()
            }
            None => {
                sqlx::query!("DELETE FROM device_setting WHERE device_id = ? AND key = ?", d, DEVICE_STREAM_QUALITY)
                    .execute(self.conn())
                    .await?
                    .rows_affected()
            }
        } > 0;
        if changed {
            let user = sqlx::query_scalar!(r#"SELECT user_id AS "u!: i64" FROM device WHERE id = ?"#, d)
                .fetch_one(self.conn())
                .await?;
            self.record(Change::Settings { user: Id::from_raw(user) });
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::device::DeviceKind;
    use chorus_domain::quality::{Quality, StreamQuality};
    use chorus_domain::settings::SettingsPatch;

    use crate::testutil::store;

    /// Audit answer 6 (owner, session 009): one setting per person, a device may override it.
    #[tokio::test]
    async fn a_device_override_wins_over_the_person_and_clears_back() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let me = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        let k = DeviceKind::SubsonicApp;
        let phone = tx.create_device(me, "phone", k, k.default_scopes(), true).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.stream_quality(me, Some(phone)).await.unwrap(), StreamQuality::default());

        let mine = StreamQuality { wifi: Quality::High, mobile: Quality::Low };
        let opus = StreamQuality { wifi: Quality::Normal, mobile: Quality::Normal };
        let mut tx = store.write().await.unwrap();
        tx.set_user_settings(me, SettingsPatch { stream_quality: Some(mine), ..Default::default() }).await.unwrap();
        assert!(tx.set_device_stream_quality(phone, Some(opus)).await.unwrap());
        assert!(!tx.set_device_stream_quality(phone, Some(opus)).await.unwrap(), "the same value changes nothing");
        tx.commit().await.unwrap();
        assert_eq!(store.stream_quality(me, None).await.unwrap(), mine);
        assert_eq!(store.stream_quality(me, Some(phone)).await.unwrap(), opus);

        let mut tx = store.write().await.unwrap();
        assert!(tx.set_device_stream_quality(phone, None).await.unwrap());
        tx.commit().await.unwrap();
        assert_eq!(store.stream_quality(me, Some(phone)).await.unwrap(), mine);
    }
}
