//! Logging a device in to a chorus server; every path ends in a long-lived device API key
//! (docs/design/AUTH.md §"Device pairing", §"IdP device flow").
//!
//! * **Pairing** ([`Server::pair_start`], [`Server::pair_poll`]): chorusd's own RFC 8628-shaped
//!   flow; a signed-in person approves the shown code at `<server>/pair`.
//! * **IdP device flow** ([`Idp`]): RFC 8628 at the identity provider as the public client the
//!   server names, run by the `openidconnect` crate; the ID token is then exchanged at chorusd
//!   ([`Server::idp_exchange`]).
//!
//! Pairing polls with [`wait_for`], which honours `interval` and `slow_down` the same way.

use crate::gate::Gate;
pub use crate::sign_in_here::LoginPage;
use std::future::Future;
use std::net::IpAddr;
use std::time::Duration;

use chorus_domain::device::DeviceKind;
use chorus_wire::login::{Me, NewDeviceKey, TokenRequest};
use chorus_wire::pairing::{DeviceExchange, DeviceLoginMethods, DeviceStart, DeviceTokenRequest, IdpDeviceInfo};
use openidconnect::core::{
    CoreAuthDisplay, CoreClaimName, CoreClaimType, CoreClient, CoreClientAuthMethod, CoreDeviceAuthorizationResponse,
    CoreGrantType, CoreJsonWebKey, CoreJweContentEncryptionAlgorithm, CoreJweKeyManagementAlgorithm, CoreResponseMode,
    CoreResponseType, CoreSubjectIdentifierType,
};
use openidconnect::{
    AdditionalProviderMetadata, AuthType, ClientId, DeviceAuthorizationUrl, DeviceCodeErrorResponseType, IssuerUrl,
    OAuth2TokenResponse, ProviderMetadata, RequestTokenError, Scope,
};
use reqwest::{StatusCode, Url};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// RFC 8628 §3.5: without a server-given interval, `slow_down` adds 5 s.
const SLOW_DOWN_STEP: Duration = Duration::from_secs(5);

/// See [`insist`].
const TRIES: u32 = 5;
const TRY_AGAIN: Duration = Duration::from_secs(2);

#[derive(Debug, Error)]
pub enum LoginError {
    #[error("{0} is not a valid server URL (use https://host[:port])")]
    BadUrl(String),
    #[error("chorus can't be reached: {}", crate::api::plainly(.0))]
    Http(#[from] reqwest::Error),
    #[error("the server answered {status}: {message}")]
    Refused { status: StatusCode, message: String },
    #[error("the request was denied")]
    Denied,
    #[error("the code expired before anyone approved it; start again")]
    Expired,
    #[error("the login failed: {0}")]
    Grant(String),
    #[error("{0}")]
    Unsupported(String),
    /// A login page answered instead of chorus: the server sits behind a gate (Authelia…) and
    /// the app needs the gate's token header ([`crate::gate`]).
    #[error("a login page answered instead of chorus; the server is behind a login gate, so add its token")]
    Gated,
}

/// RFC 8628 §3.2's response, from chorusd or the IdP. Not chorus-wire's `DeviceStarted`: IdPs
/// may leave out `verification_uri_complete` and `interval`, and both flows share this type.
#[derive(Debug, Clone, Deserialize)]
pub struct DeviceAuthorization {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: Option<String>,
    pub expires_in: u64,
    /// Seconds between polls (RFC 8628 default 5).
    #[serde(default = "default_interval")]
    pub interval: u64,
}

const fn default_interval() -> u64 {
    5
}

/// One poll's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Poll<T> {
    Done(T),
    Pending,
    /// Poll slower: the new interval if the server gave one.
    SlowDown(Option<Duration>),
    Denied,
    Expired,
    /// Any other error code, with its description.
    Failed(String),
}

/// An RFC 8628 §3.5 error, from chorusd or the IdP (so the code is any string, not chorus-wire's
/// `DeviceGrantError`).
#[derive(Debug, Deserialize)]
struct GrantError {
    error: String,
    #[serde(default)]
    error_description: Option<String>,
    #[serde(default)]
    interval: Option<u64>,
}

