//! Why a request failed, and what a caller does about it.

use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::HeaderMap;
use thiserror::Error;

use crate::line::{Why, stranger};

/// Why a request failed.
#[derive(Debug, Error)]
pub enum Failure {
    #[error("{0} is not a valid server URL (use https://host[:port])")]
    BadUrl(String),
    /// The request never got an answer (DNS, connect, TLS, timeout, a cut connection).
    #[error("chorus can't be reached: {}", plainly(.0))]
    Unreachable(#[source] reqwest::Error),
    /// The server is known to be out of reach: not asked ([`crate::line`]).
    #[error("{0}")]
    Away(Why),
    /// The server answered with an error status (its `{"error": …}` message, or the body).
    #[error("{}", answered(*.status, .message, *.retry_after))]
    Status {
        status: StatusCode,
        message: String,
        /// How long it asked to be left alone (`Retry-After` in seconds; 429 and 503 carry it).
        retry_after: Option<Duration>,
    },
    /// A success whose body isn't what this client expects.
    #[error("unexpected answer from the server: {0}")]
    Decode(String),
    /// A success that is whole, but says something this version doesn't know: the server is newer.
    #[error("this version doesn't understand the server's answer: {0}")]
    Unknown(String),
}

/// What went wrong with a connection, in words for a person: reqwest's own name the whole address, which
/// helps nobody and may carry a signature.
pub(crate) fn plainly(e: &reqwest::Error) -> &'static str {
    if e.is_timeout() {
        "no answer in time"
    } else if e.is_connect() || e.is_request() {
        "no connection"
    } else {
        "the connection broke off"
    }
}

/// What an error answer comes to, for a person: chorus's own reason alone, where it gives one. Without a
/// message it wasn't chorus that spoke ([`Failure::refused`]).
fn answered(status: StatusCode, message: &str, wait: Option<Duration>) -> String {
    match status.as_u16() {
        429 => {
            let said = if message.is_empty() { "too many requests from here at once" } else { message };
            match wait.filter(|_| !said.contains("try again")) {
                Some(wait) => format!("{said}; try again in {} s", wait.as_secs().max(1)),
                None => said.to_owned(),
            }
        }
        502..=504 if message.is_empty() => format!("{}: only the proxy in front of it answers", Why::NoAnswer),
        // chorus gives a reason with its own.
        403 if message.is_empty() => "a firewall in front of chorus refuses this app (403)".to_owned(),
        _ if message.is_empty() => format!("chorus answered {status}"),
        // Written for a program: a person's key was revoked, or their session is over.
        401 if message.contains("session cookie") => "this device isn't signed in any more: sign in again".to_owned(),
        // A fault of its own: the number is what the server's log has too.
        500 => format!("chorus answered {status}: {message}"),
        _ => message.to_owned(),
    }
}

/// An error answer in words, for those who read it themselves (the player).
pub(crate) fn words(status: StatusCode, content_type: Option<&str>, headers: &HeaderMap, body: &[u8]) -> String {
    match stranger(status, content_type, body) {
        // A page that refuses is a firewall's, unless somebody has to sign in.
        Some(Why::LoginPage) if status != StatusCode::FORBIDDEN => Why::LoginPage.to_string(),
        _ => Failure::refused(status, headers, body).to_string(),
    }
}

/// What to do about a [`Failure`] (CLIENT-CORE.md, the admission table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Try again later: the request never arrived, or the server couldn't judge it.
    Retry,
    /// Keep the data and stop: the key is revoked or lacks a scope. A new login fixes it.
    HoldForCredentials,
    /// Sending the same request again will fail the same way.
    Refused,
}

/// How long to hold a request back that a proxy didn't let through for coming too soon after others (429): nothing was
/// done of it, and in a moment it may pass. `None`: another answer, or a wait somebody should hear of.
pub(super) fn short_wait(status: StatusCode, headers: &HeaderMap) -> Option<Duration> {
    const SHORT: u64 = 5;
    let secs: u64 = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?.trim().parse().ok()?;
    (status == StatusCode::TOO_MANY_REQUESTS && secs <= SHORT).then(|| Duration::from_secs(secs.max(1)))
}

