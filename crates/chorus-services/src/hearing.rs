//! Reading what a file's audio is [G-017] (docs/design/FINGERPRINTS.md): a checksum of its encoded
//! packets by ffmpeg, and a Chromaprint fingerprint by `fpcalc`. Files are only read.
//!
//! The checksum is of the packets as stored, not of decoded samples: it takes no decoding, it is
//! the same whatever the tags, and it differs for a re-encode. "The same recording in another
//! encoding" is the fingerprint's question.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use chorus_domain::time::DurationMs;
use chorus_metadata::hearing::AudioPrint;
use chorus_store::{AudioFacts, PlayedPart, SongSound, Store, StoreError};
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tracing::{info, warn};

use crate::transcode::seek;

/// How much of a song `fpcalc` listens to.
const FINGERPRINTED: DurationMs = DurationMs(120_000);
/// Samples a second it is given: what Chromaprint makes of any sound first.
const RATE: &str = "11025";

/// The programs that read audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ears {
    ffmpeg: PathBuf,
    /// Chromaprint's command line program; without it there are no fingerprints.
    fpcalc: Option<PathBuf>,
}

impl Default for Ears {
    fn default() -> Self {
        Self::new("ffmpeg", None)
    }
}

/// Why audio couldn't be read.
#[derive(Debug, thiserror::Error)]
pub enum HearingError {
    /// The program isn't there: nothing is wrong with the file.
    #[error("can't run {0}: {1}")]
    Program(String, std::io::Error),
    #[error("{0}")]
    File(String),
}

#[derive(Debug, Deserialize)]
struct Fpcalc {
    fingerprint: Vec<u32>,
}

/// Its compressed form.
#[derive(Debug, Deserialize)]
struct FpcalcText {
    duration: f64,
    fingerprint: String,
}

impl Ears {
    pub fn new(ffmpeg: impl Into<PathBuf>, fpcalc: Option<PathBuf>) -> Self {
        Self { ffmpeg: ffmpeg.into(), fpcalc }
    }

    pub const fn fingerprints(&self) -> bool {
        self.fpcalc.is_some()
    }

    /// SHA-256 of the first audio stream's packets.
    pub async fn hash(&self, file: &Path) -> Result<[u8; 32], HearingError> {
        let mut cmd = Command::new(&self.ffmpeg);
        cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-i"]).arg(file);
        cmd.args(["-map", "0:a:0", "-c", "copy", "-f", "hash", "-hash", "sha256", "-"]);
        let out = output(cmd, &self.ffmpeg).await?;
        hex32(out.trim().strip_prefix("SHA256=").unwrap_or_default())
            .ok_or_else(|| HearingError::File("ffmpeg printed no checksum".into()))
    }

    /// The raw fingerprint of the file's first two minutes; `None` without a fingerprinter.
    async fn fingerprint(&self, file: &Path) -> Result<Option<Vec<u8>>, HearingError> {
        let Some(fpcalc) = &self.fpcalc else { return Ok(None) };
        let mut cmd = Command::new(fpcalc);
        cmd.args(["-raw", "-json"]).arg(file);
        let read: Fpcalc = serde_json::from_str(&output(cmd, fpcalc).await?)
            .map_err(|e| HearingError::File(format!("unreadable fpcalc output: {e}")))?;
        Ok(Some(read.fingerprint.iter().flat_map(|n| n.to_le_bytes()).collect()))
    }

    /// The compressed fingerprint and the length, as lookups want them.
    pub async fn print(&self, sound: &SongSound) -> Result<AudioPrint, HearingError> {
        let fpcalc = self.fpcalc.as_ref().ok_or_else(|| HearingError::File("no fingerprinter is configured".into()))?;
        let (file, mut cmd) = (sound.at.abs(), Command::new(fpcalc));
        cmd.arg("-json");
        let Some(part) = sound.part else {
            cmd.arg(&file);
            return read_print(&output(cmd, fpcalc).await?, None);
        };
        let samples = self.beginning(&file, part).await?;
        cmd.args(["-format", "s16le", "-rate", RATE, "-channels", "1", "-"]);
        read_print(&fed(cmd, fpcalc, samples).await?, sound.duration)
    }

