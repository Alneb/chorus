//! The review lists of music magazines (RSS, which each publishes for readers' programs) [G-184], and Bandcamp Daily's
//! columns on a genre, which its list only names. One question a day for each magazine somebody chose, after its
//! `robots.txt`; without an account, and without a word about anybody here: who likes what is compared here.

use chorus_domain::retry::RetryClass;
use chorus_domain::review::Reviewer;
use chorus_domain::time::UnixMs;
use serde::Deserialize;

use crate::http::{self, Answer, ProviderError};
use crate::robots;

/// Articles read of one list: the longest has 40.
const MOST: usize = 100;

/// An article that praises one album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub by: Reviewer,
    /// The article.
    pub url: String,
    pub artist: String,
    pub album: String,
    /// What the magazine files it under.
    pub genre: Option<String>,
    pub published: UnixMs,
}

/// An article that praises several albums, which only its page names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub url: String,
    pub published: UnixMs,
}

/// A magazine's list, the newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listed {
    pub reviews: Vec<Review>,
    pub columns: Vec<Column>,
}

/// Its site, and where on it the list is.
const fn place(of: Reviewer) -> (&'static str, &'static str) {
    match of {
        Reviewer::BandcampDaily => ("https://daily.bandcamp.com", "/feed"),
        Reviewer::Stereogum => ("https://www.stereogum.com", "/category/reviews/album-of-the-week/feed/"),
        Reviewer::Quietus => ("https://thequietus.com", "/feed/"),
        Reviewer::AngryMetalGuy => ("https://www.angrymetalguy.com", "/feed/"),
        Reviewer::HeavyBlog => ("https://heavyblogisheavy.com", "/feed/"),
        Reviewer::EverythingIsNoise => ("https://everythingisnoise.net", "/feed/"),
        Reviewer::ProgressiveAspect => ("https://theprogressiveaspect.net", "/feed/"),
    }
}

pub const fn site(of: Reviewer) -> &'static str {
    place(of).0
}

/// One magazine's site, for one reading.
#[derive(Debug)]
pub struct Reader {
    http: reqwest::Client,
    of: Reviewer,
    /// [`site`]; a test's own server.
    at: String,
    robots: String,
}

impl Reader {
    /// Begins with what the site asks of programs.
    pub async fn open(of: Reviewer, at: &str) -> Result<Self, ProviderError> {
        let http = http::follower(http::USER_AGENT)?;
        let mut one = Self { http, of, at: at.trim_end_matches('/').to_owned(), robots: String::new() };
        one.robots = match one.page("/robots.txt").await {
            // A site without the file asks nothing.
            Err(e) if e.status.is_some_and(|s| matches!(s, 404 | 410)) => String::new(),
            read => read?,
        };
        Ok(one)
    }

    /// The album reviews on the magazine's list, and the columns it names.
    pub async fn list(&self) -> Result<Listed, ProviderError> {
        let body = self.allowed(place(self.of).1).await?;
        decode(self.of, &body).ok_or_else(|| self.unreadable())
    }

    /// The albums a column praises.
    pub async fn column(&self, c: &Column) -> Result<Vec<Review>, ProviderError> {
        let path = c.url.strip_prefix(site(self.of)).filter(|p| p.starts_with('/')).ok_or_else(|| self.unreadable())?;
        let body = self.allowed(path).await?;
        albums_on(self.of, c, &body).ok_or_else(|| self.unreadable())
    }

    fn unreadable(&self) -> ProviderError {
        ProviderError::transient(format!("{}'s list of reviews can't be read", self.of.name()))
    }

    async fn allowed(&self, path: &str) -> Result<String, ProviderError> {
        if !robots::allows(&self.robots, "chorus", path) {
            return Err(ProviderError::permanent(format!("{} asks programs not to read its list", self.of.name())));
        }
        self.page(path).await
    }