impl Failure {
    pub fn admission(&self) -> Admission {
        match self {
            // A bad URL is a configuration error; the same request can never work.
            Self::BadUrl(_) => Admission::Refused,
            // A decode failure is retried too: only safe because every request this client
            // retries is idempotent (play events are keyed by (play, seq); sync is read-only).
            Self::Unreachable(_) | Self::Away(_) | Self::Decode(_) | Self::Unknown(_) => Admission::Retry,
            Self::Status { status, .. } => match status.as_u16() {
                401 | 403 => Admission::HoldForCredentials,
                408 | 429 | 500..=599 => Admission::Retry,
                _ => Admission::Refused,
            },
        }
    }

    /// An error answer.
    pub(super) fn refused(status: StatusCode, headers: &HeaderMap, body: &[u8]) -> Self {
        let wait = headers.get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()?.trim().parse().ok());
        Self::Status { status, message: error_message(status, body), retry_after: wait.map(Duration::from_secs) }
    }

    /// The server knows who asks, and their role on this one thing isn't enough (a playlist no longer
    /// shared for changes): no other credential helps, unlike a missing scope.
    pub fn is_not_theirs(&self) -> bool {
        matches!(self, Self::Status { message, .. } if self.is_closed() && !message.starts_with(chorus_wire::error::LACKS))
    }

    /// The server knows who asks and doesn't let them: a download to the server, to a guest (GUESTS.md).
    pub fn is_closed(&self) -> bool {
        matches!(self, Self::Status { status, .. } if *status == StatusCode::FORBIDDEN)
    }

    /// A proxy answered that it finds no server, as while chorus is restarted.
    pub(crate) fn is_a_proxys(&self) -> bool {
        matches!(self, Self::Status { status, message, .. } if message.is_empty() && matches!(status.as_u16(), 502..=504))
    }

    /// The server is there and can't get this now: a streaming service refuses it, or is left alone.
    pub(crate) fn is_not_now(&self) -> bool {
        matches!(self, Self::Status { status, .. } if matches!(status.as_u16(), 502..=504)) && !self.is_a_proxys()
    }

    /// The server failed at what was asked (500): it is there, and may well do something else.
    pub(crate) fn is_its_fault(&self) -> bool {
        matches!(self, Self::Status { status: StatusCode::INTERNAL_SERVER_ERROR, .. })
    }

    /// What was asked can't be done as things are (409): a service that gives no answer now, say.
    pub fn is_conflict(&self) -> bool {
        matches!(self, Self::Status { status, .. } if *status == StatusCode::CONFLICT)
    }

    /// The server says the object doesn't exist (any more).
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::Status { status, .. } if *status == StatusCode::NOT_FOUND)
    }
}