    /// The first two minutes of a song that is `part` of `file`, as bare samples: all that a fingerprint is made of.
    async fn beginning(&self, file: &Path, part: PlayedPart) -> Result<Vec<u8>, HearingError> {
        let most = DurationMs(part.start.0.saturating_add(FINGERPRINTED.0));
        let mut cmd = Command::new(&self.ffmpeg);
        cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error"]);
        seek(&mut cmd, PlayedPart { start: part.start, end: Some(part.end.map_or(most, |e| e.min(most))) });
        cmd.arg("-i").arg(file).args(["-map", "0:a:0", "-vn", "-ac", "1", "-ar", RATE, "-f", "s16le", "-"]);
        run(cmd, &self.ffmpeg).await
    }

    /// Both facts. Only a missing program is an error: a file that can't be read has none.
    async fn hear(&self, file: &Path) -> Result<AudioFacts, HearingError> {
        let readable = |what: &str, e: HearingError| match e {
            HearingError::Program(..) => Err(e),
            HearingError::File(why) => {
                warn!(path = %file.display(), why, "no {what} for a file");
                Ok(())
            }
        };
        let mut facts = AudioFacts { fingerprinted: self.fingerprints(), ..AudioFacts::default() };
        match self.hash(file).await {
            Ok(h) => facts.hash = Some(h),
            Err(e) => readable("audio checksum", e)?,
        }
        match self.fingerprint(file).await {
            Ok(f) => facts.fingerprint = f,
            Err(e) => readable("fingerprint", e)?,
        }
        Ok(facts)
    }
}

/// What `fpcalc` said; `long`: the song's length, where the program was only given its beginning.
fn read_print(said: &str, long: Option<DurationMs>) -> Result<AudioPrint, HearingError> {
    let read: FpcalcText =
        serde_json::from_str(said).map_err(|e| HearingError::File(format!("unreadable fpcalc output: {e}")))?;
    let length = match long {
        Some(ms) => Some(std::time::Duration::from_millis(ms.0)),
        None => std::time::Duration::try_from_secs_f64(read.duration).ok(),
    };
    let seconds = length
        .and_then(|d| u32::try_from(d.as_secs()).ok())
        .ok_or_else(|| HearingError::File("fpcalc gave no usable length".into()))?;
    Ok(AudioPrint { seconds, fingerprint: read.fingerprint })
}

/// Read the audio of up to `limit` files that weren't read yet, one at a time (a whole library is
/// gigabytes of reading, behind whatever plays). How many were read. A file that isn't there (its
/// disk is away) is passed over, not remembered as unreadable: it is due again next time.
pub async fn hear_pass(store: &Store, ears: &Ears, limit: u32) -> Result<u32, HearPassError> {
    let (mut heard, mut away, mut last) = (0, 0, 0);
    while heard < limit {
        let due = store.unheard_files(ears.fingerprints(), last, limit - heard).await?;
        let Some(end) = due.last() else { break };
        last = end.file;
        for f in &due {
            let path = f.at.abs();
            if !is_there(&path).await {
                away += 1;
                continue;
            }
            let facts = ears.hear(&path).await?;
            if facts.hash.is_none() && !is_there(&path).await {
                away += 1;
                continue;
            }
            let mut tx = store.write().await?;
            tx.put_audio_facts(f.file, f.version, &facts).await?;
            tx.commit().await?;
            heard += 1;
        }
    }
    if heard + away > 0 {
        info!(files = heard, away, fingerprints = ears.fingerprints(), "read the audio of files");
    }
    Ok(heard)
}

/// Whether a file of the library can be looked at now (its disk is mounted): asked before a failed
/// reading is held against the file.
pub(crate) async fn is_there(file: &Path) -> bool {
    tokio::fs::metadata(file).await.is_ok_and(|m| m.is_file())
}

