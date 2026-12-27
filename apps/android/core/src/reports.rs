//! What went wrong on this phone, for whoever runs the server: a crash, a song that didn't play or didn't come, or
//! what the person writes. Kept in a file until the server has it, since after a crash there is no time to send.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chorus_client_core::api::Failure;
use chorus_client_core::player::Snapshot;
use chorus_wire::reports::{NewReport, ReportKind};
use tokio::sync::watch;

use crate::app::Chorus;
use crate::live::Live;
use crate::views::Trouble;

/// So many lines of what happened before go along.
const STEPS: usize = 120;
const STEP_CHARS: usize = 400;
/// So many wait for the server, the newest.
const OWED: usize = 30;
/// The same trouble is told again after this.
const AGAIN: Duration = Duration::from_secs(600);
/// The app tells no more than this by itself until it is started again.
const BY_ITSELF: usize = 30;

static LAST: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// Remember a line of what happens here.
pub(crate) fn step(what: &str) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) % 86_400;
    let line: String = what.trim().chars().take(STEP_CHARS).collect();
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if last.len() == STEPS {
        last.pop_front();
    }
    last.push_back(format!("{:02}:{:02}:{:02} {line}", secs / 3600, secs / 60 % 60, secs % 60));
}

fn steps() -> String {
    // A crash may have come while a line was put down: then it goes without them.
    let Ok(last) = LAST.try_lock() else { return String::new() };
    last.iter().map(String::as_str).collect::<Vec<_>>().join("\n")
}

/// What is still to be told, and what was.
#[derive(Clone)]
pub(crate) struct Reports(Arc<Inner>);

struct Inner {
    file: PathBuf,
    /// Which app and phone; empty until Kotlin said it.
    app: Mutex<String>,
    /// Held while the file is changed.
    writing: Mutex<()>,
    told: Mutex<HashMap<String, Instant>>,
    sending: tokio::sync::Mutex<()>,
}

impl Reports {
    pub fn new(files: &std::path::Path) -> Self {
        Self(Arc::new(Inner {
            file: files.join("reports.json"),
            app: Mutex::default(),
            writing: Mutex::default(),
            told: Mutex::default(),
            sending: tokio::sync::Mutex::default(),
        }))
    }

