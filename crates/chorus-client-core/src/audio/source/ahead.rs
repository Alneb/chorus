//! Reading ahead (docs/design/READ-AHEAD.md): a stream is read on a thread of its own into a window of its bytes, so
//! a song goes on when the network doesn't, and a read that waits can be called away.

use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use symphonia::core::io::MediaSource;

use super::super::drawn::Pen;
use super::super::sound::Held;
use super::{GIVEN_UP, HttpSource, Wait, Waits, nothing_left};

const NO_RANGE: &str = "the server doesn't support Range";
const STOPPED: &str = "the reading thread stopped";

const KB: u64 = 1024;
/// How much music is held ahead of the song that plays, and the bytes that may take.
const AHEAD_SECONDS: u64 = 120;
const MOST: u64 = 16 * 1024 * KB;
/// Where the bitrate isn't known.
const UNSURE: u64 = 4 * 1024 * KB;
/// Of a song that doesn't play yet: its start is all a gapless join needs.
const NOT_YET: u64 = 1024 * KB;
/// A song plays once this much was read after it was opened.
const PLAYS: u64 = 128 * KB;
/// Kept behind, for a small step back.
const BEHIND: u64 = 1024 * KB;
/// The first bytes stay: a container may look at its end first and come back.
const HEAD: usize = 256 * 1024;
/// Past the window by no more than this, the reader is nearly there: waiting is quicker than asking anew,
/// unless nothing comes for so long.
const NEAR: u64 = 256 * KB;
const NEARLY: Duration = Duration::from_secs(1);

/// How long the stream is tried again once its bytes have run out.
const PATIENCE: Duration = Duration::from_secs(15);
/// After the music stopped for want of bytes, it goes on with this much held, not with the first scrap.
const RESUMES_SECONDS: u64 = 5;

/// How often a read that waits looks whether it is still wanted.
const LOOK: Duration = Duration::from_millis(10);
/// Asked of the stream at once, at most; the window is made of pieces of this size.
const PIECE: usize = 64 * 1024;

/// The byte a seek from `pos` goes to.
fn target(to: SeekFrom, pos: u64, len: Option<u64>) -> io::Result<u64> {
    match to {
        SeekFrom::Start(p) => Some(p),
        SeekFrom::Current(d) => pos.checked_add_signed(d),
        SeekFrom::End(d) => len.and_then(|l| l.checked_add_signed(d)),
    }
    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek out of range"))
}

fn end((start, bytes): &(u64, Vec<u8>)) -> u64 {
    start + bytes.len() as u64
}

/// What is held of a stream, and how its reader stands.
struct Window {
    /// The first bytes, unbroken from 0.
    head: Vec<u8>,
    /// Unbroken up to `read_at`, each with the place of its first byte.
    pieces: VecDeque<(u64, Vec<u8>)>,
    /// Where the reader reads next.
    read_at: u64,
    /// Where the decoder reads next, and since when it waits for that without a byte coming.
    pos: u64,
    dry: Option<Instant>,
    patience: Duration,
    /// The bytes of a second of music.
    second: u64,
    /// How far ahead to read once the song plays, and the place from which on it does.
    ahead: u64,
    plays_from: u64,
    /// The reader reads on when no more than this is left ahead.
    rests: Option<u64>,
    /// The stream's end was read, where its length wasn't known.
    ended: bool,
    /// For the decoder, which waits for it.
    failed: Option<io::Error>,
    /// Counts the readers: only the last one's bytes are put in.
    turn: u64,
    alive: bool,
    /// The same stream without its connection, to read on from elsewhere.
    like: HttpSource,
    held: Held,
    /// Hears every byte that comes.
    pen: Option<Pen>,
}

impl Window {
    fn tell_held(&self) {
        let part = self.like.len.filter(|l| *l > 0).map_or(0, |len| self.read_at.min(len) * 1_000 / len);
        self.held.store(u32::try_from(part).unwrap_or(0), Ordering::Relaxed);
    }