impl<T> Poll<T> {
    /// RFC 8628 §3.5 error codes (both chorusd and IdPs use them).
    fn from_error(e: GrantError) -> Self {
        match e.error.as_str() {
            "authorization_pending" => Self::Pending,
            "slow_down" => Self::SlowDown(e.interval.map(Duration::from_secs)),
            "access_denied" => Self::Denied,
            "expired_token" => Self::Expired,
            _ => Self::Failed(match e.error_description {
                Some(d) => format!("{}: {d}", e.error),
                None => e.error,
            }),
        }
    }
}

impl LoginError {
    /// Nothing was decided: no answer came, or one of a proxy whose server is away for a moment.
    fn passes(&self) -> bool {
        match self {
            Self::Http(e) => !(e.is_decode() || e.is_builder()),
            Self::Refused { status, .. } => status.is_server_error() || *status == StatusCode::TOO_MANY_REQUESTS,
            _ => false,
        }
    }

    /// The request never reached the server: asking again can't do anything twice.
    fn never_arrived(&self) -> bool {
        matches!(self, Self::Http(e) if e.is_connect())
    }
}

/// Ask up to [`TRIES`] times, as long as `again` says the error is worth it. For what follows an approval: a phone
/// that comes back from the browser may be without a network for a moment, and the approval would be lost.
async fn insist<T, Fut>(again: fn(&LoginError) -> bool, mut ask: impl FnMut() -> Fut) -> Result<T, LoginError>
where
    Fut: Future<Output = Result<T, LoginError>>,
{
    for _ in 1..TRIES {
        match ask().await {
            Err(e) if again(&e) => tokio::time::sleep(TRY_AGAIN).await,
            done => return done,
        }
    }
    ask().await
}

/// Poll until done, honouring `interval` and `slow_down`; give up at `expires_in`. A poll that gets no answer
/// is asked again, more slowly (RFC 8628 §3.5).
pub async fn wait_for<T, F, Fut>(interval: Duration, expires_in: Duration, mut poll: F) -> Result<T, LoginError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<Poll<T>, LoginError>>,
{
    let deadline = tokio::time::Instant::now() + expires_in;
    let mut interval = interval;
    loop {
        tokio::time::sleep(interval).await;
        if tokio::time::Instant::now() >= deadline {
            return Err(LoginError::Expired);
        }
        let answer = match poll().await {
            Err(e) if e.passes() => Poll::SlowDown(None),
            answer => answer?,
        };
        match answer {
            Poll::Done(t) => return Ok(t),
            Poll::Pending => {}
            Poll::SlowDown(given) => interval = given.unwrap_or(interval + SLOW_DOWN_STEP).max(interval),
            Poll::Denied => return Err(LoginError::Denied),
            Poll::Expired => return Err(LoginError::Expired),
            Poll::Failed(why) => return Err(LoginError::Grant(why)),
        }
    }
}

/// A server's address as a person types it: "music.example.org" is https, a machine of the house
/// (`192.168.1.5:4533`, `nas.local`, `localhost`) http, and a typed scheme is kept.
pub fn address(typed: &str) -> String {
    let typed = typed.trim();
    if typed.contains("://") {
        return typed.to_owned();
    }
    let plain = format!("http://{typed}");
    let host = Url::parse(&plain).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_default();
    let at_home = match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        Ok(IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        Err(_) => !host.contains('.') || [".local", ".lan"].iter().any(|end| host.ends_with(end)),
    };
    if at_home { plain } else { format!("https://{typed}") }
}

fn client(gate: Option<&Gate>) -> Result<reqwest::Client, LoginError> {
    Ok(reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("chorus/", env!("CARGO_PKG_VERSION")))
        .default_headers(Gate::headers(gate))
        .build()?)
}

/// An error body from chorusd (`{"error": "..."}`) or plain text, as a [`LoginError`].
async fn refused(resp: reqwest::Response) -> LoginError {
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    let message = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned))
        .unwrap_or(text);
    LoginError::Refused { status, message }
}

/// The `T` of a success; anything else is refused.
async fn granted<T: serde::de::DeserializeOwned>(resp: reqwest::Response) -> Result<T, LoginError> {
    if !resp.status().is_success() {
        return Err(refused(resp).await);
    }
    Ok(resp.json().await?)
}

