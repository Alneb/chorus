//! One running sidecar process: starting it, exchanging lines with it, and ending it. What its
//! failures mean (health, backoff, restarts) is the supervisor's ([`super::Extractor`]).

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::oneshot;
use tracing::{debug, info, warn};

use super::protocol::Line;
use super::{ExtractError, Launch, lock, proc};

const MEMORY_POLL: Duration = Duration::from_secs(5);
/// The longest answer line accepted (an artist page with every section is ~100 KiB).
const MAX_LINE: usize = 8 * 1024 * 1024;
/// The longest line of its log kept.
const MAX_LOG_LINE: usize = 16 * 1024;

/// A request sent and not answered yet.
#[derive(Debug)]
struct Waiter {
    answer: oneshot::Sender<Line>,
    /// A worker announced it started.
    started: Arc<AtomicBool>,
}

type Pending = Arc<Mutex<HashMap<u64, Waiter>>>;

/// One running sidecar process.
#[derive(Debug, Clone)]
pub(super) struct Live {
    stdin: Arc<tokio::sync::Mutex<Option<ChildStdin>>>,
    pending: Pending,
    child: Arc<tokio::sync::Mutex<Child>>,
    dead: Arc<AtomicBool>,
    /// Killed on purpose to free its memory (the cap): its in-flight requests are asked again
    /// on a fresh process, and nothing counts it as the extractor failing.
    recycled: Arc<AtomicBool>,
    /// Its end is booked (one restart, one health failure, one backoff step) however many requests
    /// were in flight: six requests failing with it had counted six restarts and pushed the backoff
    /// to its cap.
    booked: Arc<AtomicBool>,
}

