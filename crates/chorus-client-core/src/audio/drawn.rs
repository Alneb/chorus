//! The waveform of a stream that no server has: the app fetches it from the streaming service itself, and holds only
//! some of it at a time. It is measured as it is read ahead, on a thread of its own, so its picture grows a little
//! before the song does.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use chorus_domain::waveform;
use symphonia::core::io::MediaSource;

use super::decode::TrackDecoder;

/// Loudness readings of a second.
const A_SECOND: u32 = 10;
/// A sample at full scale, as the readings count.
const FULL: f64 = 32_768.0;

/// What was measured so far.
#[derive(Debug, Default)]
struct Heard {
    /// The loudness of each tenth of a second.
    readings: Vec<f64>,
    /// How many there will be, where the song says how long it is.
    all: Option<usize>,
    /// Else judged by its bytes: those read, of how many.
    read: u64,
    whole: Option<u64>,
}

impl Heard {
    /// How many readings the whole song has, about.
    fn all(&self) -> usize {
        let here = self.readings.len();
        let judged = || {
            let whole = u128::from(self.whole?) * here as u128;
            usize::try_from(whole.checked_div(self.read.into())?).ok()
        };
        self.all.or_else(judged).unwrap_or(here)
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Drawn(Arc<Mutex<Heard>>);

impl Drawn {
    /// As [`waveform::levels`]; what wasn't read yet is 0.
    pub(super) fn levels(&self) -> Vec<u8> {
        let h = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        waveform::levels(&h.readings, h.all())
    }

    fn change(&self, how: impl FnOnce(&mut Heard)) {
        how(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

/// The song's bytes to whoever measures them, each once and in order.
pub(super) struct Pen {
    to: Sender<Vec<u8>>,
    /// The byte that is wanted next.
    at: u64,
}

impl Pen {
    /// `bytes` of the song from `from` on. After a jump ahead nothing is measured until they join on.
    pub(super) fn give(&mut self, from: u64, bytes: &[u8]) {
        let Some(new) = self.at.checked_sub(from).and_then(|had| bytes.get(usize::try_from(had).ok()?..)) else {
            return;
        };
        if !new.is_empty() {
            self.at += new.len() as u64;
            // Whoever measured may have given up on it.
            let _ = self.to.send(new.to_vec());
        }
    }
}

/// Measure a song of `whole` bytes that the pen is given, until that is dropped.
pub(super) fn begin(extension: Option<String>, whole: Option<u64>) -> io::Result<(Pen, Drawn)> {
    let (to, from) = channel();
    let drawn = Drawn::default();
    drawn.change(|h| h.whole = whole);
    let told = drawn.clone();
    let bytes = Bytes { from: Mutex::new(from), piece: Vec::new(), at: 0, told: drawn.clone() };
    let work = move || {
        if let Err(e) = measure(bytes, extension.as_deref(), &told) {
            tracing::debug!(error = %e, "a stream can't be drawn");
        }
    };
    std::thread::Builder::new().name("chorus-audio-draw".into()).spawn(work)?;
    Ok((Pen { to, at: 0 }, drawn))
}

fn measure(bytes: Bytes, extension: Option<&str>, drawn: &Drawn) -> Result<(), super::decode::DecodeError> {
    let mut song = TrackDecoder::open(Box::new(bytes), extension)?;
    let all = song.seconds().and_then(|s| usize::try_from(s * u64::from(A_SECOND)).ok());
    drawn.change(|h| h.all = all);
    let spec = song.spec();
    let window = (spec.rate / A_SECOND) as usize * spec.channels;
    let (mut sum, mut n) = (0.0, 0_u32);
    while let Some(block) = song.next_block()? {
        for sample in block {
            sum += f64::from(*sample).powi(2);
            n += 1;
            if n as usize >= window {
                let reading = f64::sqrt(sum / f64::from(n)) * FULL;
                drawn.change(|h| h.readings.push(reading));
                (sum, n) = (0.0, 0);
            }
        }
    }
    Ok(())
}

/// The bytes as they come, once from front to back.
struct Bytes {
    /// Behind a lock only because a [`MediaSource`] is shared between threads by its type.
    from: Mutex<Receiver<Vec<u8>>>,
    piece: Vec<u8>,
    at: usize,
    told: Drawn,
}

impl Read for Bytes {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.at == self.piece.len() {
            let Ok(next) = self.from.get_mut().unwrap_or_else(PoisonError::into_inner).recv() else { return Ok(0) };
            self.told.change(|h| h.read += next.len() as u64);
            (self.piece, self.at) = (next, 0);
        }
        let n = buf.len().min(self.piece.len() - self.at);
        buf[..n].copy_from_slice(&self.piece[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl Seek for Bytes {
    fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

impl MediaSource for Bytes {
    fn is_seekable(&self) -> bool {
        false
    }

    fn byte_len(&self) -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::audio::test_audio::{RATE, sine};

    fn until(what: &str, is: impl Fn() -> bool) {
        let begun = Instant::now();
        while !is() {
            assert!(begun.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// In what YouTube sends, and in others: with the first half of its bytes about half of it is drawn.
    #[test]
    fn it_grows_with_what_is_read() {
        let dir = tempfile::tempdir().unwrap();
        for ext in ["webm", "m4a", "flac"] {
            let bytes = std::fs::read(sine(dir.path(), "song", ext, 0, u64::from(RATE) * 20)).unwrap();
            let (mut pen, drawn) = begin(Some(ext.to_owned()), Some(bytes.len() as u64)).unwrap();
            assert_eq!(drawn.levels(), [0u8; 0]);
            let half = bytes.len() / 2;
            pen.give(0, &bytes[..half]);
            let filled = || drawn.levels().iter().filter(|l| **l > 0).count();
            until(&format!("{ext}: half is drawn"), || filled() > 60);
            std::thread::sleep(Duration::from_millis(200));
            assert!(filled() < 140, "{ext}: {}", filled());
            // A jump ahead leaves it as it is; read over again, only what is new counts.
            pen.give(bytes.len() as u64 - 10, &bytes[bytes.len() - 10..]);
            pen.give(half as u64 - 100, &bytes[half - 100..]);
            drop(pen);
            until(&format!("{ext}: all of it is drawn"), || filled() > 196);
        }
    }

    #[test]
    fn what_is_no_music_draws_nothing() {
        let (mut pen, drawn) = begin(None, None).unwrap();
        pen.give(0, &vec![7; 100_000]);
        drop(pen);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(drawn.levels(), [0u8; 0]);
    }
}