/// A 200 with `T`, or a 400 with an RFC 8628 error; anything else is refused.
async fn poll_response<T: serde::de::DeserializeOwned>(resp: reqwest::Response) -> Result<Poll<T>, LoginError> {
    match resp.status() {
        StatusCode::OK => Ok(Poll::Done(resp.json().await?)),
        StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED => {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            serde_json::from_str::<GrantError>(&text)
                .map(Poll::from_error)
                .map_err(|_| LoginError::Refused { status, message: text })
        }
        _ => Err(refused(resp).await),
    }
}

/// A chorus server.
#[derive(Debug, Clone)]
pub struct Server {
    base: Url,
    http: reqwest::Client,
    gate: Option<Gate>,
}

impl Server {
    pub fn new(url: &str) -> Result<Self, LoginError> {
        Self::gated(url, None)
    }

    /// Behind a login gate that wants `gate` on every request ([`crate::gate`]).
    pub fn gated(url: &str, gate: Option<Gate>) -> Result<Self, LoginError> {
        let mut base = Url::parse(url.trim()).map_err(|_| LoginError::BadUrl(url.to_owned()))?;
        if !matches!(base.scheme(), "http" | "https") || base.cannot_be_a_base() {
            return Err(LoginError::BadUrl(url.to_owned()));
        }
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        Ok(Self { base, http: client(gate.as_ref())?, gate })
    }

    pub fn url(&self) -> &Url {
        &self.base
    }

    /// `url` as credentials are keyed (trailing slash added), however the user typed it.
    pub fn canonical(url: &str) -> Result<String, LoginError> {
        Ok(Self::new(url)?.base.to_string())
    }

    fn at(&self, path: &str) -> Result<Url, LoginError> {
        self.base.join(path.trim_start_matches('/')).map_err(|_| LoginError::BadUrl(path.to_owned()))
    }

    /// A URL the server returned, made absolute (it may be relative, e.g. `/pair`).
    pub fn resolve(&self, url: &str) -> String {
        self.base.join(url).map_or_else(|_| url.to_owned(), |u| u.to_string())
    }

    /// Which device logins the server offers. Reads only `device_login`, not the whole
    /// `AuthMethods`, so a newer server's new `AuthMode` or login method can't break an older
    /// client's login. (`device_login` in `GET /api/auth/methods`).
    pub async fn methods(&self) -> Result<DeviceLoginMethods, LoginError> {
        let resp = self.http.get(self.at("api/auth/methods")?).send().await?;
        if resp.status() != StatusCode::OK {
            return Err(refused(resp).await);
        }
        Ok(resp.json::<DeviceLoginOnly>().await?.device_login)
    }

