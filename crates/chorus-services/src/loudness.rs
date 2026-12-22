//! Measuring how loud the library's files are (EBU R 128, with ffmpeg) for ReplayGain [G-010].
//! The files are only read: levels live in the database and players apply them.

use std::path::Path;
use std::process::Stdio;

use chorus_domain::loudness::Level;
use chorus_domain::num::whole;
use chorus_store::Store;
use tokio::process::Command;
use tracing::{info, warn};

use crate::error::Result;
use crate::hearing::is_there;
use crate::services::write;

/// Files measured in one pass; the sweep goes on at once while there are more.
pub const PER_PASS: u32 = 50;
/// The filter's floor: what it reports for silence.
const SILENCE_X100: i32 = -7_000;

/// Measure up to [`PER_PASS`] files, one at a time (it decodes whole songs: one core, no more).
/// Returns how many were asked; fewer than that means the library is done. A file that isn't there
/// (its disk is away) says nothing about its sound: it is passed over, and asked again next time.
pub async fn measure(store: &Store, ffmpeg: &Path) -> Result<u32> {
    let (mut asked, mut failed, mut away) = (0, 0, 0);
    let mut last = None;
    while asked < PER_PASS {
        let todo = store.unmeasured_copies(last.as_ref(), PER_PASS - asked).await?;
        for c in &todo {
            let file = c.dir.as_path().join(c.path.as_path());
            if !is_there(&file).await {
                away += 1;
                continue;
            }
            let level = match level_of(ffmpeg, &file).await {
                Ok(level) => level,
                // ffmpeg itself is missing: nothing was learned about the file.
                Err(Failed::NoFfmpeg(e)) => {
                    warn!(error = %e, "loudness isn't measured: ffmpeg doesn't start");
                    return Ok(0);
                }
                // Its disk went while ffmpeg read it.
                Err(Failed::File(_)) if !is_there(&file).await => {
                    away += 1;
                    continue;
                }
                Err(Failed::File(why)) => {
                    warn!(copy = c.copy.raw(), why, "a file's loudness can't be measured");
                    failed += 1;
                    None
                }
            };
            write(store, async |tx| tx.set_loudness(c.copy, level).await).await?;
            asked += 1;
        }
        last = todo.into_iter().next_back();
        if last.is_none() {
            break;
        }
    }
    if asked + away > 0 {
        info!(files = asked, failed, away, "loudness measured");
    }
    Ok(asked)
}

#[derive(Debug)]
enum Failed {
    NoFfmpeg(std::io::Error),
    File(String),
}

async fn level_of(ffmpeg: &Path, file: &Path) -> std::result::Result<Option<Level>, Failed> {
    let out = Command::new(ffmpeg)
        .args(["-nostdin", "-hide_banner", "-nostats", "-threads", "1", "-i"])
        .arg(file)
        // framelog=verbose keeps the per-frame lines out at the default log level; `quiet` would
        // too, but ffmpeg 5.1 (Debian 12, the container image) refuses it.
        .args(["-map", "0:a:0", "-vn", "-af", "ebur128=peak=true:framelog=verbose", "-f", "null", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(Failed::NoFfmpeg)?;
    let said = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        // ffmpeg's last line is a bare "Conversion failed!"; the first error line says why.
        let why = said.lines().find(|l| l.contains("Error")).or_else(|| said.lines().last()).unwrap_or_default();
        return Err(Failed::File(chorus_providers::http::clip(why)));
    }
    parse(&said)
}

/// The filter's closing summary; `None`: the file is silent.
fn parse(said: &str) -> Result<Option<Level>, Failed> {
    let missing = || Failed::File("ffmpeg gave no summary".into());
    let summary = &said[said.rfind("Summary:").ok_or_else(missing)?..];
    let value = |name: &str| {
        summary.lines().find_map(|l| l.trim().strip_prefix(name)?.split_whitespace().next()?.parse::<f64>().ok())
    };
    let x100 = |v: f64| whole(v * 100.0);
    let lufs_x100 = x100(value("I:").ok_or_else(missing)?);
    // "-inf" parses to an infinity: a file with no sound at all.
    let peak = value("Peak:").ok_or_else(missing)?;
    Ok((lufs_x100 > SILENCE_X100 && peak.is_finite()).then(|| Level { lufs_x100, peak_x100: x100(peak) }))
}

#[cfg(test)]
mod tests {
    use chorus_domain::path::LibRoot;
    use chorus_store::testutil::store_with_lib;

    use super::*;
    use crate::scanner::Scanner;
    use crate::testutil::wav;

    const SAID: &str = "[Parsed_ebur128_0 @ 0x5] Summary:\n\n  Integrated loudness:\n    I:          -9.8 LUFS\n    Threshold: -20.0 LUFS\n\n  Loudness range:\n    LRA:         5.1 LU\n\n  True peak:\n    Peak:        0.4 dBFS\n";

    /// A disk that is away says nothing about its files: only one that is there and can't be read
    /// is remembered as such, and the ones behind it in the queue still get their turn.
    #[tokio::test]
    async fn a_file_that_is_away_is_asked_again() {
        let (store, dir) = store_with_lib().await;
        let lib = dir.path().join("lib");
        for song in ["Music/A/1.wav", "Music/A/2.wav"] {
            wav(&lib.join(song));
        }
        Scanner::new(store.clone(), LibRoot::new(&lib).unwrap()).scan().await.unwrap();
        std::fs::rename(lib.join("Music/A/1.wav"), dir.path().join("away.wav")).unwrap();
        // A program that fails on every file.
        let fails = Path::new("false");
        assert_eq!(measure(&store, fails).await.unwrap(), 1, "the one that is there");
        assert_eq!(measure(&store, fails).await.unwrap(), 0, "remembered");
        std::fs::rename(dir.path().join("away.wav"), lib.join("Music/A/1.wav")).unwrap();
        assert_eq!(measure(&store, fails).await.unwrap(), 1, "back, and asked");
    }

    #[test]
    fn the_summary_is_read_and_silence_has_no_level() {
        assert_eq!(parse(SAID).unwrap(), Some(Level { lufs_x100: -980, peak_x100: 40 }));
        let silent = SAID.replace("-9.8", "-70.0").replace("0.4 dBFS", "-inf dBFS");
        assert_eq!(parse(&silent).unwrap(), None);
        assert!(parse("no such file").is_err());
    }
}