    async fn page(&self, path: &str) -> Result<String, ProviderError> {
        let name = self.of.name();
        let asked = self.http.get(format!("{}{path}", self.at)).send().await;
        let resp = asked.map_err(|e| ProviderError::from_transport(&e, name))?;
        let status = resp.status().as_u16();
        if !resp.status().is_success() {
            let class = chorus_domain::retry::classify_http(status, http::now(), None);
            return Err(ProviderError::new(class, format!("{name} answered with error {status}")).with_status(status));
        }
        http::read_body(resp, Answer::Page, name).await
    }
}

/// A failure in words for whoever chose the magazine, without a full stop.
pub fn said(of: Reviewer, e: &ProviderError) -> String {
    let ours = e.message.starts_with(of.name()) && !e.message[of.name().len()..].starts_with(':');
    if ours && (e.status.is_some() || e.class == RetryClass::Permanent || e.message.contains("can't be read")) {
        e.message.clone()
    } else {
        format!("{} doesn't answer", of.name())
    }
}

/// One of the players on a column's page: they stand there for the page's own script.
#[derive(Deserialize)]
struct Shown {
    /// The artist's page at Bandcamp, or a label's: nothing is found under a label's name.
    band_name: Option<String>,
    title: Option<String>,
}

fn albums_on(by: Reviewer, c: &Column, page: &str) -> Option<Vec<Review>> {
    let shown = page.split_once("data-player-infos=\"")?.1.split_once('"')?.0;
    let shown: Vec<Shown> = serde_json::from_str(&unescape(shown)).ok()?;
    // Its own word for the genre; empty on a list of everything.
    let word = page.split_once("\"keywords\":\"").and_then(|(_, rest)| rest.split_once('"')).map(|(w, _)| w.trim());
    let genre = word.filter(|w| !w.is_empty() && !w.contains(['\\', ','])).map(str::to_owned);
    let album = |s: Shown| {
        let (artist, album) = (s.band_name?.trim().to_owned(), s.title?.trim().to_owned());
        let all = !artist.is_empty() && !album.is_empty();
        all.then(|| Review { by, url: c.url.clone(), artist, album, genre: genre.clone(), published: c.published })
    };
    Some(shown.into_iter().filter_map(album).collect())
}

/// Whether an article is a column: "The Best Jazz on Bandcamp, November 2026", "The Best Metal Albums of 2026".
fn is_column(of: Reviewer, url: &str) -> bool {
    of == Reviewer::BandcampDaily && url.strip_prefix(site(of)).is_some_and(|path| path.starts_with("/best-"))
}

/// `None`: this is no list (a web page in its place).
fn decode(of: Reviewer, body: &str) -> Option<Listed> {
    if !body.contains("<rss") && !body.contains("<channel") {
        return None;
    }
    let items = body.split("<item").skip(1).filter_map(|i| i.split_once('>')?.1.split_once("</item>").map(|(i, _)| i));
    let mut all = Listed::default();
    for item in items.take(MOST) {
        read_item(of, item, &mut all);
    }
    Some(all)
}

fn read_item(of: Reviewer, item: &str, all: &mut Listed) -> Option<()> {
    let url = text(item, "link").filter(|u| u.starts_with("https://"))?;
    let day = chrono::DateTime::parse_from_rfc2822(&text(item, "pubDate")?).ok()?;
    let published = UnixMs(day.timestamp_millis());
    if is_column(of, &url) {
        all.columns.push(Column { url, published });
        return None;
    }
    // Escaped once for the list and once more for the page it stands on.
    let summary = text(item, "description").map(|s| unescape(&s)).unwrap_or_default();
    let (artist, album) = of.album_in(&text(item, "title")?, &summary)?;
    all.reviews.push(Review { by: of, url, artist, album, genre: None, published });
    None
}

