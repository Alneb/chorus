//! The line to the server, shared by every request of one [`crate::api::Api`]: its connections, and
//! whether the server can be reached right now (docs/design/APP.md §3).
//!
//! * Every answer of chorus says it can ([`Reach::Here`]). A request that gets none, or a proxy's or a
//!   login page's instead, only raises a doubt ([`Line::look`]).
//! * [`Line::watch`] settles doubts with a small request over a connection of its own: no answer means
//!   [`Reach::Away`], and it asks again until there is one. Without a watcher nothing is ever `Away`.
//! * While away a read fails at once ([`Failure::Away`]), so a page gets what is kept here instead of
//!   waiting out a timeout. A change still tries: a wrong verdict mustn't refuse what a person does.
//! * A connection can be dead without a word (another network, a phone that slept). A read without an answer
//!   after [`QUIET`] is asked over a new one as well, and the first answer counts. While other answers
//!   still begin the line is only slow, and asking twice would make it slower.
//! * All requests share one HTTP/2 connection where the server's proxy speaks it: a page of covers needs no
//!   thirty handshakes.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, SystemTime};

use chorus_domain::copy_rule::Network;
use reqwest::header::{CONTENT_TYPE, HeaderMap};
use reqwest::{Client, Method, Request, RequestBuilder, StatusCode, Url};
use tokio::sync::{Notify, watch};
use tracing::{debug, info};

use crate::api::Failure;
use crate::gate::Gate;

/// Requests that take longer are treated as unreachable (and retried later).
const TIMEOUT: Duration = Duration::from_secs(30);
/// A read this long without the start of an answer is doubtful.
const QUIET: Duration = Duration::from_secs(3);
/// The watcher's question must be answered within this, connection and all.
const PROBE: Duration = Duration::from_secs(6);
/// A connection that just broke may be a change of networks: asked twice before the server is away.
const SECOND_LOOK: Duration = Duration::from_secs(1);
/// How long a request that got no answer waits to learn whether the server is away.
const VERDICT: Duration = Duration::from_secs(3);
/// While away the server is asked again after this, longer each time.
const AGAIN_FIRST: Duration = Duration::from_secs(2);
const AGAIN_MOST: Duration = Duration::from_secs(30);
/// After such a silence (by the wall clock, which runs on while a phone sleeps) kept connections are
/// not trusted.
const STALE_AFTER: Duration = Duration::from_secs(60);

/// Whether the server can be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reach {
    /// Nothing was heard yet.
    #[default]
    Unknown,
    Here,
    Away(Why),
}

/// What stands between this device and the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The person wants no network used ([`Line::rest`]).
    Chosen,
    /// The platform says this device has no network at all.
    NoNetwork,
    /// No answer, or only a proxy's "nothing there".
    NoAnswer,
    /// A web page answered for the server: a login gate that no longer lets this app in, or a Wi-Fi
    /// that wants a login first.
    LoginPage,
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Chosen => "offline mode is on",
            Self::NoNetwork => "this device has no network",
            Self::NoAnswer => "chorus can't be reached",
            Self::LoginPage => "a login page answers instead of chorus",
        })
    }
}

/// An answer, read to its end.
pub(crate) type Answer = (StatusCode, HeaderMap, Vec<u8>);

/// What a proxy written in Go says of a server it doesn't know (now).
const NO_ROUTE: &[u8] = b"404 page not found";

/// Whether the server itself said this: a 502, 503 or 504 of its own has the JSON body `{"error": "…"}`
/// (a proxy for a dead server answers HTML or nothing), and it never answers the API with a web page.
/// Traefik forgets a container that restarts, and answers 404 in words of its own ([`NO_ROUTE`]).
pub fn stranger(status: StatusCode, content_type: Option<&str>, body: &[u8]) -> Option<Why> {
    if matches!(status.as_u16(), 502..=504) {
        let own = serde_json::from_slice::<serde_json::Value>(body)
            .is_ok_and(|v| v.get("error").is_some_and(serde_json::Value::is_string));
        return (!own).then_some(Why::NoAnswer);
    }
    if status == StatusCode::NOT_FOUND && body.trim_ascii() == NO_ROUTE {
        return Some(Why::NoAnswer);
    }
    // A proxy refusing too many requests (429) stands before a server that is there.
    let page = content_type.is_some_and(|t| t.trim_start().to_ascii_lowercase().starts_with("text/html"));
    (page && status != StatusCode::TOO_MANY_REQUESTS).then_some(Why::LoginPage)
}