    /// Every way in this server offers, for a sign-in screen that shows only those. A login page
    /// answering instead of chorus (a redirect to another origin, or a page that isn't JSON) is
    /// [`LoginError::Gated`].
    pub async fn offers(&self) -> Result<Offers, LoginError> {
        let resp = self.http.get(self.at("api/auth/methods")?).send().await?;
        let elsewhere = resp.url().origin() != self.base.origin();
        let json = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("application/json"));
        if elsewhere || !json {
            return Err(LoginError::Gated);
        }
        if resp.status() != StatusCode::OK {
            return Err(refused(resp).await);
        }
        let all: AllMethods = resp.json().await?;
        Ok(Offers {
            password: all.methods.iter().any(|m| m == "password"),
            pairing: all.device_login.pairing,
            idp: all
                .device_login
                .idp_device
                .map(|i| Url::parse(&i.issuer).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or(i.issuer)),
        })
    }

    /// Who a device key belongs to (`GET /api/me`); also proves the key works before it is stored.
    pub async fn whoami(&self, api_key: &str) -> Result<String, LoginError> {
        Ok(self.me(api_key).await?.user)
    }

    async fn me(&self, api_key: &str) -> Result<Me, LoginError> {
        let resp = self.http.get(self.at("api/me")?).bearer_auth(api_key).send().await?;
        if resp.status() != StatusCode::OK {
            return Err(refused(resp).await);
        }
        Ok(resp.json::<Me>().await?)
    }

    /// A device key made elsewhere (the web's Account page, `chorusd device add`), checked and
    /// described by the server.
    async fn existing_key(&self, api_key: &str) -> Result<NewDeviceKey, LoginError> {
        let me = self.me(api_key).await?;
        let (Some(device_id), Some(device_name)) = (me.device_id, me.device) else {
            return Err(LoginError::Unsupported(
                "that key isn't a device key (or the server is too old to say which device it is)".into(),
            ));
        };
        Ok(NewDeviceKey {
            device_id,
            device_name,
            kind: DeviceKind::ChorusApp,
            scopes: Vec::new(),
            api_key: api_key.to_owned(),
            app_password: None,
        })
    }

    /// Start a pairing; `admin` asks to manage the server too (granted if the user is an admin).
    pub async fn pair_start(
        &self,
        device_name: &str,
        kind: DeviceKind,
        admin: bool,
    ) -> Result<DeviceAuthorization, LoginError> {
        let body = DeviceStart { device_name: device_name.to_owned(), kind, admin };
        let resp = self.http.post(self.at("api/auth/device/start")?).json(&body).send().await?;
        granted(resp).await
    }

    /// The new device and its API key once approved (shown once by the server: store it).
    pub async fn pair_poll(&self, device_code: &str) -> Result<Poll<NewDeviceKey>, LoginError> {
        let body = DeviceTokenRequest { device_code: device_code.to_owned() };
        poll_response(self.http.post(self.at("api/auth/device/token")?).json(&body).send().await?).await
    }

    /// A device key for a user name and password (`POST /api/auth/token`; auth mode `local`
    /// only): the TUI's login when the server has no IdP.
    pub async fn password_token(
        &self,
        username: &str,
        password: &str,
        device_name: &str,
        kind: DeviceKind,
        admin: bool,
    ) -> Result<NewDeviceKey, LoginError> {
        let body = TokenRequest {
            username: username.to_owned(),
            password: password.to_owned(),
            device_name: device_name.to_owned(),
            kind,
            admin,
        };
        let resp = self.http.post(self.at("api/auth/token")?).json(&body).send().await?;
        granted(resp).await
    }

    pub async fn idp_exchange(
        &self,
        tokens: &IdpTokens,
        device_name: &str,
        kind: DeviceKind,
        admin: bool,
    ) -> Result<NewDeviceKey, LoginError> {
        let body = DeviceExchange {
            id_token: tokens.id.clone(),
            access_token: tokens.access.clone(),
            device_name: device_name.to_owned(),
            kind,
            admin,
        };
        let resp = self.http.post(self.at("api/auth/oidc/device-exchange")?).json(&body).send().await?;
        granted(resp).await
    }
}

/// `device_authorization_endpoint` from discovery (not in openidconnect's core metadata).
#[derive(Debug, Clone, Deserialize, Serialize)]
struct DeviceEndpoint {
    device_authorization_endpoint: Option<DeviceAuthorizationUrl>,
}
impl AdditionalProviderMetadata for DeviceEndpoint {}

type DeviceProviderMetadata = ProviderMetadata<
    DeviceEndpoint,
    CoreAuthDisplay,
    CoreClientAuthMethod,
    CoreClaimName,
    CoreClaimType,
    CoreGrantType,
    CoreJweContentEncryptionAlgorithm,
    CoreJweKeyManagementAlgorithm,
    CoreJsonWebKey,
    CoreResponseMode,
    CoreResponseType,
    CoreSubjectIdentifierType,
>;

/// What the IdP's device grant ends in, for [`Server::idp_exchange`].
#[derive(Clone)]
pub struct IdpTokens {
    pub id: String,
    /// The server asks the IdP with it for the groups an ID token may leave out [G-379].
    pub access: Option<String>,
}

/// Without the tokens: they log someone in.
impl std::fmt::Debug for IdpTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdpTokens").finish_non_exhaustive()
    }
}

/// The IdP's device grant, run with the `openidconnect` crate (its RFC 8628 client polls and
/// honours `slow_down`) as the public client the chorus server named.
#[derive(Debug, Clone, Copy)]
pub struct Idp;

