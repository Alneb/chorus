//! The Last.fm 2.0 scrobble API (`/2.0/`), for clients that speak Last.fm or GNU FM only.
//!
//! The contract is Last.fm's (`track.scrobble`, `track.updateNowPlaying`,
//! `auth.getMobileSession`; error codes from its error-code table), reimplemented. Parameters
//! come from the query string and/or a form body; answers are XML unless `format=json`.
//!
//! **Credentials:** the "password" of `auth.getMobileSession` is a device API key of the user;
//! the session key handed back *is* that key, so a revoked key ends the session. `api_key` and
//! `api_sig` are accepted and not checked: chorus can't know a client's shared secret (Pano's is
//! inside its app), so the session key alone authenticates, as on ListenBrainz's compat API.
//!
//! Not served: the browser flow (`auth.getToken`/`auth.getSession`), and every non-scrobble
//! method. Clients that need them get error 3 with the method's name.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{RawQuery, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use chorus_domain::entity::Recording;
use chorus_domain::id::Mbid;
use chorus_domain::like::{Feeling, LikeTarget};
use chorus_domain::listen::{ImplausibleTime, ListenOrigin, ListenText, NewListen, check_listen_time};
use chorus_domain::time::DurationMs;
use chorus_services::model::DeviceRow;
use chorus_services::scrobble::{NowPlaying, now};
use serde_json::{Value, json};
use tracing::warn;

use crate::{KeyRefusal, LbState, from_secs, scrobbler};

/// Last.fm's batch limit for `track.scrobble`.
pub const MAX_SCROBBLES: usize = 50;

pub(crate) fn router() -> Router<Arc<LbState>> {
    Router::new().route("/2.0/", any(handle)).route("/2.0", any(handle))
}

/// A Last.fm error code with its standard message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    InvalidMethod = 3,
    AuthFailed = 4,
    InvalidParameters = 6,
    OperationFailed = 8,
    InvalidSession = 9,
}

impl Fault {
    const fn message(self) -> &'static str {
        match self {
            Self::InvalidMethod => "Invalid Method - No method with that name in this package",
            Self::AuthFailed => "Authentication Failed - You do not have permissions to access the service",
            Self::InvalidParameters => "Invalid parameters - Your request is missing a required parameter",
            Self::OperationFailed => "Operation failed - Something else went wrong",
            Self::InvalidSession => "Invalid session key - Please re-authenticate",
        }
    }
}

/// The request's parameters: the query string, then the form body (a body value wins).
#[derive(Debug, Default)]
struct Params(HashMap<String, String>);

impl Params {
    fn from(query: Option<&str>, body: &[u8]) -> Self {
        let mut m = HashMap::new();
        for src in [query.unwrap_or("").as_bytes(), body] {
            if let Ok(pairs) = serde_urlencoded::from_bytes::<Vec<(String, String)>>(src) {
                m.extend(pairs);
            }
        }
        Self(m)
    }

    fn get(&self, k: &str) -> Option<&str> {
        self.0.get(k).map(String::as_str).map(str::trim).filter(|v| !v.is_empty())
    }

    /// `name[i]`, or plain `name` for the first item (single-track requests may omit the index).
    fn item(&self, name: &str, i: usize) -> Option<&str> {
        self.get(&format!("{name}[{i}]")).or_else(|| if i == 0 { self.get(name) } else { None })
    }

    /// Whether the client sent an item `i`, blank or not: a blank one is ignored by its code, and
    /// must not hide those after it.
    fn has_item(&self, i: usize) -> bool {
        ["artist", "track", "timestamp"]
            .iter()
            .any(|name| self.0.contains_key(&format!("{name}[{i}]")) || (i == 0 && self.0.contains_key(*name)))
    }
}

/// How the answer is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Xml,
    Json,
}