    /// A crash of the core is told too, by the first that asks.
    pub fn watch_for_crashes(&self) {
        static ONCE: Once = Once::new();
        let here = self.clone();
        ONCE.call_once(|| {
            let before = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                let said = info.payload();
                let why =
                    said.downcast_ref::<&str>().copied().or_else(|| said.downcast_ref::<String>().map(String::as_str));
                let why = why.unwrap_or("no reason given");
                let at = info.location().map(ToString::to_string).unwrap_or_default();
                here.keep(ReportKind::Auto, &format!("The core crashed at {at}: {why}"), "");
                before(info);
            }));
        });
    }

    fn owed(&self) -> Vec<NewReport> {
        std::fs::read(&self.0.file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn write(&self, owed: &[NewReport]) {
        let written = serde_json::to_vec(owed).map_err(std::io::Error::from).and_then(|b| {
            // Whole or not at all: the process may end meanwhile.
            let new = self.0.file.with_extension("new");
            std::fs::write(&new, b)?;
            std::fs::rename(new, &self.0.file)
        });
        if let Err(e) = written {
            tracing::info!(error = %e, "a report couldn't be kept");
        }
    }

    /// Whether the app may tell `what` by itself now.
    fn may(&self, what: &str) -> bool {
        let mut told = self.0.told.lock().unwrap_or_else(PoisonError::into_inner);
        if told.len() >= BY_ITSELF || told.get(what).is_some_and(|at| at.elapsed() < AGAIN) {
            return false;
        }
        told.insert(what.to_owned(), Instant::now());
        true
    }

    /// Put it down for the server. Whether there is something new to send.
    pub fn keep(&self, kind: ReportKind, what: &str, more: &str) -> bool {
        if kind == ReportKind::Auto && !self.may(what) {
            return false;
        }
        let detail = [steps(), more.to_owned()].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n");
        let app = self.0.app.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let _one = self.0.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut owed = self.owed();
        owed.push(NewReport { kind, what: what.to_owned(), detail, app });
        let from = owed.len().saturating_sub(OWED);
        self.write(&owed[from..]);
        true
    }

    /// Whoever signs in next, perhaps elsewhere, isn't told of it.
    pub fn forget(&self) {
        let _one = self.0.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = std::fs::remove_file(&self.0.file);
    }

    /// Give the server what it hasn't. What it can't take now waits for the next time.
    pub async fn send(&self, live: &Live) {
        let _one = self.0.sending.lock().await;
        for new in self.owed() {
            match live.session.client.api().report(&new).await {
                Ok(()) => {}
                // It would say the same again.
                Err(Failure::Status { status, .. }) if matches!(status.as_u16(), 400 | 422) => {}
                Err(e) => {
                    tracing::info!(error = %e, "a report waits for the server");
                    return;
                }
            }
            let _one = self.0.writing.lock().unwrap_or_else(PoisonError::into_inner);
            let mut owed = self.owed();
            owed.retain(|o| *o != new);
            self.write(&owed);
        }
    }

    /// Tell that `what` went wrong, without a word to the person.
    pub fn trouble(&self, live: &Live, what: &str) {
        if self.keep(ReportKind::Auto, what, "") {
            let (here, live) = (self.clone(), live.clone());
            tokio::spawn(async move { here.send(&live).await });
        }
    }
}

/// A song that doesn't play is told, wherever it was started from.
pub(crate) async fn follow(live: Live, mut snapshots: watch::Receiver<Snapshot>) {
    let mut before = None;
    loop {
        let error = snapshots.borrow_and_update().error.clone();
        if error != before {
            // Without a network nothing plays, and nobody has to look at it.
            if let Some(why) = error.as_deref().filter(|_| !live.away()) {
                live.reports.trouble(&live, &format!("The player: {why}"));
            }
            before = error;
        }
        if snapshots.changed().await.is_err() {
            return;
        }
    }
}

#[uniffi::export]
impl Chorus {
    /// Which app and phone this is, for the reports.
    pub fn describe(&self, app: String) {
        *self.reports.0.app.lock().unwrap_or_else(PoisonError::into_inner) = app;
    }

    /// Remember a line of what happens on the screen; it goes along with a report.
    pub fn step(&self, what: String) {
        step(&what);
    }

    /// The app crashed or hung; told when the server is there next.
    pub fn crashed(&self, what: String, more: String) {
        self.reports.keep(ReportKind::Auto, &what, &more);
    }

    /// What the person writes under "Report a problem".
    pub async fn report(self: Arc<Self>, what: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let reports = self.reports.clone();
        self.on_core(async move {
            reports.keep(ReportKind::Person, &what, "");
            reports.send(&live).await;
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_waits_on_the_phone_and_the_same_trouble_is_told_once() {
        let dir = tempfile::tempdir().unwrap();
        let reports = Reports::new(dir.path());
        step("pressed play");
        assert!(reports.keep(ReportKind::Auto, "it crashed", "at line 3"));
        assert!(!reports.keep(ReportKind::Auto, "it crashed", ""), "a moment later");
        assert!(reports.keep(ReportKind::Person, "the bar went away", ""));
        // As the app finds them when it starts again.
        let owed = Reports::new(dir.path()).owed();
        assert_eq!(owed.iter().map(|r| r.what.as_str()).collect::<Vec<_>>(), ["it crashed", "the bar went away"]);
        assert!(owed[0].detail.contains("pressed play") && owed[0].detail.ends_with("at line 3"), "{owed:?}");
        for i in 0..40 {
            reports.keep(ReportKind::Person, &format!("no. {i}"), "");
        }
        assert_eq!(reports.owed().len(), OWED);
        reports.forget();
        assert_eq!(reports.owed(), []);
    }
}
