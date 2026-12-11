//! What the updater remembers beyond the links on disk: the hold, which sets failed, each set's
//! state and the named-stage history (DISCOVERY.md §5 steps 6–9).
//!
//! It lives in the database (owner, 2026-12-11: "in the DB, no separate update.json"), behind
//! the [`StateStore`] port so this crate never names the store: chorus-services adapts
//! chorus-store to it, and [`MemoryState`] serves the tests.

use std::fmt::Debug;
use std::sync::{Arc, Mutex};

use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

pub use chorus_domain::stream::ExtractorEnvState as EnvState;
/// The named stages every update logs (§5 step 9); one spelling with the wire.
pub use chorus_domain::stream::UpdateStage as Stage;

use super::UpdateError;
use super::layout::{EnvName, EnvSpec};
use crate::stream::BoxFuture;

/// One line of the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub at: UnixMs,
    pub stage: Stage,
    pub env: Option<EnvName>,
    pub ok: bool,
    pub detail: String,
}

/// An admin's pin on the active environment: no automatic update while it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    pub at: UnixMs,
    pub by: String,
    pub reason: Option<String>,
    /// The environment active when it was held (kept by the pruning).
    pub env: Option<EnvName>,
}

/// One environment's new state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvChange {
    pub name: EnvName,
    /// The versions, when the caller knows them (an install does; a rollback needn't).
    pub spec: Option<EnvSpec>,
    pub state: EnvState,
    /// The canary's one-line summary.
    pub canary: Option<String>,
}

impl EnvChange {
    pub const fn new(name: EnvName, state: EnvState) -> Self {
        Self { name, spec: None, state, canary: None }
    }
}

/// What the updater reads back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub hold: Option<Hold>,
    /// Version sets that failed their canary or were rolled back: not retried until a newer one
    /// exists (§5 step 6).
    pub failed: Vec<EnvName>,
    /// Oldest first, the newest [`HISTORY_KEPT`].
    pub history: Vec<Step>,
}

pub const HISTORY_KEPT: usize = 200;

/// Where the state is kept. Every method is one write the server and `chorusd extract …` can
/// both make; nothing is cached between calls, so each sees the other's changes.
pub trait StateStore: Send + Sync + Debug {
    fn load(&self) -> BoxFuture<'_, Result<State, UpdateError>>;
    fn log(&self, step: Step) -> BoxFuture<'_, Result<(), UpdateError>>;
    fn set_hold(&self, hold: Option<Hold>) -> BoxFuture<'_, Result<(), UpdateError>>;
    /// Record an environment's state; making one `Active` moves the old active one to
    /// `Previous`, as the links do.
    fn set_env(&self, change: EnvChange) -> BoxFuture<'_, Result<(), UpdateError>>;
}

/// The state in memory: tests, and a server whose database isn't writable.
#[derive(Debug, Clone, Default)]
pub struct MemoryState {
    inner: Arc<Mutex<(State, Vec<EnvChange>)>>,
}

impl MemoryState {
    /// Every environment change recorded, oldest first.
    pub fn changes(&self) -> Vec<EnvChange> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1.clone()
    }

    fn with<T>(&self, f: impl FnOnce(&mut (State, Vec<EnvChange>)) -> T) -> T {
        f(&mut self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

impl StateStore for MemoryState {
    fn load(&self) -> BoxFuture<'_, Result<State, UpdateError>> {
        let st = self.with(|s| s.0.clone());
        Box::pin(async move { Ok(st) })
    }

    fn log(&self, step: Step) -> BoxFuture<'_, Result<(), UpdateError>> {
        self.with(|s| {
            s.0.history.push(step);
            let extra = s.0.history.len().saturating_sub(HISTORY_KEPT);
            s.0.history.drain(..extra);
        });
        Box::pin(async { Ok(()) })
    }

    fn set_hold(&self, hold: Option<Hold>) -> BoxFuture<'_, Result<(), UpdateError>> {
        self.with(|s| s.0.hold = hold);
        Box::pin(async { Ok(()) })
    }

    fn set_env(&self, change: EnvChange) -> BoxFuture<'_, Result<(), UpdateError>> {
        self.with(|s| {
            if change.state == EnvState::Failed && !s.0.failed.contains(&change.name) {
                s.0.failed.push(change.name.clone());
            }
            s.1.push(change);
        });
        Box::pin(async { Ok(()) })
    }
}
