//! A request as Jellyfin's apps send it: names in any case, the credential in one of six places.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use axum::Json;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{ConnectInfo, Query, Request};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chorus_services::ServiceError;
use chorus_services::model::{DeviceRow, Named};
use chorus_services::scrobble::ScrobbleError;
use serde_json::{Value, json};
use tracing::warn;
use uuid::Uuid;

use crate::JellyfinState;

/// The largest body read: a queue of a few thousand songs fits.
const MAX_BODY: usize = 1 << 20;
/// Ids answered in one request.
const MAX_IDS: usize = 5_000;

/// Why a request got no answer.
#[derive(Debug)]
pub enum Refused {
    /// No credential, or one that is not valid (any more): the app asks to sign in again.
    Unauthorized,
    Forbidden(String),
    NotFound(&'static str),
    Bad(String),
    TooMany(Duration),
    /// A song its service can't give now: when to ask again.
    NotNow(Duration),
    Internal,
}

impl Refused {
    /// An unexpected failure: logged here, not told.
    pub fn internal(e: &dyn std::fmt::Display) -> Self {
        warn!(error = %e, "a Jellyfin request failed");
        Self::Internal
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let (status, why) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "sign in first".to_owned()),
            Self::Forbidden(why) => (StatusCode::FORBIDDEN, why),
            Self::NotFound(what) => (StatusCode::NOT_FOUND, format!("not found: {what}")),
            Self::Bad(why) => (StatusCode::BAD_REQUEST, why),
            Self::TooMany(wait) => {
                let wait = [(header::RETRY_AFTER, wait.as_secs().max(1).to_string())];
                return (StatusCode::TOO_MANY_REQUESTS, wait, "too many attempts; wait a while").into_response();
            }
            Self::NotNow(wait) => {
                let wait = [(header::RETRY_AFTER, wait.as_secs().max(1).to_string())];
                let why = "the service this song streams from can't give it now";
                return (StatusCode::SERVICE_UNAVAILABLE, wait, why).into_response();
            }
            Self::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "internal error; see the server log".to_owned()),
        };
        (status, Json(json!({ "title": why, "status": status.as_u16() }))).into_response()
    }
}

impl From<ServiceError> for Refused {
    fn from(e: ServiceError) -> Self {
        match e {
            ServiceError::NotFound(what) => Self::NotFound(what),
            ServiceError::Forbidden(why) => Self::Forbidden(why.to_owned()),
            ServiceError::Refused(why) | ServiceError::Conflict(why) => Self::Bad(why),
            e @ ServiceError::Store(_) => Self::internal(&e),
        }
    }
}

impl From<ScrobbleError> for Refused {
    fn from(e: ScrobbleError) -> Self {
        match e {
            ScrobbleError::UnknownTrack(_) | ScrobbleError::UnknownRecording(_) => Self::NotFound("song"),
            ScrobbleError::Refused(why) => Self::Bad(why.to_owned()),
            e => Self::internal(&e),
        }
    }
}

/// A public id as Jellyfin writes ids: 32 hex digits.
pub fn guid(id: Uuid) -> String {
    id.simple().to_string()
}

/// One request, read.
#[derive(Debug)]
pub struct Call {
    pub parts: Parts,
    pub body: Bytes,
    /// Query parameters, their names in lower case.
    query: Vec<(String, String)>,
}

impl Call {
    pub async fn read(req: Request) -> Result<Self, Refused> {
        let (parts, body) = req.into_parts();
        let body = to_bytes(body, MAX_BODY).await.map_err(|_| Refused::Bad("the body is too large".to_owned()))?;
        let Query(mut query) = Query::<Vec<(String, String)>>::try_from_uri(&parts.uri)
            .map_err(|_| Refused::Bad("the query can't be read".to_owned()))?;
        for (name, _) in &mut query {
            name.make_ascii_lowercase();
        }
        Ok(Self { parts, body, query })
    }

    pub fn is(&self, method: &str) -> bool {
        self.parts.method.as_str() == method
    }

