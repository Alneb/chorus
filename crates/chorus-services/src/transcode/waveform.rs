//! How loud a song is along its length, for the players' position bar [G-344]. Measured when a
//! player first asks (a few seconds of decoding), then kept beside the transcodes.

use std::path::Path;
use std::process::Stdio;

use chorus_domain::waveform::{LEVELS, levels};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

use super::{SourceKey, TranscodeError, Transcoder, hit};
use crate::disk_cache;

/// Enough to hear where a song is loud, and quick to decode.
const RATE: &str = "8000";
/// One loudness reading: a tenth of a second of 16-bit samples.
const WINDOW: usize = 800 * 2;

impl Transcoder {
    pub async fn waveform(&self, file: &Path, key: SourceKey<'_>) -> Result<Vec<u8>, TranscodeError> {
        let entry = self.entry(key, &["waveform", "1"], "wave");
        if let Some(done) = hit(entry.clone()) {
            return tokio::fs::read(done).await.map_err(TranscodeError::Cache);
        }
        let mut child = Command::new(&self.ffmpeg)
            .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-threads", "1", "-i"])
            .arg(file)
            .args(["-map", "0:a:0", "-vn", "-ac", "1", "-ar", RATE, "-f", "s16le", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| TranscodeError::Spawn { ffmpeg: self.ffmpeg.display().to_string(), source: e })?;
        let heard = match child.stdout.take() {
            Some(out) => windows(out).await.map_err(TranscodeError::Cache)?,
            None => Vec::new(),
        };
        // A file that stops decoding halfway would show a song that ends too early: don't keep it.
        if !child.wait().await.is_ok_and(|s| s.success()) {
            return Ok(Vec::new());
        }
        let levels = levels(&heard, heard.len());
        let part = disk_cache::Part::of(&entry);
        tokio::fs::write(&part.0, &levels).await.map_err(TranscodeError::Cache)?;
        tokio::fs::rename(&part.0, &entry).await.map_err(TranscodeError::Cache)?;
        self.budget.added(LEVELS as u64).await;
        Ok(levels)
    }
}

/// The loudness (root mean square) of each [`WINDOW`]. Read as it comes: a long mix never sits in memory.
async fn windows(mut pcm: impl AsyncRead + Unpin) -> std::io::Result<Vec<f64>> {
    let mut out = Vec::new();
    let mut buf = [0_u8; WINDOW];
    loop {
        let mut filled = 0;
        while filled < WINDOW {
            match pcm.read(&mut buf[filled..]).await? {
                0 => break,
                n => filled += n,
            }
        }
        let (samples, _) = buf[..filled].as_chunks::<2>();
        if samples.is_empty() {
            return Ok(out);
        }
        let (sum, n) = samples.iter().fold((0.0, 0.0), |(sum, n), s| {
            let v = f64::from(i16::from_le_bytes(*s));
            (v.mul_add(v, sum), n + 1.0)
        });
        out.push(f64::sqrt(sum / n));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn loud_and_quiet_parts_show_and_short_songs_fill_the_bar() {
        // Ten quiet windows, then ten loud ones, and a cut-off last sample.
        let mut pcm: Vec<u8> = Vec::new();
        for v in [1_000_i16, 10_000] {
            pcm.extend(v.to_le_bytes().repeat(8_000));
        }
        pcm.push(1);
        let l = levels(&windows(pcm.as_slice()).await.unwrap(), 20);
        assert_eq!((l.len(), l[0], l[LEVELS - 1]), (LEVELS, 10, 100));
    }
}
