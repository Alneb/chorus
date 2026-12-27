//! What a person bought on Bandcamp, from their own account [G-219] (docs/design/DISCOVERY.md "Bandcamp purchases").
//!
//! Bandcamp has no public interface for buyers, so this reads the pages a signed-in browser reads:
//! 1. **Who:** the home page names the account (`pageContext.identity` in the data of `HomepageApp`).
//! 2. **What:** the account's own page has the first purchases (`collection_data.redownload_urls`: a sale's key and the
//!    page it is downloaded from), and `POST /api/fancollection/1/collection_items` the older ones, page by page. What
//!    the person hid is a list of its own, and stays out.
//! 3. **The file:** a purchase's page lists its formats (`digital_items[].downloads`). `/statdownload/` in place of
//!    `/download/` has Bandcamp make the file ready and names its address: a ZIP archive for an album, the song's file
//!    for a song.
//!
//! The only sign-in is the browser's `identity` cookie: Bandcamp's login asks for a captcha. The cookie goes to Bandcamp's
//! own `https` names only.
//!
//! **Prior art:** bandcamp-downloader and bandsnatch (both MIT) and bandcamp-collection-downloader (AGPL-3.0) read the same
//! pages; the shapes are theirs to have found, the code here is new.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::Duration;

use chorus_domain::secret::Secret;
use chorus_domain::stream::BandcampItemUrl;
use chorus_domain::time::UnixMs;
use reqwest::header::{CONTENT_TYPE, COOKIE};
use reqwest::{RequestBuilder, Response, StatusCode, Url};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::http::{
    Answer, DEFAULT_RATE_LIMIT_WAIT_MS, ProviderError, USER_AGENT, now, public_client, public_reader, read_body,
    retry_after, unreadable,
};
use crate::stream::bandcamp::unescape_html;

const NAME: &str = "Bandcamp";
/// The page of a collection by the thousand is long.
const TIMEOUT: Duration = Duration::from_secs(60);
/// A download that says nothing for so long is over.
const SILENCE: Duration = Duration::from_secs(60);
/// Pages of older purchases asked for at most: no answer keeps the server asking for ever.
const PAGES: usize = 1_000;
/// New releases told at most, and pages of the feed read for them.
const NEWS: usize = 40;
const FEED_PAGES: usize = 4;
/// Formats in the order they are wanted. Bandcamp makes every one of anything it sells.
const FORMATS: [&str; 3] = ["flac", "alac", "mp3-320"];

/// The cookie that signs a browser in to Bandcamp.
#[derive(Debug)]
pub struct Session(Secret<String>);

impl Session {
    /// From what a person pasted: the cookie's value alone, or a line of cookies that has it.
    pub fn parse(pasted: &str) -> Option<Self> {
        let named = pasted.split(';').find_map(|c| c.trim().strip_prefix("identity="));
        let value = named.unwrap_or(pasted).trim().trim_matches('"');
        let plain = |b: u8| b.is_ascii_graphic() && !matches!(b, b';' | b',' | b'"' | b'\\');
        let sound = (16..=4096).contains(&value.len()) && value.bytes().all(plain);
        sound.then(|| Self(Secret::new(value.to_owned())))
    }

    /// The value, to be kept sealed.
    pub const fn secret(&self) -> &Secret<String> {
        &self.0
    }
}

/// An account of Bandcamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fan {
    /// Its name in web addresses.
    pub name: String,
}

/// Something bought.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bought {
    /// Bandcamp's key of the sale.
    pub key: String,
    /// The page it is downloaded from. Whoever has this address can download it.
    pub page: String,
    /// Empty when the list doesn't say.
    pub artist: String,
    pub title: String,
    /// The page everybody sees it at; `None` when the list names none that can be read.
    pub shown_at: Option<BandcampItemUrl>,
}

/// Something on the wishlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wished {
    /// Its page: an album's or a song's.
    pub at: BandcampItemUrl,
    pub artist: String,
    pub title: String,
    pub cover: Option<String>,
}