impl Live {
    /// Start the process of `launch` and the tasks that read its answers, its log and its memory.
    /// Whether it speaks the protocol is the caller's handshake to find out.
    pub(super) fn start(launch: &Launch) -> Result<Self, ExtractError> {
        std::fs::create_dir_all(&launch.cache_dir)
            .map_err(|e| ExtractError::Unavailable(format!("cache directory: {e}")))?;
        let (program, args) = launch.command_line();
        let mut cmd = Command::new(&program);
        cmd.args(&args)
            .env_clear()
            .envs(launch.command_env())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| ExtractError::Unavailable(format!("{}: {e}", program.display())))?;
        let pid = child.id();
        let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(ExtractError::Unavailable("no pipes to the extractor".into()));
        };
        let live = Self {
            stdin: Arc::new(tokio::sync::Mutex::new(Some(stdin))),
            pending: Pending::default(),
            child: Arc::new(tokio::sync::Mutex::new(child)),
            dead: Arc::new(AtomicBool::new(false)),
            recycled: Arc::new(AtomicBool::new(false)),
            booked: Arc::new(AtomicBool::new(false)),
        };
        tokio::spawn(read_answers(live.clone(), BufReader::new(stdout)));
        tokio::spawn(log_stderr(BufReader::new(stderr)));
        if let Some(pid) = pid {
            tokio::spawn(watch_memory(live.clone(), pid, launch.memory_cap));
        }
        Ok(live)
    }

    /// Write one request line and wait for its answer, up to `deadline`.
    pub(super) async fn exchange(&self, id: u64, line: &str, deadline: Duration) -> Result<Line, ExtractError> {
        let (tx, rx) = oneshot::channel();
        let started = Arc::new(AtomicBool::new(false));
        lock(&self.pending).insert(id, Waiter { answer: tx, started: started.clone() });
        {
            let mut stdin = self.stdin.lock().await;
            let Some(w) = stdin.as_mut() else {
                lock(&self.pending).remove(&id);
                return Err(ExtractError::Busy("the extractor is being replaced".into()));
            };
            let wrote = async {
                w.write_all(line.as_bytes()).await?;
                w.write_all(b"\n").await?;
                w.flush().await
            }
            .await;
            if wrote.is_err() {
                lock(&self.pending).remove(&id);
                self.dead.store(true, Ordering::SeqCst);
                return Err(ExtractError::Crashed);
            }
        }
        match tokio::time::timeout(deadline, rx).await {
            Ok(Ok(line)) => Ok(line),
            Ok(Err(_)) => Err(ExtractError::Crashed),
            Err(_) => {
                lock(&self.pending).remove(&id);
                Err(if started.load(Ordering::SeqCst) {
                    ExtractError::Timeout(deadline)
                } else {
                    ExtractError::Queued(deadline)
                })
            }
        }
    }

    /// Whether it was killed for its memory.
    pub(super) fn was_recycled(&self) -> bool {
        self.recycled.load(Ordering::SeqCst)
    }

    /// The first to see this process end books it; `false` for everyone after.
    pub(super) fn book_end(&self) -> bool {
        !self.booked.swap(true, Ordering::SeqCst)
    }

    pub(super) fn alive(&self) -> bool {
        !self.dead.load(Ordering::SeqCst)
    }

    /// Close its input (it finishes in-flight requests and exits); kill it after `grace`.
    pub(super) fn retire(&self, grace: Duration) {
        let me = self.clone();
        tokio::spawn(async move {
            me.dead.store(true, Ordering::SeqCst);
            drop(me.stdin.lock().await.take());
            let exited = tokio::time::timeout(grace, async {
                loop {
                    if me.pending_count() == 0 {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            })
            .await;
            if exited.is_err() {
                warn!(stage = "drain", "the old extractor didn't finish within {grace:?}; killing it");
            }
            let _ = me.child.lock().await.start_kill();
        });
    }

    /// One line of the sidecar, to the request it is about.
    fn route(&self, line: Line) {
        let Some(id) = line.id else {
            warn!(stage = "protocol", err = ?line.err, "the extractor refused a line");
            return;
        };
        let mut pending = lock(&self.pending);
        if line.started {
            if let Some(w) = pending.get(&id) {
                w.started.store(true, Ordering::SeqCst);
            }
        } else if let Some(w) = pending.remove(&id) {
            let _ = w.answer.send(line);
        } else {
            debug!(stage = "protocol", id, "an answer for a request nobody waits on (timed out)");
        }
    }

    fn pending_count(&self) -> usize {
        lock(&self.pending).len()
    }

    pub(super) async fn kill(&self) {
        self.dead.store(true, Ordering::SeqCst);
        let _ = self.child.lock().await.start_kill();
        lock(&self.pending).clear();
    }
}

/// The answer reader: routes each line to its request; at end of output, the process is dead
/// and every waiting request fails as `Crashed` (its sender is dropped).
async fn read_answers(running: Live, mut out: BufReader<tokio::process::ChildStdout>) {
    let mut buf = Vec::new();
    loop {
        match read_line(&mut out, &mut buf, MAX_LINE).await {
            Ok(0) | Err(_) => break,
            Ok(n) if n > MAX_LINE => warn!(stage = "protocol", bytes = n, "dropped an oversized answer line"),
            Ok(_) => match serde_json::from_slice::<Line>(buf.trim_ascii_end()) {
                Ok(line) => running.route(line),
                Err(e) => warn!(stage = "protocol", error = %e, "the extractor wrote a line that isn't an answer"),
            },
        }
    }
    // Whoever ended it said so before: retired for another, or killed with a reason logged.
    let ended_here = running.dead.swap(true, Ordering::SeqCst);
    lock(&running.pending).clear();
    say_exit(running.child.lock().await.wait().await, ended_here);
}

fn say_exit(status: std::io::Result<std::process::ExitStatus>, ended_here: bool) {
    match status {
        Ok(s) if s.success() => info!(stage = "exit", "the extractor exited"),
        // SIGTERM: the server is stopping and takes its extractor along.
        Ok(s) if std::os::unix::process::ExitStatusExt::signal(&s) == Some(15) => {
            info!(stage = "exit", "the extractor was stopped");
        }
        Ok(_) if ended_here => info!(stage = "exit", "the extractor was ended by the server"),
        Ok(s) => warn!(stage = "exit", status = %s, "the extractor exited with a failure"),
        Err(e) => warn!(stage = "exit", error = %e, "the extractor's exit status is unknown"),
    }
}

/// The next line of `from` in `into`, no more of it than `most` bytes: the rest is read past and
/// dropped, never held. Its whole length; 0 at the end.
async fn read_line(from: &mut (impl AsyncBufRead + Unpin), into: &mut Vec<u8>, most: usize) -> std::io::Result<usize> {
    into.clear();
    let mut length = 0;
    loop {
        let some = from.fill_buf().await?;
        let end = some.iter().position(|b| *b == b'\n');
        let taken = end.map_or(some.len(), |at| at + 1);
        into.extend_from_slice(&some[..taken.min(most - into.len())]);
        from.consume(taken);
        length += taken;
        if end.is_some() || taken == 0 {
            return Ok(length);
        }
    }
}

/// The sidecar's stderr goes to the log: tracebacks loudly, the rest at debug.
async fn log_stderr(mut err: BufReader<tokio::process::ChildStderr>) {
    let mut buf = Vec::new();
    while let Ok(1..) = read_line(&mut err, &mut buf, MAX_LOG_LINE).await {
        // A title in another encoding must not end the log.
        let line = String::from_utf8_lossy(buf.trim_ascii_end());
        if line.contains("Traceback") || line.contains("Error") {
            warn!(stage = "stderr", "{line}");
        } else {
            debug!(stage = "stderr", "{line}");
        }
    }
}

/// The memory cap: kill the process tree when its RSS passes `cap` (the next request restarts it).
async fn watch_memory(live: Live, pid: u32, cap: u64) {
    while live.alive() {
        tokio::time::sleep(MEMORY_POLL).await;
        match proc::rss_of_tree(pid) {
            Some(rss) if rss > cap => {
                warn!(
                    stage = "memory",
                    rss, cap, "the extractor passed its memory cap; restarting it (requests in flight are asked again)"
                );
                live.recycled.store(true, Ordering::SeqCst);
                live.kill().await;
                break;
            }
            Some(_) => {}
            None => {
                debug!(stage = "memory", "can't read the extractor's memory (no /proc?): the cap is not enforced");
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_line_too_long_is_read_past_and_a_wrong_byte_ends_nothing() {
        let said = [&b"short\n"[..], &[b'x'; 100], b"\n", b"caf\xe9\n", b"last"].concat();
        let mut from = BufReader::with_capacity(7, &said[..]);
        let mut buf = Vec::new();
        let mut heard = Vec::new();
        while let Ok(n @ 1..) = read_line(&mut from, &mut buf, 10).await {
            heard.push((n, String::from_utf8_lossy(buf.trim_ascii_end()).into_owned()));
        }
        let expected = [(6, "short"), (101, "xxxxxxxxxx"), (5, "caf\u{fffd}"), (4, "last")];
        assert_eq!(heard, expected.map(|(n, s)| (n, s.to_owned())));
    }
}
