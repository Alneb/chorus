//! What went wrong, kept until somebody looked at it (table `report`): the apps and the server tell it by themselves,
//! and a person can write one. The same trouble again is counted, not listed twice.

use chorus_domain::id::UserId;
use chorus_domain::time::UnixMs;
use chorus_store::{NewReport, ReportRow};

use crate::error::{Result, ServiceError};
use crate::services::{area, pass, write};

/// The longest that is kept of what is said, and of what went on before. From an app, so it may be anything.
const WHAT_CHARS: usize = 2_000;
const DETAIL_CHARS: usize = 20_000;
const APP_CHARS: usize = 120;
/// So much of a sentence tells one trouble from another.
const SAME_CHARS: usize = 160;

/// One told by an app or a person.
#[derive(Debug, Clone, Copy)]
pub struct Told<'a> {
    pub by_person: bool,
    pub app: &'a str,
    pub what: &'a str,
    pub detail: &'a str,
    /// The server's own warnings of the minutes before.
    pub server: &'a str,
}

area! {
    /// What went wrong.
    Reports, reports
}

/// The end of `s` counts most: what happened last.
fn last_chars(s: &str, most: usize) -> String {
    let all = s.chars().count();
    s.chars().skip(all.saturating_sub(most)).filter(|c| !c.is_control() || *c == '\n').collect()
}

fn first_chars(s: &str, most: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control() || *c == '\n').take(most).collect()
}

/// What is the same however often it happens: the sentence without its numbers and names of songs, and the app without
/// its version.
fn same(app: &str, what: &str) -> String {
    let mut quoted = false;
    let plain = what.chars().filter(|c| {
        let mark = matches!(c, '“' | '”' | '"');
        quoted ^= mark;
        !(mark || quoted || c.is_ascii_digit())
    });
    let app = app.split(|c: char| c.is_ascii_digit()).next().unwrap_or_default().trim();
    format!("{app}: {}", plain.take(SAME_CHARS).collect::<String>())
}

impl Reports<'_> {
    pass! {
        /// All that are kept, the last one heard of first.
        fn reports() -> Vec<ReportRow>;
        /// When the server itself last reported something.
        fn server_reported() -> Option<UnixMs>;
    }

    /// Keep what `user`'s app, or with none the server itself, tells.
    ///
    /// # Errors
    /// Nothing was said, or it couldn't be written.
    pub async fn add(&self, user: Option<UserId>, told: Told<'_>) -> Result<()> {
        let (what, app) = (first_chars(told.what, WHAT_CHARS), first_chars(told.app, APP_CHARS));
        if what.is_empty() {
            return Err(ServiceError::Refused("say what went wrong".into()));
        }
        let (detail, server) = (last_chars(told.detail, DETAIL_CHARS), last_chars(told.server, DETAIL_CHARS));
        let same = same(&app, &what);
        let new = NewReport {
            user,
            by_person: told.by_person,
            app: &app,
            what: &what,
            detail: &detail,
            server: &server,
            same: &same,
        };
        write(self.store, async |tx| tx.add_report(new).await).await
    }

    /// Somebody dealt with it.
    ///
    /// # Errors
    /// There is no such open report.
    pub async fn finish(&self, id: i64) -> Result<()> {
        if write(self.store, async |tx| tx.finish_report(id).await).await? {
            return Ok(());
        }
        Err(ServiceError::NotFound("report"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(what: &str) -> Told<'_> {
        Told { by_person: false, app: "Android 1.0.4, Pixel", what, detail: "", server: "" }
    }

    #[tokio::test]
    async fn the_same_trouble_is_counted_until_somebody_dealt_with_it() {
        let (store, _dir) = chorus_store::testutil::store().await;
        let reports = crate::Services::new(&store).reports();
        for what in ["“Noon” took 5.4 s to begin", "“Night” took 12.0 s to begin", "the app crashed"] {
            reports.add(None, told(what)).await.unwrap();
        }
        let all = reports.reports().await.unwrap();
        assert_eq!(all.len(), 2, "{all:?}");
        let slow = all.iter().find(|r| r.times == 2).unwrap();
        assert_eq!(slow.what, "“Night” took 12.0 s to begin", "as it was last");
        reports.finish(slow.id).await.unwrap();
        assert!(matches!(reports.finish(slow.id).await, Err(ServiceError::NotFound(_))));
        reports.add(None, told("“Noon” took 9.9 s to begin")).await.unwrap();
        assert_eq!(reports.reports().await.unwrap().len(), 3, "it came back");
    }

    #[tokio::test]
    async fn what_a_person_writes_is_never_counted_as_one_with_another() {
        let (store, _dir) = chorus_store::testutil::store().await;
        let reports = crate::Services::new(&store).reports();
        for _ in 0..2 {
            reports.add(None, Told { by_person: true, ..told("it stopped") }).await.unwrap();
        }
        assert_eq!(reports.reports().await.unwrap().len(), 2);
        assert!(reports.add(None, told(" \n ")).await.is_err(), "nothing was said");
    }
}
