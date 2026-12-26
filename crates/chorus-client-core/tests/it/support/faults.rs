//! What goes wrong between a device and the server, in front of the real router: answers that come late, fail, or
//! never come though the server did what was asked; and one answer held back while something else happens.
//! Nothing does, until a test says so for one device's key.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use tokio::sync::oneshot;

/// What happens to one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// It never gets to the server.
    CutBefore,
    /// The server did it; its answer is lost.
    CutAfter,
    /// The answer comes this many milliseconds late.
    Late(u64),
    Status(u16),
}

/// The answers a held request is waited for with, and how it is let go: dropped, it goes on too.
pub type Held = (oneshot::Receiver<String>, oneshot::Sender<()>);

#[derive(Debug, Default)]
struct Trouble {
    /// Of a thousand reads this many meet something, drawn from `seed` by what is read and how often it was.
    rate: u64,
    seed: u64,
    times: HashMap<String, u64>,
    next_write: Option<Fault>,
    /// Whether the last write whose answer was lost was done.
    landed: bool,
    hold: Option<(usize, oneshot::Sender<String>, oneshot::Receiver<()>)>,
    /// Paths that hold this always fail.
    broken: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Faults(Arc<Mutex<HashMap<String, Trouble>>>);

fn mixed(seed: u64, what: &str) -> u64 {
    what.bytes().fold(seed ^ 0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)) >> 7
}

impl Faults {
    fn all(&self) -> MutexGuard<'_, HashMap<String, Trouble>> {
        self.0.lock().unwrap()
    }

    fn of(&self, key: &str, change: impl FnOnce(&mut Trouble)) {
        change(self.all().entry(key.to_owned()).or_default());
    }

    /// From now on `rate` of a thousand reads of `key` go wrong somehow.
    pub fn storm(&self, key: &str, rate: u64, seed: u64) {
        self.of(key, |t| (t.rate, t.seed, t.times) = (rate, seed, HashMap::new()));
    }

    pub fn calm(&self) {
        self.all().clear();
    }

    pub fn next_write(&self, key: &str, fault: Fault) {
        self.of(key, |t| (t.next_write, t.landed) = (Some(fault), false));
    }

    /// Whether the write whose answer was lost was done all the same; forgets it, and a fault nothing met.
    pub fn landed(&self, key: &str) -> bool {
        let mut all = self.all();
        let Some(t) = all.get_mut(key) else { return false };
        t.next_write = None;
        std::mem::take(&mut t.landed)
    }

    /// The server answers the read of `key` after the next `skip`, and that answer waits: the receiver says which.
    pub fn hold(&self, key: &str, skip: usize) -> Held {
        let ((held, holds), (go, goes)) = (oneshot::channel(), oneshot::channel());
        self.of(key, |t| t.hold = Some((skip, held, goes)));
        (holds, go)
    }

    pub fn broken(&self, key: &str, path: Option<&str>) {
        self.of(key, |t| t.broken = path.map(str::to_owned));
    }

    fn meets(&self, key: &str, what: &str, reads: bool) -> Option<Fault> {
        let mut all = self.all();
        let t = all.get_mut(key)?;
        if t.broken.as_ref().is_some_and(|b| what.contains(b.as_str())) {
            return Some(Fault::Status(500));
        }
        if !reads {
            return t.next_write.take();
        }
        let nth = t.times.entry(what.to_owned()).or_default();
        *nth += 1;
        let drawn = mixed(t.seed.wrapping_mul(31).wrapping_add(*nth), what);
        (drawn % 1000 < t.rate).then(|| match (drawn / 1000) % 10 {
            0 | 1 => Fault::CutBefore,
            2 | 3 => Fault::CutAfter,
            4 => Fault::Status(503),
            5 => Fault::Status(500),
            6 if drawn.is_multiple_of(3) => Fault::Status(401),
            n => Fault::Late(3 * n),
        })
    }

    fn held(&self, key: &str) -> Option<(oneshot::Sender<String>, oneshot::Receiver<()>)> {
        let mut all = self.all();
        let hold = &mut all.get_mut(key)?.hold;
        match hold {
            Some((0, ..)) => hold.take().map(|(_, held, go)| (held, go)),
            Some((skip, ..)) => {
                *skip -= 1;
                None
            }
            None => None,
        }
    }
}

/// The connection breaks before the answer is whole.
fn cut() -> Response {
    let broken = std::io::Error::new(std::io::ErrorKind::ConnectionReset, "cut by the test");
    let body = futures_util::stream::once(std::future::ready(Err::<Vec<u8>, _>(broken)));
    Response::new(Body::from_stream(body))
}

pub async fn layer(State(faults): State<Faults>, req: Request, next: Next) -> Response {
    let key = req.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()?.strip_prefix("Bearer "));
    let Some(key) = key.map(str::to_owned) else { return next.run(req).await };
    let path = req.uri().path_and_query().map(ToString::to_string).unwrap_or_default();
    let reads = req.method() == Method::GET || path.ends_with("/api/batch");
    let what = format!("{} {path}", req.method());
    let fault = faults.meets(&key, &what, reads);
    match fault {
        Some(Fault::CutBefore) => return cut(),
        Some(Fault::Status(status)) => {
            let status = StatusCode::from_u16(status).unwrap();
            return (status, axum::Json(serde_json::json!({"error": "made up by the test"}))).into_response();
        }
        Some(Fault::CutAfter | Fault::Late(_)) | None => {}
    }
    let resp = next.run(req).await;
    if reads && let Some((held, go)) = faults.held(&key) {
        let _ = held.send(what);
        let _ = go.await;
    }
    match fault {
        Some(Fault::CutAfter) => {
            faults.of(&key, |t| t.landed |= !reads && resp.status().is_success());
            cut()
        }
        Some(Fault::Late(ms)) => {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            resp
        }
        _ => resp,
    }
}