/// An album or song that can be downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub title: String,
    pub artist: String,
    pub format: &'static str,
    url: String,
}

#[derive(Debug)]
pub struct BandcampBuys {
    pages: reqwest::Client,
    files: reqwest::Client,
    base: String,
    /// Between two questions.
    pace: Duration,
    next: Mutex<Instant>,
}

impl BandcampBuys {
    /// `base`: Bandcamp's address (tests name another).
    pub fn new(base: &str, pace: Duration) -> Result<Self, ProviderError> {
        let builder = || reqwest::Client::builder().user_agent(USER_AGENT);
        let unmade = |e: reqwest::Error| ProviderError::from_transport(&e, NAME);
        Ok(Self {
            pages: public_client(builder(), TIMEOUT).map_err(unmade)?,
            files: public_reader(builder(), SILENCE).map_err(unmade)?,
            base: base.trim_end_matches('/').to_owned(),
            pace,
            next: Mutex::new(Instant::now()),
        })
    }

    /// Whose session it is. An error of the class `Auth`: nobody's, or not any more.
    pub async fn who(&self, session: &Session) -> Result<Fan, ProviderError> {
        let page = self.page(session, &format!("{}/", self.base)).await?;
        let home: Home = blob(&page, "HomepageApp")?;
        let known = home.context.identity.filter(|i| i.logged_in).and_then(|i| i.name).filter(|n| is_name(n));
        known.map(|name| Fan { name }).ok_or_else(signed_out)
    }

    /// Everything the account bought and didn't hide.
    pub async fn bought(&self, session: &Session, fan: &Fan) -> Result<Vec<Bought>, ProviderError> {
        let page = self.page(session, &format!("{}/{}", self.base, fan.name)).await?;
        let first: FanPage = blob(&page, "pagedata")?;
        if !first.fan.own {
            return Err(signed_out());
        }
        let mut found = first.collection.sales;
        let mut named: BTreeMap<String, Item> =
            first.items.collection.into_values().filter_map(|i| Some((i.key()?, i))).collect();
        let mut token = first.collection.last_token;
        for _ in 0..PAGES {
            let Some(after) = token.filter(|t| !t.is_empty()) else { break };
            let body = json!({ "fan_id": first.fan.id, "older_than_token": after, "count": 100 });
            let url = format!("{}/api/fancollection/1/collection_items", self.base);
            let text = self.text(self.pages.post(url).json(&body), session).await?;
            let older: Older = serde_json::from_str(&text).map_err(|e| unreadable(NAME, &e))?;
            let before = found.len();
            found.extend(older.sales);
            named.extend(older.items.into_iter().filter_map(|i| Some((i.key()?, i))));
            let onward = older.more && found.len() > before && older.last_token.as_ref() != Some(&after);
            token = older.last_token.filter(|_| onward);
        }
        let told = |(key, page): (String, String)| {
            let item = named.remove(&key).unwrap_or_default();
            let shown_at = item.page();
            Bought {
                key,
                page,
                artist: item.artist.unwrap_or_default(),
                title: item.title.unwrap_or_default(),
                shown_at,
            }
        };
        Ok(found.into_iter().map(told).collect())
    }

