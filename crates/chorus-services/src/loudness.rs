//! Measuring how loud the library's files are (EBU R 128, with ffmpeg) for ReplayGain [G-010].
//! The files are only read: levels live in the database and players apply them. A stream is measured from the
//! server's copy of what was played [G-361]: the first time it sounds as its service sends it.

use std::path::Path;
use std::process::Stdio;

use chorus_domain::loudness::Level;
use chorus_domain::num::whole;
use chorus_store::{PlayedPart, Store};
use tokio::process::Command;
use tracing::{info, warn};

use crate::discover::StreamCache;
use crate::error::Result;
use crate::hearing::is_there;
use crate::services::write;
use crate::transcode::seek;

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
            let file = c.at.abs();
            if !is_there(&file).await {
                away += 1;
                continue;
            }
            let level = match level_of(ffmpeg, &file, c.part).await {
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

/// Streams looked at in one read of the database.
const STREAMS: u32 = 500;

/// [`measure`] for the streams that `kept` has whole.
pub async fn measure_streams(store: &Store, ffmpeg: &Path, kept: &StreamCache) -> Result<u32> {
    let (mut asked, mut after) = (0, 0);
    loop {
        let todo = store.unmeasured_streams(after, STREAMS).await?;
        let Some((last, _)) = todo.last() else { break };
        after = last.raw();
        for (copy, stream) in todo {
            let Some(song) = kept.holds(&stream) else { continue };
            let level = match level_of(ffmpeg, &song.path, None).await {
                Ok(level) => level,
                Err(Failed::NoFfmpeg(e)) => {
                    warn!(error = %e, "loudness isn't measured: ffmpeg doesn't start");
                    return Ok(0);
                }
                // Made room for another song meanwhile: asked again when it is here again.
                Err(Failed::File(_)) if kept.holds(&stream).is_none() => continue,
                Err(Failed::File(why)) => {
                    warn!(copy = copy.raw(), why, "a stream's loudness can't be measured");
                    None
                }
            };
            write(store, async |tx| tx.set_loudness(copy, level).await).await?;
            asked += 1;
            if asked == PER_PASS {
                return Ok(asked);
            }
        }
    }
    if asked > 0 {
        info!(streams = asked, "loudness measured");
    }
    Ok(asked)
}

#[derive(Debug)]
enum Failed {
    NoFfmpeg(std::io::Error),
    File(String),
}

/// How loud `file` is, or `part` of it.
async fn level_of(ffmpeg: &Path, file: &Path, part: Option<PlayedPart>) -> std::result::Result<Option<Level>, Failed> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-nostdin", "-hide_banner", "-nostats", "-threads", "1"]);
    if let Some(part) = part {
        seek(&mut cmd, part);
    }
    let out = cmd
        .arg("-i")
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
    use super::*;
    use crate::testutil::a_song_away;

    const SAID: &str = "[Parsed_ebur128_0 @ 0x5] Summary:\n\n  Integrated loudness:\n    I:          -9.8 LUFS\n    Threshold: -20.0 LUFS\n\n  Loudness range:\n    LRA:         5.1 LU\n\n  True peak:\n    Peak:        0.4 dBFS\n";

    /// A disk that is away says nothing about its files: only one that is there and can't be read
    /// is remembered as such, and the ones behind it in the queue still get their turn.
    #[tokio::test]
    async fn a_file_that_is_away_is_asked_again() {
        let (store, _dir, bring_back) = a_song_away().await;
        // A program that fails on every file.
        let fails = Path::new("false");
        assert_eq!(measure(&store, fails).await.unwrap(), 1, "the one that is there");
        assert_eq!(measure(&store, fails).await.unwrap(), 0, "remembered");
        bring_back();
        assert_eq!(measure(&store, fails).await.unwrap(), 1, "back, and asked");
    }

    /// Only a stream whose bytes are here can be measured; one that isn't says nothing yet.
    #[tokio::test]
    async fn a_stream_is_measured_once_it_is_kept() {
        let (store, dir) = chorus_store::testutil::store().await;
        let stream: chorus_domain::stream::StreamRef = "ytmusic:4IJI6soiQhI".parse().unwrap();
        let mut tx = store.write().await.unwrap();
        tx.materialise_stream(&chorus_store::NewStream {
            stream: stream.clone(),
            title: "Near Dark".into(),
            artists: vec![chorus_store::testutil::artist("Burial")],
            album: Some("Untrue".into()),
            year: None,
            duration: Some(chorus_domain::time::DurationMs(200_000)),
            place: chorus_store::TrackPlace::default(),
            explicit: false,
        })
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let kept = StreamCache::new(dir.path().join("kept"), 1_000_000).unwrap();
        let fails = Path::new("false");
        assert_eq!(measure_streams(&store, fails, &kept).await.unwrap(), 0, "nobody played it");
        let file = dir.path().join("kept").join(format!("{}.webm", crate::discover::stream_cache::name_of(&stream)));
        std::fs::write(file, "a song").unwrap();
        assert_eq!(measure_streams(&store, fails, &kept).await.unwrap(), 1);
        assert_eq!(measure_streams(&store, fails, &kept).await.unwrap(), 0, "asked once");
    }

    /// Two songs in one file: the first is silent, and only the second has a level.
    #[tokio::test]
    async fn each_song_of_a_divided_file_is_measured_by_itself() {
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("skipped: no ffmpeg");
            return;
        }
        let (store, dir) = chorus_store::testutil::store_with_lib().await;
        let lib = dir.path().join("lib");
        let file = lib.join("CDs/Untrue.wav");
        crate::testutil::wav_of(&file, 4000);
        let mut bytes = std::fs::read(&file).unwrap();
        // Two of the four seconds, after the header.
        let half = 44 + 2 * 16_000;
        for (n, sample) in bytes[half..].as_chunks_mut::<2>().0.iter_mut().enumerate() {
            sample.copy_from_slice(&if n % 16 < 8 { 9_000_i16 } else { -9_000 }.to_le_bytes());
        }
        std::fs::write(&file, &bytes).unwrap();
        let sheet = "PERFORMER \"Burial\"\nTITLE \"Untrue\"\nFILE \"Untrue.wav\" WAVE\nTRACK 01 AUDIO\nTITLE \"One\"\n\
            INDEX 01 00:00:00\nTRACK 02 AUDIO\nTITLE \"Two\"\nINDEX 01 00:02:00\n";
        std::fs::write(lib.join("CDs/Untrue.cue"), sheet).unwrap();
        let root = chorus_domain::path::LibRoot::new(&lib).unwrap();
        crate::scanner::Scanner::new(store.clone(), root).scan().await.unwrap();

        let due = store.unmeasured_copies(None, 9).await.unwrap();
        let [one, two] = due.as_slice() else { panic!("{due:?}") };
        let ffmpeg = Path::new("ffmpeg");
        assert_eq!(level_of(ffmpeg, &file, one.part).await.unwrap(), None, "silence");
        let level = level_of(ffmpeg, &file, two.part).await.unwrap().unwrap();
        assert!((-2_000..-500).contains(&level.lufs_x100), "{level:?}");
        assert_eq!(measure(&store, ffmpeg).await.unwrap(), 2);
        assert_eq!(measure(&store, ffmpeg).await.unwrap(), 0, "asked once");
    }

    #[test]
    fn the_summary_is_read_and_silence_has_no_level() {
        assert_eq!(parse(SAID).unwrap(), Some(Level { lufs_x100: -980, peak_x100: 40 }));
        let silent = SAID.replace("-9.8", "-70.0").replace("0.4 dBFS", "-inf dBFS");
        assert_eq!(parse(&silent).unwrap(), None);
        assert!(parse("no such file").is_err());
    }
}
