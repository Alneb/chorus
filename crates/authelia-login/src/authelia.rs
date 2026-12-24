use std::fmt;
use std::sync::Arc;

use serde_json::{Value, json};
use url::Url;

use crate::cookies::Cookies;
use crate::http::{Http, Method, Request, Response};
use crate::keys::{KeyAnswer, KeyOptions};
use crate::trouble::Trouble;

/// The end of the name of the cookie a request must repeat in a header.
const CSRF: &str = "_csrf";

/// How many redirects lead to the login at most.
const HOPS: usize = 4;

/// What a step left to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Nothing: [`Authelia::cookie`] opens the way.
    Done,
    /// One more proof, of a kind [`Authelia::ways`] knows.
    SecondFactor,
}

/// The second proofs this person can give here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
#[expect(clippy::struct_excessive_bools, reason = "each is a way of its own, and any mix of them can be")]
pub struct Ways {
    /// A security key or passkey: [`Authelia::key_options`], then [`Authelia::key`].
    pub key: bool,
    /// A one-time code: [`Authelia::code`].
    pub code: bool,
    /// The password, after a passkey that didn't count for both: [`Authelia::second_password`].
    pub password: bool,
    /// The person's own choice in Authelia is the key.
    pub prefers_key: bool,
}

/// One login at an Authelia, by the API its own web page uses.
///
/// Its steps go one after another. It holds the login's cookies in memory only, and no password. Its `Debug` output shows
/// the names of the cookies, never what they hold.
pub struct Authelia {
    http: Arc<dyn Http>,
    address: String,
    target: String,
    at: Url,
    cookies: Cookies,
}

impl fmt::Debug for Authelia {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Authelia")
            .field("address", &self.address)
            .field("cookies", &self.cookies.names())
            .finish_non_exhaustive()
    }
}

impl Authelia {
    /// The Authelia at `address`, such as `https://auth.example.com`, for a person who wants to reach `target` behind it.
    /// [`Authelia::in_front_of`] finds the address by itself.
    ///
    /// Fails with [`Trouble::InTheClear`] for a login on plain http in front of an https target.
    pub fn new(http: Arc<dyn Http>, address: &str, target: &str) -> Result<Self, Trouble> {
        let at = web(address).ok_or(Trouble::NotAnAddress)?;
        let goal = web(target).ok_or(Trouble::NotAnAddress)?;
        if at.scheme() != "https" && goal.scheme() != "http" {
            return Err(Trouble::InTheClear);
        }
        // Only where it is: no name, question or place in the page.
        let address = format!("{}{}", at.origin().ascii_serialization(), at.path().trim_end_matches('/'));
        let cookies = Cookies::new(at.host_str().unwrap_or_default());
        Ok(Self { http, address, target: target.to_owned(), at, cookies })
    }

    /// The Authelia in front of `target`, found as a browser finds it: by where it is sent. `None` when nothing stands
    /// there, or something else does.
    pub async fn in_front_of(http: Arc<dyn Http>, target: &str) -> Result<Option<Self>, Trouble> {
        let mut from = web(target).ok_or(Trouble::NotAnAddress)?;
        let mut url = target.to_owned();
        let safe = from.scheme() == "https";
        for _ in 0..HOPS {
            // Some gates send only a browser to the login, and anything else a bare 401.
            let headers = vec![("Accept", "text/html".to_owned()), ("Sec-Fetch-Mode", "navigate".to_owned())];
            let request = Request { method: Method::Get, url: url.clone(), headers, body: None, read: false };
            let answer = http.send(request).await.map_err(Trouble::Unreachable)?;
            let Some(to) = sent_to(&from, &answer) else { return Ok(None) };
            // Where Authelia sends a browser afterwards: only its redirect has one.
            if to.query_pairs().any(|(name, _)| name == "rd") {
                if safe && to.scheme() != "https" {
                    return Err(Trouble::InTheClear);
                }
                let mut found = Self::new(http, to.as_str(), &url)?;
                return match found.state().await {
                    Ok(_) => Ok(Some(found)),
                    Err(trouble @ Trouble::Unreachable(_)) => Err(trouble),
                    Err(_) => Ok(None),
                };
            }
            if safe && to.scheme() != "https" {
                return Ok(None);
            }
            url = to.to_string();
            from = to;
        }
        Ok(None)
    }

    /// Authelia's address, without a slash after it: `https://auth.example.com`.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// The address behind it that the person wants to reach.
    pub fn target(&self) -> &str {
        &self.target
    }

    /// Authelia's own name for a person: its host, to show before a password is typed.
    pub fn host(&self) -> &str {
        self.at.host_str().unwrap_or_default()
    }

    /// Name and password. `remember`: for as long as Authelia lets a login stay, instead of until it is idle.
    pub async fn password(&mut self, user: &str, password: &str, remember: bool) -> Result<Next, Trouble> {
        let body =
            json!({ "username": user, "password": password, "keepMeLoggedIn": remember, "requestMethod": "GET" });
        self.step("firstfactor", body).await
    }

    /// The question for a passkey in place of name and password; `None` where Authelia doesn't offer that.
    pub async fn passkey_options(&mut self) -> Result<Option<KeyOptions>, Trouble> {
        match self.options("firstfactor/passkey").await {
            Ok(options) => Ok(Some(options)),
            Err(Trouble::Refused { .. } | Trouble::Unexpected(_)) => Ok(None),
            Err(trouble) => Err(trouble),
        }
    }

    /// What the passkey said to [`Authelia::passkey_options`]. `remember` as in [`Authelia::password`].
    pub async fn passkey(&mut self, answer: &KeyAnswer, remember: bool) -> Result<Next, Trouble> {
        let body = json!({ "response": answer.value(), "keepMeLoggedIn": remember, "requestMethod": "GET" });
        self.step("firstfactor/passkey", body).await
    }

