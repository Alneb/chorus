//! Covers from two music shops, for songs and albums of a list that nobody else pictures: Deezer's search
//! (<https://developers.deezer.com/api/search>, at most 50 requests in 5 seconds) and Apple's
//! (<https://performance-partners.apple.com/search-api>, about 20 a minute; both read 2026-12-25). Neither needs an
//! account. They are sent the artist and the title, and only their picture servers are asked for pictures.

use std::time::Duration;

use reqwest::Url;
use serde::Deserialize;
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::http::{self, Answer, ProviderError};
use crate::stream::cover::fetch_picture;

pub const DEEZER: &str = "https://api.deezer.com";
pub const APPLE: &str = "https://itunes.apple.com";
/// Apple's limit is the lower: one question to the shops every so often.
pub const MIN_INTERVAL: Duration = Duration::from_secs(3);
/// Rows looked at of each answer.
const ROWS: &str = "10";
/// Where the shops keep their pictures; nothing else is asked.
const HOSTS: [&str; 2] = ["dzcdn.net", "mzstatic.com"];

/// What a cover is looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    Album,
    Song,
}

/// One row of a shop's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub title: String,
    pub artist: String,
    pub cover: ShopCover,
}

/// A picture a shop named, about 1,000 pixels wide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShopCover(Url);

impl ShopCover {
    /// `None` for an address that is no shop's picture, and for Deezer's picture of nothing.
    pub fn parse(address: &str) -> Option<Self> {
        let url = Url::parse(address).ok().filter(|u| u.scheme() == "https" && u.port().is_none())?;
        let host = url.host_str()?;
        let known = HOSTS.iter().any(|h| host.strip_suffix(h).is_some_and(|rest| rest.ends_with('.')));
        (known && !url.path().contains("/cover//")).then_some(Self(url))
    }

    pub fn address(&self) -> &str {
        self.0.as_str()
    }

    /// The same picture about `px` wide: both shops write the size in the file's name.
    #[must_use]
    pub fn at(&self, px: u32) -> Self {
        let address = self.0.as_str();
        let sized = address.rsplit_once('/').and_then(|(folder, file)| {
            let (width, rest) = file.split_once('x')?;
            let height = rest.find(|c: char| !c.is_ascii_digit())?;
            let sizes = width.parse::<u32>().is_ok() && height > 0;
            sizes.then(|| format!("{folder}/{px}x{px}{}", &rest[height..]))
        });
        sized.and_then(|a| Url::parse(&a).ok()).map_or_else(|| self.clone(), Self)
    }

    pub async fn fetch(&self) -> Result<Vec<u8>, ProviderError> {
        fetch_picture(&self.0).await
    }
}

/// The shops, asked one question at a time.
#[derive(Debug)]
pub struct Shops {
    http: reqwest::Client,
    deezer: String,
    apple: String,
    interval: Duration,
    last: Mutex<Option<Instant>>,
}

#[derive(Deserialize)]
struct Deezer {
    /// Missing where it refuses: it answers 200 with an `error`.
    data: Option<Vec<DeezerRow>>,
}

#[derive(Deserialize)]
struct DeezerRow {
    title: String,
    artist: DeezerArtist,
    cover_xl: Option<String>,
    album: Option<DeezerAlbum>,
}

#[derive(Deserialize)]
struct DeezerArtist {
    name: String,
}

#[derive(Deserialize)]
struct DeezerAlbum {
    cover_xl: Option<String>,
}

#[derive(Deserialize)]
struct Apple {
    results: Vec<AppleRow>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppleRow {
    artist_name: String,
    track_name: Option<String>,
    collection_name: Option<String>,
    artwork_url100: Option<String>,
}

impl Shops {
    pub fn new(deezer: &str, apple: &str, interval: Duration) -> Result<Self, ProviderError> {
        Ok(Self {
            http: http::client()?,
            deezer: deezer.trim_end_matches('/').to_owned(),
            apple: apple.trim_end_matches('/').to_owned(),
            interval,
            last: Mutex::new(None),
        })
    }

    /// Deezer's rows for this artist and title.
    pub async fn deezer(&self, artist: &str, title: &str, wanted: Wanted) -> Result<Vec<Row>, ProviderError> {
        const WHAT: &str = "Deezer";
        let kind = match wanted {
            Wanted::Album => "album",
            Wanted::Song => "track",
        };
        let words = format!("{artist} {title}");
        let url = format!("{}/search/{kind}", self.deezer);
        let answer: Deezer = self.ask(&url, &[("q", &words), ("limit", ROWS)], WHAT).await?;
        let rows =
            answer.data.ok_or_else(|| ProviderError::transient(format!("{WHAT} doesn't answer the search now")))?;
        let row = |r: DeezerRow| {
            let cover = r.cover_xl.or_else(|| r.album?.cover_xl)?;
            Some(Row { title: r.title, artist: r.artist.name, cover: ShopCover::parse(&cover)? })
        };
        Ok(rows.into_iter().filter_map(row).collect())
    }

