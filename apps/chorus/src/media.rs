//! `chorus-media://localhost/<path>` (on Android `http://chorus-media.localhost/<path>`): pictures
//! the server gave as relative URLs, fetched by the core with the device key and the gate's header.
//! The page makes these URLs with `mediaUrl` (`web/src/lib/app.ts`), which encodes the whole path
//! and query as one component. Pictures shown are kept by the core and drawn from there at once;
//! the server is asked again a day later, behind what is shown.

use std::path::Path;
use std::sync::Arc;

use chorus_client_core::cover::{self, Covers, Of};
use chorus_domain::id::ReleaseUid;
use reqwest::Method;
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{Manager, Runtime, UriSchemeContext, UriSchemeResponder};

use crate::{Core, Shared};

pub fn serve<R: Runtime>(ctx: UriSchemeContext<'_, R>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let shared = ctx.app_handle().state::<Arc<Shared>>().inner().clone();
    let wanted = decode(request.uri().path().trim_start_matches('/'));
    tauri::async_runtime::spawn(async move {
        responder.respond(fetch(&shared, wanted).await);
    });
}

fn plain(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder().status(status).body(Vec::new()).unwrap_or_default()
}

async fn fetch(shared: &Shared, wanted: Option<String>) -> Response<Vec<u8>> {
    let Some(path) = wanted else { return plain(StatusCode::BAD_REQUEST) };
    let Some(core) = shared.core().await else { return plain(StatusCode::UNAUTHORIZED) };
    let covers = core.session.covers.clone();
    let cover = Wanted::cover(&path);
    // The mirror's pages name covers without a signature, which the server would refuse.
    if let Some(c) = cover.filter(|c| !c.signed) {
        if let Some(kept) = kept(&covers, c) {
            return kept;
        }
        // At the size asked for where the server can be reached: the whole cover is many times it.
        if let Some(edge) = c.edge
            && let Ok(Some(path)) = covers.sized(c.edition, edge).await
        {
            return picture(&path, "max-age=3600").unwrap_or_else(|| plain(StatusCode::NOT_FOUND));
        }
        let file = covers.file(Of::Edition(c.edition)).await.ok().flatten();
        return file.and_then(|(path, _)| picture(&path, "no-store")).unwrap_or_else(|| plain(StatusCode::NOT_FOUND));
    }
    let shown = match cover {
        Some(Wanted { edition, edge: Some(edge), .. }) => covers.shown(edition, edge),
        Some(_) => None,
        None => covers.shown_picture(&path),
    };
    if let Some(shown) = shown
        && let Some(response) = picture(&shown.path, "max-age=3600")
    {
        if shown.stale {
            let core = core.clone();
            tauri::async_runtime::spawn(async move { ask(&core, &path, cover).await });
        }
        return response;
    }
    ask(&core, &path, cover).await
}

/// The picture from the server, kept for the next time.
async fn ask(core: &Core, path: &str, cover: Option<Wanted>) -> Response<Vec<u8>> {
    let covers = &core.session.covers;
    let answer = core.session.client.api().raw(Method::GET, &format!("/{path}"), None, Vec::new()).await;
    let answer = answer.ok().filter(|a| !a.status.is_server_error());
    let Some(answer) = answer else {
        return cover.and_then(|c| kept(covers, c)).unwrap_or_else(|| plain(StatusCode::SERVICE_UNAVAILABLE));
    };
    let mut response = Response::builder().status(answer.status.as_u16());
    if let Some(ct) = answer.content_type {
        response = response.header(header::CONTENT_TYPE, ct);
    }
    // Only a picture is kept a day: a 502 or 503 kept as long stuck a letter in its place.
    if answer.status.is_success() {
        response = response.header(header::CACHE_CONTROL, "max-age=86400");
        let keeping = match cover {
            Some(Wanted { edition, edge: Some(edge), .. }) => covers.keep_shown(edition, edge, &answer.body),
            Some(_) => Ok(()),
            None => covers.keep_picture(path, &answer.body),
        };
        if let Err(e) = keeping {
            tracing::debug!(error = %e, "a cover wasn't kept for later");
        }
    }
    response.body(answer.body).unwrap_or_default()
}

/// A cover the page asks for: `cover/<edition>?…&size=<edge>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Wanted {
    edition: ReleaseUid,
    edge: Option<u32>,
    signed: bool,
}

impl Wanted {
    fn cover(path: &str) -> Option<Self> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let edition = path.strip_prefix("cover/")?.parse().ok()?;
        let value = |name: &str| query.split('&').filter_map(|p| p.split_once('=')).find(|p| p.0 == name).map(|p| p.1);
        Some(Self { edition, edge: value("size").and_then(|v| v.parse().ok()), signed: value("sig").is_some() })
    }
}

/// A cover there is without the server.
fn kept(covers: &Covers, wanted: Wanted) -> Option<Response<Vec<u8>>> {
    picture(&covers.kept(wanted.edition, wanted.edge)?, "no-store")
}

/// `keep`: `no-store` where the next time there may be a better one.
fn picture(path: &Path, keep: &'static str) -> Option<Response<Vec<u8>>> {
    let bytes = std::fs::read(path).ok()?;
    let kind = match cover::extension(&bytes)? {
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        _ => "image/jpeg",
    };
    Response::builder().header(header::CONTENT_TYPE, kind).header(header::CACHE_CONTROL, keep).body(bytes).ok()
}

/// `%2F`-style escapes undone; `None` for an escape that isn't one or text that isn't UTF-8.
fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::{Wanted, decode};

    #[test]
    fn covers_are_told_from_other_pictures() {
        let id = "00000000-0000-4000-8000-000000000001";
        let edition = id.parse().unwrap();
        let signed = Wanted::cover(&format!("cover/{id}?s=d1&exp=9&sig=ab&size=128"));
        assert_eq!(signed, Some(Wanted { edition, edge: Some(128), signed: true }));
        assert_eq!(Wanted::cover(&format!("cover/{id}")), Some(Wanted { edition, edge: None, signed: false }));
        assert_eq!(Wanted::cover("artist-image/1?sig=ab"), None);
    }

    #[test]
    fn the_page_s_encoding_is_undone() {
        assert_eq!(decode("cover%2F12%3Fsize%3D96").as_deref(), Some("cover/12?size=96"));
        assert_eq!(decode("plain").as_deref(), Some("plain"));
        assert_eq!(decode("bad%2"), None);
        assert_eq!(decode("bad%zz"), None);
    }
}