    /// The account's wishlist, the last wish first. Without what has no page to open.
    pub async fn wished(&self, session: &Session, fan: &Fan) -> Result<Vec<Wished>, ProviderError> {
        let page = self.page(session, &format!("{}/{}", self.base, fan.name)).await?;
        let mut first: FanPage = blob(&page, "pagedata")?;
        if !first.fan.own {
            return Err(signed_out());
        }
        let mut items: Vec<Item> =
            first.wishes.sequence.iter().filter_map(|key| first.items.wishlist.remove(key)).collect();
        let mut token = first.wishes.last_token;
        for _ in 0..PAGES {
            let Some(after) = token.filter(|t| !t.is_empty()) else { break };
            let body = json!({ "fan_id": first.fan.id, "older_than_token": after, "count": 100 });
            let url = format!("{}/api/fancollection/1/wishlist_items", self.base);
            let text = self.text(self.pages.post(url).json(&body), session).await?;
            let older: Older = serde_json::from_str(&text).map_err(|e| unreadable(NAME, &e))?;
            let onward = older.more && !older.items.is_empty() && older.last_token.as_ref() != Some(&after);
            items.extend(older.items);
            token = older.last_token.filter(|_| onward);
        }
        let mut seen = HashSet::new();
        let told = |item: Item| {
            let at = item.page()?;
            seen.insert(at.as_str().to_owned()).then(|| Wished {
                at,
                artist: item.artist.unwrap_or_default(),
                title: item.title.unwrap_or_default(),
                cover: item.cover,
            })
        };
        Ok(items.into_iter().filter_map(told).collect())
    }

    /// What the artists and labels the account follows put out lately, the last first: at most [`NEWS`].
    pub async fn news(&self, session: &Session, fan: &Fan) -> Result<Vec<Wished>, ProviderError> {
        let first: FanPage = blob(&self.page(session, &format!("{}/{}", self.base, fan.name)).await?, "pagedata")?;
        if !first.fan.own {
            return Err(signed_out());
        }
        let (mut found, mut seen) = (Vec::new(), HashSet::new());
        let mut before = now().0 / 1000;
        let fan_id = first.fan.id.as_str().map_or_else(|| first.fan.id.to_string(), str::to_owned);
        // Between the releases stands what other people bought.
        for _ in 0..FEED_PAGES {
            let form = [("fan_id", fan_id.clone()), ("older_than", before.to_string())];
            let url = format!("{}/fan_dash_feed_updates", self.base);
            let text = self.text(self.pages.post(url).form(&form), session).await?;
            let feed: Feed = serde_json::from_str(&text).map_err(|e| unreadable(NAME, &e))?;
            let releases = feed.stories.entries.into_iter().filter_map(Story::release);
            found.extend(releases.filter(|r| seen.insert(r.at.as_str().to_owned())));
            let Some(oldest) = feed.stories.oldest.filter(|o| *o < before && found.len() < NEWS) else { break };
            before = oldest;
        }
        found.truncate(NEWS);
        Ok(found)
    }

    /// What a purchase can be downloaded as. Empty: nothing yet (it isn't out), or it is no music.
    pub async fn offers(&self, session: &Session, bought: &Bought) -> Result<Vec<Offer>, ProviderError> {
        let page: DownloadPage = blob(&self.page(session, &bought.page).await?, "pagedata")?;
        let offers = |items: Option<Vec<DigitalItem>>| -> Vec<Offer> {
            items.unwrap_or_default().into_iter().filter_map(DigitalItem::offer).collect()
        };
        // Never both: they name the same files.
        let first = offers(page.digital);
        Ok(if first.is_empty() { offers(page.download) } else { first })
    }

    /// Download what is offered to `into`, a new file; its size.
    pub async fn fetch(&self, session: &Session, offer: &Offer, into: &Path) -> Result<u64, ProviderError> {
        let url = self.ready(session, &offer.url).await?;
        let answer = self.send(self.files.get(self.own(&url)?), &url, session).await?;
        let kind = answer.headers().get(CONTENT_TYPE).and_then(|t| t.to_str().ok()).unwrap_or_default();
        if kind.starts_with("text/") {
            return Err(ProviderError::transient("Bandcamp hasn't made the file ready yet"));
        }
        let size = answer.content_length();
        let written = write(answer, into).await?;
        if size.is_some_and(|s| s != written) {
            return Err(ProviderError::transient("Bandcamp's file broke off"));
        }
        Ok(written)
    }