    /// Apple's rows for this artist and title.
    pub async fn apple(&self, artist: &str, title: &str, wanted: Wanted) -> Result<Vec<Row>, ProviderError> {
        let kind = match wanted {
            Wanted::Album => "album",
            Wanted::Song => "song",
        };
        let words = format!("{artist} {title}");
        let asked = [("term", words.as_str()), ("entity", kind), ("limit", ROWS)];
        let answer: Apple = self.ask(&format!("{}/search", self.apple), &asked, "Apple's shop").await?;
        let row = |r: AppleRow| {
            let title = match wanted {
                Wanted::Song => r.track_name?,
                // It writes what an album is behind its name.
                Wanted::Album => {
                    let name = r.collection_name?;
                    [" - Single", " - EP"].iter().find_map(|s| name.strip_suffix(s)).unwrap_or(&name).to_owned()
                }
            };
            Some(Row { title, artist: r.artist_name, cover: ShopCover::parse(&r.artwork_url100?)?.at(1000) })
        };
        Ok(answer.results.into_iter().filter_map(row).collect())
    }

    async fn ask<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        asked: &[(&str, &str)],
        what: &str,
    ) -> Result<T, ProviderError> {
        let mut last = self.last.lock().await;
        if let Some(at) = *last {
            tokio::time::sleep_until(at + self.interval).await;
        }
        let sent = self.http.get(url).query(asked).send().await;
        *last = Some(Instant::now());
        drop(last);
        let answer = sent.map_err(|e| ProviderError::from_transport(&e, what))?;
        let status = answer.status();
        if !status.is_success() {
            return Err(ProviderError::transient(format!("{what} answered {status}")));
        }
        let body = http::read_body(answer, Answer::Page, what).await?;
        serde_json::from_str(&body).map_err(|e| http::unreadable(what, &e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_shops_picture_is_asked_for() {
        let deezer = "https://cdn-images.dzcdn.net/images/cover/0afe/1000x1000-000000-80-0-0.jpg";
        let cover = ShopCover::parse(deezer).unwrap();
        assert_eq!(cover.address(), deezer);
        assert_eq!(cover.at(250).address(), "https://cdn-images.dzcdn.net/images/cover/0afe/250x250-000000-80-0-0.jpg");
        let apple = ShopCover::parse("https://is1-ssl.mzstatic.com/image/thumb/a/b.jpg/100x100bb.jpg").unwrap();
        assert_eq!(apple.at(1000).address(), "https://is1-ssl.mzstatic.com/image/thumb/a/b.jpg/1000x1000bb.jpg");
        let plain = ShopCover::parse("https://is1-ssl.mzstatic.com/extra.jpg").unwrap();
        assert_eq!(plain.at(250), plain, "no size in its name");
        for no in [
            "http://cdn-images.dzcdn.net/images/cover/0afe/1x1.jpg",
            "https://evildzcdn.net/x",
            "https://dzcdn.net.example.org/x",
            "https://cdn-images.dzcdn.net:8443/x",
            "https://cdn-images.dzcdn.net/images/cover//1000x1000-000000-80-0-0.jpg",
            "https://127.0.0.1/x",
            "x",
        ] {
            assert_eq!(ShopCover::parse(no), None, "{no}");
        }
    }

    #[test]
    fn the_shops_answers_read() {
        let song = r#"{"data":[{"title":"A","artist":{"name":"B"},"album":{"cover_xl":"https://x.dzcdn.net/c"}}]}"#;
        let read: Deezer = serde_json::from_str(song).unwrap();
        assert_eq!(read.data.unwrap()[0].album.as_ref().unwrap().cover_xl.as_deref(), Some("https://x.dzcdn.net/c"));
        let refused: Deezer = serde_json::from_str(r#"{"error":{"code":4}}"#).unwrap();
        assert!(refused.data.is_none());
        let album = r#"{"resultCount":1,"results":[{"artistName":"B","collectionName":"A - EP","artworkUrl100":"u"}]}"#;
        let read: Apple = serde_json::from_str(album).unwrap();
        assert_eq!(read.results[0].artwork_url100.as_deref(), Some("u"));
    }
}
