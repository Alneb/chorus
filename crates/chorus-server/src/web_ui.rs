//! The built web UI, served by chorusd itself [G-231]: one origin for pages, API and sound, so the
//! session cookie works and a strict content policy can hold.

use std::path::PathBuf;

use anyhow::Context as _;
use axum::Router;
use axum::http::{HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{Html, IntoResponse, Response};
use tower_http::services::{ServeDir, ServeFile};

/// Nothing is loaded from other servers. Inline style *attributes* are Svelte's (`style:width`).
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; style-src-attr 'unsafe-inline'; \
    font-src 'self' data:; img-src 'self' data:; media-src 'self'; connect-src 'self'; manifest-src 'self'; \
    form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

/// The build's own files at its root (web/public): the tab's icon, the home-screen icon and the
/// manifest. A browser asks for `/favicon.ico` by that name whatever the page links, so these
/// can't live under `/assets` with hashed names.
const ROOT_FILES: [&str; 6] =
    ["favicon.ico", "favicon.svg", "apple-touch-icon.png", "icon-192.png", "icon-512.png", "manifest.webmanifest"];

/// Paths that belong to the server: an unknown one is a 404, never the UI's page.
const OURS: [&str; 8] = ["api", "rest", "auth", "stream", "cover", "artist-image", "1", "2.0"];

#[derive(Debug, clap::Args)]
pub struct WebArgs {
    /// The built web UI (`web/dist`, from `npm run build`); without it, chorusd serves no pages.
    #[arg(long, env = "CHORUS_WEB")]
    web: Option<PathBuf>,
}

impl WebArgs {
    /// `app` with the web UI under every path it doesn't answer. A directory without the page is
    /// refused at the start, not found out by the first visitor.
    pub fn over(&self, app: Router) -> anyhow::Result<Router> {
        let Some(dir) = &self.web else { return Ok(app) };
        let index = dir.join("index.html");
        std::fs::read_to_string(&index)
            .with_context(|| format!("--web: reading {} (build it with `npm run build` in web/)", index.display()))?;
        tracing::info!(dir = %dir.display(), "serving the web UI");
        // The build leaves a `.gz` beside each file (web/vite.config.ts).
        // Vite names these by their content, so a browser may keep them for good.
        let assets = Router::new()
            .fallback_service(ServeDir::new(dir.join("assets")).precompressed_gzip())
            .layer(axum::middleware::map_response(keep));
        let app = ROOT_FILES
            .iter()
            .fold(app, |app, name| app.route_service(&format!("/{name}"), ServeFile::new(dir.join(name))));
        Ok(app.nest("/assets", assets).fallback(move |method: Method, uri: Uri| {
            // Read each time: a new build names other assets, and the old page would ask for lost ones.
            let index = index.clone();
            async move {
                match tokio::fs::read_to_string(&index).await {
                    Ok(page) => answer(&method, uri.path(), page),
                    Err(e) => {
                        tracing::error!(error = %e, page = %index.display(), "the web UI's page is gone");
                        StatusCode::SERVICE_UNAVAILABLE.into_response()
                    }
                }
            }
        }))
    }
}

async fn keep(mut res: Response) -> Response {
    if res.status().is_success() {
        let forever = HeaderValue::from_static("public, max-age=31536000, immutable");
        res.headers_mut().insert(header::CACHE_CONTROL, forever);
    }
    res
}

/// The page, for any address the UI may route: not a server path, not a file name.
fn answer(method: &Method, path: &str, page: String) -> Response {
    let mut parts = path.trim_start_matches('/').split('/');
    let ours = parts.next().is_some_and(|first| OURS.contains(&first));
    if ours || names_a_file(path) || !matches!(*method, Method::GET | Method::HEAD) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let headers = [
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::CACHE_CONTROL, "no-cache"),
        (header::REFERRER_POLICY, "same-origin"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    (headers, Html(page)).into_response()
}

/// A request for a file rather than a page: a literal extension in the last segment. The UI encodes
/// each route parameter into one segment (`/found/album/bandcamp%3Ahttps%3A%2F%2Fhost%2Falbum%2Fx`),
/// and an id names a host, so its dots must never turn the page into a missing file. A browser asks
/// for a missing file by its literal name, so an encoded segment is always a parameter.
fn names_a_file(path: &str) -> bool {
    let last = path.rsplit('/').next().unwrap_or_default();
    if last.contains('%') {
        return false;
    }
    last.rsplit_once('.').is_some_and(|(_, ext)| !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(method: &Method, path: &str) -> u16 {
        answer(method, path, "<!doctype html>".into()).status().as_u16()
    }

    #[test]
    fn pages_are_answered_server_paths_and_files_are_not() {
        for path in [
            "/",
            "/albums",
            "/album/0190f0c0-0000-7000-8000-000000000001",
            "/pair",
            "/app-pass",
            // A found album's address: one encoded segment whose host has dots (owner, 2026-12-14).
            "/found/album/bandcamp%3Ahttps%3A%2F%2Fstillfools.bandcamp.com%2Falbum%2Fstill-fools",
            "/found/artist/bandcamp%3Ahttps%3A%2F%2Fstillfools.bandcamp.com",
        ] {
            assert_eq!(status(&Method::GET, path), 200, "{path}");
        }
        for path in ["/api/nothing", "/rest/x/y", "/stream", "/robots.txt", "/old/app.js"] {
            assert_eq!(status(&Method::GET, path), 404, "{path}");
        }
        assert_eq!(status(&Method::POST, "/albums"), 404);
    }

    #[test]
    fn a_page_carries_the_policy_and_a_missing_build_stops_the_start() {
        let page = answer(&Method::GET, "/", String::new());
        assert!(page.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().contains("script-src 'self';"));
        let empty = tempfile::tempdir().unwrap();
        let args = WebArgs { web: Some(empty.path().to_owned()) };
        assert!(args.over(Router::new()).unwrap_err().to_string().contains("npm run build"));
    }

    #[tokio::test]
    async fn the_icons_are_served_from_the_build_root() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<!doctype html>").unwrap();
        std::fs::write(dir.path().join("favicon.ico"), b"ico").unwrap();
        let app = WebArgs { web: Some(dir.path().to_owned()) }.over(Router::new()).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        let icon = reqwest::get(format!("http://{at}/favicon.ico")).await.unwrap();
        assert_eq!(icon.status(), 200);
        assert_eq!(icon.bytes().await.unwrap().as_ref(), b"ico");
        // One the build doesn't have, and any other file name, stay 404.
        assert_eq!(reqwest::get(format!("http://{at}/favicon.svg")).await.unwrap().status(), 404);
        assert_eq!(reqwest::get(format!("http://{at}/robots.txt")).await.unwrap().status(), 404);
    }
}
