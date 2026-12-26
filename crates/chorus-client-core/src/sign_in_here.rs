//! Letting this app in as whoever just signed in at the login page in front of the server, without a second question.
//!
//! An app that asked that page for name and password holds its session. Where chorus's own login asks the same
//! identity provider, that session is all a browser would need: `/auth/oidc/login`, the provider, and back. The app
//! goes that way itself, approves its own code as that person, and ends the browser session again.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use chorus_wire::pairing::UserCodeBody;
use reqwest::header::{COOKIE, LOCATION, SET_COOKIE};
use reqwest::{Response, StatusCode, Url};

use crate::gate::Gate;

/// What the app's own browser, or its own login, holds for an address of the login page. Such a page may keep the
/// session that signs in to apps for itself and give its sites a lesser one (porter does), so the gate's cookie alone
/// doesn't get through its login. Asked while signing in, and never stored.
#[derive(Clone, Default)]
pub struct LoginPage(Option<Arc<Cookies>>);

type Cookies = dyn Fn(&Url) -> Option<String> + Send + Sync;

impl LoginPage {
    /// `cookies`: the `Cookie` header a browser would send to that address, and to no other.
    pub fn new(cookies: impl Fn(&Url) -> Option<String> + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(cookies)))
    }

    /// A login at `address` that holds `cookies` for it.
    pub fn at(address: &str, cookies: String) -> Self {
        let Ok(address) = Url::parse(address) else { return Self::default() };
        Self::new(move |url| (url.origin() == address.origin()).then(|| cookies.clone()))
    }

    fn cookies(&self, url: &Url) -> String {
        self.0.as_ref().and_then(|cookies| cookies(url)).unwrap_or_default()
    }
}

/// Without the cookies: they log someone in.
impl std::fmt::Debug for LoginPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginPage").finish_non_exhaustive()
    }
}

/// More redirects than any login takes.
const STEPS: usize = 12;

/// The walk through the login: whom it may tell the session, and the cookies got on the way.
struct Walk {
    http: reqwest::Client,
    server: Url,
    session: String,
    page: LoginPage,
    got: HashMap<String, HashMap<String, String>>,
}

/// Approve `code` at `server` as whoever `gate`'s session belongs to. An error says why the person has to be asked.
pub(crate) async fn approve(server: &Url, gate: &Gate, page: &LoginPage, code: &str) -> Result<(), String> {
    let headers = Gate::headers(Some(gate));
    let session = headers.get(COOKIE).and_then(|v| v.to_str().ok()).ok_or("the login page gave no session")?;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("chorus/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;
    let (session, page) = (session.to_owned(), page.clone());
    let mut walk = Walk { http, server: server.clone(), session, page, got: HashMap::new() };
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
        // chorus itself gets no more than the gate lets it see.
        let page = if host(at) == host(&self.server) { String::new() } else { self.page.cookies(at) };
        // By name, the newest last: what came on the way replaces what the app held before.
        let mut sent: BTreeMap<&str, &str> = pairs(&self.session).chain(pairs(&page)).collect();
        let own = self.got.get(host(at)).into_iter().flatten();
        sent.extend(own.map(|(name, value)| (name.as_str(), value.as_str())));
        Ok(sent.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("; "))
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

/// The names and values of a `Cookie` header.
fn pairs(cookies: &str) -> impl Iterator<Item = (&str, &str)> {
    cookies.split(';').filter_map(|pair| pair.trim().split_once('='))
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

    /// Porter keeps the session that signs in to apps for its own address: with the gate's cookie alone its login
    /// asked again, and the app fell back to a code (the owner, 2026-12-26).
    #[test]
    fn the_login_page_gets_its_own_cookies_and_nobody_else_does() {
        let url = |s: &str| Url::parse(s).unwrap();
        let mut walk = Walk {
            http: reqwest::Client::new(),
            server: url("https://music.example.org/"),
            session: "site=s1".to_owned(),
            page: LoginPage::at("https://auth.example.org", "site=s1; main=m1".to_owned()),
            got: HashMap::new(),
        };
        let sent = |walk: &Walk, to: &str| walk.cookies(&url(to));
        assert_eq!(sent(&walk, "https://auth.example.org/authorize?x=1").unwrap(), "main=m1; site=s1");
        assert_eq!(sent(&walk, "https://music.example.org/auth/oidc/login").unwrap(), "site=s1");
        assert_eq!(sent(&walk, "https://other.example.org/").unwrap(), "site=s1");
        for elsewhere in ["http://auth.example.org/", "https://auth.example.org.evil.net/", "https://evil.net/"] {
            assert!(sent(&walk, elsewhere).is_err(), "{elsewhere}");
        }
        // An app's browser answers for every address: what it holds for chorus is still not used.
        walk.page = LoginPage::new(|_| Some("main=m1".to_owned()));
        assert_eq!(sent(&walk, "https://music.example.org/").unwrap(), "site=s1");
        walk.got.entry("auth.example.org".to_owned()).or_default().insert("main".to_owned(), "m2".to_owned());
        assert_eq!(sent(&walk, "https://auth.example.org/").unwrap(), "main=m2; site=s1");
        assert!(!format!("{:?}", walk.page).contains("m1"));
    }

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