    /// Where the file is, once Bandcamp has made it. When it doesn't say, the address it gave at first is good.
    async fn ready(&self, session: &Session, url: &str) -> Result<String, ProviderError> {
        if !url.contains("/download/") {
            return Ok(url.to_owned());
        }
        let ask = format!("{}&.vrs=1", url.replacen("/download/", "/statdownload/", 1));
        let text = self.page(session, &ask).await?;
        let stat: Stat = object(&text).and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
        Ok(stat.download_url.unwrap_or_else(|| url.to_owned()))
    }

    async fn page(&self, session: &Session, url: &str) -> Result<String, ProviderError> {
        self.text(self.pages.get(self.own(url)?), session).await
    }

    async fn text(&self, ask: RequestBuilder, session: &Session) -> Result<String, ProviderError> {
        let answer = self.send(ask, &self.base, session).await?;
        read_body(answer, Answer::Catalogue, NAME).await
    }

    /// `url` as one of Bandcamp's own. A page can name any address, and the session goes with the question.
    fn own(&self, url: &str) -> Result<Url, ProviderError> {
        let parsed = Url::parse(url).ok();
        let theirs = |u: &Url| {
            let at = |site: &str| {
                u.host_str()
                    .and_then(|h| h.strip_suffix(site))
                    .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
            };
            u.scheme() == "https" && u.port().is_none() && (at("bandcamp.com") || at("bcbits.com"))
        };
        let ours = Url::parse(&self.base).ok();
        let same = |u: &Url| ours.as_ref().is_some_and(|o| o.origin() == u.origin());
        parsed
            .filter(|u| theirs(u) || same(u))
            .ok_or_else(|| ProviderError::permanent("Bandcamp names an address that isn't its own"))
    }

    async fn send(&self, ask: RequestBuilder, url: &str, session: &Session) -> Result<Response, ProviderError> {
        self.turn().await;
        // Where the files lie nobody needs to be signed in.
        let signed = !Url::parse(url).is_ok_and(|u| u.host_str().is_some_and(|h| h.ends_with("bcbits.com")));
        let ask = if signed { ask.header(COOKIE, format!("identity={}", session.0.expose())) } else { ask };
        let answer = ask.send().await.map_err(|e| ProviderError::from_transport(&e, NAME))?;
        let status = answer.status();
        if status.is_success() {
            return Ok(answer);
        }
        let said = format!("Bandcamp answered {status}");
        let error = match status {
            StatusCode::UNAUTHORIZED => signed_out(),
            StatusCode::TOO_MANY_REQUESTS | StatusCode::FORBIDDEN => {
                let now = now();
                let wait = UnixMs(now.0 + DEFAULT_RATE_LIMIT_WAIT_MS);
                let why = format!("Bandcamp was asked too much and wants a pause ({status})");
                ProviderError::rate_limited(retry_after(answer.headers(), now).unwrap_or(wait), why)
            }
            s if s.is_client_error() => ProviderError::permanent(said),
            _ => ProviderError::transient(said),
        };
        Err(error.with_status(status.as_u16()))
    }

    /// One question after the other, with a pause between them.
    async fn turn(&self) {
        let mut next = self.next.lock().await;
        tokio::time::sleep_until(*next).await;
        *next = Instant::now() + self.pace;
    }
}

fn signed_out() -> ProviderError {
    ProviderError::auth("Bandcamp doesn't know this sign-in, or not any more: connect the account again")
}

/// A name as it stands in an account's address.
fn is_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 100 && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// The `{…}` within the brackets of `if (window.Downloads) { Downloads.statResult( {…} ) };`, or alone.
fn object(told: &str) -> Option<&str> {
    if told.trim_start().starts_with('{') {
        return Some(told.trim());
    }
    let inner = &told[told.find("statResult")?..];
    let (from, to) = (inner.find('{')?, inner.rfind(')')?);
    let inner = inner.get(from..to)?;
    inner.get(..=inner.rfind('}')?)
}