    fn left(&self) -> u64 {
        self.read_at.saturating_sub(self.pos)
    }

    /// Whether the reader should read on. A phone's radio sleeps between two bursts.
    fn wants_more(&mut self) -> bool {
        if self.ended || self.failed.is_some() || self.rests.is_some_and(|r| self.left() > r) {
            return false;
        }
        self.rests = None;
        let limit = if self.pos < self.plays_from { NOT_YET } else { self.ahead };
        if self.left() >= limit {
            self.rests = Some(limit / 2);
        }
        self.rests.is_none()
    }

    fn put(&mut self, mut bytes: &[u8]) {
        if let Some(pen) = self.pen.as_mut() {
            pen.give(self.read_at, bytes);
        }
        if self.read_at == self.head.len() as u64 {
            let room = HEAD - self.head.len().min(HEAD);
            self.head.extend_from_slice(&bytes[..room.min(bytes.len())]);
        }
        while !bytes.is_empty() {
            let last = match self.pieces.back_mut() {
                Some((_, last)) if last.len() < PIECE => last,
                _ => {
                    self.pieces.push_back((self.read_at, Vec::with_capacity(PIECE)));
                    continue;
                }
            };
            let (now, rest) = bytes.split_at(bytes.len().min(PIECE - last.len()));
            last.extend_from_slice(now);
            self.read_at += now.len() as u64;
            bytes = rest;
        }
        self.tell_held();
        if let Some(since) = self.dry.as_mut() {
            *since = Instant::now();
        }
        let keep = self.pos.saturating_sub(BEHIND);
        while self.pieces.front().is_some_and(|p| end(p) <= keep) {
            self.pieces.pop_front();
        }
    }

    /// The network failed. Nobody has to know while there are bytes left: tried again once half of them are played,
    /// so only a few times in all. Once they have run out, it is tried on for [`PATIENCE`]; each try pauses by itself.
    fn broke(&mut self, e: io::Error) {
        if self.dry.is_none() && self.left() > 0 {
            self.rests = Some(self.left() / 2);
            return;
        }
        let open = self.plays_from != u64::MAX;
        let mendable = self.like.ranges && self.like.len.is_some() && e.kind() != io::ErrorKind::PermissionDenied;
        let in_time = self.dry.is_some_and(|since| since.elapsed() < self.patience);
        if !(open && mendable && in_time) {
            self.failed = Some(e);
        }
    }

    /// The bytes a read at `pos` waits for after the music stopped.
    fn resumes(&self) -> u64 {
        self.second.saturating_mul(RESUMES_SECONDS).min(NOT_YET / 2)
    }

    /// Whether `more` bytes are held from `pos` on, or all that will come.
    fn lasts(&self, more: u64) -> bool {
        let wanted = self.pos.saturating_add(more);
        self.read_at >= self.like.len.map_or(wanted, |len| wanted.min(len)) || self.ended || self.failed.is_some()
    }

    /// The failure to tell. One that nobody waited for may have passed since: it is tried again first.
    fn failure(&mut self) -> Option<io::Error> {
        let e = self.failed.take()?;
        (self.dry.is_some() || e.kind() == io::ErrorKind::PermissionDenied).then_some(e)
    }

    /// What is held from `pos` on.
    fn at(&self, pos: u64) -> Option<&[u8]> {
        if let Some(there) = usize::try_from(pos).ok().and_then(|p| self.head.get(p..)).filter(|b| !b.is_empty()) {
            return Some(there);
        }
        let after = self.pieces.partition_point(|(start, _)| *start <= pos);
        let (start, bytes) = self.pieces.get(after.checked_sub(1)?)?;
        bytes.get(usize::try_from(pos - start).ok()?..).filter(|b| !b.is_empty())
    }

    /// The byte the reader has to bring for a read at `pos`: the one after the head for a read within it.
    fn needs(&self, pos: u64) -> u64 {
        pos.max(self.head.len() as u64)
    }

