use std::error::Error;
use std::fmt;
use std::pin::Pin;
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderValue, LOCATION, RETRY_AFTER, SET_COOKIE};

const PATIENCE: Duration = Duration::from_secs(20);

/// Nothing Authelia says is longer; a page of another server may be.
const LONGEST: usize = 1 << 20;

/// What [`Http::send`] returns: the answer, once it is there.
pub type Reply<'a> = Pin<Box<dyn Future<Output = Result<Response, HttpTrouble>> + Send + 'a>>;

/// Sends the login's requests. [`ReqwestHttp`] is the one that comes with the library; a program with its own HTTP client,
/// proxy or certificates brings another.
pub trait Http: Send + Sync {
    /// Sends one request exactly as it stands. It must not follow a redirect, nor keep or add cookies: the library does.
    /// Any status is an answer; an error is only for no answer at all.
    fn send(&self, request: Request) -> Reply<'_>;
}

/// The kind of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// `GET`
    Get,
    /// `POST`
    Post,
}

/// One request. Its headers and body can hold secrets, so `Debug` leaves their contents out.
#[non_exhaustive]
pub struct Request {
    /// How to ask.
    pub method: Method,
    /// The whole address.
    pub url: String,
    /// Names and values. The user agent isn't among them: that is the client's.
    pub headers: Vec<(&'static str, String)>,
    /// JSON, for a `POST`.
    pub body: Option<String>,
    /// Whether the answer's body is wanted. If not, [`Response::body`] may stay empty.
    pub read: bool,
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let url = self.url.split(['?', '#']).next().unwrap_or_default();
        let headers: Vec<_> = self.headers.iter().map(|(name, _)| name).collect();
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("url", &url)
            .field("headers", &headers)
            .finish_non_exhaustive()
    }
}

/// An answer. It can hold secrets, so `Debug` shows only the status.
#[derive(Clone, Default)]
pub struct Response {
    /// The status, such as 200.
    pub status: u16,
    /// The header `Location`.
    pub location: Option<String>,
    /// The header `Retry-After`, where it is a number of seconds.
    pub retry_after: Option<u64>,
    /// Every `Set-Cookie` header, one entry each.
    pub cookies: Vec<String>,
    /// The body as text. The library needs no more than its first MiB.
    pub body: String,
}

impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response").field("status", &self.status).finish_non_exhaustive()
    }
}

/// Why no answer came: no network, no such host, a certificate that isn't trusted.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{0}")]
pub struct HttpTrouble(String);

impl HttpTrouble {
    /// `text` ends up in logs, so it must hold nothing of the request but where it went.
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }
}

impl From<reqwest::Error> for HttpTrouble {
    fn from(error: reqwest::Error) -> Self {
        // The address may carry a secret of its own after the `?`.
        let error = error.without_url();
        let mut text = error.to_string();
        let mut cause = error.source();
        while let Some(it) = cause {
            text = format!("{text}: {it}");
            cause = it.source();
        }
        Self(text)
    }
}

/// The library's own HTTP client: reqwest, with rustls and the certificates of the public web. It must run inside a tokio
/// runtime.
#[derive(Debug, Clone)]
pub struct ReqwestHttp {
    client: reqwest::Client,
}

impl ReqwestHttp {
    /// `app` is the user agent: the program's own name and version, such as `example/1.0`.
    pub fn new(app: &str) -> Result<Self, HttpTrouble> {
        let client = reqwest::Client::builder()
            .user_agent(app)
            .redirect(reqwest::redirect::Policy::none())
            .referer(false)
            .connect_timeout(PATIENCE)
            .timeout(PATIENCE)
            .build()?;
        Ok(Self { client })
    }

    async fn go(&self, request: Request) -> Result<Response, HttpTrouble> {
        let mut asked = match request.method {
            Method::Get => self.client.get(&request.url),
            Method::Post => self.client.post(&request.url),
        };
        for (name, value) in request.headers {
            let mut value = HeaderValue::from_str(&value).map_err(|_| HttpTrouble::new(format!("a bad {name}")))?;
            // Keeps it out of the HTTP library's own debug messages.
            value.set_sensitive(true);
            asked = asked.header(name, value);
        }
        if let Some(body) = request.body {
            asked = asked.body(body);
        }
        let mut answer = asked.send().await?;
        let mut body = Vec::new();
        while request.read && body.len() < LONGEST {
            let Some(part) = answer.chunk().await? else { break };
            body.extend_from_slice(&part);
        }
        let headers = answer.headers();
        Ok(Response {
            status: answer.status().as_u16(),
            location: text(headers, LOCATION),
            retry_after: text(headers, RETRY_AFTER).and_then(|it| it.trim().parse().ok()),
            cookies: headers.get_all(SET_COOKIE).iter().map(lossy).collect(),
            body: String::from_utf8_lossy(&body).into_owned(),
        })
    }
}

fn text(headers: &HeaderMap, name: reqwest::header::HeaderName) -> Option<String> {
    headers.get(name).map(lossy)
}

fn lossy(value: &HeaderValue) -> String {
    String::from_utf8_lossy(value.as_bytes()).into_owned()
}

impl Http for ReqwestHttp {
    fn send(&self, request: Request) -> Reply<'_> {
        Box::pin(self.go(request))
    }
}