/// The JSON a page keeps in `data-blob` of its element `id`.
fn blob<T: DeserializeOwned>(html: &str, id: &str) -> Result<T, ProviderError> {
    let unknown = || ProviderError::permanent("Bandcamp's page isn't as chorus knows it");
    let named = html.find(&format!("id=\"{id}\"")).ok_or_else(unknown)?;
    let tag = &html[html[..named].rfind('<').ok_or_else(unknown)?..];
    let value = tag.split_once("data-blob=\"").ok_or_else(unknown)?.1;
    let value = value.split_once('"').ok_or_else(unknown)?.0;
    serde_json::from_str(&unescape_html(value)).map_err(|e| unreadable(NAME, &e))
}

async fn write(mut answer: Response, into: &Path) -> Result<u64, ProviderError> {
    let unwritten = |e: std::io::Error| ProviderError::transient(format!("can't write the download: {e}"));
    let mut file = tokio::fs::File::create_new(into).await.map_err(unwritten)?;
    let mut written = 0;
    while let Some(piece) = answer.chunk().await.map_err(|e| ProviderError::from_transport(&e, NAME))? {
        file.write_all(&piece).await.map_err(unwritten)?;
        written += piece.len() as u64;
    }
    file.flush().await.map_err(unwritten)?;
    Ok(written)
}

#[derive(Deserialize)]
struct Home {
    #[serde(rename = "pageContext")]
    context: PageContext,
}

#[derive(Deserialize)]
struct PageContext {
    identity: Option<Identity>,
}

#[derive(Deserialize)]
struct Identity {
    #[serde(rename = "isLoggedIn", default)]
    logged_in: bool,
    #[serde(rename = "fanUsername")]
    name: Option<String>,
}

#[derive(Deserialize)]
struct FanPage {
    #[serde(rename = "fan_data")]
    fan: FanData,
    #[serde(rename = "collection_data")]
    collection: Collection,
    #[serde(rename = "wishlist_data", default)]
    wishes: Wishes,
    #[serde(rename = "item_cache", default)]
    items: ItemCache,
}

#[derive(Default, Deserialize)]
struct Wishes {
    /// The keys of the first ones, in their order.
    #[serde(default)]
    sequence: Vec<String>,
    last_token: Option<String>,
}

#[derive(Default, Deserialize)]
struct ItemCache {
    #[serde(default)]
    collection: BTreeMap<String, Item>,
    #[serde(default)]
    wishlist: BTreeMap<String, Item>,
}

/// The account's feed.
#[derive(Deserialize)]
struct Feed {
    stories: Stories,
}

#[derive(Deserialize)]
struct Stories {
    entries: Vec<Story>,
    /// Seconds, sometimes with a fraction.
    #[serde(rename = "oldest_story_date", default, deserialize_with = "seconds")]
    oldest: Option<i64>,
}

fn seconds<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    let said = Option::<serde_json::Value>::deserialize(d)?;
    Ok(said.and_then(|v| v.to_string().trim_matches('"').split('.').next()?.parse().ok()))
}

#[derive(Deserialize)]
struct Story {
    #[serde(rename = "story_type")]
    kind: Option<String>,
    /// A song's album; a release that is an album has `item_title`.
    album_title: Option<String>,
    #[serde(flatten)]
    item: Item,
}

impl Story {
    /// `None`: no new release.
    fn release(self) -> Option<Wished> {
        let at = self.item.page().filter(|_| self.kind.as_deref() == Some("nr"))?;
        let title = self.item.title.or(self.album_title)?;
        Some(Wished { at, artist: self.item.artist.unwrap_or_default(), title, cover: self.item.cover })
    }
}

/// What the list says of a purchase.
#[derive(Default, Deserialize)]
struct Item {
    #[serde(rename = "sale_item_type")]
    kind: Option<String>,
    /// A number, or its digits.
    #[serde(rename = "sale_item_id")]
    id: Option<serde_json::Value>,
    #[serde(rename = "band_name")]
    artist: Option<String>,
    #[serde(rename = "item_title")]
    title: Option<String>,
    #[serde(rename = "item_url")]
    url: Option<String>,
    #[serde(rename = "item_art_url")]
    cover: Option<String>,
}

