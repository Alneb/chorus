//! The review lists of music magazines (RSS, which each publishes for readers) [G-184]. One question a day for each
//! magazine somebody chose, without an account and without a word about anybody here: who likes what is compared here.

use chorus_domain::review::Reviewer;
use chorus_domain::time::UnixMs;

use crate::http::{self, Answer, ProviderError};

/// Reviews read of one list: the longest has 40.
const MOST: usize = 100;

/// A review of one album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub by: Reviewer,
    /// The article.
    pub url: String,
    pub artist: String,
    pub album: String,
    pub published: UnixMs,
}

/// Where its list is.
pub const fn address(of: Reviewer) -> &'static str {
    match of {
        Reviewer::BandcampDaily => "https://daily.bandcamp.com/feed",
        Reviewer::Pitchfork => "https://pitchfork.com/feed/feed-album-reviews/rss",
        Reviewer::Stereogum => "https://www.stereogum.com/category/reviews/album-of-the-week/feed/",
        Reviewer::Quietus => "https://thequietus.com/feed/",
        Reviewer::Nme => "https://www.nme.com/reviews/album/feed",
        Reviewer::AngryMetalGuy => "https://www.angrymetalguy.com/feed/",
        Reviewer::HeavyBlog => "https://heavyblogisheavy.com/feed/",
        Reviewer::EverythingIsNoise => "https://everythingisnoise.net/feed/",
        Reviewer::ProgressiveAspect => "https://theprogressiveaspect.net/feed/",
        Reviewer::JeNeSaisPop => "https://jenesaispop.com/feed/",
    }
}

/// The album reviews on a magazine's list, as it has them (the newest first). `at`: [`address`].
pub async fn latest(of: Reviewer, at: &str) -> Result<Vec<Review>, ProviderError> {
    let http = http::follower(http::USER_AGENT)?;
    let resp = http.get(at).send().await.map_err(|e| ProviderError::from_transport(&e, of.name()))?;
    let status = resp.status().as_u16();
    if !resp.status().is_success() {
        let class = chorus_domain::retry::classify_http(status, http::now(), None);
        return Err(
            ProviderError::new(class, format!("{} answered with error {status}", of.name())).with_status(status)
        );
    }
    let body = http::read_body(resp, Answer::Page, of.name()).await?;
    decode(of, &body).ok_or_else(|| ProviderError::transient(format!("{}'s list of reviews can't be read", of.name())))
}

/// `None`: this is no list (a web page in its place).
fn decode(of: Reviewer, body: &str) -> Option<Vec<Review>> {
    if !body.contains("<rss") && !body.contains("<channel") {
        return None;
    }
    let items = body.split("<item").skip(1).filter_map(|i| i.split_once('>')?.1.split_once("</item>").map(|(i, _)| i));
    let review = |item: &str| {
        let url = text(item, "link").filter(|u| u.starts_with("https://"))?;
        // Escaped once for the list and once more for the page it stands on.
        let summary = text(item, "description").map(|s| unescape(&s)).unwrap_or_default();
        let (artist, album) = of.album_in(&text(item, "title")?, &url, &summary)?;
        let day = chrono::DateTime::parse_from_rfc2822(&text(item, "pubDate")?).ok()?;
        Some(Review { by: of, url, artist, album, published: UnixMs(day.timestamp_millis()) })
    };
    Some(items.take(MOST).filter_map(review).collect())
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
        let all = decode(Reviewer::AngryMetalGuy, LIST).unwrap();
        let names: Vec<_> = all.iter().map(|r| (r.artist.as_str(), r.album.as_str())).collect();
        assert_eq!(names, [("Flickers from the Fen", "Stoned in Gielinor III"), ("Tom & Jerry", "AT&T &bogus; Blues")]);
        assert_eq!(all[0].published, UnixMs(1_798_120_057_000));
        assert_eq!(all[0].url, "https://www.angrymetalguy.com/flickers/");
        assert_eq!(decode(Reviewer::Nme, "<!DOCTYPE html><title>Are you a robot?</title>"), None);
    }

    #[test]
    fn an_album_named_only_in_the_summary_is_read_from_there() {
        let list = "<rss><channel><item><title>Album Of The Week: King Gizzard &#038; The Lizard Wizard Entropy</title>\
            <link>https://stereogum.com/2523424/x/</link><pubDate>Tue, 24 Nov 2026 19:17:29 +0000</pubDate><description><![CDATA[<p>The post <a href=\"https://x\">Album Of The \
            Week: King Gizzard &#038; The Lizard Wizard &lt;em&gt;Entropy&lt;/em&gt;</a> appeared first</p>]]></description></item></channel></rss>";
        let all = decode(Reviewer::Stereogum, list).unwrap();
        assert_eq!((all[0].artist.as_str(), all[0].album.as_str()), ("King Gizzard & The Lizard Wizard", "Entropy"));
    }
}
