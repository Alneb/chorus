//! The identity provider's signing keys. It may change them at any time (a rotation, a new
//! installation), and chorus runs for weeks: a token signed with a key chorus doesn't know has the
//! keys fetched again, once, before it is refused. Without this every login failed until a restart.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use openidconnect::core::{CoreJsonWebKey, CoreProviderMetadata};
use openidconnect::{ClaimsVerificationError, JsonWebKeySet, JsonWebKeySetUrl, SignatureVerificationError};
use tracing::{info, warn};

pub(crate) type KeySet = JsonWebKeySet<CoreJsonWebKey>;

/// The keys are fetched again at most this often: anybody can send a token with a made-up key.
const PAUSE: Duration = Duration::from_secs(30);

/// Keys as they were read, and which reading that was.
#[derive(Debug, Clone)]
pub(crate) struct Known {
    pub(crate) set: KeySet,
    reading: u64,
}

pub(crate) struct Keys {
    /// Where they are; `None` without discovery (tests).
    at: Option<(JsonWebKeySetUrl, openidconnect::reqwest::Client)>,
    known: Mutex<Known>,
    /// When they were last asked for again. Held while asking, so that logins at once share an answer.
    asked: tokio::sync::Mutex<Option<Instant>>,
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keys").field("at", &self.at.as_ref().map(|(url, _)| url)).finish_non_exhaustive()
    }
}

impl Keys {
    /// Only these, for good.
    pub(crate) fn fixed(set: KeySet) -> Self {
        Self { at: None, known: Mutex::new(Known { set, reading: 0 }), asked: tokio::sync::Mutex::new(None) }
    }

    /// Those that came with the discovery document.
    pub(crate) fn of(meta: &CoreProviderMetadata, http: openidconnect::reqwest::Client) -> Self {
        Self { at: Some((meta.jwks_uri().clone(), http)), ..Self::fixed(meta.jwks().clone()) }
    }

    pub(crate) fn known(&self) -> Known {
        self.known.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Newer keys than `used`, which didn't verify a token; `None` when there are none to be had now.
    pub(crate) async fn newer(&self, used: &Known) -> Option<Known> {
        let (url, http) = self.at.as_ref()?;
        let mut asked = self.asked.lock().await;
        let known = self.known();
        if known.reading != used.reading {
            // Another login fetched them while this one waited.
            return Some(known);
        }
        if asked.is_some_and(|at| at.elapsed() < PAUSE) {
            return None;
        }
        *asked = Some(Instant::now());
        match KeySet::fetch_async(url, http).await {
            Ok(set) => {
                info!("a token with an unknown key: the identity provider's keys were read again");
                let new = Known { set, reading: known.reading + 1 };
                *self.known.lock().unwrap_or_else(PoisonError::into_inner) = new.clone();
                Some(new)
            }
            Err(e) => {
                warn!(error = %e, "a token with an unknown key, and the identity provider's keys can't be read");
                None
            }
        }
    }
}

/// The keys are what failed, so newer ones may help: an unknown one, or another under a known name.
pub(crate) fn may_be_newer(e: &ClaimsVerificationError) -> bool {
    use SignatureVerificationError::{CryptoError, NoMatchingKey};
    matches!(e, ClaimsVerificationError::SignatureVerification(NoMatchingKey | CryptoError(_)))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    /// An IdP whose key page says `set` now; `known` is what chorus read before. Counts the requests.
    pub(crate) async fn rotated(known: KeySet, set: &KeySet) -> (Keys, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = JsonWebKeySetUrl::new(format!("http://{}/jwks", listener.local_addr().unwrap())).unwrap();
        let body = serde_json::to_string(set).unwrap();
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        tokio::spawn(async move {
            while let Ok((mut to, _)) = listener.accept().await {
                count.fetch_add(1, Ordering::SeqCst);
                let _ = to.read(&mut [0; 4096]).await;
                let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close";
                let _ =
                    to.write_all(format!("{head}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).await;
            }
        });
        let http = crate::oidc::back_channel().unwrap();
        (Keys { at: Some((url, http)), ..Keys::fixed(known) }, asked)
    }

    #[tokio::test]
    async fn logins_at_once_share_one_answer_and_a_flood_asks_once() {
        let (keys, asked) = rotated(KeySet::new(vec![]), &crate::device_flow::test_idp::jwks()).await;
        let old = keys.known();
        let (a, b) = tokio::join!(keys.newer(&old), keys.newer(&old));
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!((a.set.keys().len(), a.reading, b.reading), (1, 1, 1));
        assert!(keys.newer(&a).await.is_none(), "just asked");
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert!(Keys::fixed(KeySet::new(vec![])).newer(&old).await.is_none());
    }
}