impl Item {
    /// Its page, where that is one of Bandcamp's own.
    fn page(&self) -> Option<BandcampItemUrl> {
        BandcampItemUrl::parse(self.url.as_deref()?.split(['?', '#']).next()?).ok()
    }

    /// The key its sale has among the addresses.
    fn key(&self) -> Option<String> {
        let id = self.id.as_ref()?;
        Some(format!("{}{}", self.kind.as_ref()?, id.as_str().map_or_else(|| id.to_string(), str::to_owned)))
    }
}

#[derive(Deserialize)]
struct FanData {
    /// Sent back as it came: a number, or its digits.
    #[serde(rename = "fan_id")]
    id: serde_json::Value,
    #[serde(rename = "is_own_page", default)]
    own: bool,
}

#[derive(Deserialize)]
struct Collection {
    #[serde(rename = "redownload_urls", default)]
    sales: BTreeMap<String, String>,
    last_token: Option<String>,
}

#[derive(Deserialize)]
struct Older {
    #[serde(default)]
    items: Vec<Item>,
    #[serde(rename = "redownload_urls", default)]
    sales: BTreeMap<String, String>,
    last_token: Option<String>,
    #[serde(rename = "more_available", default)]
    more: bool,
}

/// Pages have either list, or both at once (2026-12-27).
#[derive(Deserialize)]
struct DownloadPage {
    #[serde(rename = "digital_items")]
    digital: Option<Vec<DigitalItem>>,
    #[serde(rename = "download_items")]
    download: Option<Vec<DigitalItem>>,
}

#[derive(Deserialize)]
struct DigitalItem {
    title: Option<String>,
    artist: Option<String>,
    downloads: Option<BTreeMap<String, Made>>,
}

impl DigitalItem {
    /// `None`: no music, or nothing of it yet.
    fn offer(self) -> Option<Offer> {
        let mut made = self.downloads.unwrap_or_default();
        let (format, file) = FORMATS.iter().find_map(|f| Some((*f, made.remove(*f)?)))?;
        Some(Offer { title: self.title?, artist: self.artist.unwrap_or_default(), format, url: file.url? })
    }
}

#[derive(Deserialize)]
struct Made {
    url: Option<String>,
}

#[derive(Default, Deserialize)]
struct Stat {
    download_url: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_taken_from_what_people_paste() {
        let value = "7%09abc123%2Bdef456%3D%09%7B%22id%22%3A1%7D";
        for pasted in
            [value.to_owned(), format!(" {value}\n"), format!("client_id=9; identity={value}; js_logged_in=1")]
        {
            assert_eq!(Session::parse(&pasted).unwrap().secret().expose(), value);
        }
        for odd in ["", "identity=", "short", "a value with spaces in it", "client_id=123456789; js_logged_in=1"] {
            assert!(Session::parse(odd).is_none(), "{odd}");
        }
        assert!(!format!("{:?}", Session::parse(value)).contains("abc123"));
    }

    #[test]
    fn a_ready_files_address_is_read_in_its_script_or_alone() {
        for told in [r#"if ( window.Downloads ) { Downloads.statResult ( {"a":"b)"} ) };"#, " {\"a\":\"b)\"}\n"] {
            assert_eq!(object(told), Some(r#"{"a":"b)"}"#), "{told}");
        }
        assert_eq!(object("<html>"), None);
    }

    #[test]
    fn only_bandcamps_own_addresses_are_asked() {
        let b = BandcampBuys::new("https://bandcamp.com", Duration::ZERO).unwrap();
        for good in ["https://bandcamp.com/download?id=1", "https://p4.bcbits.com/download/album/x"] {
            assert!(b.own(good).is_ok(), "{good}");
        }
        for bad in
            ["http://bandcamp.com/x", "https://bandcamp.com.evil.example/", "https://notbandcamp.com/", "file:///etc"]
        {
            assert!(b.own(bad).is_err(), "{bad}");
        }
    }
}