    /// The path under the base in lower case. `/Users/{id}/Items/…` and its like are the older
    /// spelling of `/Items/…?userId=`, and come out as the newer one.
    pub fn path(&self) -> Vec<String> {
        let raw = self.parts.uri.path().trim_start_matches(crate::BASE);
        let all: Vec<String> = raw.split('/').filter(|s| !s.is_empty()).map(str::to_ascii_lowercase).collect();
        let (Some("users"), Some(of)) = (all.first().map(String::as_str), all.get(2)) else { return all };
        let newer = match of.as_str() {
            "items" => "items",
            "views" => "userviews",
            "favoriteitems" => "userfavoriteitems",
            _ => return all,
        };
        std::iter::once(newer.to_owned()).chain(all.into_iter().skip(3)).collect()
    }

    /// A request names the user it is for; only the signed-in one is answered.
    pub fn own_user(&self, device: &DeviceRow) -> Result<(), Refused> {
        let mut path = self.parts.uri.path().trim_start_matches(crate::BASE).split('/').filter(|s| !s.is_empty());
        let users = path.next().is_some_and(|s| s.eq_ignore_ascii_case("users"));
        let in_path = if users { path.next().and_then(|id| Uuid::parse_str(id).ok()) } else { None };
        let asked = in_path.or_else(|| self.get("userid").and_then(|id| Uuid::parse_str(id).ok()));
        match asked {
            Some(id) if id != device.user.uid.uuid() => Err(Refused::Forbidden("only your own library".to_owned())),
            _ => Ok(()),
        }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.query.iter().find(|(k, v)| k == name && !v.is_empty()).map(|(_, v)| v.as_str())
    }

    /// Every value of a list parameter: repeated, or with commas (genres by name: `|`).
    pub fn list(&self, name: &str) -> Vec<&str> {
        let values = self.query.iter().filter(|(k, _)| k == name).map(|(_, v)| v.as_str());
        values.flat_map(|v| v.split([',', '|'])).map(str::trim).filter(|v| !v.is_empty()).collect()
    }

    pub fn flag(&self, name: &str) -> Option<bool> {
        self.get(name).map(|v| v.eq_ignore_ascii_case("true"))
    }

    pub fn number(&self, name: &str) -> Option<u32> {
        self.get(name)?.parse().ok()
    }

    /// A list of names, which only `|` parts: there are commas in "Folk, World, & Country".
    pub fn names(&self, name: &str) -> Vec<&str> {
        let values = self.query.iter().filter(|(k, _)| k == name).flat_map(|(_, v)| v.split('|'));
        values.map(str::trim).filter(|v| !v.is_empty()).collect()
    }

    /// Where in the song to start, in whole seconds; `None` from its beginning.
    pub fn start_secs(&self) -> Option<u32> {
        // Ten million ticks a second: seven minutes are more than a `u32` holds.
        let ticks: u64 = self.get("starttimeticks")?.parse().ok()?;
        u32::try_from(ticks / 10_000_000).ok().filter(|s| *s > 0)
    }

    /// The first list item, and how many: Jellyfin's paging.
    pub fn page(&self) -> (usize, usize) {
        let of = |name| self.number(name).and_then(|n| usize::try_from(n).ok());
        (of("startindex").unwrap_or(0), of("limit").unwrap_or(usize::MAX))
    }

    /// Whether the app wants this field on items (`Fields`).
    pub fn wants(&self, field: &str) -> bool {
        self.list("fields").iter().any(|f| f.eq_ignore_ascii_case(field))
    }

    /// The ids of a list parameter; what is no id is refused, not skipped.
    pub fn ids(&self, name: &str) -> Result<Vec<Uuid>, Refused> {
        parse_ids(self.list(name).into_iter())
    }

    /// The body as JSON; an empty one is an empty object.
    pub fn json(&self) -> Result<Value, Refused> {
        if self.body.is_empty() {
            return Ok(json!({}));
        }
        serde_json::from_slice(&self.body).map_err(|e| Refused::Bad(format!("the body is not JSON: {e}")))
    }

