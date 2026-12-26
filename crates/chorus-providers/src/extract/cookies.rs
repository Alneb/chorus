//! The YouTube cookies an administrator uploaded, for the plays and downloads YouTube refuses to a stranger
//! (DISCOVERY.md §4). They lie below the extractor's cache folder, the only one its sandbox may write to.
//!
//! chorusd writes and removes `uploaded.txt`. The extractor reads it, keeps the cookies as YouTube renews them in a
//! file of its own, and marks an upload that YouTube no longer accepts (`extract/src/chorus_extract/account.py`).
//! Both know an upload by the file's modification time, so nothing has to be told to a running extractor.
//!
//! The content is a secret: it is never read back here, and no error or log line has any of it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use serde::Deserialize;

/// The largest file taken. A browser's whole export is some hundred kilobytes.
pub const MOST_BYTES: usize = 1024 * 1024;

const FOLDER: &str = "youtube-cookies";
const UPLOADED: &str = "uploaded.txt";
const PART: &str = "uploaded.part";
/// The lines kept are the ones of these sites.
const SITES: [&str; 2] = ["youtube.com", "google.com"];
/// Pages somebody has open in the browser they use every day, not in a window opened for this alone.
const EVERYDAY: [&str; 6] = ["mail", "meet", "chat", "calendar", "docs", "drive"];

/// Why cookies weren't kept. The texts say nothing of the content.
#[derive(Debug, thiserror::Error)]
pub enum CookieError {
    #[error("this is no cookies.txt file with a line for youtube.com or google.com")]
    NotCookies,
    #[error("this server has no program that fetches streams")]
    NoExtractor,
    #[error("the cookies can't be written down: {0}")]
    Disk(#[from] std::io::Error),
}

/// The uploaded cookies, without their content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uploaded {
    pub at: UnixMs,
    /// `false` once YouTube signed them out.
    pub accepted: bool,
    /// They come from a browser in daily use, which renews its own and so ends these.
    pub everyday: bool,
    pub uses: Uses,
}

/// How often songs were asked for with one upload, as the extractor writes it down.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Uses {
    pub used: u32,
    /// Of those, how many YouTube didn't give.
    pub failed: u32,
    pub last_used_at: Option<UnixMs>,
    /// The last few, the newest first.
    pub failures: Vec<Failure>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Failure {
    pub at: UnixMs,
    pub why: String,
}

/// Where the cookies are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookieFolder(PathBuf);

impl CookieFolder {
    /// Below the extractor's cache folder ([`super::Launch::cache_dir`]).
    pub fn in_cache(cache: &Path) -> Self {
        Self(cache.join(FOLDER))
    }

    /// Keep the YouTube and Google lines of a cookies.txt, in place of any there were.
    pub fn put(&self, file: &Secret<String>) -> Result<(), CookieError> {
        let lines = Secret::new(sites_lines(file.expose()).ok_or(CookieError::NotCookies)?);
        self.make_folder()?;
        let part = self.0.join(PART);
        gone(&part)?;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&part)?;
        f.write_all(lines.expose().as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&part, self.0.join(UPLOADED))?;
        // What was kept of the ones before.
        let now = self.stamp().map(stamp_name);
        self.sweep(now.as_deref())?;
        if let Some(upload) = now.filter(|_| of_everyday(lines.expose())) {
            std::fs::write(self.0.join(format!("{upload}.everyday")), "")?;
        }
        Ok(())
    }

    /// Remove the cookies and all that was kept of them.
    pub fn remove(&self) -> Result<(), CookieError> {
        // First: without it the extractor uses nothing else, and removes what it was just writing.
        gone(&self.0.join(UPLOADED))?;
        self.sweep(None)?;
        Ok(())
    }

    pub fn state(&self) -> Option<Uploaded> {
        let stamp = self.stamp()?;
        let ms = stamp.duration_since(UNIX_EPOCH).ok()?.as_millis();
        let of = |what: &str| self.0.join(format!("{}.{what}", stamp_name(stamp)));
        let uses = std::fs::read(of("uses")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Some(Uploaded {
            at: UnixMs(i64::try_from(ms).ok()?),
            accepted: !of("refused").exists(),
            everyday: of("everyday").exists(),
            uses,
        })
    }

    /// Whether YouTube can be asked with them.
    pub fn usable(&self) -> bool {
        self.state().is_some_and(|u| u.accepted)
    }

    fn stamp(&self) -> Option<SystemTime> {
        std::fs::metadata(self.0.join(UPLOADED)).and_then(|m| m.modified()).ok()
    }

    fn make_folder(&self) -> std::io::Result<()> {
        let mut dir = std::fs::DirBuilder::new();
        dir.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
        dir.create(&self.0)
    }

    /// Remove every file but the upload and what belongs to it.
    fn sweep(&self, upload: Option<&str>) -> std::io::Result<()> {
        let entries = match std::fs::read_dir(&self.0) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let stays = upload.is_some_and(|u| name == UPLOADED || name.starts_with(u));
            if !stays {
                gone(&entry.path())?;
            }
        }
        Ok(())
    }
}

