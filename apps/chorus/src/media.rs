//! `chorus-media://localhost/<path>` (on Android `http://chorus-media.localhost/<path>`): pictures
//! the server gave as relative URLs, fetched by the core with the device key and the gate's header.
//! The page makes these URLs with `mediaUrl` (`web/src/lib/app.ts`), which encodes the whole path
//! and query as one component.

use std::sync::Arc;

use reqwest::Method;
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{Manager, Runtime, UriSchemeContext, UriSchemeResponder};

use crate::Shared;

pub fn serve<R: Runtime>(ctx: UriSchemeContext<'_, R>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let shared = ctx.app_handle().state::<Arc<Shared>>().inner().clone();
    let wanted = decode(request.uri().path().trim_start_matches('/'));
    tauri::async_runtime::spawn(async move {
        responder.respond(fetch(&shared, wanted).await);
    });
}

async fn fetch(shared: &Shared, wanted: Option<String>) -> Response<Vec<u8>> {
    let plain = |status: StatusCode| Response::builder().status(status).body(Vec::new()).unwrap_or_default();
    let Some(path) = wanted else { return plain(StatusCode::BAD_REQUEST) };
    let Some(core) = shared.core().await else { return plain(StatusCode::UNAUTHORIZED) };
    match core.session.client.api().raw(Method::GET, &format!("/{path}"), None, Vec::new()).await {
        Ok(answer) => {
            let mut response = Response::builder().status(answer.status.as_u16());
            if let Some(ct) = answer.content_type {
                response = response.header(header::CONTENT_TYPE, ct);
            }
            // Only a picture is kept a day: a 502 or 503 kept as long stuck a letter in its place.
            if answer.status.is_success() {
                response = response.header(header::CACHE_CONTROL, "max-age=86400");
            }
            response.body(answer.body).unwrap_or_default()
        }
        Err(_) => plain(StatusCode::SERVICE_UNAVAILABLE),
    }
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
    use super::decode;

    #[test]
    fn the_page_s_encoding_is_undone() {
        assert_eq!(decode("cover%2F12%3Fsize%3D96").as_deref(), Some("cover/12?size=96"));
        assert_eq!(decode("plain").as_deref(), Some("plain"));
        assert_eq!(decode("bad%2"), None);
        assert_eq!(decode("bad%zz"), None);
    }
}
