//! A user's own settings (design/SETTINGS.md): one `user_setting` row per key set, read back
//! into the typed `UserSettings` (a missing row is the default).

use chorus_domain::change::Change;
use chorus_domain::id::UserId;
use chorus_domain::settings::{SettingKey, SettingsPatch, UserSettings};
use serde_json::Value;

use crate::{Result, Store, StoreError, WriteTx};

fn fill(settings: &mut UserSettings, key: &str, value: &str) -> Result<()> {
    let bad = || StoreError::Corrupt { table: "user_setting", column: "value", value: format!("{key}={value}") };
    let parsed: Value = serde_json::from_str(value).map_err(|_| bad())?;
    match SettingKey::parse(key).ok_or_else(bad)? {
        SettingKey::ShowHidden => settings.show_hidden = parsed.as_bool().ok_or_else(bad)?,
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
        if let Some(v) = patch.show_hidden.filter(|v| *v != current.show_hidden) {
            current.show_hidden = v;
            writes.push((SettingKey::ShowHidden, Value::Bool(v)));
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
