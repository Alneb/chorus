//! A read that can be called away: the stream is read on a thread of its own.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use symphonia::core::io::MediaSource;

use super::{GIVEN_UP, HttpSource, Overtaken, nothing_left};

const NO_RANGE: &str = "the server doesn't support Range";

/// The byte a seek from `pos` goes to.
fn target(to: SeekFrom, pos: u64, len: Option<u64>) -> io::Result<u64> {
    match to {
        SeekFrom::Start(p) => Some(p),
        SeekFrom::Current(d) => pos.checked_add_signed(d),
        SeekFrom::End(d) => len.and_then(|l| l.checked_add_signed(d)),
    }
    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek out of range"))
}

/// How often a read that waits looks whether it is still wanted.
const LOOK: Duration = Duration::from_millis(10);
/// Asked of the stream at once, at most.
const PIECE: usize = 64 * 1024;

type Answer = (HttpSource, io::Result<Vec<u8>>);

/// A stream read on a thread of its own, because a blocking read can't be broken off: on a connection that went
/// dead it says nothing for half a minute, and a seek or a skip would wait as long.
pub(super) struct Wakeable {
    overtaken: Overtaken,
    /// The stream while nothing is asked of it; else [`Self::again`] is how to go on without it.
    resting: Option<HttpSource>,
    again: Option<HttpSource>,
    /// Sends the stream to the thread and gets it back with what it read.
    asks: Option<Sender<HttpSource>>,
    answers: Option<Mutex<Receiver<Answer>>>,
    given_up: Arc<AtomicBool>,
    pos: u64,
    len: Option<u64>,
    ranges: bool,
    /// Read, and from `held_from` on not handed out yet.
    held: Vec<u8>,
    held_from: usize,
}

impl Wakeable {
    pub(super) fn new(source: HttpSource, overtaken: Overtaken) -> Self {
        Self {
            overtaken,
            again: None,
            asks: None,
            answers: None,
            given_up: source.given_up.clone(),
            pos: source.pos,
            len: source.len,
            ranges: source.ranges,
            resting: Some(source),
            held: Vec::new(),
            held_from: 0,
        }
    }

    fn start(&mut self) -> io::Result<()> {
        let (asks, asked) = mpsc::channel::<HttpSource>();
        let (tell, answers) = mpsc::channel::<Answer>();
        std::thread::Builder::new().name("chorus-audio-read".into()).spawn(move || {
            while let Ok(mut source) = asked.recv() {
                let mut piece = vec![0; PIECE];
                let out = source.read(&mut piece).map(|n| {
                    piece.truncate(n);
                    piece
                });
                if tell.send((source, out)).is_err() {
                    return;
                }
            }
        })?;
        self.asks = Some(asks);
        self.answers = Some(Mutex::new(answers));
        Ok(())
    }

    /// Have the thread read on from where this is, unless it is at it already.
    fn ask(&mut self) -> io::Result<()> {
        if self.asks.is_none() {
            self.start()?;
        }
        let Some(mut source) = self.resting.take() else { return Ok(()) };
        if source.pos != self.pos {
            source.body = None;
            source.pos = self.pos;
        }
        self.again = Some(source.again());
        self.given_up = source.given_up.clone();
        let sent = self.asks.as_ref().is_some_and(|a| a.send(source).is_ok());
        if sent { Ok(()) } else { Err(self.lost()) }
    }

    /// The thread is gone, which only a panic does: the next read starts another.
    fn lost(&mut self) -> io::Error {
        self.leave();
        io::Error::other("the reading thread stopped")
    }

    /// Leave the stream to end by itself, and go on with its like.
    fn leave(&mut self) {
        self.given_up.store(true, Ordering::Release);
        self.asks = None;
        self.answers = None;
        self.resting = self.again.take();
    }

    /// What the thread read. Called away, its answer is still to come: a read from the same place waits on for it.
    fn wait(&mut self) -> io::Result<Vec<u8>> {
        loop {
            if (self.overtaken)() {
                return Err(io::Error::other(GIVEN_UP));
            }
            let Some(answers) = self.answers.as_mut() else { return Err(self.lost()) };
            match answers.get_mut().unwrap_or_else(PoisonError::into_inner).recv_timeout(LOOK) {
                Ok((source, out)) => {
                    self.ranges = source.ranges;
                    self.resting = Some(source);
                    self.again = None;
                    return out;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(self.lost()),
            }
        }
    }
}

impl Read for Wakeable {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if nothing_left(buf, self.pos, self.len) {
            return Ok(0);
        }
        if self.held_from == self.held.len() {
            self.ask()?;
            self.held = self.wait()?;
            self.held_from = 0;
        }
        let there = &self.held[self.held_from..];
        let n = there.len().min(buf.len());
        buf[..n].copy_from_slice(&there[..n]);
        self.held_from += n;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Wakeable {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = target(to, self.pos, self.len)?;
        if target != self.pos {
            if !self.ranges {
                return Err(io::Error::new(io::ErrorKind::Unsupported, NO_RANGE));
            }
            self.held.clear();
            self.held_from = 0;
            self.pos = target;
            // It still reads elsewhere.
            if self.resting.is_none() {
                self.leave();
            }
        }
        Ok(self.pos)
    }
}

impl MediaSource for Wakeable {
    fn is_seekable(&self) -> bool {
        self.ranges
    }

    fn byte_len(&self) -> Option<u64> {
        self.len
    }
}

impl Drop for Wakeable {
    fn drop(&mut self) {
        self.given_up.store(true, Ordering::Release);
    }
}
