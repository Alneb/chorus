//! A song played straight from an audio CD [G-485]. The decoder is given it as a WAV file that is never written:
//! a header, then the disc's own sound. It is read ahead on a thread of its own, as a drive needs seconds to start
//! turning and stumbles over scratches.

use std::fmt::Debug;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use symphonia::core::io::MediaSource;

use super::source::{Wait, Waits};

/// Bytes of one sector's sound, and sectors in a second: 44,100 times two samples of two bytes.
pub const SECTOR: usize = 2352;
pub const SECTORS_A_SECOND: u32 = 75;

/// Sectors asked for at once: the most every drive gives (64 KB).
pub(crate) const PIECE: u32 = 27;
/// Pieces held ahead: 20 seconds.
const AHEAD: usize = 56;
/// This many sectors in a row that can't be read, two seconds, are no scratch: the disc is out, or ruined.
pub(crate) const LOST: u32 = 2 * SECTORS_A_SECOND;
/// How often a read that waits looks whether it is still wanted.
const LOOK: Duration = Duration::from_millis(20);
const HEADER: usize = 44;

/// Whatever gives a disc's sound: a drive, or a made-up disc in a test.
pub trait Sectors: Send + Sync + Debug {
    /// `count` sectors from `from` on, all of them, as the disc has them: 16 bits, two channels, low byte first.
    fn read(&self, from: u32, count: u32) -> io::Result<Vec<u8>>;

    /// The same with all the patience there is, for a copy.
    fn read_well(&self, from: u32, count: u32) -> io::Result<Vec<u8>> {
        self.read(from, count)
    }

    /// Whether nothing plays from it: a drive that reads two places at once does neither well.
    fn is_idle(&self) -> bool {
        true
    }
}

/// Where a song lies on a disc.
#[derive(Debug, Clone)]
pub struct DiscSong {
    pub disc: Arc<dyn Sectors>,
    pub from: u32,
    pub sectors: u32,
}

impl PartialEq for DiscSong {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.disc, &other.disc) && (self.from, self.sectors) == (other.from, other.sectors)
    }
}

impl Eq for DiscSong {}

/// What stands before the sound in a WAV file.
fn header(sound: u32) -> [u8; HEADER] {
    const RATE: u32 = 44_100;
    let mut h = [0; HEADER];
    h[..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(sound + 36).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16_u32.to_le_bytes());
    // Plain samples, two channels.
    h[20..22].copy_from_slice(&1_u16.to_le_bytes());
    h[22..24].copy_from_slice(&2_u16.to_le_bytes());
    h[24..28].copy_from_slice(&RATE.to_le_bytes());
    h[28..32].copy_from_slice(&(RATE * 4).to_le_bytes());
    h[32..34].copy_from_slice(&4_u16.to_le_bytes());
    h[34..36].copy_from_slice(&16_u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..].copy_from_slice(&sound.to_le_bytes());
    h
}

/// A song's sound as it is read.
pub(super) struct DiscSound {
    song: DiscSong,
    header: [u8; HEADER],
    len: u64,
    pos: u64,
    waits: Waits,
    /// The piece that is being given out, and where in the file it begins.
    piece: (u64, Vec<u8>),
    /// The pieces after it; locked only because the decoder asks for something that can be shared.
    comes: Option<Mutex<Receiver<io::Result<Vec<u8>>>>>,
}

impl Debug for DiscSound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiscSound").field("song", &self.song).field("pos", &self.pos).finish_non_exhaustive()
    }
}

impl DiscSound {
    pub(super) fn new(song: &DiscSong, waits: Waits) -> io::Result<Self> {
        let sound = u32::try_from(SECTOR).ok().and_then(|s| song.sectors.checked_mul(s)).filter(|n| *n < u32::MAX - 36);
        let sound = sound.ok_or_else(|| io::Error::other("no song is that long"))?;
        Ok(Self {
            song: song.clone(),
            header: header(sound),
            len: HEADER as u64 + u64::from(sound),
            pos: 0,
            waits,
            piece: (0, Vec::new()),
            comes: None,
        })
    }

