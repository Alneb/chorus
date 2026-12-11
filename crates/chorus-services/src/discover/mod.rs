//! Discovery (docs/design/DISCOVERY.md): the stream providers, their health, and (from B5) the
//! merged search over the library, the catalogue and the providers.
//!
//! [`Discover`] is one per server, like `Search` and `Scrobbles`: chorusd builds it with the
//! provider adapters (`chorus-providers::stream`, each behind its breaker and rate bucket) and
//! the extractor supervisor; tests build it with fakes. Adapters reach it as `state.discover`.
//!
//! Built so far (B1):
//! * [`Discover::search`]: every provider in parallel up to a deadline (1.5 s by default, §9);
//!   a provider that is late is reported `late`, never as an error, and its answer still lands
//!   in a 10-minute answer cache so repeating the search shows it ([`cache`]);
//! * [`Discover::providers`]: each provider's state and the extractor's health (G-189).

pub mod cache;
pub mod extractor_state;
pub mod search;

use std::sync::Arc;

pub use chorus_providers::extract::update::layout::EnvName;
pub use chorus_providers::extract::update::state::StateStore;
pub use chorus_providers::extract::update::{HoldChange, UpdateAlert, UpdateStatus, Updater, set_hold};
pub use chorus_providers::extract::{Counters, Extractor, Status as ExtractorStatus};
pub use chorus_providers::stream::canned::Canned;
pub use chorus_providers::stream::{
    Kinds, ProviderHealth, ProviderState, RemoteHit, SearchQuery, StreamError, StreamProvider,
};
pub use extractor_state::DbState;
pub use search::{ProviderOutcome, SearchAnswer, SearchStatus};

/// One per server: the providers and the extractor behind them.
#[derive(Debug, Clone)]
pub struct Discover {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    /// In the owner's preference order (DISCOVERY.md Q3), which is also the answer's order.
    providers: Vec<Arc<dyn StreamProvider>>,
    extractor: Option<Extractor>,
    /// The extractor's updater (G-161), when automatic updates are on.
    updater: Option<Arc<Updater>>,
    cache: cache::AnswerCache,
    /// Resolve each search's top song in the background (research/19-stream-speed.md), so a
    /// play of it starts from the provider's URL cache instead of a 2–3 s resolve.
    pre_resolve: std::sync::atomic::AtomicBool,
}

/// What `/api/discover/providers` reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvidersReport {
    pub providers: Vec<ProviderHealth>,
    pub extractor: Option<ExtractorStatus>,
}

impl Discover {
    /// A server with no stream providers (tests, tools, a server started without discovery):
    /// searches answer nothing, with no provider listed.
    pub fn none() -> Self {
        Self::new(Vec::new(), None)
    }

    pub fn new(providers: Vec<Arc<dyn StreamProvider>>, extractor: Option<Extractor>) -> Self {
        Self::with_updater(providers, extractor, None)
    }

    /// [`Discover::new`] with the extractor's updater (its background task is the caller's).
    pub fn with_updater(
        mut providers: Vec<Arc<dyn StreamProvider>>,
        extractor: Option<Extractor>,
        updater: Option<Arc<Updater>>,
    ) -> Self {
        providers.sort_by_key(|p| p.id());
        Self {
            inner: Arc::new(Inner {
                providers,
                extractor,
                updater,
                cache: cache::AnswerCache::default(),
                pre_resolve: std::sync::atomic::AtomicBool::new(false),
            }),
        }
    }

    /// Turn the top hit's background resolve on or off (off by default; the server turns it on).
    pub fn set_pre_resolve(&self, on: bool) {
        self.inner.pre_resolve.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    pub(crate) fn pre_resolve(&self) -> bool {
        self.inner.pre_resolve.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn updater(&self) -> Option<&Arc<Updater>> {
        self.inner.updater.as_ref()
    }

    pub fn providers_list(&self) -> &[Arc<dyn StreamProvider>] {
        &self.inner.providers
    }

    pub fn extractor(&self) -> Option<&Extractor> {
        self.inner.extractor.as_ref()
    }

    /// Each provider's health (breaker state included) and the extractor's.
    pub async fn providers(&self) -> ProvidersReport {
        let mut providers = Vec::with_capacity(self.inner.providers.len());
        for p in &self.inner.providers {
            providers.push(p.health().await);
        }
        ProvidersReport { providers, extractor: self.inner.extractor.as_ref().map(Extractor::status) }
    }
}
