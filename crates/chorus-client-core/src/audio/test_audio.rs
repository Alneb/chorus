//! Test audio made with ffmpeg at test time (no binary fixtures in the repo): a 440 Hz sine of a
//! known length, whole or cut at a sample into two files. ffmpeg is required; a missing ffmpeg
//! fails the test loudly rather than skipping it.

use std::path::{Path, PathBuf};
use std::process::Command;

pub const RATE: u32 = 48_000;
pub const AMPLITUDE: f32 = 0.5;
pub const FREQ: f32 = 440.0;

/// The ideal signal at frame `n` (both channels carry it).
pub fn ideal(n: u64) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let t = n as f64 / f64::from(RATE);
    #[allow(clippy::cast_possible_truncation)]
    let v = (f64::from(AMPLITUDE) * (2.0 * std::f64::consts::PI * f64::from(FREQ) * t).sin()) as f32;
    v
}

/// The codec arguments for a file extension.
fn codec(ext: &str) -> &'static [&'static str] {
    match ext {
        "opus" => &["-c:a", "libopus", "-b:a", "160k"],
        "ogg" => &["-c:a", "libvorbis", "-q:a", "6"],
        "mp3" => &["-c:a", "libmp3lame", "-b:a", "256k"],
        "flac" => &["-c:a", "flac"],
        "wav" => &["-c:a", "pcm_s16le"],
        other => panic!("no test codec for .{other}"),
    }
}

/// Frames `[from, to)` of the sine, stereo, encoded by extension.
///
/// # Panics
/// Without ffmpeg (or its encoder for `ext`), or for an extension with no test codec: a test
/// helper fails loudly rather than skip.
pub fn sine(dir: &Path, name: &str, ext: &str, from: u64, to: u64) -> PathBuf {
    let path = dir.join(format!("{name}.{ext}"));
    let src = format!("aevalsrc={AMPLITUDE}*sin(2*PI*{FREQ}*t)|{AMPLITUDE}*sin(2*PI*{FREQ}*t):s={RATE}:d=60");
    let trim = format!("atrim=start_sample={from}:end_sample={to},asetpts=PTS-STARTPTS");
    let out = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", &src, "-af", &trim])
        .args(codec(ext))
        .arg(&path)
        .output()
        .unwrap_or_else(|e| panic!("ffmpeg is needed for the audio tests: {e}"));
    assert!(out.status.success(), "ffmpeg failed: {}", String::from_utf8_lossy(&out.stderr));
    path
}

/// The worst distance from the ideal sine over all frames of interleaved stereo (channel 0), its
/// first frame being frame `first` of the signal.
pub fn max_error(stereo: &[f32], first: u64) -> f32 {
    stereo.as_chunks::<2>().0.iter().zip(first..).map(|(f, n)| (f[0] - ideal(n)).abs()).fold(0.0, f32::max)
}
