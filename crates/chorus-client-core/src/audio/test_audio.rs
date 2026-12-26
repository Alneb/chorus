//! Test audio made with ffmpeg at test time (no binary fixtures in the repo): a 440 Hz sine of a
//! known length, whole or cut at a sample into two files. ffmpeg is required; a missing ffmpeg
//! fails the test loudly rather than skipping it.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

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
        // As YouTube sends them: Opus in WebM, AAC in pieces.
        "webm" => &["-c:a", "libopus", "-b:a", "128k"],
        "m4a" => &["-c:a", "aac", "-b:a", "128k", "-movflags", "frag_keyframe+empty_moov+default_base_moof"],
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

/// A server of one file whose connection goes dead.
#[derive(Debug)]
pub struct Stalling {
    pub url: String,
    /// How often it was asked.
    pub asked: Arc<AtomicUsize>,
    /// Lets it go on.
    pub go: Arc<AtomicBool>,
}

/// Serves `bytes` by range. An answer that begins before the byte `until` stops there and stays silent, without
/// closing, for as long as `go` doesn't say otherwise.
///
/// # Panics
/// When no port can be listened on.
pub fn stalling(bytes: Vec<u8>, until: usize) -> Stalling {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap_or_else(|e| panic!("no port to listen on: {e}"));
    let at = listener.local_addr().unwrap_or_else(|e| panic!("a port without an address: {e}"));
    let url = format!("http://{at}/a.wav");
    let (asked, go) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
    let (seen, goes, bytes) = (asked.clone(), go.clone(), Arc::new(bytes));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            seen.fetch_add(1, Ordering::SeqCst);
            let (bytes, goes) = (bytes.clone(), goes.clone());
            // Whoever asked may be gone: no matter.
            std::thread::spawn(move || answer(stream, &bytes, until, &goes).ok());
        }
    });
    Stalling { url, asked, go }
}

fn answer(mut stream: TcpStream, bytes: &[u8], until: usize, go: &AtomicBool) -> std::io::Result<()> {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte)?;
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).to_lowercase();
    let from = head.split("range: bytes=").nth(1).and_then(|r| r.split('-').next()?.parse().ok()).unwrap_or(0);
    let whole = bytes.len();
    write!(
        stream,
        "HTTP/1.1 206 Partial Content\r\ncontent-range: bytes {from}-{}/{whole}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        whole - 1,
        whole - from,
    )?;
    let stop = if from < until { until } else { whole };
    stream.write_all(&bytes[from..stop])?;
    while stop < whole && !go.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
    }
    stream.write_all(&bytes[stop..])
}
