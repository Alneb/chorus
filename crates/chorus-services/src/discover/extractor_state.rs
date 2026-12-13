//! The extractor updater's state in chorus.db (`extractor_env`, `extractor_hold`,
//! `extractor_step`; owner, 2026-12-11): chorus-store adapted to chorus-providers'
//! [`StateStore`] port. The server and `chorusd extract …` both use it, so either sees the
//! other's hold, failures and history without a running server.

use chorus_domain::stream::ExtractorEnvState;
use chorus_providers::extract::update::UpdateError;
use chorus_providers::extract::update::layout::EnvName;
use chorus_providers::extract::update::state::{EnvChange, Hold, State, StateStore, Step};
use chorus_providers::stream::BoxFuture;
use chorus_store::{ExtractorEnvChange, ExtractorHoldRow, ExtractorStepRow, Store, StoreError};

/// [`StateStore`] over the database.
#[derive(Debug, Clone)]
pub struct DbState {
    store: Store,
}

impl DbState {
    pub const fn new(store: Store) -> Self {
        Self { store }
    }
}

fn err(e: &StoreError) -> UpdateError {
    UpdateError::Io(format!("the database: {e}"))
}

/// A name read back from the database; a row that doesn't parse is skipped (logged), never
/// turned into a path.
fn name(s: &str) -> Option<EnvName> {
    let n = EnvName::parse(s);
    if n.is_none() {
        tracing::warn!(stage = "update", "an extractor_env name that isn't one: {s:?}");
    }
    n
}

impl DbState {
    async fn read(&self) -> Result<State, StoreError> {
        let failed = self
            .store
            .extractor_envs()
            .await?
            .into_iter()
            .filter(|r| r.state == ExtractorEnvState::Failed)
            .filter_map(|r| name(&r.name))
            .collect();
        let hold = self.store.extractor_hold().await?.map(|h| Hold {
            at: h.at,
            by: h.by,
            reason: h.reason,
            env: h.env.as_deref().and_then(name),
        });
        let history = self
            .store
            .extractor_steps()
            .await?
            .into_iter()
            .map(|s| Step {
                at: s.at,
                stage: s.stage,
                env: s.env.as_deref().and_then(name),
                ok: s.ok,
                detail: s.detail,
            })
            .collect();
        Ok(State { hold, failed, history })
    }
}

impl StateStore for DbState {
    fn load(&self) -> BoxFuture<'_, Result<State, UpdateError>> {
        Box::pin(async move { self.read().await.map_err(|e| err(&e)) })
    }

    fn log(&self, step: Step) -> BoxFuture<'_, Result<(), UpdateError>> {
        Box::pin(async move {
            let row = ExtractorStepRow {
                at: step.at,
                stage: step.stage,
                env: step.env.map(String::from),
                ok: step.ok,
                detail: step.detail,
            };
            let mut tx = self.store.write().await.map_err(|e| err(&e))?;
            tx.log_extractor_step(&row).await.map_err(|e| err(&e))?;
            tx.commit().await.map(drop).map_err(|e| err(&e))
        })
    }

    fn set_hold(&self, hold: Option<Hold>) -> BoxFuture<'_, Result<(), UpdateError>> {
        Box::pin(async move {
            let row =
                hold.map(|h| ExtractorHoldRow { env: h.env.map(String::from), by: h.by, reason: h.reason, at: h.at });
            let mut tx = self.store.write().await.map_err(|e| err(&e))?;
            tx.set_extractor_hold(row.as_ref()).await.map_err(|e| err(&e))?;
            tx.commit().await.map(drop).map_err(|e| err(&e))
        })
    }

    fn set_env(&self, c: EnvChange) -> BoxFuture<'_, Result<(), UpdateError>> {
        Box::pin(async move {
            let versions = c.spec.as_ref().map(|s| [s.yt_dlp.as_str(), s.ytmusicapi.as_str(), s.yt_dlp_ejs.as_str()]);
            let change =
                ExtractorEnvChange { name: c.name.as_str(), versions, state: c.state, canary: c.canary.as_deref() };
            let mut tx = self.store.write().await.map_err(|e| err(&e))?;
            tx.set_extractor_env(&change).await.map_err(|e| err(&e))?;
            tx.commit().await.map(drop).map_err(|e| err(&e))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chorus_domain::stream::UpdateStage;
    use chorus_domain::time::UnixMs;

    #[tokio::test]
    async fn the_state_round_trips_through_the_database() {
        let (store, _dir) = chorus_store::testutil::store().await;
        let db = DbState::new(store);
        let a = EnvName::parse("2026.12.6-1.12.4-0.9.0").unwrap();
        db.set_env(EnvChange::new(a.clone(), ExtractorEnvState::Failed)).await.unwrap();
        db.set_hold(Some(Hold { at: UnixMs(5), by: "admin".into(), reason: Some("why".into()), env: Some(a.clone()) }))
            .await
            .unwrap();
        db.log(Step { at: UnixMs(6), stage: UpdateStage::Hold, env: Some(a.clone()), ok: true, detail: "held".into() })
            .await
            .unwrap();
        let st = db.load().await.unwrap();
        assert_eq!(st.failed, vec![a.clone()]);
        assert_eq!(st.hold.unwrap().env, Some(a));
        assert_eq!(st.history.len(), 1);
        db.set_hold(None).await.unwrap();
        assert!(db.load().await.unwrap().hold.is_none());
    }
}