    /// Whether the reader brings this byte as it goes on, or has.
    fn comes(&self, byte: u64) -> bool {
        let first = self.pieces.front().map_or(self.read_at, |(start, _)| *start);
        self.alive && (first..=self.read_at + NEAR).contains(&byte)
    }
}

struct Shared {
    window: Mutex<Window>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Window> {
        self.window.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self) {
        self.changed.notify_all();
    }

    /// Whether to read on; `false` once this reader is no longer wanted.
    fn until_wanted(&self, turn: u64) -> bool {
        let mut w = self.lock();
        while w.turn == turn {
            if w.wants_more() {
                return true;
            }
            w = self.changed.wait(w).unwrap_or_else(PoisonError::into_inner);
        }
        false
    }
}

/// Of the reader's thread: that it is gone is told, whatever ended it.
struct Alive {
    shared: Arc<Shared>,
    turn: u64,
}

impl Drop for Alive {
    fn drop(&mut self) {
        let mut w = self.shared.lock();
        if w.turn == self.turn {
            w.alive = false;
            w.failed = Some(io::Error::other(STOPPED));
        }
        drop(w);
        self.shared.tell();
    }
}

fn read_on(alive: &Alive, mut source: HttpSource) {
    let Alive { shared, turn } = alive;
    let mut piece = vec![0; PIECE];
    while shared.until_wanted(*turn) {
        let out = source.read(&mut piece);
        let mut w = shared.lock();
        if w.turn != *turn {
            return;
        }
        if source.spare.is_none() && w.like.spare.is_some() {
            // It reads from the spare now.
            w.like = source.again();
        }
        match out {
            Ok(0) => w.ended = true,
            Ok(n) => w.put(&piece[..n]),
            Err(e) => w.broke(e),
        }
        drop(w);
        shared.tell();
    }
}

/// A stream with its bytes read ahead. A blocking read can't be broken off (on a connection that went dead it says
/// nothing for half a minute), so a reader that is left behind ends by itself, and its bytes are dropped.
pub(super) struct Ahead {
    shared: Arc<Shared>,
    waits: Waits,
    pos: u64,
    len: Option<u64>,
    ranges: bool,
    given_up: Arc<AtomicBool>,
}

/// Tells the window that its song is open.
pub(super) struct Opened(Arc<Shared>);

impl Opened {
    /// `seconds`: how long the song is.
    pub(super) fn tell(&self, seconds: Option<u64>) {
        let mut w = self.0.lock();
        if let (Some(len), Some(seconds)) = (w.like.len, seconds.filter(|s| *s > 0)) {
            w.second = len / seconds;
            w.ahead = w.second.saturating_mul(AHEAD_SECONDS).clamp(NOT_YET, MOST);
        }
        w.plays_from = w.pos + PLAYS;
    }
}

impl Ahead {
    pub(super) fn new(source: HttpSource, waits: Waits, pen: Option<Pen>) -> io::Result<Self> {
        let window = Window {
            head: Vec::new(),
            pieces: VecDeque::new(),
            read_at: source.pos,
            pos: source.pos,
            dry: None,
            patience: PATIENCE,
            second: UNSURE / AHEAD_SECONDS,
            ahead: UNSURE,
            plays_from: u64::MAX,
            rests: None,
            ended: false,
            failed: None,
            turn: 0,
            alive: false,
            like: source.again(),
            held: Held::default(),
            pen,
        };
        let mut ahead = Self {
            waits,
            pos: source.pos,
            len: source.len,
            ranges: source.ranges,
            given_up: source.given_up.clone(),
            shared: Arc::new(Shared { window: Mutex::new(window), changed: Condvar::new() }),
        };
        ahead.start(source)?;
        Ok(ahead)
    }

    /// Goes on telling how far it is read.
    pub(super) fn held(&self) -> Held {
        self.shared.lock().held.clone()
    }

    pub(super) fn opened(&self) -> Opened {
        Opened(self.shared.clone())
    }

