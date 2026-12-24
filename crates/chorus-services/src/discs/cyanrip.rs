//! `cyanrip`, the program that reads the disc: what it is asked, and what its words mean. It reads every part of
//! a disc until two readings agree, and compares each song with other people's copies (AccurateRip).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::Command;

/// How long it may take to say what a disc is.
const TO_LOOK: Duration = Duration::from_secs(3 * 60);
/// How long it may search for how far off the drive reads.
const TO_MEASURE: Duration = Duration::from_secs(10 * 60);
/// A badly scratched disc is read again and again; at some point it is enough.
const TO_COPY: Duration = Duration::from_secs(6 * 60 * 60);
/// What is kept of what it said last, to tell why it failed.
const LAST_WORDS: usize = 200;

/// What a disc says of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// MusicBrainz's disc id.
    pub disc_id: String,
    /// The barcode, on the few discs that have it.
    pub barcode: Option<String>,
    pub tracks: u32,
    /// Where a person can tell MusicBrainz what it is.
    pub link: Option<String>,
}

/// How the copy went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// The songs it copied, and whether other people's copies have the very same sound.
    pub songs: BTreeMap<u32, bool>,
    pub errors: u32,
}

/// Where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    pub track: u32,
    /// Of this song, whole ones.
    pub percent: u32,
    /// Places of this song it couldn't read well.
    pub errors: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("the drive can't be read: {0}")]
    Drive(String),
    #[error("cyanrip can't be started: {0}")]
    Start(std::io::Error),
    #[error("the drive took too long")]
    TooLong,
}

#[derive(Debug, Clone)]
pub struct Cyanrip(pub PathBuf);

impl Cyanrip {
    /// Whether it is on this server.
    pub async fn is_here(&self) -> bool {
        let asked = Command::new(&self.0).arg("-V").stdin(Stdio::null()).output().await;
        asked.is_ok()
    }

    /// Which disc is in the drive.
    pub async fn info(&self, device: &Path, work: &Path) -> Result<Info, ToolError> {
        let said = self.run(device, &["-I", "-N", "-A"], work, TO_LOOK, |_| {}).await?;
        read_info(&said.text).ok_or(ToolError::Drive(said.last))
    }

    /// How many samples too early or late the drive reads, found with the disc in it; `None` when that disc can't
    /// tell (nobody else has copied it).
    pub async fn offset(&self, device: &Path, work: &Path) -> Result<Option<i32>, ToolError> {
        match self.run(device, &["-f"], work, TO_MEASURE, |_| {}).await {
            Ok(said) => Ok(read_offset(&said.text)),
            Err(ToolError::TooLong) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Copy the disc into `work`, as [`song_file`] says, and put it out when that went without errors.
    pub async fn copy(
        &self,
        device: &Path,
        work: &Path,
        offset: i32,
        mut on: impl FnMut(Reading) + Send,
    ) -> Result<Report, ToolError> {
        let offset = offset.to_string();
        // No names from MusicBrainz, no covers, no loudness: chorus does these itself.
        let how = ["-N", "-U", "-G", "-K", "-Q", "-s", offset.as_str(), "-o", "flac", "-D", "tracks", "-F", "{track}"];
        let how = [how.as_slice(), &["-L", "rip", "-M", "rip"]].concat();
        let said = self.run(device, &how, work, TO_COPY, |line| {
            if let Some(at) = read_reading(line) {
                on(at);
            }
        });
        let said = said.await?;
        let log = tokio::fs::read_to_string(work.join("tracks/rip.log")).await.unwrap_or(said.text);
        let report = read_report(&log);
        if report.songs.is_empty() { Err(ToolError::Drive(said.last)) } else { Ok(report) }
    }

    /// Run it, hand on each line, and keep what isn't progress. Whether it went well is told by its words: it
    /// ends with an error for one unreadable second too.
    async fn run(
        &self,
        device: &Path,
        how: &[&str],
        work: &Path,
        limit: Duration,
        mut on: impl FnMut(&str) + Send,
    ) -> Result<Said, ToolError> {
        let mut child = Command::new(&self.0)
            .args(how)
            .arg("-d")
            .arg(device)
            .current_dir(work)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            // The server stops, or the time is up: it must not go on alone.
            .kill_on_drop(true)
            .spawn()
            .map_err(ToolError::Start)?;
        let mut out = child.stdout.take().ok_or_else(|| ToolError::Drive("it says nothing".into()))?;
        let mut said = Said::default();
        let reading = async {
            let (mut piece, mut line) = ([0_u8; 4096], Vec::new());
            while let Ok(n) = out.read(&mut piece).await {
                if n == 0 {
                    break;
                }
                for byte in &piece[..n] {
                    // Progress is written over itself: such lines end with \r.
                    if matches!(byte, b'\n' | b'\r') {
                        let text = String::from_utf8_lossy(&line).into_owned();
                        line.clear();
                        on(&text);
                        said.hear(&text);
                    } else {
                        line.push(*byte);
                    }
                }
            }
            said.hear(&String::from_utf8_lossy(&line));
            let _ = child.wait().await;
        };
        tokio::time::timeout(limit, reading).await.map_err(|_| ToolError::TooLong)?;
        Ok(said)
    }
}

/// The file of a song in the folder it was copied into.
pub fn song_file(work: &Path, track: u32) -> PathBuf {
    work.join("tracks").join(format!("{track}.flac"))
}

#[derive(Debug, Default)]
struct Said {
    text: String,
    last: String,
}

impl Said {
    fn hear(&mut self, line: &str) {
        let line = line.trim_end();
        if line.is_empty() || read_reading(line).is_some() {
            return;
        }
        self.text.push_str(line);
        self.text.push('\n');
        self.last = line.trim().chars().take(LAST_WORDS).collect();
    }
}

fn after<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|l| l.strip_prefix(name)).map(str::trim).filter(|v| !v.is_empty())
}