impl Idp {
    /// Discover the IdP, get a device code, call `show` with it, poll until the person has
    /// approved, and return the raw tokens (chorusd verifies the ID token; the client doesn't need to).
    pub async fn login(info: &IdpDeviceInfo, show: impl FnOnce(&DeviceAuthorization)) -> Result<IdpTokens, LoginError> {
        let http = openidconnect::reqwest::ClientBuilder::new()
            // A nameless client is a bot to many a gate.
            .user_agent(concat!("chorus/", env!("CARGO_PKG_VERSION")))
            // Never follow redirects from the IdP (SSRF hardening, the crate's advice).
            .redirect(openidconnect::reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()?;
        let issuer = IssuerUrl::new(info.issuer.clone()).map_err(|_| LoginError::BadUrl(info.issuer.clone()))?;
        let meta = DeviceProviderMetadata::discover_async(issuer, &http)
            .await
            .map_err(|e| LoginError::Grant(format!("discovering {}: {e}", info.issuer)))?;
        let endpoint = meta.additional_metadata().device_authorization_endpoint.clone().ok_or_else(|| {
            LoginError::Unsupported(format!("{} offers no device_authorization_endpoint; use pairing", info.issuer))
        })?;
        let client = CoreClient::from_provider_metadata(meta, ClientId::new(info.client_id.clone()), None)
            .set_device_authorization_url(endpoint)
            .set_auth_type(AuthType::RequestBody);
        let mut request = client.exchange_device_code();
        for scope in info.scopes.split_whitespace().filter(|s| *s != "openid") {
            request = request.add_scope(Scope::new(scope.to_owned()));
        }
        let details: CoreDeviceAuthorizationResponse =
            request.request_async(&http).await.map_err(|e| LoginError::Grant(grant_error(&e)))?;
        show(&DeviceAuthorization {
            device_code: String::new(),
            user_code: details.user_code().secret().clone(),
            verification_uri: details.verification_uri().to_string(),
            verification_uri_complete: details.verification_uri_complete().map(|u| u.secret().clone()),
            expires_in: details.expires_in().as_secs(),
            interval: details.interval().as_secs(),
        });
        let tokens = client
            .exchange_device_access_token(&details)
            .map_err(|e| LoginError::Grant(e.to_string()))?
            .request_async(&http, tokio::time::sleep, None)
            .await
            .map_err(|e| match &e {
                RequestTokenError::ServerResponse(r) => match r.error() {
                    DeviceCodeErrorResponseType::AccessDenied => LoginError::Denied,
                    DeviceCodeErrorResponseType::ExpiredToken => LoginError::Expired,
                    _ => LoginError::Grant(grant_error(&e)),
                },
                _ => LoginError::Grant(grant_error(&e)),
            })?;
        let id =
            tokens.extra_fields().id_token().map(ToString::to_string).ok_or_else(|| {
                LoginError::Grant("the IdP returned no ID token (is the `openid` scope allowed?)".into())
            })?;
        Ok(IdpTokens { id, access: Some(tokens.access_token().secret().clone()) })
    }
}

/// An error and its causes on one line.
fn grant_error(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        out.push_str(": ");
        out.push_str(&c.to_string());
        cause = c.source();
    }
    out
}

/// The part of `GET /api/auth/methods` a device login needs; other fields are ignored on purpose.
#[derive(Deserialize)]
struct DeviceLoginOnly {
    device_login: DeviceLoginMethods,
}

/// `GET /api/auth/methods` for [`Server::offers`]: the human logins read as plain strings, so a
/// newer server's new method is skipped rather than failing the whole answer.
#[derive(Deserialize)]
struct AllMethods {
    #[serde(default)]
    methods: Vec<String>,
    device_login: DeviceLoginMethods,
}

/// The ways in a server offers an app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Offers {
    /// A user name and password (auth mode `local`).
    pub password: bool,
    /// A code a signed-in person approves at `<server>/pair` (always on).
    pub pairing: bool,
    /// The identity provider's device flow, by the IdP's host name.
    pub idp: Option<String>,
}

/// How this login proves who it is.
#[derive(Debug, Clone)]
pub enum Way {
    /// As whoever just signed in at the login page in front of the server; where that isn't enough, as [`Self::Pair`].
    Here(LoginPage),
    /// A code approved at `<server>/pair` by someone signed in.
    Pair,
    /// A code entered at the identity provider.
    Idp,
    Password {
        user: String,
        password: String,
    },
    /// A device key made elsewhere.
    Key(String),
}

impl From<Method> for Way {
    fn from(m: Method) -> Self {
        match m {
            Method::Pair => Self::Pair,
            Method::Idp => Self::Idp,
        }
    }
}

/// How a device logs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// A code a signed-in person approves at `<server>/pair`.
    Pair,
    /// A code entered at the identity provider (Authelia…).
    Idp,
}

