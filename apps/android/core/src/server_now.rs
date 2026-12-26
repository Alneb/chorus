//! What the server needs looked at, and its scan of the music folders. The scan is for who may correct the library,
//! the problems for who manages the server; a guest gets neither. The rest of administration stays on the web.

use std::sync::Arc;

use chorus_client_core::format::plural;
use chorus_domain::curation::ScanStage;
use chorus_wire::curation::{ScanProgress, ScanReportDto, ScanStatus};
use chorus_wire::login::Me;
use chorus_wire::status::ServerOverview;

use crate::app::Chorus;
use crate::live::Live;
use crate::views::Trouble;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ServerNow {
    pub version: String,
    /// Why the problems aren't here; `None` when they are, even if there are none.
    pub unseen: Option<String>,
    /// What needs looking at, the most important first.
    pub problems: Vec<ServerProblem>,
    pub scan: ScanNow,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServerProblem {
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ScanNow {
    pub running: bool,
    /// What it does now, or how the last one went.
    pub says: String,
    /// How far this stage is, 0 to 1, where the server knows.
    pub share: Option<f32>,
    /// When the last one began, while none runs.
    pub at_ms: Option<i64>,
}

#[uniffi::export]
impl Chorus {
    /// The server as it is now, for who may correct the library.
    pub async fn server_now(self: Arc<Self>) -> Result<ServerNow, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let me = allowed(&live).await?;
            let api = live.session.client.api();
            let scan = api.scan_status().await.map_err(Trouble::of)?;
            let overview = if me.manage { Some(api.admin_overview().await.map_err(Trouble::of)?) } else { None };
            Ok(now(&me, overview, &scan))
        })
        .await
    }

    /// Look for new and changed files, or end the scan that runs.
    pub async fn scan(self: Arc<Self>, on: bool) -> Result<ScanNow, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            allowed(&live).await?;
            let api = live.session.client.api();
            let scan = if on { api.start_scan().await } else { api.cancel_scan().await };
            Ok(scanning(&scan.map_err(Trouble::of)?))
        })
        .await
    }
}

/// The server refuses them as well; asked first, it says so in words.
async fn allowed(live: &Live) -> Result<Me, Trouble> {
    let me = live.session.client.api().me().await.map_err(Trouble::of)?;
    if me.curate { Ok(me) } else { Err(Trouble::of("only who may correct the library sees this")) }
}

fn now(me: &Me, overview: Option<ServerOverview>, scan: &ScanStatus) -> ServerNow {
    let unseen = match (&overview, me.admin) {
        (Some(_), _) => None,
        (None, true) => Some(
            "This phone may not manage the server. In the browser, Settings → Apps and devices can let it.".to_owned(),
        ),
        (None, false) => Some("Only an administrator sees what the server needs.".to_owned()),
    };
    let problems = overview.map_or_else(Vec::new, |o| o.problems);
    ServerNow {
        version: me.version.clone().unwrap_or_default(),
        unseen,
        problems: problems.into_iter().map(|p| ServerProblem { title: p.title, detail: p.detail }).collect(),
        scan: scanning(scan),
    }
}

fn scanning(scan: &ScanStatus) -> ScanNow {
    if let Some(run) = &scan.running {
        return ScanNow { running: true, says: how_far(run), share: share(run), at_ms: None };
    }
    let says = scan.last.as_ref().map_or_else(|| "The music folders were never scanned.".to_owned(), told);
    ScanNow { running: false, says, share: None, at_ms: scan.last.as_ref().map(|l| l.started_at.0) }
}

/// "Reading files, 120 of 900".
fn how_far(run: &ScanProgress) -> String {
    let stage = match run.stage {
        ScanStage::Walk => "Looking for files",
        ScanStage::Diff => "Comparing with the library",
        ScanStage::Read => "Reading files",
        ScanStage::Identify => "Finding what belongs together",
        ScanStage::Sweep => "Tidying up",
        ScanStage::Relink => "Linking listens",
    };
    match run.total {
        Some(total) => format!("{stage}, {} of {total}", run.done),
        None if run.done > 0 => format!("{stage}, {}", run.done),
        None => stage.to_owned(),
    }
}

#[expect(clippy::cast_precision_loss, reason = "a bar on a phone")]
fn share(run: &ScanProgress) -> Option<f32> {
    run.total.filter(|t| *t > 0).map(|total| (run.done as f32 / total as f32).min(1.0))
}

fn told(last: &ScanReportDto) -> String {
    if last.state == "failed" {
        return format!("The last scan failed: {}", last.note.as_deref().unwrap_or("no reason given"));
    }
    let files = |n: u64| plural(usize::try_from(n).unwrap_or(usize::MAX), "file");
    let mut parts = vec![format!("{} seen", files(last.seen)), format!("{} new", last.new)];
    if last.gone > 0 {
        parts.push(format!("{} gone", last.gone));
    }
    if last.errors > 0 {
        parts.push(format!("{} could not be read", files(last.errors)));
    }
    format!("Last scan: {}", parts.join(", "))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn scan(it: Value) -> ScanNow {
        scanning(&serde_json::from_value(it).unwrap())
    }

    fn me(admin: bool, manage: bool) -> Me {
        serde_json::from_value(json!({"user": "ann", "admin": admin, "curate": true, "manage": manage, "via": "device", "device": null, "device_id": null, "version": "0.0.30"})).unwrap()
    }

    #[test]
    fn a_scan_says_how_far_it_is_and_how_the_last_one_went() {
        let run = |total: Option<u64>| {
            scan(json!({"running": {"started_at": 1, "stage": "read", "done": 120, "total": total}, "last": null}))
        };
        assert_eq!((run(Some(480)).says.as_str(), run(Some(480)).share), ("Reading files, 120 of 480", Some(0.25)));
        assert_eq!((run(None).says.as_str(), run(None).share), ("Reading files, 120", None));
        assert_eq!(run(Some(0)).share, None);
        let last = |state: &str, note: Option<&str>| {
            scan(
                json!({"running": null, "last": {"started_at": 7, "finished_at": 9, "state": state, "seen": 1, "read": 1, "new": 1, "gone": 0, "errors": 2, "note": note, "identify": null}}),
            )
        };
        assert_eq!(last("finished", None).says, "Last scan: 1 file seen, 1 new, 2 files could not be read");
        assert_eq!(last("finished", None).at_ms, Some(7));
        assert_eq!(last("failed", Some("the disk is away")).says, "The last scan failed: the disk is away");
        assert!(!scan(json!({"running": null, "last": null})).running);
    }

    #[test]
    fn who_does_not_manage_the_server_is_told_why_no_problems_are_listed() {
        let none = ScanStatus { running: None, last: None };
        let seen = |admin| now(&me(admin, false), None, &none).unseen.unwrap();
        assert!(seen(true).contains("may not manage the server"));
        assert!(seen(false).contains("Only an administrator"));
        let overview = serde_json::from_value(json!({"version": "0.0.30", "started_at": 1, "library": {"artists": 1, "albums": 1, "songs": 1, "files": 1}, "disks": [], "people": 1, "apps": 1, "scanning": false, "problems": [{"title": "Little room", "detail": "1 GB is left.", "tab": "library"}]})).unwrap();
        let it = now(&me(true, true), Some(overview), &none);
        assert_eq!((it.unseen, it.problems.len()), (None, 1));
    }
}
