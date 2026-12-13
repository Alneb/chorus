//! The extractor's update state (DISCOVERY.md §5, G-161): the installed environments and where
//! each stands, the admin's hold, and the named-stage history. The updater in chorus-providers
//! reaches these through its `StateStore` port (chorus-services adapts it), so the server and
//! `chorusd extract …` share one source of truth with no server running.

use chorus_domain::stream::{ExtractorEnvState, UpdateStage};
use chorus_domain::time::UnixMs;

use crate::{Result, Store, StoreError, WriteTx};

fn corrupt(table: &'static str, value: &str) -> StoreError {
    StoreError::Corrupt { table, column: "state", value: value.to_owned() }
}

/// How many history lines are kept.
pub const EXTRACTOR_STEPS_KEPT: i64 = 200;

/// One installed environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractorEnvRow {
    pub name: String,
    pub yt_dlp: Option<String>,
    pub ytmusicapi: Option<String>,
    pub yt_dlp_ejs: Option<String>,
    pub state: ExtractorEnvState,
    pub canary: Option<String>,
    pub installed_at: UnixMs,
    pub updated_at: UnixMs,
}

/// The admin's pin on the active environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractorHoldRow {
    pub env: Option<String>,
    pub by: String,
    pub reason: Option<String>,
    pub at: UnixMs,
}

/// One history line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractorStepRow {
    pub at: UnixMs,
    pub stage: UpdateStage,
    pub env: Option<String>,
    pub ok: bool,
    pub detail: String,
}

/// An environment's change: its versions when known, its new state, the canary's summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractorEnvChange<'a> {
    pub name: &'a str,
    pub versions: Option<[&'a str; 3]>,
    pub state: ExtractorEnvState,
    pub canary: Option<&'a str>,
}

impl Store {
    /// Every environment the updater installed, newest first.
    pub async fn extractor_envs(&self) -> Result<Vec<ExtractorEnvRow>> {
        let rows = sqlx::query!(
            r#"SELECT name AS "name!: String", yt_dlp, ytmusicapi, yt_dlp_ejs, state AS "state!: String", canary,
                      installed_at, updated_at
               FROM extractor_env ORDER BY installed_at DESC, name DESC"#
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(ExtractorEnvRow {
                    state: ExtractorEnvState::parse(&r.state).ok_or_else(|| corrupt("extractor_env", &r.state))?,
                    name: r.name,
                    yt_dlp: r.yt_dlp,
                    ytmusicapi: r.ytmusicapi,
                    yt_dlp_ejs: r.yt_dlp_ejs,
                    canary: r.canary,
                    installed_at: UnixMs(r.installed_at),
                    updated_at: UnixMs(r.updated_at),
                })
            })
            .collect()
    }

    pub async fn extractor_hold(&self) -> Result<Option<ExtractorHoldRow>> {
        let row = sqlx::query!(r#"SELECT env, held_by, reason, held_at FROM extractor_hold WHERE id = 1"#)
            .fetch_optional(self.reader())
            .await?;
        Ok(row.map(|r| ExtractorHoldRow { env: r.env, by: r.held_by, reason: r.reason, at: UnixMs(r.held_at) }))
    }

    /// The kept history, oldest first.
    pub async fn extractor_steps(&self) -> Result<Vec<ExtractorStepRow>> {
        let rows = sqlx::query!(
            r#"SELECT at, stage AS "stage!: String", env, ok AS "ok!: bool", detail FROM extractor_step ORDER BY id"#
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                Ok(ExtractorStepRow {
                    stage: UpdateStage::parse(&r.stage).ok_or_else(|| StoreError::Corrupt {
                        table: "extractor_step",
                        column: "stage",
                        value: r.stage.clone(),
                    })?,
                    at: UnixMs(r.at),
                    env: r.env,
                    ok: r.ok,
                    detail: r.detail,
                })
            })
            .collect()
    }
}

