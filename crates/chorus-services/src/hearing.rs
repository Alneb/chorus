//! Reading what a file's audio is [G-017] (docs/design/FINGERPRINTS.md): a checksum of its encoded
//! packets by ffmpeg, and a Chromaprint fingerprint by `fpcalc`. Files are only read.
//!
//! The checksum is of the packets as stored, not of decoded samples: it takes no decoding, it is
//! the same whatever the tags, and it differs for a re-encode. "The same recording in another
//! encoding" is the fingerprint's question.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use chorus_metadata::hearing::AudioPrint;
use chorus_store::{AudioFacts, Store, StoreError};
use serde::Deserialize;
use tokio::process::Command;
use tracing::{info, warn};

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
    pub async fn print(&self, file: &Path) -> Result<AudioPrint, HearingError> {
        let fpcalc = self.fpcalc.as_ref().ok_or_else(|| HearingError::File("no fingerprinter is configured".into()))?;
        let mut cmd = Command::new(fpcalc);
        cmd.arg("-json").arg(file);
        let read: FpcalcText = serde_json::from_str(&output(cmd, fpcalc).await?)
            .map_err(|e| HearingError::File(format!("unreadable fpcalc output: {e}")))?;
        let seconds = std::time::Duration::try_from_secs_f64(read.duration)
            .ok()
            .and_then(|d| u32::try_from(d.as_secs()).ok())
            .ok_or_else(|| HearingError::File("fpcalc gave no usable length".into()))?;
        Ok(AudioPrint { seconds, fingerprint: read.fingerprint })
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

async fn output(mut cmd: Command, program: &Path) -> Result<String, HearingError> {
    let out = cmd
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| HearingError::Program(program.display().to_string(), e))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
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
    use chorus_domain::path::LibRoot;
    use chorus_store::testutil::store_with_lib;

    use super::*;
    use crate::scanner::Scanner;
    use crate::testutil::wav;

    /// As `loudness`'s test: an unmounted disk's files aren't remembered as unreadable.
    #[tokio::test]
    async fn a_file_that_is_away_is_read_when_it_is_back() {
        let (store, dir) = store_with_lib().await;
        let lib = dir.path().join("lib");
        for song in ["Music/A/1.wav", "Music/A/2.wav"] {
            wav(&lib.join(song));
        }
        Scanner::new(store.clone(), LibRoot::new(&lib).unwrap()).scan().await.unwrap();
        std::fs::rename(lib.join("Music/A/1.wav"), dir.path().join("away.wav")).unwrap();
        // A program that fails on every file.
        let ears = Ears::new("false", None);
        assert_eq!(hear_pass(&store, &ears, 1).await.unwrap(), 1, "the one that is there, behind the other");
        assert_eq!(hear_pass(&store, &ears, 1).await.unwrap(), 0, "remembered");
        std::fs::rename(dir.path().join("away.wav"), lib.join("Music/A/1.wav")).unwrap();
        assert_eq!(hear_pass(&store, &ears, 1).await.unwrap(), 1, "back, and read");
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
