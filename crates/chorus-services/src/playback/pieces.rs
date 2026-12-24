//! A converted song in short pieces (HLS), so an app can jump in it before the whole is made.
//!
//! One transcode serves them all: a piece is cut out of it, or out of its part while it is being made. That
//! works because chorus's MP3 has a constant bit rate: where a frame begins follows from its number, give or take
//! the one byte the encoder pads with. Decoded one after another the pieces are the song, sample by sample.

use std::io;

use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::mpsc;

use super::Planned;

/// How long a piece is.
const PIECE_MS: u64 = 10_000;
/// A rest shorter than this belongs to the piece before it.
const REST_MS: u64 = 2_000;

/// The lengths of the pieces of a song of `duration_ms`, in order. Never empty.
pub fn lengths(duration_ms: u64) -> Vec<u64> {
    let before = duration_ms.saturating_sub(REST_MS) / PIECE_MS;
    let mut all: Vec<u64> = (0..before).map(|_| PIECE_MS).collect();
    all.push((duration_ms - before * PIECE_MS).max(1));
    all
}

/// Piece `n` of the planned MP3 of a song of `duration_ms`; the last goes on to the song's real end. `None`: there is
/// no such piece, or what was planned is no MP3 to cut.
pub async fn cut(planned: Planned, duration_ms: u64, n: usize) -> io::Result<Option<Vec<u8>>> {
    let count = lengths(duration_ms).len();
    let from = match planned {
        Planned::File { path, .. } => Origin::File(tokio::fs::File::open(path).await?),
        Planned::Live { rx, .. } => Origin::Live(rx),
        Planned::Remote(..) => return Ok(None),
    };
    if n >= count {
        return Ok(None);
    }
    let mut audio = Audio { from, held: Vec::new() };
    audio.skip_tag().await?;
    audio.fill(4).await?;
    let Some(kind) = Frames::of(&audio.held) else { return Ok(None) };
    let first = kind.first_of(n);
    let start = kind.offset(first);
    audio.skip(start).await?;
    let mut out = stamp(kind.ticks(first));
    if n + 1 == count {
        while audio.more().await? {}
        // The song may be shorter than its length says.
        let begin = if audio.held.len() < 4 { audio.held.len() } else { kind.near(&audio.held, 0)? };
        out.extend_from_slice(&audio.held[begin..]);
        return Ok(Some(out));
    }
    let size = usize::try_from(kind.offset(kind.first_of(n + 1)) - start).map_err(io::Error::other)?;
    audio.fill(size + 5).await?;
    let held = &audio.held;
    let begin = if held.len() < 4 { held.len() } else { kind.near(held, 0)? };
    let end = if held.len() < size + 5 { held.len() } else { kind.near(held, size)? };
    out.extend_from_slice(&held[begin..end]);
    Ok(Some(out))
}

/// The bytes of a transcode, whole or in the making.
enum Origin {
    File(tokio::fs::File),
    Live(mpsc::Receiver<io::Result<Vec<u8>>>),
}

struct Audio {
    from: Origin,
    /// Read and not used yet.
    held: Vec<u8>,
}

impl Audio {
    /// Read on. `false` at the end.
    async fn more(&mut self) -> io::Result<bool> {
        match &mut self.from {
            Origin::File(f) => Ok(f.take(64 * 1024).read_to_end(&mut self.held).await? > 0),
            Origin::Live(rx) => match rx.recv().await {
                Some(piece) => {
                    self.held.extend_from_slice(&piece?);
                    Ok(true)
                }
                None => Ok(false),
            },
        }
    }

    /// Hold at least `n` bytes, or all there are.
    async fn fill(&mut self, n: usize) -> io::Result<()> {
        while self.held.len() < n && self.more().await? {}
        Ok(())
    }

    async fn skip(&mut self, mut n: u64) -> io::Result<()> {
        loop {
            let here = usize::try_from(n).unwrap_or(usize::MAX).min(self.held.len());
            self.held.drain(..here);
            n -= here as u64;
            if n == 0 {
                return Ok(());
            }
            if let Origin::File(f) = &mut self.from {
                f.seek(io::SeekFrom::Current(i64::try_from(n).map_err(io::Error::other)?)).await?;
                return Ok(());
            }
            if !self.more().await? {
                return Ok(());
            }
        }
    }

    /// Past the ID3 tag ffmpeg begins with.
    async fn skip_tag(&mut self) -> io::Result<()> {
        self.fill(10).await?;
        let size = match *self.held.as_slice() {
            [b'I', b'D', b'3', _, _, _, a, b, c, d, ..] => {
                10 + [a, b, c, d].iter().fold(0, |n, byte| (n << 7) | u64::from(byte & 0x7f))
            }
            _ => 0,
        };
        self.skip(size).await
    }
}

/// The frames of an MP3 with a constant bit rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Frames {
    /// What every frame's header has the same: all up to the sample rate.
    header: u32,
    /// Samples in a second, and in a frame.
    rate: u64,
    samples: u64,
    bits_per_second: u64,
}

/// The bits of [`Frames::header`]: sync, version, layer, protection, bit rate, sample rate.
const SAME: u32 = 0xffff_fc00;

fn header(at: &[u8]) -> Option<u32> {
    at.first_chunk().map(|b| u32::from_be_bytes(*b))
}