    /// What can be the second proof, after a first step that asks for one.
    pub async fn ways(&mut self) -> Result<Ways, Trouble> {
        let state = self.state().await?;
        // As the web page: this also makes the best way the person has their preferred one, where they have chosen none.
        let person = self.ask(Method::Post, "user/info", Some(json!({}))).await?;
        if !person.is_object() {
            return Err(Trouble::Unexpected("nothing about the person".to_owned()));
        }
        let offered = self.ask(Method::Get, "configuration", None).await?;
        let offers = |way: &str| {
            offered["available_methods"].as_array().is_some_and(|all| all.iter().any(|it| it.as_str() == Some(way)))
        };
        Ok(Ways {
            key: person["has_webauthn"] == true && offers("webauthn"),
            code: person["has_totp"] == true && offers("totp"),
            password: state["factor_knowledge"] == false,
            prefers_key: person["method"] == "webauthn",
        })
    }

    /// The question for a security key, to [`KeyOptions::ask`].
    pub async fn key_options(&mut self) -> Result<KeyOptions, Trouble> {
        self.options("secondfactor/webauthn").await
    }

    /// What the key said to [`Authelia::key_options`].
    pub async fn key(&mut self, answer: &KeyAnswer) -> Result<Next, Trouble> {
        self.step("secondfactor/webauthn", json!({ "response": answer.value() })).await
    }

    /// The code of an authenticator app. Spaces in it don't matter.
    pub async fn code(&mut self, code: &str) -> Result<Next, Trouble> {
        let code: String = code.chars().filter(|it| !it.is_whitespace()).collect();
        self.step("secondfactor/totp", json!({ "token": code })).await
    }

    /// The password as the second proof.
    pub async fn second_password(&mut self, password: &str) -> Result<Next, Trouble> {
        self.step("secondfactor/password", json!({ "password": password })).await
    }

    /// For the `Cookie` header of every request to `url`, such as [`Authelia::target`]: `name=value`. `None` when the login
    /// isn't for that address. Whoever holds it is signed in: keep it as a password is kept, and send it nowhere else.
    pub fn cookie(&self, url: &str) -> Option<String> {
        let to = web(url)?;
        if to.scheme() != "https" && self.at.scheme() != "http" {
            return None;
        }
        self.cookies.header(to.host_str()?, Some(CSRF))
    }

    /// Ends the login.
    pub async fn sign_out(&mut self) -> Result<(), Trouble> {
        self.state().await?; // brings what a sign-out must show
        self.ask(Method::Post, "logout", Some(json!({}))).await?;
        Ok(())
    }

    async fn state(&mut self) -> Result<Value, Trouble> {
        let state = self.ask(Method::Get, "state", None).await?;
        if state["authentication_level"].is_null() {
            return Err(Trouble::Unexpected("no state".to_owned()));
        }
        Ok(state)
    }

    async fn step(&mut self, path: &str, mut body: Value) -> Result<Next, Trouble> {
        body["targetURL"] = Value::from(self.target.as_str());
        let data = self.ask(Method::Post, path, Some(body)).await?;
        // Authelia names the target only once this login opens it.
        if data["redirect"].as_str().is_some_and(|it| !it.is_empty()) {
            return Ok(Next::Done);
        }
        let state = self.state().await?;
        if state["password_change_required"] == true {
            return Err(Trouble::NeedsPage("the password must be changed first"));
        }
        if state["authentication_level"].as_u64().unwrap_or(0) >= 2 {
            return Err(Trouble::Unexpected("signed in, but not for the target".to_owned()));
        }
        Ok(Next::SecondFactor)
    }

    async fn options(&mut self, path: &str) -> Result<KeyOptions, Trouble> {
        let data = self.ask(Method::Get, path, None).await?;
        KeyOptions::read(&data["publicKey"], &self.at)
    }

    /// The `data` of an answer, null where it has none.
    async fn ask(&mut self, method: Method, path: &str, body: Option<Value>) -> Result<Value, Trouble> {
        let mut headers = vec![("Accept", "application/json".to_owned())];
        if body.is_some() {
            headers.push(("Content-Type", "application/json".to_owned()));
        }
        if let Some(cookies) = self.cookies.header(self.host(), None) {
            headers.push(("Cookie", cookies));
        }
        if let Some(token) = self.cookies.value(CSRF) {
            headers.push(("X-CSRF-Token", token.to_owned()));
        }
        let url = format!("{}/api/{path}", self.address);
        let request = Request { method, url, headers, body: body.map(|it| it.to_string()), read: true };
        let answer = self.http.send(request).await.map_err(Trouble::Unreachable)?;
        for line in &answer.cookies {
            self.cookies.take(line);
        }
        let status = answer.status;
        if status == 429 {
            return Err(Trouble::TooMany { seconds: answer.retry_after });
        }
        let mut read: Value = serde_json::from_str(&answer.body).unwrap_or_default();
        match read["status"].as_str() {
            Some("OK") if (200..300).contains(&status) => Ok(read["data"].take()),
            Some("KO") => Err(Trouble::Refused { status }),
            _ if status == 401 || status == 403 => Err(Trouble::Refused { status }),
            _ => Err(Trouble::Unexpected(format!("/api/{path}: {status}"))),
        }
    }
}

/// Where `answer` sends a browser that asked `from`.
fn sent_to(from: &Url, answer: &Response) -> Option<Url> {
    let location = answer.location.as_deref().filter(|_| (300..400).contains(&answer.status))?;
    from.join(location).ok().filter(is_web)
}

fn web(text: &str) -> Option<Url> {
    Url::parse(text).ok().filter(is_web)
}

fn is_web(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https") && url.has_host()
}
