//! Library upkeep every client shows the same way: the scan's progress and last report [G-216],
//! and the imported playlists the user deleted [G-217]. Online only: both are the server's.

use chorus_wire::curation::{ScanProgress, ScanReportDto, ScanStatus};
use chorus_wire::playlists::DeletedImportDto;

use crate::format::plural;

/// "scanning: read 120 of 2,731", "last scan 2026-12-11: 2731 files, 3 new, 1 gone", "never scanned".
pub fn scan_line(s: &ScanStatus) -> String {
    match (&s.running, &s.last) {
        (Some(p), _) => progress_line(p),
        (None, Some(r)) => report_line(r),
        (None, None) => "never scanned".to_owned(),
    }
}

fn progress_line(p: &ScanProgress) -> String {
    let of = p.total.map(|t| format!(" of {t}")).unwrap_or_default();
    format!("scanning: {} {}{of}", p.stage.as_str(), p.done)
}

fn report_line(r: &ScanReportDto) -> String {
    let when = r.finished_at.unwrap_or(r.started_at).date();
    if let Some(why) = &r.note {
        return format!("last scan {when}, {}: {why}", r.state);
    }
    let mut out = format!("last scan {when}: {} files, {} new, {} gone", r.seen, r.new, r.gone);
    if r.errors > 0 {
        out = format!("{out}, {}", plural(usize::try_from(r.errors).unwrap_or(usize::MAX), "error"));
    }
    out
}

/// "Road trip · deleted 2026-12-01 · Playlists/road.m3u8".
pub fn deleted_import_line(d: &DeletedImportDto) -> String {
    format!("{} · deleted {} · {}", d.name, d.deleted_at.date(), d.source)
}

#[cfg(test)]
mod tests {
    use chorus_domain::curation::ScanStage;
    use chorus_domain::time::UnixMs;

    use super::*;

    #[test]
    fn a_scan_reads_as_progress_then_as_its_report() {
        let mut s = ScanStatus { running: None, last: None };
        assert_eq!(scan_line(&s), "never scanned");
        let mut r = ScanReportDto {
            started_at: UnixMs(0),
            finished_at: Some(UnixMs(86_400_000)),
            state: "finished".into(),
            seen: 2731,
            read: 3,
            new: 3,
            gone: 1,
            errors: 0,
            note: None,
            identify: None,
        };
        s.last = Some(r.clone());
        assert_eq!(scan_line(&s), "last scan 1970-01-02: 2731 files, 3 new, 1 gone");
        r.errors = 2;
        s.last = Some(r.clone());
        assert_eq!(scan_line(&s), "last scan 1970-01-02: 2731 files, 3 new, 1 gone, 2 errors");
        (r.state, r.note) = ("failed".into(), Some("disk gone".into()));
        s.last = Some(r);
        assert_eq!(scan_line(&s), "last scan 1970-01-02, failed: disk gone");
        s.running = Some(ScanProgress { started_at: UnixMs(0), stage: ScanStage::Read, done: 120, total: Some(2731) });
        assert_eq!(scan_line(&s), "scanning: read 120 of 2731");
    }
}