async fn handle(State(state): State<Arc<LbState>>, RawQuery(query): RawQuery, body: Bytes) -> Response {
    let p = Params::from(query.as_deref(), &body);
    let format =
        if p.get("format").is_some_and(|f| f.eq_ignore_ascii_case("json")) { Format::Json } else { Format::Xml };
    let result = match p.get("method").map(str::to_ascii_lowercase).as_deref() {
        Some("auth.getmobilesession") => mobile_session(&state, &p).await,
        Some("track.scrobble") => scrobble(&state, &p).await,
        Some("track.updatenowplaying") => update_now_playing(&state, &p).await,
        Some("track.love") => love(&state, &p, true).await,
        Some("track.unlove") => love(&state, &p, false).await,
        _ => Err(Fault::InvalidMethod),
    };
    match result {
        Ok(answer) => answer.render(format),
        Err(f) => fault(f, format),
    }
}

/// An answer, kept as data so it renders as XML or JSON from one description.
#[derive(Debug)]
enum Answer {
    Session {
        name: String,
        key: String,
    },
    Scrobbles {
        items: Vec<Item>,
        accepted: usize,
        ignored: usize,
    },
    NowPlaying(Item),
    /// `<lfm status="ok"/>` / `{}` (track.love, track.unlove).
    Empty,
}

/// One track in an answer, with its ignored code (0 = accepted).
#[derive(Debug)]
struct Item {
    artist: String,
    track: String,
    album: String,
    album_artist: String,
    timestamp: Option<i64>,
    ignored: u8,
}

impl Item {
    fn json(&self) -> Value {
        let t = |s: &str| json!({ "corrected": "0", "#text": s });
        let mut v = json!({
            "artist": t(&self.artist), "track": t(&self.track), "album": t(&self.album),
            "albumArtist": t(&self.album_artist),
            "ignoredMessage": { "code": self.ignored.to_string(), "#text": ignored_message(self.ignored) },
        });
        if let Some(ts) = self.timestamp {
            v["timestamp"] = json!(ts.to_string());
        }
        v
    }

    fn xml(&self, out: &mut String) {
        for (tag, text) in [
            ("track", &self.track),
            ("artist", &self.artist),
            ("album", &self.album),
            ("albumArtist", &self.album_artist),
        ] {
            let _ = write!(out, "<{tag} corrected=\"0\">{}</{tag}>", escape(text));
        }
        if let Some(ts) = self.timestamp {
            let _ = write!(out, "<timestamp>{ts}</timestamp>");
        }
        let _ = write!(
            out,
            "<ignoredMessage code=\"{}\">{}</ignoredMessage>",
            self.ignored,
            escape(ignored_message(self.ignored))
        );
    }
}

const fn ignored_message(code: u8) -> &'static str {
    match code {
        0 => "",
        1 => "Artist was ignored",
        2 => "Track was ignored",
        3 => "Timestamp was too old",
        4 => "Timestamp was too new",
        _ => "Ignored",
    }
}

impl Answer {
    fn render(self, f: Format) -> Response {
        match f {
            Format::Json => axum::Json(self.json()).into_response(),
            Format::Xml => xml(&self.xml()),
        }
    }

    fn json(&self) -> Value {
        match self {
            Self::Session { name, key } => json!({ "session": { "name": name, "key": key, "subscriber": 0 } }),
            Self::Scrobbles { items, accepted, ignored } => {
                // Like Last.fm: one scrobble is an object, several are an array.
                let list = match items.as_slice() {
                    [one] => one.json(),
                    many => Value::Array(many.iter().map(Item::json).collect()),
                };
                json!({ "scrobbles": { "scrobble": list, "@attr": { "accepted": accepted, "ignored": ignored } } })
            }
            Self::NowPlaying(item) => json!({ "nowplaying": item.json() }),
            Self::Empty => json!({}),
        }
    }