#[derive(Debug)]
struct Inner {
    gate: RwLock<Option<Gate>>,
    /// With how many there were before it.
    client: RwLock<(Client, u64)>,
    reach: watch::Sender<Reach>,
    /// How many answers came, and when the last one did (Unix seconds).
    answers: AtomicU64,
    heard: AtomicU64,
    /// How many answers began: each one's head, before its body.
    begun: AtomicU64,
    doubt: Notify,
    network: RwLock<Network>,
    /// There is no network, as far as the platform says.
    cut: AtomicBool,
    /// Offline mode: nothing is asked, and nothing that is heard changes it.
    resting: AtomicBool,
}

#[derive(Debug, Clone)]
pub struct Line(Arc<Inner>);

fn client(gate: Option<&Gate>) -> Result<Client, reqwest::Error> {
    Client::builder()
        .timeout(TIMEOUT)
        .connect_timeout(Duration::from_secs(10))
        .user_agent(concat!("chorus/", env!("CARGO_PKG_VERSION")))
        .default_headers(Gate::headers(gate))
        .build()
}

fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Line {
    pub(crate) fn new(gate: Option<Gate>) -> Result<Self, reqwest::Error> {
        Ok(Self(Arc::new(Inner {
            client: RwLock::new((client(gate.as_ref())?, 0)),
            gate: RwLock::new(gate),
            reach: watch::Sender::default(),
            answers: AtomicU64::new(0),
            heard: AtomicU64::new(now()),
            begun: AtomicU64::new(0),
            doubt: Notify::new(),
            network: RwLock::default(),
            cut: AtomicBool::new(false),
            resting: AtomicBool::new(false),
        })))
    }

    pub(crate) fn gate(&self) -> Option<Gate> {
        self.0.gate.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Another way past the login page in front of the server, from the next request on.
    pub fn regate(&self, gate: Option<Gate>) {
        *self.0.gate.write().unwrap_or_else(PoisonError::into_inner) = gate;
        self.moved();
    }

    pub(crate) fn client(&self) -> Client {
        self.numbered().0
    }

    fn numbered(&self) -> (Client, u64) {
        self.0.client.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn reach(&self) -> watch::Receiver<Reach> {
        self.0.reach.subscribe()
    }

    /// A request just got no answer: whether the server is away, known within a moment.
    pub(crate) async fn verdict(&self) -> Option<Why> {
        let mut reach = self.reach();
        let _ = tokio::time::timeout(VERDICT, reach.wait_for(|r| matches!(r, Reach::Away(_)))).await;
        self.away()
    }

    pub fn away(&self) -> Option<Why> {
        match *self.0.reach.borrow() {
            Reach::Away(why) => Some(why),
            Reach::Unknown | Reach::Here => None,
        }
    }

    /// The server answered something, on any connection.
    pub(crate) fn answered(&self) {
        self.0.answers.fetch_add(1, Ordering::Relaxed);
        self.0.heard.store(now(), Ordering::Relaxed);
        // It may have been on its way when the network went, and say nothing about now: ask.
        if self.away() == Some(Why::NoNetwork) {
            self.0.doubt.notify_one();
        }
        self.set(Reach::Here);
    }

    /// Something suggests the server is gone, or back: find out now.
    pub fn look(&self) {
        if now().saturating_sub(self.0.heard.load(Ordering::Relaxed)) > STALE_AFTER.as_secs() {
            self.renew(self.numbered().1);
        }
        self.0.doubt.notify_one();
    }

    /// The device is on another network: no kept connection works there.
    pub fn moved(&self) {
        self.renew(self.numbered().1);
        self.0.doubt.notify_one();
    }

    /// The device has a network now, or none at all: then the server is away without a question. It is asked
    /// all the same, in case the platform is wrong (a server on this very device).
    pub fn connected(&self, on: bool) {
        self.0.cut.store(!on, Ordering::Relaxed);
        if on {
            return self.moved();
        }
        self.set(Reach::Away(Why::NoNetwork));
        self.0.doubt.notify_one();
    }

    /// Offline mode, until it is turned off: the server is away, also for changes, and isn't asked whether it is.
    pub fn rest(&self, on: bool) {
        self.0.resting.store(on, Ordering::Relaxed);
        if on {
            return self.set(Reach::Away(Why::Chosen));
        }
        self.moved();
    }

    fn resting(&self) -> bool {
        self.0.resting.load(Ordering::Relaxed)
    }

    /// Whether anything may be sent.
    pub(crate) fn open(&self) -> Result<(), Failure> {
        if self.resting() { Err(Failure::Away(Why::Chosen)) } else { Ok(()) }
    }

    /// Until offline mode is on.
    pub(crate) async fn rests(&self) {
        // The sender lives as long as `self`.
        let _ = self.reach().wait_for(|r| *r == Reach::Away(Why::Chosen)).await;
    }

    /// Which network this is, as far as the platform says: the server sends music as set for it.
    pub fn on_network(&self, network: Network) {
        *self.0.network.write().unwrap_or_else(PoisonError::into_inner) = network;
    }

    pub(crate) fn network(&self) -> Network {
        *self.0.network.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// New connections instead of those of client number `old`; nothing when somebody was first.
    fn renew(&self, old: u64) {
        let mut kept = self.0.client.write().unwrap_or_else(PoisonError::into_inner);
        if kept.1 != old {
            return;
        }
        match client(self.gate().as_ref()) {
            Ok(new) => *kept = (new, old + 1),
            Err(e) => debug!(error = %e, "the connections could not be renewed"),
        }
    }

    fn set(&self, reach: Reach) {
        let reach = if self.resting() { Reach::Away(Why::Chosen) } else { reach };
        let changed = self.0.reach.send_if_modified(|r| std::mem::replace(r, reach) != reach);
        if changed {
            info!(?reach, "the line to the server");
        }
    }

    /// Send `req` and read the whole answer.
    pub(crate) async fn send(&self, req: RequestBuilder) -> Result<Answer, Failure> {
        self.open()?;
        let (client, req) = req.build_split();
        let req = req.map_err(Failure::Unreachable)?;
        let api = req.url().path().contains("/api/");
        let got = if reads(&req) { self.read(client, req).await? } else { exchange(client, req, &self.0.begun).await };
        match &got {
            Ok((status, headers, body)) => {
                let kind = headers.get(CONTENT_TYPE).and_then(|t| t.to_str().ok());
                match stranger(*status, kind, body).filter(|_| api) {
                    None => self.answered(),
                    Some(why) => {
                        self.look();
                        // A login page reads as a success, and a proxy's 404 as "that is gone": nobody may take
                        // them for the server's answer.
                        if why == Why::LoginPage || *status == StatusCode::NOT_FOUND {
                            return Err(Failure::Away(why));
                        }
                    }
                }
            }
            Err(_) => self.look(),
        }
        got.map_err(Failure::Unreachable)
    }

    /// A read: given up as soon as the server is away, and asked twice when a connection seems dead.
    async fn read(&self, client: Client, req: Request) -> Result<Result<Answer, reqwest::Error>, Failure> {
        let mut reach = self.reach();
        let again = req.try_clone().filter(|r| !slow(r));
        let number = self.numbered().1;
        let begun = || self.0.begun.load(Ordering::Relaxed);
        let asking = async {
            let mut first = std::pin::pin!(exchange(client, req, &self.0.begun));
            loop {
                let before = begun();
                tokio::select! {
                    got = &mut first => return got,
                    () = tokio::time::sleep(QUIET) => {}
                }
                // Nothing at all began in this time, not even this one's own answer.
                if begun() == before {
                    break;
                }
            }
            let Some(again) = again else {
                self.look();
                return first.await;
            };
            debug!(path = again.url().path(), "no answer yet: asked over a new connection too");
            self.renew(number);
            self.look();
            let mut second = std::pin::pin!(exchange(self.client(), again, &self.0.begun));
            tokio::select! {
                got = &mut first => if got.is_ok() { got } else { second.await },
                got = &mut second => if got.is_ok() { got } else { first.await },
            }
        };
        tokio::select! {
            got = asking => Ok(got),
            Ok(away) = reach.wait_for(|r| matches!(r, Reach::Away(_))) => {
                let why = match *away { Reach::Away(why) => why, Reach::Unknown | Reach::Here => Why::NoAnswer };
                Err(Failure::Away(why))
            }
        }
    }

    /// Settle every doubt, for as long as the returned guard lives. `server`: its base address.
    pub(crate) fn watch(&self, server: &Url) -> Result<Watch, Failure> {
        let bad = |_| Failure::BadUrl(server.to_string());
        let question = server.join("api/auth/methods").map_err(bad)?;
        let asker = Client::builder()
            .timeout(PROBE)
            // Each question over a connection of its own: a kept one may be the dead one.
            .pool_max_idle_per_host(0)
            .user_agent(concat!("chorus/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(Failure::Unreachable)?;
        let line = self.clone();
        Ok(Watch(tokio::spawn(async move { line.settle(asker, question).await })))
    }

    /// Why the server isn't reached, after `found`.
    fn why(&self, found: &Found) -> Why {
        match found {
            Found::LoginPage => Why::LoginPage,
            _ if self.0.cut.load(Ordering::Relaxed) => Why::NoNetwork,
            Found::Server | Found::Nothing { .. } => Why::NoAnswer,
        }
    }

    async fn ask(&self, asker: &Client, question: &Url) -> Found {
        let req = asker.get(question.clone()).headers(Gate::headers(self.gate().as_ref()));
        let got = async { exchange(asker.clone(), req.build()?, &AtomicU64::new(0)).await };
        match got.await {
            Ok((status, headers, body)) => {
                let kind = headers.get(CONTENT_TYPE).and_then(|t| t.to_str().ok());
                match stranger(status, kind, &body) {
                    None => Found::Server,
                    Some(Why::LoginPage) => Found::LoginPage,
                    Some(Why::NoAnswer | Why::NoNetwork | Why::Chosen) => Found::Nothing { slow: false },
                }
            }
            Err(e) => Found::Nothing { slow: e.is_timeout() },
        }
    }

    async fn settle(&self, asker: Client, question: Url) {
        let mut reach = self.reach();
        let mut pause = AGAIN_FIRST;
        loop {
            if self.resting() {
                self.0.doubt.notified().await;
                pause = AGAIN_FIRST;
                continue;
            }
            let before = *self.0.reach.borrow();
            if before == Reach::Here {
                self.0.doubt.notified().await;
                pause = AGAIN_FIRST;
                // Offline mode may have begun meanwhile.
                if self.resting() {
                    continue;
                }
            }
            let heard = self.0.answers.load(Ordering::Relaxed);
            let mut found = self.ask(&asker, &question).await;
            if before == Reach::Here && matches!(found, Found::Nothing { slow: false }) {
                tokio::time::sleep(SECOND_LOOK).await;
                found = self.ask(&asker, &question).await;
            }
            let here = matches!(found, Found::Server) || self.0.answers.load(Ordering::Relaxed) != heard;
            if here {
                // What was kept from before the gap is likely dead.
                if matches!(before, Reach::Away(_)) {
                    self.renew(self.numbered().1);
                }
                self.answered();
                continue;
            }
            self.set(Reach::Away(self.why(&found)));
            tokio::select! {
                () = tokio::time::sleep(pause) => pause = (pause * 2).min(AGAIN_MOST),
                () = self.0.doubt.notified() => {}
                _ = reach.wait_for(|r| *r == Reach::Here) => {}
            }
        }
    }
}

/// The watcher, stopped when this goes.
#[derive(Debug)]
pub struct Watch(tokio::task::JoinHandle<()>);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.abort();
    }
}

enum Found {
    Server,
    LoginPage,
    /// `slow`: silence until the time was up, not a refusal.
    Nothing {
        slow: bool,
    },
}

/// `begun` counts the answers whose head is here.
async fn exchange(client: Client, req: Request, begun: &AtomicU64) -> Result<Answer, reqwest::Error> {
    let resp = client.execute(req).await?;
    begun.fetch_add(1, Ordering::Relaxed);
    let (status, headers) = (resp.status(), resp.headers().clone());
    Ok((status, headers, resp.bytes().await?.to_vec()))
}

/// A question that changes nothing (a batch of reads is a POST).
fn reads(req: &Request) -> bool {
    req.method() == Method::GET || req.url().path().ends_with("/api/batch")
}

/// What takes the server seconds by its nature: asking twice would only double its work.
fn slow(req: &Request) -> bool {
    ["/api/discover", "/api/metadata", "/api/admin", "/api/sync/snapshot"].iter().any(|p| req.url().path().contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_servers_error_is_its_own_answer_and_a_proxys_page_is_not() {
        let why = |status, kind: &str, body: &str| {
            stranger(StatusCode::from_u16(status).unwrap_or_default(), Some(kind), body.as_bytes())
        };
        assert_eq!(why(200, "application/json", "{}"), None);
        assert_eq!(why(502, "application/json", r#"{"error":"the provider did not answer"}"#), None);
        assert_eq!(why(502, "text/html", "<html><title>502 Bad Gateway"), Some(Why::NoAnswer));
        assert_eq!(why(503, "application/json", r#"{"code":503}"#), Some(Why::NoAnswer));
        assert_eq!(why(200, "text/html; charset=utf-8", "<html>Sign in"), Some(Why::LoginPage));
        assert_eq!(why(401, "Text/HTML", "<html>Sign in"), Some(Why::LoginPage));
        assert_eq!(why(429, "text/html", "<html>Too many"), None, "a proxy that counts stands before a server");
        assert_eq!(why(404, "text/plain; charset=utf-8", "404 page not found\n"), Some(Why::NoAnswer));
        assert_eq!(why(404, "text/plain", ""), None, "an older server without this route");
        assert_eq!(why(404, "application/json", r#"{"error":"no such track"}"#), None);
        assert_eq!(stranger(StatusCode::NO_CONTENT, None, b""), None);
    }
}