/// How the extractor names an upload: the nanoseconds of its modification time (`st_mtime_ns`).
fn stamp_name(t: SystemTime) -> String {
    t.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos().to_string()
}

fn gone(file: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The lines of [`SITES`] in a Netscape cookies.txt, as yt-dlp reads them without a complaint: its complaints quote
/// the line. `None` when there are none.
fn sites_lines(text: &str) -> Option<String> {
    let mut out = String::from("# Netscape HTTP Cookie File\n");
    let before = out.len();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
        if line.starts_with('#') || line.chars().any(|c| c.is_control() && c != '\t') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let &[domain, _, path, secure, expires, name, value] = fields.as_slice() else { continue };
        if name.is_empty() || !of_our_sites(domain) {
            continue;
        }
        let flag = |on: bool| if on { "TRUE" } else { "FALSE" };
        // Some exports have a fraction, or -1 for a cookie of the session.
        let seconds = expires.split('.').next().unwrap_or_default();
        let digits = !seconds.is_empty() && seconds.len() <= 12 && seconds.bytes().all(|b| b.is_ascii_digit());
        let fields = [
            domain,
            flag(domain.starts_with('.')),
            path,
            flag(secure.eq_ignore_ascii_case("true")),
            if digits { seconds } else { "0" },
            name,
            value,
        ];
        out.push_str(&fields.join("\t"));
        out.push('\n');
    }
    (out.len() > before).then_some(out)
}

/// Whether the lines have cookies of Google's other pages ([`EVERYDAY`]).
fn of_everyday(lines: &str) -> bool {
    lines.lines().filter_map(|l| l.split('\t').next()).any(|domain| {
        let host = domain.trim_start_matches('.').to_ascii_lowercase();
        host.strip_suffix(".google.com").is_some_and(|page| EVERYDAY.contains(&page))
    })
}