    fn xml(&self) -> String {
        let mut out = String::from(r#"<lfm status="ok">"#);
        match self {
            Self::Session { name, key } => {
                let _ = write!(
                    out,
                    "<session><name>{}</name><key>{}</key><subscriber>0</subscriber></session>",
                    escape(name),
                    escape(key)
                );
            }
            Self::Scrobbles { items, accepted, ignored } => {
                let _ = write!(out, r#"<scrobbles accepted="{accepted}" ignored="{ignored}">"#);
                for i in items {
                    out.push_str("<scrobble>");
                    i.xml(&mut out);
                    out.push_str("</scrobble>");
                }
                out.push_str("</scrobbles>");
            }
            Self::NowPlaying(item) => {
                out.push_str("<nowplaying>");
                item.xml(&mut out);
                out.push_str("</nowplaying>");
            }
            Self::Empty => {}
        }
        out.push_str("</lfm>");
        out
    }
}

fn xml(body: &str) -> Response {
    let doc = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n{body}");
    ([(header::CONTENT_TYPE, "text/xml; charset=utf-8")], doc).into_response()
}

/// An error: the Last.fm code and message in the body (what clients read), with a matching
/// HTTP status (403 for credentials, 400 for the request, 500 for ours).
fn fault(f: Fault, format: Format) -> Response {
    let code = f as u8;
    let status = match f {
        Fault::AuthFailed | Fault::InvalidSession => StatusCode::FORBIDDEN,
        Fault::InvalidMethod | Fault::InvalidParameters => StatusCode::BAD_REQUEST,
        Fault::OperationFailed => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let body = match format {
        Format::Json => axum::Json(json!({ "error": code, "message": f.message() })).into_response(),
        Format::Xml => {
            xml(&format!(r#"<lfm status="failed"><error code="{code}">{}</error></lfm>"#, escape(f.message())))
        }
    };
    (status, body).into_response()
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Characters XML 1.0 forbids are dropped: one in a title made the whole answer
            // unreadable, and the client sent the stored scrobble again for ever.
            '\u{FFFE}' | '\u{FFFF}' => {}
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

/// `auth.getMobileSession`: username + password (a device key of that user) → the session key.
async fn mobile_session(state: &LbState, p: &Params) -> Result<Answer, Fault> {
    let (Some(user), Some(key)) = (p.get("username"), p.get("password")) else { return Err(Fault::InvalidParameters) };
    let d = device(state, key, Fault::AuthFailed).await?;
    if !d.user.name.eq_ignore_ascii_case(user) {
        return Err(Fault::AuthFailed);
    }
    Ok(Answer::Session { name: d.user.name, key: key.to_owned() })
}

async fn device(state: &LbState, key: &str, refused: Fault) -> Result<DeviceRow, Fault> {
    match scrobbler(state, key).await {
        Ok(d) => Ok(d),
        Err(KeyRefusal::Unknown | KeyRefusal::NoScope) => Err(refused),
        Err(KeyRefusal::Internal) => Err(Fault::OperationFailed),
    }
}

async fn session(state: &LbState, p: &Params) -> Result<DeviceRow, Fault> {
    let sk = p.get("sk").ok_or(Fault::InvalidSession)?;
    device(state, sk, Fault::InvalidSession).await
}

/// The text of item `i`, or the ignored code that explains why there is none.
fn item_text(p: &Params, i: usize) -> Result<ListenText, u8> {
    let artist = p.item("artist", i).unwrap_or("");
    let track = p.item("track", i).unwrap_or("");
    if artist.is_empty() {
        return Err(1);
    }
    let mut t = ListenText::new(artist, track, p.item("album", i)).map_err(|_| 2_u8)?;
    t.release_artist = chorus_domain::listen::optional("albumArtist", p.item("albumArtist", i)).ok().flatten();
    t.duration = p
        .item("duration", i)
        .and_then(|d| d.parse::<u64>().ok())
        .filter(|d| *d > 0)
        .map(|s| DurationMs(s.saturating_mul(1000)));
    t.track_number = p.item("trackNumber", i).and_then(|n| n.parse().ok());
    t.recording_mbid = p.item("mbid", i).and_then(|m| Mbid::<Recording>::parse(m).ok());
    Ok(t)
}

fn echo(p: &Params, i: usize, timestamp: Option<i64>, ignored: u8) -> Item {
    let s = |k: &str| p.item(k, i).unwrap_or("").to_owned();
    Item {
        artist: s("artist"),
        track: s("track"),
        album: s("album"),
        album_artist: s("albumArtist"),
        timestamp,
        ignored,
    }
}

/// `track.scrobble`: up to 50 `artist[i]`, `track[i]`, `timestamp[i]` (+ optional fields).
async fn scrobble(state: &LbState, p: &Params) -> Result<Answer, Fault> {
    let d = session(state, p).await?;
    // Counting stops one past the limit: enough to refuse an oversized batch.
    let n = (0..=MAX_SCROBBLES).take_while(|i| p.has_item(*i)).count();
    if n == 0 || n > MAX_SCROBBLES {
        return Err(Fault::InvalidParameters);
    }
    let now = now();
    let mut items = Vec::with_capacity(n);
    let mut listens = Vec::with_capacity(n);
    for i in 0..n {
        let text = item_text(p, i);
        let ts = match (p.item("timestamp", i).and_then(|t| t.parse::<i64>().ok()), &text) {
            (Some(ts), _) => ts,
            // A wholly blank item: ignored, like one with a time.
            (None, Err(code)) => {
                items.push(echo(p, i, None, *code));
                continue;
            }
            (None, Ok(_)) => return Err(Fault::InvalidParameters),
        };
        let verdict = match (text, check_listen_time(from_secs(ts), now)) {
            (Err(code), _) => Err(code),
            (Ok(_), Err(ImplausibleTime::TooOld)) => Err(3),
            (Ok(_), Err(ImplausibleTime::TooNew)) => Err(4),
            (Ok(text), Ok(())) => Ok(text),
        };
        match verdict {
            Ok(text) => {
                items.push(echo(p, i, Some(ts), 0));
                listens.push(NewListen {
                    user: d.user.id,
                    at: from_secs(ts),
                    text,
                    origin: ListenOrigin::External { client: d.id },
                    recording: None,
                });
            }
            Err(code) => items.push(echo(p, i, Some(ts), code)),
        }
    }
    state.scrobbles.submit(&listens).await.map_err(|e| {
        warn!(error = %e, "storing Last.fm-style scrobbles failed");
        Fault::OperationFailed
    })?;
    // A duplicate counts as accepted: the client's job is done, and chorus already has it.
    Ok(Answer::Scrobbles { accepted: listens.len(), ignored: n - listens.len(), items })
}

/// `track.updateNowPlaying`.
async fn update_now_playing(state: &LbState, p: &Params) -> Result<Answer, Fault> {
    let d = session(state, p).await?;
    match item_text(p, 0) {
        Ok(text) => {
            state.scrobbles.set_now_playing(d.user.id, NowPlaying { text, device: d.id, since: now(), track: None });
            Ok(Answer::NowPlaying(echo(p, 0, None, 0)))
        }
        Err(code) => Ok(Answer::NowPlaying(echo(p, 0, None, code))),
    }
}

/// `track.love` / `track.unlove` (`artist`, `track`): a like of that text, linked to the
/// library when chorus has the track, and mirrored to the user's Last.fm and ListenBrainz.
/// Unlove clears a love but leaves a hate set through ListenBrainz.
async fn love(state: &LbState, p: &Params, on: bool) -> Result<Answer, Fault> {
    let d = session(state, p).await?;
    let artist = p.get("artist").unwrap_or("");
    let track = p.get("track").unwrap_or("");
    let text = ListenText::new(artist, track, None).map_err(|_| Fault::InvalidParameters)?;
    let target = LikeTarget::Text(Box::new(text));
    let done = if on {
        state.scrobbles.set_like(d.user.id, target, Some(Feeling::Love)).await
    } else {
        state.scrobbles.unlove(d.user.id, target).await
    };
    done.map_err(|e| {
        warn!(error = %e, "storing a love failed");
        Fault::OperationFailed
    })?;
    Ok(Answer::Empty)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_and_plain_parameters_merge_from_query_and_body() {
        let p = Params::from(Some("method=track.scrobble&format=json"), b"artist%5B0%5D=Burial&track=Archangel&sk=k");
        assert_eq!(p.item("artist", 0), Some("Burial"));
        assert_eq!(p.item("track", 0), Some("Archangel"));
        assert_eq!(p.item("track", 1), None);
        assert_eq!(p.get("format"), Some("json"));
    }

    #[test]
    fn xml_is_escaped() {
        assert_eq!(escape(r#"<a & "b">"#), "&lt;a &amp; &quot;b&quot;&gt;");
        assert_eq!(escape("Arch\u{b}angel\u{0}\u{FFFF}\n"), "Archangel\n", "XML has no way to write these");
        let a = Answer::Session { name: "o&o".into(), key: "k".into() };
        assert!(a.xml().contains("<name>o&amp;o</name>"));
    }
}
