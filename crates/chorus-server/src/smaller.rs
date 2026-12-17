//! The API's JSON, gzipped for whoever takes it (docs/design/APP.md §3): lists of songs shrink to a
//! fifth, which a phone's connection feels. Sound and pictures are compressed already, and the web
//! UI's files come with a `.gz` of their own ([`crate::web_ui`]).

use axum::Router;
use axum::extract::Request;
use axum::http::{HeaderMap, Version, header};
use tower_http::compression::predicate::{Predicate, SizeAbove};
use tower_http::compression::{CompressionLayer, CompressionLevel};

/// Below this the answer fits one packet anyway.
const SMALL: u64 = 860;

pub fn over(app: Router) -> Router {
    let json = |_, _: Version, headers: &HeaderMap, _: &axum::http::Extensions| is_json(headers);
    // The fastest level: a tenth larger than the default one, for a third of the work.
    let layer = CompressionLayer::new().quality(CompressionLevel::Fastest);
    app.layer(layer.compress_when(SizeAbove::new(SMALL).and(json))).layer(axum::middleware::map_request(own_pages_only))
}

/// JSON, and the batch's lines of it.
fn is_json(headers: &HeaderMap) -> bool {
    let kind = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
    ["application/json", "application/x-ndjson"].contains(&kind.split(';').next().unwrap_or_default().trim())
}

/// What another site's page makes a signed-in browser ask for is answered uncompressed: from the
/// lengths of compressed answers to questions of its choosing that site could learn what is in them
/// (BREACH). Apps send no `Sec-Fetch-Site`, and no site can send their key for them.
async fn own_pages_only(mut req: Request) -> Request {
    let from = req.headers().get("sec-fetch-site").map(axum::http::HeaderValue::as_bytes);
    if matches!(from, Some(site) if site != b"same-origin" && site != b"none") {
        req.headers_mut().remove(header::ACCEPT_ENCODING);
    }
    req
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::routing::get;
    use tower::ServiceExt as _;

    use super::*;

    /// How `path` is encoded for a client that takes gzip, asked from `site`.
    async fn encoding(path: &str, site: Option<&str>) -> Option<String> {
        let kind = |kind: &'static str| move || async move { ([(header::CONTENT_TYPE, kind)], "a song ".repeat(400)) };
        let app = Router::new()
            .route("/json", get(kind("application/json")))
            .route("/lines", get(kind("application/x-ndjson")))
            .route("/picture", get(kind("image/jpeg")))
            .route("/sound", get(kind("audio/ogg")))
            .route("/small", get(|| async { ([(header::CONTENT_TYPE, "application/json")], "{}") }));
        let mut req = Request::get(path).header(header::ACCEPT_ENCODING, "gzip");
        if let Some(site) = site {
            req = req.header("sec-fetch-site", site);
        }
        let answer = over(app).oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
        answer.headers().get(header::CONTENT_ENCODING).map(|v| v.to_str().unwrap().to_owned())
    }

    #[tokio::test]
    async fn only_json_is_compressed_and_never_for_another_site() {
        let gzip = Some("gzip".to_owned());
        assert_eq!(encoding("/json", None).await, gzip, "the app");
        assert_eq!(encoding("/lines", Some("same-origin")).await, gzip, "the web's own page");
        for path in ["/picture", "/sound", "/small"] {
            assert_eq!(encoding(path, None).await, None, "{path}");
        }
        for site in ["cross-site", "same-site"] {
            assert_eq!(encoding("/json", Some(site)).await, None, "{site}");
        }
    }
}
