//! What chorus learns from the identity provider (its discovery document, its signing keys),
//! fetched at first use rather than at startup: chorus starts and serves everything else while
//! the IdP is down (the owner, 2026-12-13: "chorus should open even if authelia is down"). A
//! failed fetch is tried again by the next use; [`AtIdp::keep_trying`] fetches in the background
//! so the first login after the IdP comes back doesn't wait for it.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::OnceCell;
use tracing::{info, warn};

use crate::oidc::OidcError;

type Fetch<T> = Box<dyn Fn() -> Pin<Box<dyn Future<Output = Result<T, OidcError>> + Send>> + Send + Sync>;

/// A `T` built from the IdP, once it answers.
pub struct AtIdp<T> {
    /// What this is, for the log ("the OIDC login", "the device flow's keys").
    what: &'static str,
    cell: OnceCell<T>,
    fetch: Fetch<T>,
}

impl<T> std::fmt::Debug for AtIdp<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AtIdp")
            .field("what", &self.what)
            .field("ready", &self.cell.initialized())
            .finish_non_exhaustive()
    }
}

/// The background retry's pace: soon at first, then every few minutes.
const FIRST_RETRY: Duration = Duration::from_secs(5);
const LONGEST_RETRY: Duration = Duration::from_secs(300);

impl<T: Send + Sync + 'static> AtIdp<T> {
    /// `fetch` asks the IdP; it runs at first use, and again after each failure.
    pub fn new<F, Fut>(what: &'static str, fetch: F) -> Self
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<T, OidcError>> + Send + 'static,
    {
        Self { what, cell: OnceCell::new(), fetch: Box::new(move || Box::pin(fetch())) }
    }

    /// Already known (tests, and an IdP given without discovery).
    pub fn ready(what: &'static str, value: T) -> Self {
        Self {
            what,
            cell: OnceCell::new_with(Some(value)),
            fetch: Box::new(|| Box::pin(async { unreachable_fetch() })),
        }
    }

    /// The provider has been found (the Server page shows it as a source).
    pub fn found(&self) -> bool {
        self.cell.initialized()
    }

    /// The value, if it is known already.
    pub fn known(&self) -> Option<&T> {
        self.cell.get()
    }

    /// The value, asking the IdP now if it isn't known yet. Concurrent callers share one fetch.
    pub async fn get(&self) -> Result<&T, OidcError> {
        self.cell.get_or_try_init(|| (self.fetch)()).await
    }

    /// Fetch in the background until it works, logging the first failure and the success.
    pub fn keep_trying(self: &Arc<Self>) {
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let mut wait = FIRST_RETRY;
            let mut warned = false;
            loop {
                match this.get().await {
                    Ok(_) => {
                        info!(what = this.what, "the identity provider answered");
                        return;
                    }
                    Err(e) => {
                        if !warned {
                            warn!(what = this.what, error = %e, retry_s = wait.as_secs(),
                                "the identity provider can't be reached; chorus runs without its logins and keeps trying");
                            warned = true;
                        }
                        tokio::time::sleep(wait).await;
                        wait = (wait * 2).min(LONGEST_RETRY);
                    }
                }
            }
        });
    }
}

impl From<crate::oidc::Oidc> for Arc<AtIdp<crate::oidc::Oidc>> {
    fn from(o: crate::oidc::Oidc) -> Self {
        Arc::new(AtIdp::ready("the OIDC login", o))
    }
}

fn unreachable_fetch<T>() -> Result<T, OidcError> {
    Err(OidcError::Config("a ready value is never fetched".into()))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[tokio::test]
    async fn a_failed_fetch_is_tried_again_and_a_good_one_is_kept() {
        let calls = Arc::new(AtomicUsize::new(0));
        let c = Arc::clone(&calls);
        let at = AtIdp::new("test", move || {
            let n = c.fetch_add(1, Ordering::SeqCst);
            async move {
                if n == 0 {
                    Err(OidcError::Discovery { issuer: "https://idp".into(), reason: "down".into() })
                } else {
                    Ok(n)
                }
            }
        });
        assert!(at.get().await.is_err());
        assert_eq!(*at.get().await.unwrap(), 1);
        assert_eq!(*at.get().await.unwrap(), 1, "kept, not fetched again");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(*AtIdp::ready("test", 7).get().await.unwrap(), 7);
    }
}
