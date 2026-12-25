//! Letting this app in as whoever just signed in at the login page in front of the server, without a second question.
//!
//! An app that asked that page for name and password holds its session. Where chorus's own login asks the same
//! identity provider, that session is all a browser would need: `/auth/oidc/login`, the provider, and back. The app
//! goes that way itself, approves its own code as that person, and ends the browser session again.

use std::collections::HashMap;
use std::time::Duration;

use chorus_wire::pairing::UserCodeBody;
use reqwest::header::{COOKIE, LOCATION, SET_COOKIE};
use reqwest::{Response, StatusCode, Url};

use crate::gate::Gate;

/// More redirects than any login takes.
const STEPS: usize = 12;

/// The walk through the login: whom it may tell the session, and the cookies got on the way.
struct Walk {
    http: reqwest::Client,
    server: Url,
    session: String,
    got: HashMap<String, HashMap<String, String>>,
}

/// Approve `code` at `server` as whoever `gate`'s session belongs to. An error says why the person has to be asked.
pub(crate) async fn approve(server: &Url, gate: &Gate, code: &str) -> Result<(), String> {
    let headers = Gate::headers(Some(gate));
    let session = headers.get(COOKIE).and_then(|v| v.to_str().ok()).ok_or("the login page gave no session")?;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("chorus/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;
    let mut walk = Walk { http, server: server.clone(), session: session.to_owned(), got: HashMap::new() };
    walk.sign_in().await?;
    let done = walk.post("api/auth/device/approve", Some(code)).await;
    // The key is what stays; this session was only for the approval.
    let _ = walk.post("auth/logout", None).await;
    match done?.status() {
        StatusCode::OK => Ok(()),
        other => Err(format!("the approval was answered with {other}")),
    }
}

impl Walk {
    async fn sign_in(&mut self) -> Result<(), String> {
        let mut at = self.server.join("auth/oidc/login").map_err(|e| e.to_string())?;
        for _ in 0..STEPS {
            let resp = self.http.get(at.clone()).header(COOKIE, self.cookies(&at)?).send().await;
            // Without the address: a login's holds secrets.
            let resp = resp.map_err(|e| e.without_url().to_string())?;
            self.keep(&at, &resp);
            let to = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok());
            let (true, Some(to)) = (resp.status().is_redirection(), to) else {
                return Err(format!("{} asks something, or refuses ({})", host(&at), resp.status()));
            };
            at = at.join(to).map_err(|e| e.to_string())?;
            if at.origin() == self.server.origin() && at.path() == self.server.path() {
                return Ok(());
            }
        }
        Err("the login goes round in circles".to_owned())
    }

    async fn post(&self, path: &str, code: Option<&str>) -> Result<Response, String> {
        let at = self.server.join(path).map_err(|e| e.to_string())?;
        let mut request = self.http.post(at.clone()).header(COOKIE, self.cookies(&at)?);
        if let Some(code) = code {
            request = request.json(&UserCodeBody { user_code: code.to_owned() });
        }
        request.send().await.map_err(|e| e.without_url().to_string())
    }

    /// The cookies a browser would send to `at`; an error for a place the session is not for.
    fn cookies(&self, at: &Url) -> Result<String, String> {
        if at.scheme() != self.server.scheme() || !related(host(&self.server), host(at)) {
            return Err(format!("the login leads to {}, which this session is not for", host(at)));
        }
        let own = self.got.get(host(at));
        let newer = |pair: &&str| {
            let name = pair.split('=').next().unwrap_or_default();
            !own.is_some_and(|got| got.contains_key(name))
        };
        let session = self.session.split("; ").filter(newer).map(str::to_owned);
        let own = own.into_iter().flatten().map(|(name, value)| format!("{name}={value}"));
        Ok(session.chain(own).collect::<Vec<_>>().join("; "))
    }

    fn keep(&mut self, at: &Url, resp: &Response) {
        let own = self.got.entry(host(at).to_owned()).or_default();
        for line in resp.headers().get_all(SET_COOKIE).iter().filter_map(|v| v.to_str().ok()) {
            if let Some((name, value)) = line.split(';').next().and_then(|pair| pair.split_once('=')) {
                own.insert(name.trim().to_owned(), value.trim().to_owned());
            }
        }
    }
}

fn host(url: &Url) -> &str {
    url.host_str().unwrap_or_default()
}

/// Whether the login of `server` may be at `other`: the same machine, or a name beside it or above it. The session in
/// front of a server is a cookie of that shared domain.
fn related(server: &str, other: &str) -> bool {
    let Some((_, domain)) = server.split_once('.').filter(|(_, d)| d.contains('.')) else { return server == other };
    let numeric = server.parse::<std::net::IpAddr>().is_ok();
    server == other
        || !numeric && (other == domain || other.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_goes_only_where_its_domain_is() {
        for other in ["music.example.org", "auth.example.org", "example.org"] {
            assert!(related("music.example.org", other), "{other}");
        }
        for other in ["example.com", "badexample.org", "org", "music.example.org.evil.net"] {
            assert!(!related("music.example.org", other), "{other}");
        }
        assert!(!related("example.org", "other.org"));
        assert!(related("127.0.0.1", "127.0.0.1"));
        assert!(!related("192.168.1.5", "10.168.1.5"));
    }
}