    /// From here on this reader's bytes count, and no other's.
    fn start(&mut self, source: HttpSource) -> io::Result<()> {
        self.given_up.store(true, Ordering::Release);
        self.given_up = source.given_up.clone();
        self.given_up.store(false, Ordering::Release);
        let mut w = self.shared.lock();
        w.turn += 1;
        w.pieces.clear();
        w.read_at = source.pos;
        w.tell_held();
        w.rests = None;
        w.ended = false;
        w.failed = None;
        w.alive = true;
        let alive = Alive { shared: self.shared.clone(), turn: w.turn };
        drop(w);
        self.shared.tell();
        std::thread::Builder::new().name("chorus-audio-read".into()).spawn(move || read_on(&alive, source))?;
        Ok(())
    }

    /// Leave what is being read, and read from `to` on.
    fn jump(&mut self, to: u64) -> io::Result<()> {
        if !self.ranges {
            return Err(io::Error::new(io::ErrorKind::Unsupported, NO_RANGE));
        }
        let mut source = self.shared.lock().like.again();
        source.pos = to;
        self.start(source)
    }

    /// Until the window holds the byte at `pos`; `false` at the stream's end.
    fn wait(&mut self) -> io::Result<bool> {
        let mut since = Instant::now();
        let mut more = 0;
        loop {
            let shared = self.shared.clone();
            let mut w = shared.lock();
            w.pos = self.pos;
            let needs = w.needs(self.pos);
            let past = self.len.is_some_and(|len| needs >= len);
            let slow = self.pos > w.read_at && since.elapsed() > NEARLY && self.ranges;
            if !past && (slow || !w.comes(needs)) {
                drop(w);
                self.jump(needs)?;
                since = Instant::now();
                continue;
            }
            let there = w.at(self.pos).is_some();
            if (there && w.lasts(more)) || (!there && w.ended) {
                w.dry = None;
                return Ok(there);
            }
            if let Some(e) = w.failure() {
                w.dry = None;
                drop(w);
                // Asked again, it tries again.
                shared.tell();
                return Err(e);
            }
            match (self.waits)() {
                Wait::Quietly => {}
                Wait::Dry => more = w.resumes(),
                Wait::NoMore => {
                    w.dry = None;
                    return Err(io::Error::other(GIVEN_UP));
                }
            }
            w.dry.get_or_insert_with(Instant::now);
            shared.tell();
            drop(shared.changed.wait_timeout(w, LOOK).unwrap_or_else(PoisonError::into_inner));
        }
    }
}

impl Read for Ahead {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if nothing_left(buf, self.pos, self.len) || !self.wait()? {
            return Ok(0);
        }
        let mut w = self.shared.lock();
        let there = w.at(self.pos).unwrap_or_default();
        let n = there.len().min(buf.len());
        buf[..n].copy_from_slice(&there[..n]);
        self.pos += n as u64;
        w.pos = self.pos;
        drop(w);
        self.shared.tell();
        Ok(n)
    }
}

impl Seek for Ahead {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = target(to, self.pos, self.len)?;
        if !self.ranges && target != self.pos {
            let w = self.shared.lock();
            if !w.comes(w.needs(target)) {
                return Err(io::Error::new(io::ErrorKind::Unsupported, NO_RANGE));
            }
        }
        // The next read goes there: a container may look at the end and come back without reading.
        self.pos = target;
        Ok(target)
    }
}

impl MediaSource for Ahead {
    fn is_seekable(&self) -> bool {
        self.ranges
    }