    /// Have the disc read from `sector` of the song on.
    fn start(&mut self, sector: u32) -> io::Result<()> {
        let (tell, comes) = sync_channel(AHEAD);
        let song = self.song.clone();
        std::thread::Builder::new().name("cd".into()).spawn(move || read_on(&song, sector, &tell))?;
        self.piece = (HEADER as u64 + u64::from(sector) * SECTOR as u64, Vec::new());
        self.comes = Some(Mutex::new(comes));
        Ok(())
    }

    fn next_piece(&mut self) -> io::Result<()> {
        let Some(comes) = &mut self.comes else { return Err(io::ErrorKind::UnexpectedEof.into()) };
        let comes = comes.get_mut().unwrap_or_else(PoisonError::into_inner);
        let new = loop {
            match comes.recv_timeout(LOOK) {
                Ok(new) => break new?,
                Err(RecvTimeoutError::Disconnected) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Err(RecvTimeoutError::Timeout) if (self.waits)() == Wait::NoMore => {
                    return Err(io::Error::other("the read was given up"));
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        };
        let begins = self.piece.0 + self.piece.1.len() as u64;
        self.piece = (begins, new);
        Ok(())
    }

    /// What is held at the place read from, if it is near enough to wait for.
    fn held(&self) -> Option<usize> {
        let into = usize::try_from(self.pos.checked_sub(self.piece.0)?).ok()?;
        let near = self.piece.1.len() + PIECE as usize * SECTOR * 2;
        (self.comes.is_some() && into <= near).then_some(into)
    }
}

/// Read the song from its `at`th sector to its end, or until nobody takes the pieces.
fn read_on(song: &DiscSong, mut at: u32, tell: &SyncSender<io::Result<Vec<u8>>>) {
    let mut lost = 0;
    while at < song.sectors {
        let count = PIECE.min(song.sectors - at);
        let piece = song.disc.read(song.from + at, count).or_else(|e| {
            tracing::debug!(sector = song.from + at, "a piece of the disc can't be read whole: {e}");
            one_by_one(song, at, count, &mut lost)
        });
        let failed = piece.is_err();
        if tell.send(piece).is_err() || failed {
            return;
        }
        at += count;
    }
}

/// A piece with a scratch in it: what can be read, and silence for the rest.
fn one_by_one(song: &DiscSong, at: u32, count: u32, lost: &mut u32) -> io::Result<Vec<u8>> {
    let mut piece = Vec::with_capacity(count as usize * SECTOR);
    for sector in at..at + count {
        match song.disc.read(song.from + sector, 1) {
            Ok(sound) => {
                *lost = 0;
                piece.extend(sound);
            }
            Err(e) => {
                *lost += 1;
                if *lost >= LOST {
                    return Err(e);
                }
                piece.resize(piece.len() + SECTOR, 0);
            }
        }
    }
    Ok(piece)
}

impl Read for DiscSound {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.len {
            return Ok(0);
        }
        let from = match usize::try_from(self.pos) {
            Ok(at) if at < HEADER => &self.header[at..],
            _ => {
                if self.held().is_none() {
                    let sector = (self.pos - HEADER as u64) / SECTOR as u64;
                    self.start(u32::try_from(sector).map_err(io::Error::other)?)?;
                }
                loop {
                    let into = usize::try_from(self.pos - self.piece.0).map_err(io::Error::other)?;
                    if into < self.piece.1.len() {
                        break &self.piece.1[into..];
                    }
                    self.next_piece()?;
                }
            }
        };
        let n = from.len().min(buf.len());
        buf[..n].copy_from_slice(&from[..n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for DiscSound {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let to = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.len.checked_add_signed(n),
            SeekFrom::Current(n) => self.pos.checked_add_signed(n),
        };
        self.pos = to.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.pos)
    }
}

impl MediaSource for DiscSound {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use super::super::decode::TrackDecoder;
    use super::*;

    /// A disc whose every sector is made of its number, with `scratched` ones that can't be read.
    #[derive(Debug, Default)]
    struct MadeUp {
        scratched: Range<u32>,
        asked: Mutex<Vec<u32>>,
    }

    impl Sectors for MadeUp {
        fn read(&self, from: u32, count: u32) -> io::Result<Vec<u8>> {
            self.asked.lock().unwrap().push(from);
            if (from..from + count).any(|s| self.scratched.contains(&s)) {
                return Err(io::Error::other("a scratch"));
            }
            Ok((from..from + count).flat_map(sector).collect())
        }
    }

    fn sector(n: u32) -> Vec<u8> {
        vec![u8::try_from(n % 250).unwrap() + 1; SECTOR]
    }

    fn sound(disc: MadeUp, sectors: u32) -> DiscSound {
        let song = DiscSong { disc: Arc::new(disc), from: 1000, sectors };
        DiscSound::new(&song, Arc::new(|| Wait::Quietly)).unwrap()
    }

    #[test]
    fn a_song_is_a_wav_file_the_decoder_opens() {
        let decoder = TrackDecoder::open(Box::new(sound(MadeUp::default(), 150)), Some("wav")).unwrap();
        assert_eq!(decoder.seconds(), Some(2));
    }

    #[test]
    fn it_is_read_whole_and_from_any_place() {
        let mut s = sound(MadeUp::default(), 100);
        let mut all = Vec::new();
        s.read_to_end(&mut all).unwrap();
        assert_eq!(all.len(), HEADER + 100 * SECTOR);
        assert!(all[HEADER..] == (1000..1100).flat_map(sector).collect::<Vec<_>>());

        for at in [HEADER + 60 * SECTOR + 7, HEADER + 3, 0, HEADER + 99 * SECTOR] {
            s.seek(SeekFrom::Start(at as u64)).unwrap();
            let mut some = [0; 40];
            s.read_exact(&mut some).unwrap();
            assert!(some == all[at..at + 40], "at {at}");
        }
    }

    #[test]
    fn a_scratch_is_silence_and_the_song_goes_on() {
        let mut s = sound(MadeUp { scratched: 1030..1033, ..MadeUp::default() }, 60);
        let mut all = Vec::new();
        s.read_to_end(&mut all).unwrap();
        let of = |n: usize| &all[HEADER + n * SECTOR..HEADER + (n + 1) * SECTOR];
        assert!(of(29) == sector(1029) && of(33) == sector(1033));
        assert!((30..33).all(|n| of(n).iter().all(|b| *b == 0)));
    }

    #[test]
    fn a_disc_that_was_taken_out_is_no_scratch() {
        let mut s = sound(MadeUp { scratched: 1010..9999, ..MadeUp::default() }, 6000);
        assert!(s.read_to_end(&mut Vec::new()).is_err());
    }

    #[test]
    fn a_read_nobody_waits_for_is_given_up() {
        #[derive(Debug)]
        struct Slow;
        impl Sectors for Slow {
            fn read(&self, _: u32, _: u32) -> io::Result<Vec<u8>> {
                std::thread::sleep(Duration::from_secs(2));
                Err(io::Error::other("too late"))
            }
        }
        let song = DiscSong { disc: Arc::new(Slow), from: 0, sectors: 100 };
        let mut s = DiscSound::new(&song, Arc::new(|| Wait::NoMore)).unwrap();
        s.seek(SeekFrom::Start(HEADER as u64)).unwrap();
        let begun = std::time::Instant::now();
        assert!(s.read(&mut [0; 8]).is_err());
        assert!(begun.elapsed() < Duration::from_secs(1));
    }
}