impl WriteTx {
    /// Append one history line and trim to the newest [`EXTRACTOR_STEPS_KEPT`].
    pub async fn log_extractor_step(&mut self, s: &ExtractorStepRow) -> Result<()> {
        let stage = s.stage.as_str();
        sqlx::query!(
            "INSERT INTO extractor_step (at, stage, env, ok, detail) VALUES (?, ?, ?, ?, ?)",
            s.at.0,
            stage,
            s.env,
            s.ok,
            s.detail
        )
        .execute(self.conn())
        .await?;
        let keep = EXTRACTOR_STEPS_KEPT;
        sqlx::query!(
            "DELETE FROM extractor_step WHERE id <= (SELECT id FROM extractor_step ORDER BY id DESC LIMIT 1 OFFSET ?)",
            keep
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Set or clear the hold.
    pub async fn set_extractor_hold(&mut self, hold: Option<&ExtractorHoldRow>) -> Result<()> {
        sqlx::query!("DELETE FROM extractor_hold").execute(self.conn()).await?;
        if let Some(h) = hold {
            sqlx::query!(
                "INSERT INTO extractor_hold (id, env, held_by, reason, held_at) VALUES (1, ?, ?, ?, ?)",
                h.env,
                h.by,
                h.reason,
                h.at.0
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }

    /// Record an environment's new state. Making one `active` moves the old active set to
    /// `previous` (and an older `previous` to `retired`), as the links on disk move; making one
    /// `previous` retires the old `previous`.
    pub async fn set_extractor_env(&mut self, c: &ExtractorEnvChange<'_>) -> Result<()> {
        let now = self.now().0;
        let name = c.name;
        if c.state == ExtractorEnvState::Active {
            sqlx::query!(
                "UPDATE extractor_env SET state = 'retired', updated_at = ? WHERE state = 'previous' AND name <> ?",
                now,
                name
            )
            .execute(self.conn())
            .await?;
            sqlx::query!(
                "UPDATE extractor_env SET state = 'previous', updated_at = ? WHERE state = 'active' AND name <> ?",
                now,
                name
            )
            .execute(self.conn())
            .await?;
        } else if c.state == ExtractorEnvState::Previous {
            sqlx::query!(
                "UPDATE extractor_env SET state = 'retired', updated_at = ? WHERE state = 'previous' AND name <> ?",
                now,
                name
            )
            .execute(self.conn())
            .await?;
        }
        let [a, b, e] = c.versions.map_or([None; 3], |v| v.map(Some));
        let state = c.state.as_str();
        sqlx::query!(
            "INSERT INTO extractor_env (name, yt_dlp, ytmusicapi, yt_dlp_ejs, state, canary, installed_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (name) DO UPDATE SET
                 yt_dlp = coalesce(excluded.yt_dlp, yt_dlp),
                 ytmusicapi = coalesce(excluded.ytmusicapi, ytmusicapi),
                 yt_dlp_ejs = coalesce(excluded.yt_dlp_ejs, yt_dlp_ejs),
                 state = excluded.state,
                 canary = coalesce(excluded.canary, canary),
                 updated_at = excluded.updated_at",
            name,
            a,
            b,
            e,
            state,
            c.canary,
            now,
            now
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::store;

    fn step(n: i64) -> ExtractorStepRow {
        ExtractorStepRow { at: UnixMs(n), stage: UpdateStage::Check, env: None, ok: true, detail: format!("{n}") }
    }

    #[tokio::test]
    async fn envs_move_like_the_links_and_the_history_is_trimmed() {
        let (store, _dir) = store().await;
        let change = |name, state| ExtractorEnvChange { name, versions: Some(["1", "2", "3"]), state, canary: None };
        let mut tx = store.write().await.unwrap();
        tx.set_extractor_env(&change("a", ExtractorEnvState::Active)).await.unwrap();
        tx.set_extractor_env(&change("b", ExtractorEnvState::Active)).await.unwrap();
        tx.set_extractor_env(&change("c", ExtractorEnvState::Active)).await.unwrap();
        tx.set_extractor_env(&ExtractorEnvChange { canary: Some("bad"), ..change("d", ExtractorEnvState::Failed) })
            .await
            .unwrap();
        for n in 0..(EXTRACTOR_STEPS_KEPT + 5) {
            tx.log_extractor_step(&step(n)).await.unwrap();
        }
        let hold = ExtractorHoldRow { env: Some("c".into()), by: "admin".into(), reason: None, at: UnixMs(1) };
        tx.set_extractor_hold(Some(&hold)).await.unwrap();
        tx.commit().await.unwrap();

        let mut states: Vec<(String, ExtractorEnvState)> =
            store.extractor_envs().await.unwrap().into_iter().map(|r| (r.name, r.state)).collect();
        states.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            states,
            vec![
                ("a".into(), ExtractorEnvState::Retired),
                ("b".into(), ExtractorEnvState::Previous),
                ("c".into(), ExtractorEnvState::Active),
                ("d".into(), ExtractorEnvState::Failed),
            ]
        );
        let steps = store.extractor_steps().await.unwrap();
        assert_eq!(i64::try_from(steps.len()).unwrap(), EXTRACTOR_STEPS_KEPT);
        assert_eq!(steps[0].detail, "5", "the oldest lines go");
        assert_eq!(store.extractor_hold().await.unwrap(), Some(hold));

        let mut tx = store.write().await.unwrap();
        tx.set_extractor_hold(None).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.extractor_hold().await.unwrap(), None);
    }
}
