//! A background sweep: a pass at start, then one per period or wake, until stopped. The pass is
//! cut off at its next await when the server stops; passes write whole transactions, so nothing
//! half-done is kept.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

/// A running sweep.
#[derive(Debug)]
pub struct Sweeping {
    name: &'static str,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Sweeping {
    /// Run `pass` now, every `every`, and whenever `wake` is notified. A pass that answers `true`
    /// has more to do and runs again at once.
    pub fn start<P, F>(name: &'static str, every: Duration, wake: Arc<Notify>, pass: P) -> Self
    where
        P: Fn() -> F + Send + 'static,
        F: Future<Output = bool> + Send,
    {
        let (stop, mut stopped) = watch::channel(false);
        let task = tokio::spawn(async move {
            info!(name, every_s = every.as_secs(), "sweep started");
            while !*stopped.borrow() {
                let more = tokio::select! {
                    more = pass() => more,
                    _ = stopped.changed() => break,
                };
                if more {
                    continue;
                }
                tokio::select! {
                    () = tokio::time::sleep(every) => {}
                    () = wake.notified() => debug!(name, "sweep woken"),
                    _ = stopped.changed() => break,
                }
            }
            info!(name, "sweep stopped");
        });
        Self { name, stop, task }
    }

    pub async fn stop(self) {
        let _ = self.stop.send(true);
        if tokio::time::timeout(Duration::from_secs(10), self.task).await.is_err() {
            warn!(name = self.name, "the sweep did not stop within 10 s; leaving it");
        }
    }
}