fn of_our_sites(domain: &str) -> bool {
    let host = domain.trim_start_matches('.').to_ascii_lowercase();
    SITES.iter().any(|s| host.strip_suffix(*s).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPORT: &str = "# Netscape HTTP Cookie File\n\
        # a comment\n\n\
        .youtube.com\tTRUE\t/\tTRUE\t1799999999\tLOGIN_INFO\tmade-up\n\
        #HttpOnly_.google.com\tTRUE\t/\ttrue\t1799999999.5\tSID\tmade-up-too\n\
        www.youtube.com\tTRUE\t/\tFALSE\t-1\tYSC\t\n\
        .bank.example\tTRUE\t/\tTRUE\t1799999999\tsession\tnot-yours\n\
        .google.com.evil.example\tTRUE\t/\tTRUE\t0\tSID\tnot-yours\n\
        .notyoutube.com\tTRUE\t/\tTRUE\t0\tSID\tnot-yours\n\
        .youtube.com\tTRUE\t/\tbroken\n";

    fn secret(s: &str) -> Secret<String> {
        Secret::new(s.to_owned())
    }

    fn names(at: &CookieFolder) -> Vec<String> {
        let mut all: Vec<_> =
            std::fs::read_dir(&at.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }

    #[test]
    fn only_youtubes_and_googles_lines_are_kept_and_in_order() {
        let want = "# Netscape HTTP Cookie File\n\
            .youtube.com\tTRUE\t/\tTRUE\t1799999999\tLOGIN_INFO\tmade-up\n\
            .google.com\tTRUE\t/\tTRUE\t1799999999\tSID\tmade-up-too\n\
            www.youtube.com\tFALSE\t/\tFALSE\t0\tYSC\t\n";
        assert_eq!(sites_lines(EXPORT).as_deref(), Some(want));
        assert_eq!(sites_lines(&EXPORT.replace('\n', "\r\n")).as_deref(), Some(want), "written on Windows");
        assert_eq!(sites_lines(want).as_deref(), Some(want));
    }

    #[test]
    fn what_is_no_cookies_file_is_refused_without_quoting_it() {
        let dir = tempfile::tempdir().unwrap();
        let at = CookieFolder::in_cache(dir.path());
        for text in ["", "hunter2", "{\"hunter2\": 1}", ".bank.example\tTRUE\t/\tTRUE\t0\tSID\thunter2\n"] {
            let e = at.put(&secret(text)).unwrap_err();
            assert!(matches!(e, CookieError::NotCookies));
            assert!(!format!("{e} {e:?}").contains("hunter2"));
        }
        assert_eq!(at.state(), None);
    }

    #[test]
    fn an_upload_is_private_and_replaces_what_was_there() {
        let dir = tempfile::tempdir().unwrap();
        let at = CookieFolder::in_cache(dir.path());
        assert!(!at.usable());
        at.put(&secret(EXPORT)).unwrap();
        let first = stamp_name(at.stamp().unwrap());
        assert!(at.usable());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&at.0), mode(&at.0.join(UPLOADED))), (0o700, 0o600));
        }

        // The extractor's own files: the renewed cookies, and that YouTube no longer accepts them.
        std::fs::write(at.0.join(format!("{first}.session")), "renewed").unwrap();
        std::fs::write(at.0.join(format!("{first}.refused")), "").unwrap();
        assert!(!at.usable());
        let told = r#"{"used": 3, "failed": 1, "last_used_at": 9, "failures": [{"at": 7, "why": "private"}]}"#;
        std::fs::write(at.0.join(format!("{first}.uses")), told).unwrap();
        let state = at.state().unwrap();
        assert!(!state.accepted, "they are there, and it shows");
        let failures = vec![Failure { at: UnixMs(7), why: "private".into() }];
        assert_eq!(state.uses, Uses { used: 3, failed: 1, last_used_at: Some(UnixMs(9)), failures });

        // A clock with coarse ticks could give both uploads one time.
        std::thread::sleep(std::time::Duration::from_millis(20));
        at.put(&secret(EXPORT)).unwrap();
        assert!(at.usable(), "a new upload is tried");
        assert_eq!(at.state().unwrap().uses, Uses::default(), "and counted anew");
        assert_eq!(names(&at), [UPLOADED]);
        assert!(!at.state().unwrap().everyday);

        std::thread::sleep(std::time::Duration::from_millis(20));
        at.put(&secret(&format!("{EXPORT}mail.google.com\tFALSE\t/\tTRUE\t0\tOSID\tmade-up\n"))).unwrap();
        assert!(at.state().unwrap().everyday, "a browser with the mail open");
    }

    #[test]
    fn a_removal_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let at = CookieFolder::in_cache(dir.path());
        at.remove().unwrap();
        at.put(&secret(EXPORT)).unwrap();
        std::fs::write(at.0.join("1.session"), "renewed").unwrap();
        at.remove().unwrap();
        assert_eq!((at.state(), names(&at)), (None, Vec::new()));
    }
}