fn first_number(s: &str) -> Option<u32> {
    s.split(|c: char| !c.is_ascii_digit()).find(|p| !p.is_empty())?.parse().ok()
}

fn read_info(text: &str) -> Option<Info> {
    let disc_id = after(text, "DiscID:").filter(|id| id.len() == 28)?.to_owned();
    let barcode = after(text, "Disc MCN:").filter(|b| b.bytes().all(|c| c.is_ascii_digit()));
    // Drives that can't find one say noughts.
    let barcode = barcode.filter(|b| b.bytes().any(|c| c != b'0')).map(str::to_owned);
    let link = after(text, "https://musicbrainz.org/cdtoc/attach?");
    Some(Info {
        disc_id,
        barcode,
        tracks: after(text, "Disc tracks:").and_then(first_number).filter(|n| *n > 0)?,
        link: link.map(|rest| format!("https://musicbrainz.org/cdtoc/attach?{rest}")),
    })
}

fn read_offset(text: &str) -> Option<i32> {
    after(text, "Drive offset of")?.split_whitespace().next()?.parse().ok()
}

/// `Ripping and encoding track 3, progress - 97.19%, ETA - 0s, errors - 2`
fn read_reading(line: &str) -> Option<Reading> {
    let (_, rest) = line.trim().strip_prefix("Ripping")?.split_once("track ")?;
    let part = |name: &str| rest.split(", ").find_map(|p| p.strip_prefix(name));
    Some(Reading {
        track: first_number(rest)?,
        percent: part("progress - ").and_then(first_number)?,
        errors: part("errors - ").and_then(first_number).unwrap_or(0),
    })
}

fn read_report(log: &str) -> Report {
    let mut report = Report::default();
    let mut now = None;
    for line in log.lines().map(str::trim) {
        if line.starts_with("Track ") && line.ends_with("ripped and encoded successfully!") {
            now = first_number(line);
            report.songs.extend(now.map(|n| (n, false)));
        } else if line.starts_with("Accurip v") && line.contains("(accurately ripped, confidence") {
            report.songs.extend(now.map(|n| (n, true)));
        } else if let Some(n) = line.strip_prefix("Ripping errors:") {
            report.errors = first_number(n).unwrap_or(0);
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As cyanrip 0.9.3 says it, of a disc made for this.
    const INFO: &str = "\
Opening drive...
MusicBrainz URL:
https://musicbrainz.org/cdtoc/attach?toc=1+3+1950+150+675+1275&tracks=3&id=eewvabDPo.6eQ1Eu7_MlBKi21ww-
System device:  disc.cue
Offset:         +0 samples
Disc tracks:    3
Tracks to rip:  all
DiscID:         eewvabDPo.6eQ1Eu7_MlBKi21ww-
CDDB ID:        13001803
Disc MCN:       0602537854158
";
    const LOG: &str = "\
Tracks:
Track 1 ripped and encoded successfully!
  Accurip:       disc found in database (max confidence: 200)
    Accurip v1:  89598EBD (not found, either a new pressing, or bad rip)
    Accurip v2:  1E31C82C (accurately ripped, confidence 12)
Track 2 ripped and encoded successfully!
    Accurip v1:  89598EBD (not found, either a new pressing, or bad rip)
    Accurip v2:  1E31C82C (not found, either a new pressing, or bad rip)
    Accurip 450: BE8A665E (matches Accurip DB, confidence 3, track is partially accurately ripped)
Ripping errors: 4
";

    #[test]
    fn a_disc_says_which_one_it_is() {
        let info = read_info(INFO).unwrap();
        assert_eq!((info.disc_id.as_str(), info.tracks), ("eewvabDPo.6eQ1Eu7_MlBKi21ww-", 3));
        assert_eq!(info.barcode.as_deref(), Some("0602537854158"));
        assert!(info.link.unwrap().ends_with("&tracks=3&id=eewvabDPo.6eQ1Eu7_MlBKi21ww-"));
        let none = read_info(&INFO.replace("0602537854158", "0000000000000")).unwrap();
        assert_eq!(none.barcode, None);
        assert_eq!(read_info("Unable to init cdio context\n"), None);
    }

    #[test]
    fn only_a_copy_others_have_too_is_a_checked_one() {
        let report = read_report(LOG);
        assert_eq!(report.songs, BTreeMap::from([(1, true), (2, false)]));
        assert_eq!(report.errors, 4);
    }

    #[test]
    fn its_progress_and_the_drives_offset_are_read() {
        let at = read_reading("Ripping and encoding track 3, progress - 97.19%, ETA - 0s   ").unwrap();
        assert_eq!(at, Reading { track: 3, percent: 97, errors: 0 });
        let bad = read_reading("Ripping and encoding track 12, progress - 5.00%, ETA - 1m, errors - 2").unwrap();
        assert_eq!((bad.track, bad.errors), (12, 2));
        assert_eq!(read_offset("x\nDrive offset of +6 found (confidence: 30)!\n"), Some(6));
        assert_eq!(read_offset("Drive offset of -472 found (confidence: 3)!\n"), Some(-472));
        assert_eq!(read_offset("No track had AccuRip entry, cannot find offset!\n"), None);
    }
}