impl Frames {
    /// Read from the first frame's header.
    fn of(first: &[u8]) -> Option<Self> {
        const MPEG1: [u64; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
        const MPEG2: [u64; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
        let h = header(first)?;
        let bits = |shift: u32, mask: u32| ((h >> shift) & mask) as usize;
        // Sync, and layer III.
        if h >> 21 != 0x7ff || bits(17, 3) != 1 {
            return None;
        }
        let (kbps, samples, slower) = match bits(19, 3) {
            3 => (MPEG1, 1_152, 1),
            2 => (MPEG2, 576, 2),
            0 => (MPEG2, 576, 4),
            _ => return None,
        };
        let rate = [44_100, 48_000, 32_000].get(bits(10, 3))? / slower;
        let bits_per_second = kbps.get(bits(12, 15)).filter(|k| **k > 0)? * 1_000;
        Some(Self { header: h & SAME, rate, samples, bits_per_second })
    }

    /// The first frame of piece `n`.
    fn first_of(self, n: usize) -> u64 {
        (n as u64 * PIECE_MS * self.rate).div_ceil(self.samples * 1_000)
    }

    /// Where frame `k` begins, at most one byte too early.
    fn offset(self, k: u64) -> u64 {
        k * self.samples * self.bits_per_second / (8 * self.rate)
    }

    /// When frame `k` plays, on the 90 kHz clock of HLS (33 bits).
    fn ticks(self, k: u64) -> u64 {
        (k * self.samples * 90_000 / self.rate) & ((1 << 33) - 1)
    }

    /// The frame that begins at `at` or the byte after.
    fn near(self, bytes: &[u8], at: usize) -> io::Result<usize> {
        let begins = |i: &usize| bytes.get(*i..).and_then(header).is_some_and(|h| h & SAME == self.header);
        [at, at + 1].into_iter().find(begins).ok_or_else(|| io::Error::other("the MP3 can't be cut there"))
    }
}

/// The tag a piece of plain audio begins with in HLS: when it plays.
fn stamp(ticks: u64) -> Vec<u8> {
    const OWNER: &[u8] = b"com.apple.streaming.transportStreamTimestamp\0";
    // Sizes under 128 are written the same in ID3's seven-bit bytes.
    const BODY: u8 = 45 + 8;
    let mut tag = vec![b'I', b'D', b'3', 4, 0, 0, 0, 0, 0, BODY + 10];
    tag.extend_from_slice(&[b'P', b'R', b'I', b'V', 0, 0, 0, BODY, 0, 0]);
    tag.extend_from_slice(OWNER);
    tag.extend_from_slice(&ticks.to_be_bytes());
    tag
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 128 kbit/s at 44.1 kHz as LAME writes it: 417 bytes a frame, one more where the rounding needs it.
    fn song(frames: u64) -> Vec<u8> {
        let mut out = vec![b'I', b'D', b'3', 4, 0, 0, 0, 0, 0, 3, 1, 2, 3];
        let begin = |k: u64| (k * 144 * 128_000).div_ceil(44_100);
        for k in 0..frames {
            let size = usize::try_from(begin(k + 1) - begin(k)).unwrap();
            let padded = if size == 418 { 2 } else { 0 };
            let mut frame = vec![0xff, 0xfb, 0x90 | padded, 0x44];
            frame.extend(k.to_be_bytes());
            frame.resize(size, 7);
            out.extend(frame);
        }
        out
    }

    fn live(song: &[u8]) -> Planned {
        let (tx, rx) = mpsc::channel(10_000);
        for piece in song.chunks(1_000) {
            tx.try_send(Ok(piece.to_vec())).unwrap();
        }
        Planned::Live { rx, content_type: "audio/mpeg", watch: None }
    }

    #[test]
    fn a_short_rest_joins_the_piece_before() {
        assert_eq!(lengths(0), [1]);
        assert_eq!(lengths(9_000), [9_000]);
        assert_eq!(lengths(11_999), [11_999]);
        assert_eq!(lengths(12_000), [10_000, 2_000]);
        assert_eq!(lengths(35_500), [10_000, 10_000, 10_000, 5_500]);
    }

    #[tokio::test]
    async fn the_pieces_together_are_the_song() {
        // 31.3 seconds; its row says 33, 25 and 90.
        let song = song(1_200);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.mp3");
        std::fs::write(&path, &song).unwrap();
        for ms in [33_000, 25_000, 90_000] {
            let (mut read, mut followed) = (Vec::new(), Vec::new());
            for n in 0..lengths(ms).len() {
                let file = Planned::File { path: path.clone(), content_type: None };
                let piece = cut(file, ms, n).await.unwrap().unwrap();
                assert_eq!(&piece[..3], b"ID3");
                read.extend_from_slice(&piece[73..]);
                followed.extend_from_slice(&cut(live(&song), ms, n).await.unwrap().unwrap()[73..]);
            }
            assert!(read == song[13..], "{ms} ms from the file");
            assert!(followed == song[13..], "{ms} ms while it is made");
        }
    }

    #[tokio::test]
    async fn a_piece_says_when_it_plays() {
        let piece = cut(live(&song(1_200)), 33_000, 1).await.unwrap().unwrap();
        // Frame 383 is the first after ten seconds.
        assert_eq!(piece[65..73], (383_u64 * 1_152 * 90_000 / 44_100).to_be_bytes());
        assert_eq!(piece[77..85], 383_u64.to_be_bytes());
    }

    #[tokio::test]
    async fn what_is_no_piece_is_none() {
        assert!(cut(live(&song(1_200)), 33_000, 4).await.unwrap().is_none(), "past the end");
        assert!(cut(live(b"OggS, not an MP3"), 33_000, 0).await.unwrap().is_none());
        let (tx, rx) = mpsc::channel(4);
        tx.try_send(Ok(song(100))).unwrap();
        tx.try_send(Err(io::Error::other("broke off"))).unwrap();
        let broken = Planned::Live { rx, content_type: "audio/mpeg", watch: None };
        assert!(cut(broken, 33_000, 0).await.is_err(), "a cut transcode is not taken for a piece");
    }
}
