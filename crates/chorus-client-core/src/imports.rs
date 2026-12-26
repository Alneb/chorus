//! Listen-history imports from a client [G-158]: which files a typed path means, and the lines a
//! UI shows for an import. The upload and the polling are [`crate::api::Api::start_import`] and
//! [`crate::api::Api::imports`]; the server does the importing (SINKS-IMPORTS.md).

use std::path::{Path, PathBuf};

use chorus_domain::listen::ImportFormat;
use chorus_wire::imports::{ImportFileReport, ImportState, ImportStatus};

use crate::format::plural;

/// The server's limit for one import, all files together (`chorus_api::imports::MAX_UPLOAD`):
/// refused here before reading a byte more.
pub const MAX_UPLOAD: u64 = 1 << 30;

/// Why a path can't be imported.
#[derive(Debug, thiserror::Error)]
pub enum PathError {
    #[error("{0}: {1}")]
    Unreadable(PathBuf, std::io::Error),
    #[error("{0} holds no files")]
    Empty(PathBuf),
    #[error("{0}: {1} MB is over the server's limit of 1024 MB for one import")]
    TooLarge(PathBuf, u64),
}

/// `~/…` as the home folder (a typed path); anything else as it is.
pub fn expand(typed: &str) -> PathBuf {
    let typed = typed.trim();
    match (typed.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => Path::new(&home).join(rest),
        _ => PathBuf::from(typed),
    }
}

/// The files a path means, as `(name, bytes)` for the upload: a file is itself; a folder is every
/// visible file directly in it, by name (Spotify's history is a folder of JSON files). Files the
/// format doesn't use are sent anyway: the server reports them as ignored, so nothing is
/// silently skipped here.
pub fn files_at(path: &Path) -> Result<Vec<(String, Vec<u8>)>, PathError> {
    let unreadable = |e| PathError::Unreadable(path.to_owned(), e);
    let paths = if path.is_dir() {
        let mut found: Vec<PathBuf> = std::fs::read_dir(path)
            .map_err(unreadable)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
            .collect();
        found.sort();
        found
    } else {
        vec![path.to_owned()]
    };
    if paths.is_empty() {
        return Err(PathError::Empty(path.to_owned()));
    }
    let mut total = 0;
    for p in &paths {
        total += std::fs::metadata(p).map_err(|e| PathError::Unreadable(p.clone(), e))?.len();
    }
    if total > MAX_UPLOAD {
        return Err(PathError::TooLarge(path.to_owned(), total >> 20));
    }
    paths
        .into_iter()
        .map(|p| {
            let name = p.file_name().map_or_else(|| "upload".to_owned(), |n| n.to_string_lossy().into_owned());
            std::fs::read(&p).map(|bytes| (name, bytes)).map_err(|e| PathError::Unreadable(p, e))
        })
        .collect()
}

/// The next (or previous) format, for a picker that cycles.
pub fn step_format(now: ImportFormat, forward: bool) -> ImportFormat {
    crate::arrange::cycle(ImportFormat::ALL, now, forward)
}

/// What a person calls the format.
pub const fn format_label(f: ImportFormat) -> &'static str {
    match f {
        ImportFormat::ListenBrainz => "ListenBrainz export (zip or JSONL)",
        ImportFormat::LastFm => "Last.fm export",
        ImportFormat::Maloja => "Maloja backup",
        ImportFormat::Spotify => "Spotify",
        ImportFormat::YouTubeMusic => "YouTube Music, from Google Takeout",
    }
}