impl std::str::FromStr for Method {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "pair" => Ok(Self::Pair),
            "idp" => Ok(Self::Idp),
            other => Err(format!("unknown login method `{other}`; use pair or idp")),
        }
    }
}

/// The method to use: the one asked for, else the IdP device flow when the server offers it,
/// else pairing.
pub fn choose_method(asked: Option<Method>, offers_idp: bool) -> Result<Method, LoginError> {
    match (asked, offers_idp) {
        (Some(Method::Idp), false) => {
            Err(LoginError::Unsupported("this server has no IdP device flow; use pairing".into()))
        }
        (Some(m), _) => Ok(m),
        (None, true) => Ok(Method::Idp),
        (None, false) => Ok(Method::Pair),
    }
}

/// What a UI shows while a login waits: open `page`, enter `code`, or open `complete` directly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub page: String,
    pub code: String,
    pub complete: Option<String>,
    pub expires_in: Duration,
}

/// A finished login, already stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedIn {
    /// The server URL as the credentials file keys it.
    pub server: String,
    pub user: String,
    pub device: String,
    pub stored_in: std::path::PathBuf,
}

#[derive(Debug, Error)]
pub enum LogInError {
    #[error(transparent)]
    Login(#[from] LoginError),
    #[error(transparent)]
    Credentials(#[from] crate::credentials::CredentialsError),
}

/// The name a device gets unless the user picks one: "chorus <app> on <hostname>".
pub fn default_device_name(app: &str) -> String {
    let host = std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_owned()).unwrap_or_default();
    if host.is_empty() { format!("chorus {app}") } else { format!("chorus {app} on {host}") }
}

/// The whole device login every client runs: pick the method, show the code (`show`), wait for
/// approval, check the key on `/api/me`, and store it in the default credentials file.
pub async fn log_in(
    url: &str,
    gate: Option<Gate>,
    asked: Option<Method>,
    device_name: &str,
    show: impl Fn(&Prompt),
) -> Result<LoggedIn, LogInError> {
    log_in_to(&crate::credentials::default_path()?, url, gate, asked, device_name, show).await
}

/// [`log_in`], storing the key in `path` (an app's own folder: Android has no config dir).
pub async fn log_in_to(
    path: &std::path::Path,
    url: &str,
    gate: Option<Gate>,
    asked: Option<Method>,
    device_name: &str,
    show: impl Fn(&Prompt),
) -> Result<LoggedIn, LogInError> {
    let server = Server::gated(url, gate.clone())?;
    let methods = server.methods().await?;
    let way = Way::from(choose_method(asked, methods.idp_device.is_some())?);
    log_in_with(path, url, gate, way, device_name, false, show).await
}

/// One login by a chosen [`Way`], stored in `path`: the code ways call `show` and wait for
/// approval; every way checks the key on `/api/me` before it is stored. `admin` asks for the
/// right to manage the server too (granted to admin users only; a pasted key keeps its own).
pub async fn log_in_with(
    path: &std::path::Path,
    url: &str,
    gate: Option<Gate>,
    way: Way,
    device_name: &str,
    admin: bool,
    show: impl Fn(&Prompt),
) -> Result<LoggedIn, LogInError> {
    let server = Server::gated(url, gate)?;
    let kind = DeviceKind::ChorusApp;
    let prompt = |code: &DeviceAuthorization, page: String, complete: Option<String>| Prompt {
        page,
        code: code.user_code.clone(),
        complete,
        expires_in: Duration::from_secs(code.expires_in),
    };
    let paired = async |here: Option<LoginPage>| {
        let code = server.pair_start(device_name, kind, admin).await?;
        if let (Some(page), Some(gate)) = (here, &server.gate) {
            match crate::sign_in_here::approve(&server.base, gate, &page, &code.user_code).await {
                // Decided already: no reason to wait before asking.
                Ok(()) => {
                    return wait_for(Duration::ZERO, TRY_AGAIN * TRIES, || server.pair_poll(&code.device_code)).await;
                }
                Err(why) => tracing::info!(why, "the login page's session isn't enough here; asking the person"),
            }
        }
        let complete = code.verification_uri_complete.as_deref().map(|c| server.resolve(c));
        show(&prompt(&code, server.resolve(&code.verification_uri), complete));
        let secs = Duration::from_secs;
        wait_for(secs(code.interval), secs(code.expires_in), || server.pair_poll(&code.device_code)).await
    };
    let issued = match way {
        Way::Password { user, password } => server.password_token(&user, &password, device_name, kind, admin).await?,
        Way::Key(key) => server.existing_key(key.trim()).await?,
        Way::Idp => {
            let methods = server.methods().await?;
            let info = methods
                .idp_device
                .ok_or_else(|| LoginError::Unsupported("this server has no IdP device flow; use pairing".into()))?;
            let asked = Idp::login(&info, |code| {
                show(&prompt(code, code.verification_uri.clone(), code.verification_uri_complete.clone()));
            });
            match asked.await {
                // An older server names every IdP, also one without a device flow: its own page asks that IdP.
                Err(LoginError::Unsupported(_)) => paired(None).await?,
                tokens => {
                    let tokens = tokens?;
                    insist(LoginError::never_arrived, || server.idp_exchange(&tokens, device_name, kind, admin)).await?
                }
            }
        }
        Way::Pair => paired(None).await?,
        Way::Here(page) => paired(Some(page)).await?,
    };
    let user = insist(LoginError::passes, || server.whoami(&issued.api_key)).await?;
    let device = issued.device_name.clone();
    let stored_as = server.url().as_str().to_owned();
    crate::credentials::save(
        path,
        &stored_as,
        crate::credentials::Stored::new(issued, user.clone(), server.gate.clone()),
    )?;
    Ok(LoggedIn { server: stored_as, user, device, stored_in: path.to_owned() })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn choosing_the_login_method() {
        assert_eq!(choose_method(None, true).unwrap(), Method::Idp);
        assert_eq!(choose_method(None, false).unwrap(), Method::Pair);
        assert_eq!(choose_method(Some(Method::Pair), true).unwrap(), Method::Pair);
        assert!(matches!(choose_method(Some(Method::Idp), false), Err(LoginError::Unsupported(_))));
        assert_eq!("idp".parse::<Method>(), Ok(Method::Idp));
        assert!(default_device_name("TUI").starts_with("chorus TUI"));
    }

    #[test]
    fn canonical_urls_key_the_credentials() {
        assert_eq!(Server::canonical(" http://127.0.0.1:4599").unwrap(), "http://127.0.0.1:4599/");
        assert_eq!(Server::canonical("https://m.example.org/chorus").unwrap(), "https://m.example.org/chorus/");
        assert!(Server::canonical("ftp://x").is_err());
    }

    /// A newer server's unknown auth mode and login method must not break an older client's login.
    #[test]
    fn methods_ignore_what_a_newer_server_adds() {
        let body = r#"{"mode":"some_future_mode","methods":["some_future_login"],
            "redirect_to_idp":false,"device_login":{"pairing":true,"idp_device":null},"extra":1}"#;
        let got: DeviceLoginOnly = serde_json::from_str(body).unwrap();
        assert!(got.device_login.pairing);
        assert!(got.device_login.idp_device.is_none());
    }