    pub fn peer(&self) -> Option<IpAddr> {
        self.parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip().to_canonical())
    }

    /// The request without its body, for what serves files (`Range`, conditional requests).
    pub fn without_body(self) -> Request {
        Request::from_parts(self.parts, Body::empty())
    }
}

/// Parse ids of a list parameter or a body.
pub fn parse_ids<'a>(raw: impl Iterator<Item = &'a str>) -> Result<Vec<Uuid>, Refused> {
    let ids: Vec<Uuid> = raw
        .map(|s| Uuid::parse_str(s).map_err(|_| Refused::Bad(format!("`{s}` is not an id"))))
        .collect::<Result<_, _>>()?;
    if ids.len() > MAX_IDS { Err(Refused::Bad(format!("at most {MAX_IDS} ids at once"))) } else { Ok(ids) }
}

/// What an id in the path names today.
pub async fn named(app: &JellyfinState, raw: &str) -> Result<Named, Refused> {
    let id = Uuid::parse_str(raw).map_err(|_| Refused::NotFound("item"))?;
    app.svc().ids().named(&[id]).await?.remove(&id).ok_or(Refused::NotFound("item"))
}

/// A field of a body, its name in any case (apps written in Dart and TypeScript differ).
pub fn field<'v>(body: &'v Value, name: &str) -> Option<&'v Value> {
    body.as_object()?.iter().find(|(k, v)| k.eq_ignore_ascii_case(name) && !v.is_null()).map(|(_, v)| v)
}

pub fn text<'v>(body: &'v Value, name: &str) -> Option<&'v str> {
    field(body, name)?.as_str().map(str::trim).filter(|s| !s.is_empty())
}

/// What the app says about itself and the token it holds.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Credential {
    pub token: Option<String>,
    pub client: Option<String>,
    pub device: Option<String>,
    pub device_id: Option<String>,
    pub version: Option<String>,
}

impl Credential {
    /// Read it from where Jellyfin's apps put it: `Authorization: MediaBrowser Client="…",
    /// Token="…"` (or `X-Emby-Authorization`), a token header, or a query parameter (players that
    /// can't send headers with a stream).
    pub fn of(call: &Call) -> Self {
        let header = |name: &str| call.parts.headers.get(name).and_then(|v| v.to_str().ok());
        let mut out = Self::default();
        for name in ["authorization", "x-emby-authorization"] {
            if let Some(pairs) = header(name).and_then(scheme) {
                out = Self::parse(pairs);
                break;
            }
        }
        if out.token.is_none() {
            let other = header("x-emby-token").or_else(|| header("x-mediabrowser-token"));
            out.token = other.or_else(|| call.get("apikey")).or_else(|| call.get("api_key")).map(str::to_owned);
        }
        out
    }

    fn parse(pairs: &str) -> Self {
        let mut out = Self::default();
        for (name, value) in pairs_of(pairs) {
            let slot = match name.to_ascii_lowercase().as_str() {
                "token" => &mut out.token,
                "client" => &mut out.client,
                "device" => &mut out.device,
                "deviceid" => &mut out.device_id,
                "version" => &mut out.version,
                _ => continue,
            };
            *slot = Some(value).filter(|v| !v.is_empty());
        }
        out
    }

    /// The name of the device this app becomes: "Finamp (Pixel 8)".
    pub fn device_name(&self) -> String {
        let client = self.client.as_deref().unwrap_or("Jellyfin app");
        let full = match self.device.as_deref() {
            Some(d) if d != client => format!("{client} ({d})"),
            _ => client.to_owned(),
        };
        // Room for the " (2)" a second sign-in under the same name gets.
        full.chars().filter(|c| !c.is_control()).take(chorus_auth::MAX_DEVICE_NAME - 4).collect()
    }
}

/// The part of the header after its scheme, for the schemes Jellyfin knows.
fn scheme(header: &str) -> Option<&str> {
    let (scheme, rest) = header.trim().split_once(' ')?;
    (scheme.eq_ignore_ascii_case("mediabrowser") || scheme.eq_ignore_ascii_case("emby")).then_some(rest)
}

