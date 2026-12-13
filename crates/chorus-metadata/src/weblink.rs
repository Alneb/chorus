//! A link to a page about an artist or album, as one claim value: the relation's name, then the
//! URL ("official homepage https://example.org/"). A URL has no spaces, so the last one splits it.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebLink {
    /// What the page is, in the source's words ("official homepage", "wikidata", "bandcamp").
    pub kind: String,
    pub url: String,
}

impl WebLink {
    /// Wikipedia's article, as the Wikidata source names it.
    pub const WIKIPEDIA: &'static str = "wikipedia";
    pub const WIKIDATA: &'static str = "wikidata";

    /// `None` when the URL is not a plain http(s) one or the kind is blank: a client opens these.
    pub fn new(kind: &str, url: &str) -> Option<Self> {
        let (kind, url) = (kind.trim(), url.trim());
        let web = url.starts_with("https://") || url.starts_with("http://");
        (web && !kind.is_empty() && !url.chars().any(|c| c.is_whitespace() || c.is_control()))
            .then(|| Self { kind: kind.to_owned(), url: url.to_owned() })
    }

    /// A claim's value read back.
    pub fn parse(value: &str) -> Option<Self> {
        let (kind, url) = value.rsplit_once(' ')?;
        Self::new(kind, url)
    }

    /// The Wikidata item a "wikidata" link names.
    pub fn wikidata_id(&self) -> Option<&str> {
        let id = self.url.rsplit('/').next()?;
        (self.kind == Self::WIKIDATA && is_item(id)).then_some(id)
    }

    /// The Spotify id of an artist's Spotify page.
    pub fn spotify_artist(&self) -> Option<&str> {
        let id = self.url.strip_prefix(SPOTIFY_ARTIST)?.split(['?', '/']).next()?;
        (id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(id)
    }

    /// An artist's Spotify page.
    pub fn spotify_artist_page(id: &str) -> String {
        format!("{SPOTIFY_ARTIST}{id}")
    }

    /// The language of a Wikipedia article, from its host.
    pub fn language(&self) -> Option<&str> {
        let host = self.url.split("://").nth(1)?.split('/').next()?;
        host.strip_suffix(".wikipedia.org").filter(|l| !l.is_empty())
    }
}

impl fmt::Display for WebLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.kind, self.url)
    }
}

/// Where Spotify's artist pages are, as MusicBrainz writes them.
const SPOTIFY_ARTIST: &str = "https://open.spotify.com/artist/";

/// "Q" and a number: what may go into a Wikidata request.
pub fn is_item(id: &str) -> bool {
    id.strip_prefix('Q').is_some_and(|n| !n.is_empty() && n.len() < 16 && n.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_one_value_and_back() {
        let l = WebLink::new("official homepage", "https://example.org/").unwrap();
        assert_eq!(l.to_string(), "official homepage https://example.org/");
        assert_eq!(WebLink::parse(&l.to_string()), Some(l));
        assert_eq!(WebLink::new("x", "javascript:alert(1)"), None);
        assert_eq!(WebLink::new("x", "https://a b"), None);
        assert_eq!(WebLink::parse("https://example.org/"), None, "no kind");
    }

    #[test]
    fn a_spotify_artist_page_gives_its_id() {
        let page = WebLink::new("free streaming", &WebLink::spotify_artist_page("4Z8W4fKeB5YxbusRsdQVPb")).unwrap();
        assert_eq!(page.spotify_artist(), Some("4Z8W4fKeB5YxbusRsdQVPb"));
        let album = WebLink::new("free streaming", "https://open.spotify.com/album/4Z8W4fKeB5YxbusRsdQVPb").unwrap();
        assert_eq!(album.spotify_artist(), None);
    }

    #[test]
    fn wikidata_and_wikipedia_are_read_from_their_urls() {
        let item = WebLink::new("wikidata", "https://www.wikidata.org/wiki/Q123").unwrap();
        assert_eq!(item.wikidata_id(), Some("Q123"));
        assert_eq!(WebLink::new("wikidata", "https://www.wikidata.org/wiki/Property:P1").unwrap().wikidata_id(), None);
        assert_eq!(WebLink::new("discogs", "https://x.org/Q123").unwrap().wikidata_id(), None);
        assert_eq!(WebLink::new("wikipedia", "https://es.wikipedia.org/wiki/Triana").unwrap().language(), Some("es"));
        assert_eq!(item.language(), None);
    }
}