/// The server's `{"error": "…"}` message. Any other text (cut to 500 characters) isn't chorus's own, and is told
/// with the number; a web page says nothing, and neither does a proxy that is busy or finds no server.
fn error_message(status: StatusCode, body: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned))
        .unwrap_or_else(|| {
            let text = String::from_utf8_lossy(body);
            let cut: String = text.trim().chars().take(500).collect();
            match status.as_u16() {
                429 | 502..=504 => String::new(),
                _ if cut.is_empty() || cut.starts_with('<') => String::new(),
                500 => cut,
                _ => format!("chorus answered {status}: {cut}"),
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(code: u16) -> Failure {
        Failure::refused(StatusCode::from_u16(code).unwrap(), &HeaderMap::new(), b"")
    }

    #[test]
    fn a_refusal_keeps_how_long_the_server_asked_for() {
        let wait = |said: &'static str| {
            let headers = HeaderMap::from_iter([(reqwest::header::RETRY_AFTER, said.parse().unwrap())]);
            match Failure::refused(StatusCode::TOO_MANY_REQUESTS, &headers, b"") {
                Failure::Status { retry_after, .. } => retry_after,
                other => panic!("{other}"),
            }
        };
        assert_eq!(wait("30"), Some(Duration::from_secs(30)));
        assert_eq!(wait("Wed, 21 Oct 2026 07:28:00 GMT"), None, "a date reads as nothing said");
    }

    #[test]
    fn only_a_short_wait_is_waited_out() {
        let after = |secs: &str| HeaderMap::from_iter([(reqwest::header::RETRY_AFTER, secs.parse().unwrap())]);
        let limited = StatusCode::TOO_MANY_REQUESTS;
        assert_eq!(short_wait(limited, &after("0")), Some(Duration::from_secs(1)));
        assert_eq!(short_wait(limited, &after("3")), Some(Duration::from_secs(3)));
        assert_eq!(short_wait(limited, &after("600")), None, "a lock after wrong passwords is told");
        assert_eq!(short_wait(limited, &HeaderMap::new()), None);
        assert_eq!(short_wait(StatusCode::SERVICE_UNAVAILABLE, &after("1")), None);
    }

    #[test]
    fn failures_are_admitted_by_class() {
        assert_eq!(status(401).admission(), Admission::HoldForCredentials);
        assert_eq!(status(403).admission(), Admission::HoldForCredentials);
        for code in [408, 429, 500, 502, 503] {
            assert_eq!(status(code).admission(), Admission::Retry, "{code}");
        }
        for code in [400, 404, 409, 422] {
            assert_eq!(status(code).admission(), Admission::Refused, "{code}");
        }
        assert_eq!(Failure::Decode("x".into()).admission(), Admission::Retry);
        assert!(status(404).is_not_found() && !status(410).is_not_found());
    }

    #[test]
    fn error_bodies_give_their_message() {
        let not_found = |body: &[u8]| error_message(StatusCode::NOT_FOUND, body);
        assert_eq!(not_found(br#"{"error":"no such track"}"#), "no such track");
        assert_eq!(not_found(b"no route"), "chorus answered 404 Not Found: no route");
        assert_eq!(not_found(b"<html>404"), "");
        assert_eq!(error_message(StatusCode::BAD_GATEWAY, b"Bad Gateway"), "");
    }

    #[test]
    fn whose_trouble_it_is_is_said() {
        let said = |code: u16, kind: &str, body: &str| {
            words(StatusCode::from_u16(code).unwrap(), Some(kind), &HeaderMap::new(), body.as_bytes())
        };
        let (json, page) = ("application/json", "text/html");
        assert_eq!(
            said(502, json, r#"{"error":"YouTube is limiting this server"}"#),
            "YouTube is limiting this server"
        );
        assert_eq!(said(400, json, r#"{"error":"chorus can't read this link"}"#), "chorus can't read this link");
        assert_eq!(said(503, json, r#"{"error":"the library is read-only"}"#), "the library is read-only");
        assert_eq!(said(404, "text/plain", ""), "chorus answered 404 Not Found");
        assert_eq!(
            said(401, json, r#"{"error":"log in (session cookie) or send a key"}"#),
            "this device isn't signed in any more: sign in again"
        );
        assert_eq!(
            said(503, "text/plain", "no server"),
            "chorus can't be reached: only the proxy in front of it answers"
        );
        assert_eq!(said(502, page, "<html>"), "chorus can't be reached: only the proxy in front of it answers");
        assert_eq!(said(401, page, "<html>"), "a login page answers instead of chorus");
        assert_eq!(said(403, page, "<html>"), "a firewall in front of chorus refuses this app (403)");
        assert_eq!(said(403, json, r#"{"error":"not for guests"}"#), "not for guests");
        assert_eq!(said(429, page, "<html>"), "too many requests from here at once");
        assert_eq!(
            said(500, json, r#"{"error":"internal error"}"#),
            "chorus answered 500 Internal Server Error: internal error"
        );
        let headers = HeaderMap::from_iter([(reqwest::header::RETRY_AFTER, "30".parse().unwrap())]);
        let limited = Failure::refused(StatusCode::TOO_MANY_REQUESTS, &headers, b"");
        assert_eq!(limited.to_string(), "too many requests from here at once; try again in 30 s");
    }
}