    type Answer = std::future::Ready<Result<Poll<u8>, LoginError>>;

    /// A scripted poll: returns the answers in order and records when each poll happened.
    fn scripted(answers: Vec<Poll<u8>>) -> (impl FnMut() -> Answer, Arc<Mutex<Vec<u64>>>) {
        let times = Arc::new(Mutex::new(Vec::new()));
        let (t, start) = (times.clone(), tokio::time::Instant::now());
        let mut answers = answers.into_iter();
        let f = move || {
            t.lock().unwrap().push(start.elapsed().as_secs());
            std::future::ready(Ok(answers.next().unwrap_or(Poll::Pending)))
        };
        (f, times)
    }

    /// Approved while the phone was between two networks: the login ended, and the approval with it.
    #[tokio::test(start_paused = true)]
    async fn a_moment_without_an_answer_ends_no_login() {
        let away = || LoginError::Refused { status: StatusCode::BAD_GATEWAY, message: String::new() };
        let no = || LoginError::Refused { status: StatusCode::FORBIDDEN, message: String::new() };
        let secs = Duration::from_secs;
        let mut answers = vec![Err(away()), Ok(Poll::Pending), Err(away()), Ok(Poll::Done(7))].into_iter();
        let start = tokio::time::Instant::now();
        let got = wait_for(secs(5), secs(600), || std::future::ready(answers.next().unwrap())).await.unwrap();
        assert_eq!((got, start.elapsed().as_secs()), (7, 5 + 10 + 10 + 15));
        let refused = wait_for(secs(5), secs(600), || std::future::ready(Err::<Poll<u8>, _>(no()))).await;
        assert!(matches!(refused, Err(LoginError::Refused { status: StatusCode::FORBIDDEN, .. })));

        let asked = std::cell::Cell::new(0);
        let ask = |ok_at: u32, e: fn() -> LoginError| {
            asked.set(asked.get() + 1);
            std::future::ready(if asked.get() == ok_at { Ok(asked.get()) } else { Err(e()) })
        };
        assert_eq!(insist(LoginError::passes, || ask(3, away)).await.unwrap(), 3);
        asked.set(0);
        assert!(insist(LoginError::passes, || ask(99, away)).await.is_err());
        assert_eq!(asked.get(), TRIES);
        asked.set(0);
        assert!(insist(LoginError::never_arrived, || ask(2, away)).await.is_err());
        assert_eq!(asked.get(), 1, "it may have arrived: not twice");
    }