/// How to get the file out of the other service, step by step, and the page where it begins.
pub const fn export_steps(f: ImportFormat) -> (Option<&'static str>, &'static [&'static str]) {
    match f {
        ImportFormat::Spotify => (
            Some("https://www.spotify.com/account/privacy/"),
            &[
                "Open your privacy page at Spotify and go down to “Download your data”.",
                "Tick only “Extended streaming history”. “Account data” comes sooner, but holds a single year.",
                "Press “Request data”, and confirm it in the mail Spotify sends you.",
                "Wait: Spotify takes up to 30 days, often fewer. A second mail then has the download.",
                "Choose the zip here as it is.",
            ],
        ),
        ImportFormat::YouTubeMusic => (
            Some("https://takeout.google.com/"),
            &[
                "Open Google Takeout with the account you listen with, and press “Deselect all”.",
                "Tick “YouTube and YouTube Music”, far down the list.",
                "Press “All YouTube data included”, deselect all and tick only “history” and “playlists”. Leave “videos” off: your own can make it many gigabytes.",
                "Press “Multiple formats” and change History from HTML to JSON. It is the surest to read.",
                "Press “Next step”, then “Create export”. Google sends a mail when it is ready.",
                "Choose the zip here as it is. For the playlists in it, choose the same zip under Playlists → New → Import playlists.",
            ],
        ),
        ImportFormat::ListenBrainz => (
            Some("https://listenbrainz.org/settings/export/"),
            &["Open the export page of ListenBrainz and ask for your data.", "Choose the zip here as it is."],
        ),
        ImportFormat::LastFm => (
            None,
            &[
                "Last.fm has no download of its own. An export tool that saves the answers of its user.getRecentTracks as JSON makes the file.",
            ],
        ),
        ImportFormat::Maloja => {
            (None, &["Export your scrobbles in Maloja’s admin pages, and choose the maloja_export file here."])
        }
    }
}

/// Where playlists can be brought in from: what a person calls it, the page where that begins, and how it goes on.
pub const PLAYLIST_SOURCES: &[(&str, Option<&str>, &[&str])] = &[
    (
        "Spotify, the quick way",
        Some("https://exportify.net/"),
        &["Open Exportify and sign in with Spotify.", "Press “Export All”.", "Choose the zip here as it is."],
    ),
    (
        "Spotify’s own export",
        Some("https://www.spotify.com/account/privacy/"),
        &[
            "Open your privacy page at Spotify and go down to “Download your data”.",
            "Tick “Account data”. It also holds what you heard in the last year. The extended history has no playlists in it.",
            "Press “Request data”, and confirm it in the mail Spotify sends you. The download comes within days.",
            "Choose the zip here as it is.",
        ],
    ),
    (
        "YouTube and YouTube Music",
        Some("https://takeout.google.com/"),
        &[
            "Open Google Takeout, press “Deselect all” and tick “YouTube and YouTube Music”.",
            "Press “All YouTube data included”, deselect all and tick only “history” and “playlists”. Leave “videos” off: your own can make it many gigabytes.",
            "Press “Multiple formats” and change History from HTML to JSON. It is the surest to read.",
            "Press “Next step”, then “Create export”. Google sends a mail when it is ready.",
            "Choose the zip here as it is. Google names only videos: the songs’ names appear one by one.",
        ],
    ),
    (
        "Apple Music, Deezer, Tidal and others",
        Some("https://www.tunemymusic.com/"),
        &["Have a converter such as TuneMyMusic or Soundiiz save your playlists as CSV.", "Choose the CSV here."],
    ),
    ("A playlist file", None, &["Choose the .m3u8, .xspf or .jspf files."]),
];

/// One line: "spotify · done · 4 files · 12,345 stored · 210 already there".
pub fn import_line(i: &ImportStatus) -> String {
    let state = match i.state {
        ImportState::Running => "running",
        ImportState::Done => "done",
        ImportState::Failed => "failed",
    };
    let t = totals(&i.reports);
    let mut parts = vec![
        i.format.as_str().to_owned(),
        state.to_owned(),
        plural(usize::try_from(i.files).unwrap_or(usize::MAX), "file"),
    ];
    if t.stored > 0 || i.state != ImportState::Running {
        parts.push(format!("{} stored", t.stored));
    }
    for (n, word) in [(t.already_there, "already there"), (t.refused, "refused"), (t.undecided, "to review")] {
        if n > 0 {
            parts.push(format!("{n} {word}"));
        }
    }
    parts.join(" · ")
}

/// The import's details, a line per file (and its error, if it failed).
pub fn import_detail(i: &ImportStatus) -> Vec<String> {
    let mut lines: Vec<String> = i.error.iter().map(|e| format!("error: {e}")).collect();
    for r in &i.reports {
        if r.ignored {
            lines.push(format!("{}: ignored (not a file this format reads)", r.name));
            continue;
        }
        let mut parts = vec![format!("{} listens", r.listens), format!("{} stored", r.stored)];
        for (n, word) in [
            (r.already_there, "already there"),
            (r.deleted_before, "deleted before"),
            (r.refused, "refused"),
            (r.undecided, "to review"),
            (r.not_listens, "not listens"),
        ] {
            if n > 0 {
                parts.push(format!("{n} {word}"));
            }
        }
        parts.extend(r.skipped.iter().map(|s| format!("{} skipped: {}", s.count, s.reason)));
        lines.push(format!("{}: {}", r.name, parts.join(" · ")));
    }
    lines
}

/// Whether any import is still running (a UI keeps asking while one is).
pub fn any_running(imports: &[ImportStatus]) -> bool {
    imports.iter().any(|i| i.state == ImportState::Running)
}

#[derive(Default)]
struct Totals {
    stored: u64,
    already_there: u64,
    refused: u64,
    undecided: u64,
}

fn totals(reports: &[ImportFileReport]) -> Totals {
    reports.iter().fold(Totals::default(), |t, r| Totals {
        stored: t.stored + r.stored,
        already_there: t.already_there + r.already_there,
        refused: t.refused + r.refused,
        undecided: t.undecided + r.undecided,
    })
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::UnixMs;
    use chorus_wire::imports::SkipCount;

    use super::*;

    fn status(state: ImportState, reports: Vec<ImportFileReport>) -> ImportStatus {
        ImportStatus {
            id: chorus_domain::id::ImportJobUid::from_u128(1),
            format: ImportFormat::Spotify,
            state,
            files: u32::try_from(reports.len()).unwrap(),
            reports,
            error: None,
            started_at: UnixMs(0),
            finished_at: None,
        }
    }

    #[test]
    fn a_folder_means_its_visible_files_by_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("b.json"), b"[]").unwrap();
        std::fs::write(dir.path().join("a.json"), b"[1]").unwrap();
        std::fs::write(dir.path().join(".DS_Store"), b"x").unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let files = files_at(dir.path()).unwrap();
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["a.json", "b.json"]);
        assert_eq!(files[0].1, b"[1]");
        let one = files_at(&dir.path().join("b.json")).unwrap();
        assert_eq!(one.len(), 1);
        let empty = tempfile::tempdir().unwrap();
        assert!(matches!(files_at(empty.path()), Err(PathError::Empty(_))));
        assert!(matches!(files_at(&dir.path().join("missing")), Err(PathError::Unreadable(..))));
    }

    #[test]
    fn a_typed_home_path_expands() {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap();
        assert_eq!(expand(" ~/exports "), home.join("exports"));
        assert_eq!(expand("/srv/x"), PathBuf::from("/srv/x"));
    }

    #[test]
    fn formats_cycle_both_ways() {
        let f = ImportFormat::ALL[0];
        assert_eq!(step_format(step_format(f, true), false), f);
        assert_eq!(step_format(f, false), *ImportFormat::ALL.last().unwrap());
    }

    #[test]
    fn lines_total_the_files_and_detail_each() {
        let report = ImportFileReport {
            name: "Streaming_History_Audio_2020.json".into(),
            listens: 10,
            stored: 7,
            already_there: 3,
            skipped: vec![SkipCount { reason: "under 30 s".into(), count: 2 }],
            ..ImportFileReport::default()
        };
        let ignored = ImportFileReport { name: "ReadMeFirst.pdf".into(), ignored: true, ..ImportFileReport::default() };
        let done = status(ImportState::Done, vec![report, ignored]);
        assert_eq!(import_line(&done), "spotify · done · 2 files · 7 stored · 3 already there");
        assert_eq!(
            import_detail(&done),
            [
                "Streaming_History_Audio_2020.json: 10 listens · 7 stored · 3 already there · 2 skipped: under 30 s",
                "ReadMeFirst.pdf: ignored (not a file this format reads)",
            ]
        );
        let running = status(ImportState::Running, Vec::new());
        assert_eq!(import_line(&running), "spotify · running · 0 files");
        assert!(any_running(&[done.clone(), running]));
        assert!(!any_running(&[done]));
    }
}