#[derive(Debug, thiserror::Error)]
pub enum HearPassError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Hearing(#[from] HearingError),
}

async fn output(cmd: Command, program: &Path) -> Result<String, HearingError> {
    Ok(String::from_utf8_lossy(&run(cmd, program).await?).into_owned())
}

async fn run(mut cmd: Command, program: &Path) -> Result<Vec<u8>, HearingError> {
    let out = cmd.stdin(Stdio::null()).kill_on_drop(true).output().await;
    printed(out.map_err(|e| HearingError::Program(program.display().to_string(), e))?)
}

/// What a program prints that is given `input`.
async fn fed(mut cmd: Command, program: &Path, input: Vec<u8>) -> Result<String, HearingError> {
    let failed = |e| HearingError::Program(program.display().to_string(), e);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = cmd.spawn().map_err(failed)?;
    let stdin = child.stdin.take();
    let feeding = async move {
        if let Some(mut stdin) = stdin {
            // It may have heard enough before the end; what it says of that comes from its exit.
            let _ = stdin.write_all(&input).await;
        }
    };
    let ((), out) = tokio::join!(feeding, child.wait_with_output());
    Ok(String::from_utf8_lossy(&printed(out.map_err(failed)?)?).into_owned())
}

fn printed(out: std::process::Output) -> Result<Vec<u8>, HearingError> {
    if out.status.success() {
        return Ok(out.stdout);
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(HearingError::File(said.lines().next().unwrap_or("it failed without saying why").to_owned()))
}

fn hex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut out = [0; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::a_song_away;

    /// As `loudness`'s test: an unmounted disk's files aren't remembered as unreadable.
    #[tokio::test]
    async fn a_file_that_is_away_is_read_when_it_is_back() {
        let (store, _dir, bring_back) = a_song_away().await;
        // A program that fails on every file.
        let ears = Ears::new("false", None);
        assert_eq!(hear_pass(&store, &ears, 1).await.unwrap(), 1, "the one that is there, behind the other");
        assert_eq!(hear_pass(&store, &ears, 1).await.unwrap(), 0, "remembered");
        bring_back();
        assert_eq!(hear_pass(&store, &ears, 1).await.unwrap(), 1, "back, and read");
    }

    /// A song in a longer file: the fingerprinter gets the song's own sound, and the lookup the song's own length.
    #[tokio::test]
    async fn a_part_of_a_file_is_fingerprinted_by_itself() {
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("skipped: no ffmpeg");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Untrue.wav");
        crate::testutil::wav_of(&file, 4000);
        let part = PlayedPart { start: DurationMs(1_000), end: Some(DurationMs(3_000)) };
        let samples = Ears::default().beginning(&file, part).await.unwrap();
        assert!((43_000..45_500).contains(&samples.len()), "two seconds of 11025 samples: {}", samples.len());

        let mut counts = Command::new("wc");
        counts.arg("-c");
        let said = fed(counts, Path::new("wc"), samples.clone()).await.unwrap();
        assert_eq!(said.trim(), samples.len().to_string());

        let said = r#"{"duration": 2.0, "fingerprint": "AQAA"}"#;
        assert_eq!(read_print(said, None).unwrap().seconds, 2);
        assert_eq!(read_print(said, Some(DurationMs(200_900))).unwrap().seconds, 200);
    }

    #[test]
    fn checksums_are_read_as_printed() {
        assert_eq!(hex32(&"0f".repeat(32)), Some([15; 32]));
        assert_eq!(hex32("0f"), None);
        assert_eq!(hex32(&"zz".repeat(32)), None);
    }

    #[tokio::test]
    async fn a_missing_program_is_not_the_files_fault() {
        let ears = Ears::new("/nonexistent/ffmpeg", None);
        assert!(matches!(ears.hash(Path::new("/tmp/x")).await, Err(HearingError::Program(..))));
    }
}