    #[tokio::test(start_paused = true)]
    async fn polling_honours_interval_and_slow_down() {
        let (f, times) = scripted(vec![
            Poll::Pending,
            Poll::SlowDown(None),
            Poll::SlowDown(Some(Duration::from_secs(30))),
            Poll::Done(7),
        ]);
        let got = wait_for(Duration::from_secs(5), Duration::from_secs(600), f).await.unwrap();
        assert_eq!(got, 7);
        assert_eq!(*times.lock().unwrap(), vec![5, 10, 20, 50], "5 s, then +5 s, then the server's 30 s");
    }

    #[tokio::test(start_paused = true)]
    async fn polling_stops_on_denial_expiry_and_deadline() {
        let (f, _) = scripted(vec![Poll::Pending, Poll::Denied]);
        assert!(matches!(wait_for(Duration::from_secs(5), Duration::from_secs(600), f).await, Err(LoginError::Denied)));
        let (f, _) = scripted(vec![Poll::Expired]);
        assert!(matches!(
            wait_for(Duration::from_secs(5), Duration::from_secs(600), f).await,
            Err(LoginError::Expired)
        ));
        let (f, times) = scripted(vec![]);
        assert!(matches!(wait_for(Duration::from_secs(5), Duration::from_secs(12), f).await, Err(LoginError::Expired)));
        assert_eq!(*times.lock().unwrap(), vec![5, 10], "no poll after the deadline");
    }

    #[test]
    fn grant_errors_map_to_polls() {
        let e = |s: &str| Poll::<()>::from_error(serde_json::from_str(s).unwrap());
        assert_eq!(e(r#"{"error":"authorization_pending"}"#), Poll::Pending);
        assert_eq!(e(r#"{"error":"slow_down","interval":10}"#), Poll::SlowDown(Some(Duration::from_secs(10))));
        assert_eq!(e(r#"{"error":"access_denied"}"#), Poll::Denied);
        assert_eq!(e(r#"{"error":"expired_token"}"#), Poll::Expired);
        assert_eq!(e(r#"{"error":"invalid_grant","error_description":"x"}"#), Poll::Failed("invalid_grant: x".into()));
    }

    #[test]
    fn an_address_says_its_scheme_or_gets_the_likely_one() {
        assert_eq!(address(" music.example.org "), "https://music.example.org");
        assert_eq!(address("HTTP://192.168.1.5:4533"), "HTTP://192.168.1.5:4533");
        for home in ["192.168.1.5:4533", "localhost:4533", "nas.local", "nas:4533", "[::1]:4533"] {
            assert_eq!(address(home), format!("http://{home}"));
        }
        assert_eq!(address("8.8.8.8"), "https://8.8.8.8");
    }

    #[test]
    fn server_urls_resolve_relative_pages() {
        let s = Server::new("https://music.example/chorus").unwrap();
        assert_eq!(s.at("api/me").unwrap().as_str(), "https://music.example/chorus/api/me");
        assert_eq!(s.resolve("/pair"), "https://music.example/pair");
        assert_eq!(s.resolve("https://other/pair"), "https://other/pair");
        assert!(Server::new("ftp://x").is_err());
        assert!(Server::new("not a url").is_err());
    }
}
