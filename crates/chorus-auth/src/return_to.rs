//! Where a browser goes after signing in (`/auth/oidc/login?return_to=/pair?code=…`).
//!
//! An open redirect is the classic bug here: `//evil.example`, `/\evil.example`, `https://…`,
//! `/\t/evil.example` (browsers drop tabs and newlines inside URLs) all leave the site. So a
//! [`ReturnTo`] can only be built by [`ReturnTo::parse`], which accepts a **same-origin relative
//! path** and nothing else (the OWASP "unvalidated redirects" advice: allow-list the shape, don't
//! deny-list tricks). The OIDC login keeps it server-side with the pending login, keyed by the
//! `state` that the browser's binding cookie must match, so it can't be swapped in the callback.

use openidconnect::url::Url;

/// Longest return path accepted; real ones (`/pair?code=ABCD-EFGH`) are tiny.
const MAX_LEN: usize = 1024;

/// A validated same-origin path (with an optional query and fragment) to redirect to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReturnTo(String);

impl ReturnTo {
    /// Accept `s` only if it is a relative path on this origin:
    /// * starts with exactly one `/` (not `//`, which is scheme-relative: another host);
    /// * printable ASCII only: no `\` (browsers read it as `/`), no spaces, tabs, newlines or
    ///   control characters (stripped by URL parsers, so `/\t/evil` becomes `//evil`), and nothing
    ///   a `Location` header can't carry; the browser percent-encodes everything else;
    /// * not under `/auth/` (no bouncing back into the login or the callback);
    /// * and, belt and braces, resolving it against a dummy origin stays on that origin.
    pub fn parse(s: &str) -> Option<Self> {
        let ok_chars = s.bytes().all(|b| b.is_ascii_graphic() && b != b'\\');
        if s.is_empty() || s.len() > MAX_LEN || !ok_chars || !s.starts_with('/') || s.starts_with("//") {
            return None;
        }
        if s == "/auth" || s.starts_with("/auth/") || s.starts_with("/auth?") || s.starts_with("/auth#") {
            return None;
        }
        let base = Url::parse("https://return-to.invalid/").ok()?;
        let joined = base.join(s).ok()?;
        let same =
            joined.scheme() == "https" && joined.host_str() == Some("return-to.invalid") && joined.port().is_none();
        same.then(|| Self(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_origin_paths_are_kept() {
        for ok in ["/", "/pair?code=ABCD-EFGH", "/album/12#tracks", "/a/b?c=%2F%2Fevil", "/pair?next=//x"] {
            assert_eq!(ReturnTo::parse(ok).map(|r| r.as_str().to_owned()).as_deref(), Some(ok), "{ok}");
        }
    }

    #[test]
    fn everything_that_could_leave_the_site_is_refused() {
        let long = format!("/{}", "a".repeat(MAX_LEN));
        let bad = [
            "",
            "pair",           // relative to the current path, not a path
            "//evil.example", // scheme-relative: another host
            "//evil.example/pair",
            "/\\evil.example", // backslash = slash in browsers
            "\\\\evil.example",
            "/\t/evil.example", // tab is stripped: //evil.example
            "/\n/evil.example",
            "/ /evil.example",
            "https://evil.example/", // absolute URLs
            "http:evil.example",
            "javascript:alert(1)", // schemes
            "data:text/html,x",
            "/pair\u{0}",
            "/päir",            // raw non-ASCII: can't go in a Location header
            "/auth/oidc/login", // no loops into the login
            "/auth/oidc/callback?code=x",
            "/auth",
            long.as_str(),
        ];
        for b in bad {
            assert_eq!(ReturnTo::parse(b), None, "{b:?}");
        }
    }
}
