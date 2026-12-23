//! The covers of what is kept here: fetched beside the downloads, asked for again until they are here, and left
//! out when the oldest covers are thrown out.

use std::collections::BTreeSet;
use std::time::Duration;

use chorus_domain::id::{ReleaseUid, TrackUid};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

use crate::cover::{self, Covers, Of};
use crate::library::Library;
use crate::line::{Line, Reach};

/// How long after a cover couldn't be had it is asked for again; twice as long each time, up to [`LONGEST`].
const AGAIN: Duration = Duration::from_secs(60);
const LONGEST: Duration = Duration::from_secs(600);

#[derive(Debug, Default)]
pub(super) struct KeptCovers {
    of: BTreeSet<ReleaseUid>,
    task: Option<JoinHandle<()>>,
    /// The oldest covers were thrown out in this run.
    pruned: bool,
}

impl KeptCovers {
    /// Fetch the covers of `editions` that aren't here, one at a time. The same ones asked for again don't begin anew.
    pub(super) fn keep(&mut self, covers: &Covers, line: &Line, editions: BTreeSet<ReleaseUid>) {
        self.prune(covers, &editions);
        if self.of == editions && self.task.as_ref().is_some_and(|t| !t.is_finished()) {
            return;
        }
        self.stop();
        self.of.clone_from(&editions);
        let (covers, reach) = (covers.clone(), line.reach());
        self.task = Some(tokio::spawn(bring(editions, reach, move |edition| {
            let covers = covers.clone();
            async move {
                let got = covers.file(Of::Edition(edition)).await;
                if let Err(e) = &got {
                    debug!(%edition, error = %e, "offline: no cover now");
                }
                got.is_ok()
            }
        })));
    }

    pub(super) fn stop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.of.clear();
    }

    /// Once in a run: throw out the oldest covers over the budget, but none of `kept`.
    pub(super) fn prune(&mut self, covers: &Covers, kept: &BTreeSet<ReleaseUid>) {
        if std::mem::replace(&mut self.pruned, true) {
            return;
        }
        let (dir, kept) = (covers.dir().to_owned(), kept.clone());
        tokio::task::spawn_blocking(move || match cover::prune(&dir, cover::DEFAULT_BUDGET, &kept) {
            Ok(0) => {}
            Ok(n) => info!(n, "cover cache: deleted the oldest covers"),
            Err(e) => warn!(error = %e, "cover cache: couldn't prune"),
        });
    }
}

/// The editions these tracks are on. A song on a single and on its album has one file, but each has its cover.
pub(super) fn editions(tracks: impl IntoIterator<Item = TrackUid>, lib: &Library) -> BTreeSet<ReleaseUid> {
    let albums: BTreeSet<_> = tracks.into_iter().filter_map(|t| lib.track(t)?.album).collect();
    albums.into_iter().filter_map(|a| lib.album(a)?.edition).collect()
}

/// `fetch` each of `left` while the server is there, until every one was answered.
async fn bring<F: Future<Output = bool>>(
    mut left: BTreeSet<ReleaseUid>,
    mut reach: watch::Receiver<Reach>,
    fetch: impl Fn(ReleaseUid) -> F,
) {
    let mut again = AGAIN;
    loop {
        for edition in left.clone() {
            if reach.wait_for(|r| !matches!(r, Reach::Away(_))).await.is_err() {
                return;
            }
            if fetch(edition).await {
                left.remove(&edition);
            }
        }
        if left.is_empty() {
            return;
        }
        tokio::time::sleep(again).await;
        again = (again * 2).min(LONGEST);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::api::Api;

    #[tokio::test(start_paused = true)]
    async fn a_cover_that_failed_is_asked_for_again_and_the_others_are_not() {
        let api = Api::new("http://127.0.0.1:1", "chk_x".into()).unwrap();
        let [good, late] = [1, 2].map(ReleaseUid::from_u128);
        let asked = Mutex::new(Vec::new());
        bring([good, late].into(), api.line().reach(), |e| {
            let mut asked = asked.lock().unwrap();
            asked.push(e);
            let ok = e == good || asked.iter().filter(|a| **a == late).count() == 3;
            async move { ok }
        })
        .await;
        assert_eq!(*asked.lock().unwrap(), [good, late, late, late]);
    }
}