/// `a="b, c", d=e` as pairs: a comma inside quotes is part of the value.
fn pairs_of(s: &str) -> Vec<(&str, String)> {
    let mut out = Vec::new();
    let mut quoted = false;
    let parts = s.split(|c: char| {
        quoted ^= c == '"';
        c == ',' && !quoted
    });
    for part in parts {
        if let Some((name, value)) = part.split_once('=') {
            out.push((name.trim(), decoded(value.trim().trim_matches('"'))));
        }
    }
    out
}

/// Percent-decoding (newer Jellyfin apps encode device names); what isn't encoded stays.
fn decoded(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let mut rest = s.as_bytes();
    while let Some((first, tail)) = rest.split_first() {
        let hex = (*first == b'%').then(|| tail.get(..2)).flatten().and_then(|h| std::str::from_utf8(h).ok());
        if let Some(byte) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            out.push(byte);
            rest = &tail[2..];
        } else {
            out.push(*first);
            rest = tail;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

/// The headers of a call, for the client's address.
pub const fn headers(call: &Call) -> &HeaderMap {
    &call.parts.headers
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn call(uri: &str, headers: &[(&str, &str)]) -> Call {
        let mut req = Request::get(uri);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        Call::read(req.body(Body::empty()).unwrap()).await.unwrap()
    }

    #[tokio::test]
    async fn a_comma_is_part_of_a_genre() {
        let c = call("/jellyfin/Items?Genres=Folk%2C%20World%2C%20%26%20Country%7CJazz&Genres=Dub", &[]).await;
        assert_eq!(c.names("genres"), ["Folk, World, & Country", "Jazz", "Dub"]);
    }

    #[tokio::test]
    async fn a_song_starts_where_the_app_says() {
        for (ticks, secs) in [("12000000000", Some(1_200)), ("95000000", Some(9)), ("0", None), ("-1", None)] {
            let uri = format!("/jellyfin/Audio/x/stream?StartTimeTicks={ticks}");
            assert_eq!(call(&uri, &[]).await.start_secs(), secs, "{ticks}");
        }
    }

    #[tokio::test]
    async fn the_credential_is_found_wherever_it_is() {
        let header = r#"MediaBrowser UserId="u", Token="abc", Client="Finamp", Device="Pixel 8, blue",DeviceId="x-1", Version="1.0""#;
        let c = Credential::of(&call("/jellyfin/Items", &[("authorization", header)]).await);
        assert_eq!(c.token.as_deref(), Some("abc"));
        assert_eq!(c.device_name(), "Finamp (Pixel 8, blue)");
        for (uri, headers) in [
            ("/jellyfin/Items?ApiKey=abc", vec![]),
            ("/jellyfin/Items?api_key=abc", vec![]),
            ("/jellyfin/Items", vec![("x-emby-token", "abc")]),
            ("/jellyfin/Items", vec![("x-emby-authorization", "Emby Token=abc")]),
        ] {
            assert_eq!(Credential::of(&call(uri, &headers).await).token.as_deref(), Some("abc"), "{uri} {headers:?}");
        }
        let other = call("/jellyfin/Items", &[("authorization", "Bearer abc")]).await;
        assert_eq!(Credential::of(&other), Credential::default());
        assert_eq!(decoded("Caf%C3%A9 100%"), "Café 100%");
    }

    #[tokio::test]
    async fn paths_and_names_ignore_case_and_age() {
        let c = call(
            "/jellyfin/Users/0190f3a47b2c7d3e8f40123456789abc/Items/Latest?IncludeItemTypes=Audio,MusicAlbum&LIMIT=5",
            &[],
        )
        .await;
        assert_eq!(c.path(), ["items", "latest"]);
        assert_eq!(c.list("includeitemtypes"), ["Audio", "MusicAlbum"]);
        assert_eq!(c.page(), (0, 5));
        assert_eq!(call("/jellyfin/Users/Me", &[]).await.path(), ["users", "me"]);
        assert!(c.ids("limit").is_err());
    }
}
