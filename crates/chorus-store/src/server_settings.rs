//! The server's runtime settings (design/SETTINGS.md): one `server_setting` row per key, seeded
//! from the command line on first start, then edited by admins. Each change is one journal
//! event (`setting`) with its undo, so an admin can take it back.

use chorus_domain::id::EventUid;
use chorus_domain::settings::{
    BadSetting, ServerSettingKey, ServerSettings, ServerSettingsPatch, SettingLock, SettingValue,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{Actor, Decision, Evidence, Step, corrupt};
use crate::{Result, Store, StoreError, WriteTx};

fn row_key(key: ServerSettingKey) -> Map<String, Value> {
    [("key".to_owned(), Value::from(key.as_str()))].into_iter().collect()
}

fn fill(out: &mut ServerSettings, key: &str, value: &str) -> Result<()> {
    let bad = || corrupt("server_setting", &format!("{key}={value}"));
    let key = ServerSettingKey::parse(key).ok_or_else(bad)?;
    let v: SettingValue = serde_json::from_str(value).map_err(|_| bad())?;
    match out.set(key, v) {
        // Written under other rules than today's: the default names the files, and the settings,
        // the downloads and their page go on.
        Err(BadSetting::Pattern(why)) => {
            tracing::warn!(value, "the stored download pattern can't be used; the default is: {why}");
            Ok(())
        }
        Err(BadSetting::RuleSets(why)) => {
            tracing::warn!("the rules kept under a name can't be used, and are left out: {why}");
            Ok(())
        }
        other => other.map_err(|_| bad()),
    }
}

impl Store {
    /// The server settings; a key never written reads as its default.
    pub async fn server_settings(&self) -> Result<ServerSettings> {
        let rows =
            sqlx::query!(r#"SELECT key AS "key!: String", value FROM server_setting"#).fetch_all(self.reader()).await?;
        let mut out = ServerSettings::default();
        for r in rows {
            fill(&mut out, &r.key, &r.value)?;
        }
        Ok(out)
    }

    /// [`Self::server_settings`], with the folder and the names of the downloads of the library reads are kept to here.
    /// The server's own are the first library's; one that sets no names has the server's.
    pub async fn library_settings(&self) -> Result<ServerSettings> {
        let mut out = self.server_settings().await?;
        let Some(library) = crate::current_library() else { return Ok(out) };
        let own: Option<(Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT download_dir, download_pattern FROM library WHERE id = ? AND id <> (SELECT min(id) FROM library)",
        )
        .bind(library.raw())
        .fetch_optional(self.reader())
        .await?;
        if let Some((dir, pattern)) = own {
            out.download_dir = dir;
            if let Some(pattern) = pattern {
                fill(&mut out, ServerSettingKey::DownloadPattern.as_str(), &json!(pattern).to_string())?;
            }
        }
        Ok(out)
    }

    /// The settings held by the flags of the last `chorusd serve` start.
    pub async fn server_setting_locks(&self) -> Result<Vec<SettingLock>> {
        let rows = sqlx::query_scalar!(r#"SELECT lock AS "lock!: String" FROM server_setting_lock ORDER BY lock"#)
            .fetch_all(self.reader())
            .await?;
        rows.iter().map(|l| SettingLock::parse(l).ok_or_else(|| corrupt("server_setting_lock", l))).collect()
    }
}

impl WriteTx {
    /// Replace the locks with `locks` (each `chorusd serve` start, from its flags). The settings
    /// they hold must already have their value: a lock never changes a setting.
    pub async fn set_server_setting_locks(&mut self, locks: &[SettingLock]) -> Result<()> {
        let current = self.read_server_settings().await?;
        if let Some(l) = locks.iter().find(|l| !l.holds(&current)) {
            return Err(StoreError::Refused(format!("{} would lock {} at a value it doesn't have", l.flag(), l.key())));
        }
        sqlx::query!("DELETE FROM server_setting_lock").execute(self.conn()).await?;
        let now = self.now().0;
        for l in locks {
            let l = l.as_str();
            sqlx::query!("INSERT INTO server_setting_lock (lock, since) VALUES (?, ?)", l, now)
                .execute(self.conn())
                .await?;
        }
        Ok(())
    }

    /// The settings as this transaction sees them.
    async fn read_server_settings(&mut self) -> Result<ServerSettings> {
        let rows =
            sqlx::query!(r#"SELECT key AS "key!: String", value FROM server_setting"#).fetch_all(self.conn()).await?;
        let mut out = ServerSettings::default();
        for r in rows {
            fill(&mut out, &r.key, &r.value)?;
        }
        Ok(out)
    }

    /// `Conflict` when `next` moves a setting a start flag locks (the one check every write
    /// path of the settings passes: patch, set by key, undo).
    async fn refuse_if_locked(&mut self, next: &ServerSettings) -> Result<()> {
        let locks = sqlx::query_scalar!(r#"SELECT lock AS "lock!: String" FROM server_setting_lock"#)
            .fetch_all(self.conn())
            .await?;
        for l in locks {
            let lock = SettingLock::parse(&l).ok_or_else(|| corrupt("server_setting_lock", &l))?;
            if !lock.holds(next) {
                return Err(StoreError::Conflict(lock.refusal()));
            }
        }
        Ok(())
    }

    /// After an undo replayed setting rows: refuse it if it moved a locked setting.
    pub(crate) async fn refuse_if_locked_settings_moved(&mut self) -> Result<()> {
        let now = self.read_server_settings().await?;
        self.refuse_if_locked(&now).await
    }

    /// First start: write `seed` (the command line's values) for every key not stored yet.
    /// Returns the settings in force.
    pub async fn seed_server_settings(&mut self, seed: &ServerSettings) -> Result<ServerSettings> {
        let now = self.now().0;
        for (key, value) in seed.entries() {
            let (key, value) = (key.as_str(), json!(value).to_string());
            sqlx::query!(
                "INSERT INTO server_setting (key, value, updated_at) VALUES (?, ?, ?) ON CONFLICT (key) DO NOTHING",
                key,
                value,
                now
            )
            .execute(self.conn())
            .await?;
        }
        self.read_server_settings().await
    }

    /// Change some settings as `actor`: one journal event for the change (none when nothing
    /// differs). Returns the settings now in force and the event.
    pub async fn set_server_settings(
        &mut self,
        patch: ServerSettingsPatch,
        actor: &Actor,
    ) -> Result<(ServerSettings, Option<i64>)> {
        self.change_server_settings(actor, |s| patch.apply(s)).await
    }

    /// Change one setting as `actor` by key (`chorusd settings set`, and `--read-only-library` at
    /// start); journaled like [`Self::set_server_settings`].
    pub async fn set_server_setting(
        &mut self,
        key: ServerSettingKey,
        value: SettingValue,
        actor: &Actor,
    ) -> Result<(ServerSettings, Option<i64>)> {
        self.change_server_settings(actor, |s| s.set(key, value)).await
    }

    /// The one write path of server settings: `edit` the current ones, check them, journal what
    /// changed (one event with its undo; none when nothing differs).
    async fn change_server_settings(
        &mut self,
        actor: &Actor,
        edit: impl FnOnce(&mut ServerSettings) -> std::result::Result<(), BadSetting>,
    ) -> Result<(ServerSettings, Option<i64>)> {
        let rows = sqlx::query!(r#"SELECT key AS "key!: String", value, updated_at, event_id FROM server_setting"#)
            .fetch_all(self.conn())
            .await?;
        let mut current = ServerSettings::default();
        for r in &rows {
            fill(&mut current, &r.key, &r.value)?;
        }
        let mut next = current.clone();
        edit(&mut next).map_err(|e| StoreError::Refused(e.to_string()))?;
        if let Some(why) = next.invalid() {
            return Err(StoreError::Refused(why.into()));
        }
        self.refuse_if_locked(&next).await?;
        let changed: Vec<(ServerSettingKey, SettingValue, SettingValue)> = current
            .entries()
            .into_iter()
            .zip(next.entries())
            .filter(|((_, a), (_, b))| a != b)
            .map(|((k, a), (_, b))| (k, a, b))
            .collect();
        if changed.is_empty() {
            return Ok((current, None));
        }
        let payload = Value::Object(
            changed.iter().map(|(k, a, b)| (k.as_str().to_owned(), json!({"before": a, "after": b}))).collect(),
        );
        let why = Decision {
            actor: actor.clone(),
            evidence: vec![Evidence::User],
            confidence: None,
            scorer: None,
            features: None,
        };
        let event = self.write_event(&crate::library::public_id(), "setting", actor, &payload, &why, None).await?;
        let mut steps = Vec::new();
        let now = self.now().0;
        for (key, _, value) in changed {
            let k = key.as_str();
            match rows.iter().find(|r| r.key == k) {
                Some(r) => steps.push(Step::Updated {
                    table: "server_setting".into(),
                    key: row_key(key),
                    before: [
                        ("value".to_owned(), Value::from(r.value.clone())),
                        ("updated_at".to_owned(), Value::from(r.updated_at)),
                        ("event_id".to_owned(), r.event_id.map_or(Value::Null, Value::from)),
                    ]
                    .into_iter()
                    .collect(),
                }),
                None => steps.push(Step::Inserted { table: "server_setting".into(), keys: vec![row_key(key)] }),
            }
            let value = json!(value).to_string();
            sqlx::query!(
                "INSERT INTO server_setting (key, value, updated_at, event_id) VALUES (?, ?, ?, ?)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at,
                                                 event_id = excluded.event_id",
                k,
                value,
                now,
                event
            )
            .execute(self.conn())
            .await?;
        }
        self.save_steps(event, &steps).await?;
        Ok((next, Some(event)))
    }
}

/// One server-setting change, for the admin's history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingEvent {
    pub id: i64,
    pub uuid: EventUid,
    pub at: i64,
    pub actor: String,
    /// (key, before, after) for each setting it changed; an undo's are the values it restored.
    pub changes: Vec<(ServerSettingKey, SettingValue, SettingValue)>,
    /// The change this one undid.
    pub undoes: Option<String>,
    pub undone: bool,
}

impl Store {
    /// The newest server-setting changes first (their undos included).
    pub async fn setting_events(&self, limit: u32) -> Result<Vec<SettingEvent>> {
        let limit = i64::from(limit);
        let rows = sqlx::query!(
            r#"SELECT id AS "id!: i64", uuid AS "uuid!: String", at AS "at!: i64", actor AS "actor!: String",
                      payload AS "payload!: String", undone_by,
               (SELECT u.uuid FROM event u WHERE u.undone_by = event.id) AS undoes
               FROM event WHERE kind = 'setting' OR (kind = 'split' AND id IN
                   (SELECT undone_by FROM event WHERE kind = 'setting'))
               ORDER BY id DESC LIMIT ?"#,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let bad = || corrupt("event", &r.id);
                let payload: Value = serde_json::from_str(&r.payload).map_err(|_| bad())?;
                // A split's payload is {undoes}; the change it undid is read back reversed.
                let changes = match &r.undoes {
                    None => changes_of(&payload).ok_or_else(bad)?,
                    Some(_) => Vec::new(),
                };
                Ok(SettingEvent {
                    id: r.id,
                    uuid: crate::browse::uid_of("event", r.uuid)?,
                    at: r.at,
                    actor: r.actor,
                    changes,
                    undoes: r.undoes,
                    undone: r.undone_by.is_some(),
                })
            })
            .collect()
    }
}

/// A `setting` event's payload, `{key: {before, after}}`, typed.
fn changes_of(payload: &Value) -> Option<Vec<(ServerSettingKey, SettingValue, SettingValue)>> {
    let value = |v: &Value| SettingValue::deserialize(v).ok();
    payload
        .as_object()?
        .iter()
        .map(|(k, v)| Some((ServerSettingKey::parse(k)?, value(&v["before"])?, value(&v["after"])?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review 2026-12-15 (downloads N4): one stored pattern a newer parser refuses took the whole
    /// settings page and the downloads down.
    #[test]
    fn a_stored_pattern_refused_today_reads_as_the_default() {
        let mut out = ServerSettings::default();
        fill(&mut out, "download_pattern", r#""{nope}/{title}""#).unwrap();
        assert_eq!(out, ServerSettings::default());
        assert!(fill(&mut out, "download_format", r#""flac""#).is_err(), "anything else is still corrupt");
    }
}