    fn byte_len(&self) -> Option<u64> {
        self.len
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.given_up.store(true, Ordering::Release);
        self.shared.lock().turn += 1;
        self.shared.tell();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{away_after, files, in_parts};
    use super::*;
    use crate::audio::test_audio::stalling;

    const MB: usize = 1024 * 1024;

    fn song(bytes: usize) -> Vec<u8> {
        (0..bytes).map(|i| u8::try_from(i % 251).unwrap()).collect()
    }

    fn open(url: &super::super::StreamUrl) -> Ahead {
        Ahead::new(HttpSource::open(url).unwrap(), Arc::new(|| Wait::Quietly), None).unwrap()
    }

    fn soon(what: &str, mut is: impl FnMut() -> bool) {
        let begun = Instant::now();
        while !is() {
            assert!(begun.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn part(src: &mut Ahead, from: usize, n: usize) -> Vec<u8> {
        src.seek(SeekFrom::Start(from as u64)).unwrap();
        let mut out = vec![0; n];
        src.read_exact(&mut out).unwrap();
        out
    }

    /// Called away, a read ends at once. From the same place it goes on with what was asked.
    #[test]
    fn a_read_that_waits_can_be_called_away() {
        let whole = song(2 * MB);
        let server = stalling(whole.clone(), 1_000);
        let away = Arc::new(AtomicBool::new(false));
        let wanted = away.clone();
        let http = HttpSource::open(&server.url.clone().into()).unwrap();
        let waits = move || if wanted.load(Ordering::SeqCst) { Wait::NoMore } else { Wait::Quietly };
        let mut src = Ahead::new(http, Arc::new(waits), None).unwrap();
        let mut first = vec![0; 1_000];
        src.read_exact(&mut first).unwrap();
        assert_eq!(first, whole[..1_000]);

        let called = away.clone();
        let call = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            called.store(true, Ordering::SeqCst);
        });
        let begun = Instant::now();
        let mut rest = vec![0; 500];
        assert_eq!(src.read_exact(&mut rest).unwrap_err().to_string(), GIVEN_UP);
        assert!(begun.elapsed() < Duration::from_secs(2), "{:?}", begun.elapsed());
        call.join().unwrap();

        away.store(false, Ordering::SeqCst);
        server.go.store(true, Ordering::SeqCst);
        src.read_exact(&mut rest).unwrap();
        assert_eq!(rest, whole[1_000..1_500]);
        assert_eq!(server.asked.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_window_fills_rests_and_reads_on_at_half() {
        let whole = song(8 * MB);
        let (url, asked) = files(whole.clone(), usize::MAX).await;
        tokio::task::spawn_blocking(move || {
            let mut src = open(&url.into());
            let held = |s: &Ahead| s.shared.lock().read_at;
            let rests = |s: &Ahead| s.shared.lock().rests.is_some();
            // Not playing yet: its start only.
            soon("the start is held", || rests(&src));
            assert!(held(&src) < NOT_YET + PIECE as u64);
            // 4 MB of a song of 8 MB that lasts 240 s.
            src.opened().tell(Some(240));
            assert_eq!(part(&mut src, 0, 600_000), whole[..600_000]);
            soon("two minutes are held", || rests(&src) && held(&src) > 3 * MB as u64);
            let full = held(&src);
            let told = src.held().load(Ordering::Relaxed);
            assert_eq!(u64::from(told), full * 1_000 / (8 * MB as u64));
            assert!(full < 600_000 + 4 * MB as u64 + PIECE as u64);
            // A little further it still rests; past the half it reads on.
            assert_eq!(part(&mut src, 600_000, MB), whole[600_000..600_000 + MB]);
            assert_eq!(held(&src), full);
            assert_eq!(part(&mut src, 600_000 + MB, 2 * MB), whole[600_000 + MB..600_000 + 3 * MB]);
            soon("it reads on", || held(&src) > full);
            // Never more than its limits, behind and ahead.
            let there: usize = src.shared.lock().pieces.iter().map(|(_, b)| b.len()).sum();
            assert!(there < 6 * MB, "{there}");
            assert_eq!(asked.load(Ordering::SeqCst), 1);
        })
        .await
        .unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_asks_the_server_only_for_what_isnt_held() {
        let whole = song(6 * MB);
        let (url, asked) = files(whole.clone(), usize::MAX).await;
        tokio::task::spawn_blocking(move || {
            let mut src = open(&url.into());
            assert_eq!(part(&mut src, 0, 300_000), whole[..300_000]);
            assert_eq!(part(&mut src, 1_000, 2_000), whole[1_000..3_000], "back, into the window");
            assert_eq!(asked.load(Ordering::SeqCst), 1);
            // To the end without reading there, and back.
            src.seek(SeekFrom::End(0)).unwrap();
            assert_eq!(part(&mut src, 5_000, 100), whole[5_000..5_100]);
            assert_eq!(asked.load(Ordering::SeqCst), 1);
            assert_eq!(part(&mut src, 6 * MB - 10, 10), whole[6 * MB - 10..], "past the window");
            assert_eq!(asked.load(Ordering::SeqCst), 2);
            // The first bytes are still there; what follows them is asked for.
            assert_eq!(part(&mut src, 0, 1_000_000), whole[..1_000_000]);
            assert_eq!(asked.load(Ordering::SeqCst), 3);
        })
        .await
        .unwrap();
    }

    /// The server goes away with a part of the song held: nobody hears of it before those bytes are played.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_break_is_told_only_when_the_bytes_run_out() {
        let whole = song(3_000);
        let (url, _) = files(whole.clone(), 2).await;
        tokio::task::spawn_blocking(move || {
            let mut src = open(&in_parts(url, None));
            soon("it broke", || src.shared.lock().rests.is_some());
            assert_eq!(part(&mut src, 0, 2_000), whole[..2_000]);
            assert!(src.read(&mut [0; 10]).is_err());
        })
        .await
        .unwrap();
    }

    /// The network is away for longer than what is held: the read waits for it, and not for ever.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stream_that_ran_dry_is_tried_again_for_a_while() {
        let whole = song(3_000);
        let (url, up) = away_after(whole.clone(), 2).await;
        tokio::task::spawn_blocking(move || {
            let mut src = open(&in_parts(url, None));
            src.opened().tell(None);
            assert_eq!(part(&mut src, 0, 2_000), whole[..2_000]);
            src.shared.lock().patience = Duration::ZERO;
            assert!(src.read(&mut [0; 10]).is_err());
            src.shared.lock().patience = PATIENCE;
            let back = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                up.store(true, Ordering::SeqCst);
            });
            assert_eq!(part(&mut src, 2_000, 1_000), whole[2_000..]);
            back.join().unwrap();
        })
        .await
        .unwrap();
    }

    /// Once the music has stopped, it doesn't begin again with the first bytes that come.
    #[test]
    fn after_silence_a_read_waits_for_more_than_a_scrap() {
        let whole = song(MB);
        let server = stalling(whole.clone(), 100_000);
        let dry = Arc::new(AtomicBool::new(false));
        let silent = dry.clone();
        let http = HttpSource::open(&server.url.clone().into()).unwrap();
        let waits = move || if silent.load(Ordering::SeqCst) { Wait::Dry } else { Wait::Quietly };
        let mut src = Ahead::new(http, Arc::new(waits), None).unwrap();
        // 10 kB a second.
        src.opened().tell(Some(MB as u64 / 10_000));
        assert_eq!(part(&mut src, 0, 100_000), whole[..100_000]);
        dry.store(true, Ordering::SeqCst);
        server.go.store(true, Ordering::SeqCst);
        assert_eq!(part(&mut src, 100_000, 1), whole[100_000..100_001]);
        assert!(src.shared.lock().read_at >= 150_000);
        // At the end there is no more to wait for.
        assert_eq!(part(&mut src, MB - 10, 10), whole[MB - 10..]);
    }

    /// Nearly there, a seek waits for the reader; where nothing comes, it asks anew.
    #[test]
    fn a_seek_just_past_the_window_doesnt_wait_for_a_dead_connection() {
        let whole = song(MB);
        let server = stalling(whole.clone(), 100_000);
        let mut src = open(&server.url.clone().into());
        soon("the start is held", || src.shared.lock().read_at == 100_000);
        let begun = Instant::now();
        assert_eq!(part(&mut src, 150_000, 1_000), whole[150_000..151_000]);
        assert!(begun.elapsed() < Duration::from_secs(5), "{:?}", begun.elapsed());
        assert_eq!(server.asked.load(Ordering::SeqCst), 2);
    }
}