/// What stands in the first `tag` of an item, as text.
fn text(item: &str, tag: &str) -> Option<String> {
    let (_, rest) = item.split_once(&format!("<{tag}"))?;
    let (attributes, rest) = rest.split_once('>')?;
    // `<linked>` isn't `<link>`, and `<link/>` holds nothing.
    if !(attributes.is_empty() || attributes.starts_with(char::is_whitespace)) || attributes.ends_with('/') {
        return None;
    }
    let inside = rest.split_once(&format!("</{tag}>"))?.0.trim();
    let verbatim = inside.strip_prefix("<![CDATA[").and_then(|t| t.strip_suffix("]]>"));
    let said = verbatim.map_or_else(|| unescape(inside), |v| if tag == "title" { unescape(v) } else { v.to_owned() });
    Some(said.trim().to_owned()).filter(|t| !t.is_empty())
}

/// Text with its character references resolved; one nobody knows stays as it is.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        let known =
            after.split_once(';').filter(|(name, _)| name.len() <= 8).and_then(|(name, on)| Some((named(name)?, on)));
        if let Some((c, on)) = known {
            out.push(c);
            rest = on;
        } else {
            out.push('&');
            rest = after;
        }
    }
    out + rest
}

fn named(reference: &str) -> Option<char> {
    if let Some(number) = reference.strip_prefix('#') {
        let hex = number.strip_prefix(['x', 'X']).map(|h| u32::from_str_radix(h, 16));
        return char::from_u32(hex.unwrap_or_else(|| number.parse()).ok()?).filter(|c| !c.is_control());
    }
    Some(match reference {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Reviews</title><link>https://x.org</link>
        <item><title>Flickers from the Fen &#8211; Stoned in Gielinor III Review</title>
          <link>https://www.angrymetalguy.com/flickers/</link><comments>https://x</comments>
          <pubDate>Thu, 24 Dec 2026 13:47:37 +0000</pubDate>
          <description><![CDATA[<p>"I feel guilty"</p>]]></description></item>
        <item><title><![CDATA[Songs of the week]]></title><link>https://www.angrymetalguy.com/songs/</link></item>
        <item><title>No Address &#8211; Nothing</title><link/></item>
        <item><title>Tom &amp; Jerry &#8211; AT&amp;T &bogus; Blues</title><link>https://www.angrymetalguy.com/tom/</link>
          <pubDate>Wed, 23 Dec 2026 13:47:37 +0000</pubDate></item>
        <item><title>No Day &#8211; Nothing</title><link>https://www.angrymetalguy.com/no/</link></item>
        </channel></rss>"#;

    #[test]
    fn a_list_gives_the_reviews_of_albums_and_a_page_is_no_list() {
        let all = decode(Reviewer::AngryMetalGuy, LIST).unwrap().reviews;
        let names: Vec<_> = all.iter().map(|r| (r.artist.as_str(), r.album.as_str())).collect();
        assert_eq!(names, [("Flickers from the Fen", "Stoned in Gielinor III"), ("Tom & Jerry", "AT&T &bogus; Blues")]);
        assert_eq!(all[0].published, UnixMs(1_798_120_057_000));
        assert_eq!(all[0].url, "https://www.angrymetalguy.com/flickers/");
        assert_eq!(decode(Reviewer::Quietus, "<!DOCTYPE html><title>Are you a robot?</title>"), None);
    }

    #[test]
    fn an_album_named_only_in_the_summary_is_read_from_there() {
        let list = "<rss><channel><item><title>Album Of The Week: King Gizzard &#038; The Lizard Wizard Entropy</title>\
            <link>https://stereogum.com/2523424/x/</link><pubDate>Tue, 24 Nov 2026 19:17:29 +0000</pubDate><description><![CDATA[<p>The post <a href=\"https://x\">Album Of The \
            Week: King Gizzard &#038; The Lizard Wizard &lt;em&gt;Entropy&lt;/em&gt;</a> appeared first</p>]]></description></item></channel></rss>";
        let all = decode(Reviewer::Stereogum, list).unwrap().reviews;
        assert_eq!((all[0].artist.as_str(), all[0].album.as_str()), ("King Gizzard & The Lizard Wizard", "Entropy"));
    }
}
