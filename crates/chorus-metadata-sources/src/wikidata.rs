//! Wikidata, Wikipedia and Wikimedia Commons as one source [G-102, G-247]: an artist's or album's
//! item (named by its MusicBrainz record's links) leads to the introduction of its Wikipedia article
//! and, for artists, to a portrait on Commons. Documented APIs, read 2026-12-12:
//! * `www.wikidata.org/w/api.php?action=wbgetentities` (labels, sitelinks, the `P18` image claim);
//! * `{language}.wikipedia.org/w/api.php?action=query&prop=extracts` (the introduction, as text);
//! * `commons.wikimedia.org/w/api.php?action=query&prop=imageinfo` (a scaled file, its author and
//!   licence).
//!
//! No key. Wikimedia's User-Agent policy asks for a program name and a contact: MusicBrainz's
//! configured contact is sent. Article texts are CC BY-SA 4.0, pictures carry their own licences:
//! both are shown with their page, and pictures with their author.

use std::collections::BTreeMap;
use std::time::Duration;

use chorus_domain::retry::RetryClass;
use chorus_metadata::lookup::{Capabilities, MetadataSource, Query, Record, SourceError, Stated};
use chorus_metadata::model::{ArtistField, Facts, FieldId, RecordKind, RecordRef, ReleaseGroupField, Share, Source};
use chorus_metadata::picture::{Picture, PictureSource};
use chorus_metadata::weblink::{WebLink, is_item};
use chorus_providers::http::ProviderError;
use serde::{Deserialize, Serialize};

use crate::web::Web;

/// Where the three sites are (tests point them at one local server).
#[derive(Debug, Clone)]
pub struct Sites {
    pub wikidata: String,
    pub commons: String,
    /// `{language}` is replaced.
    pub wikipedia: String,
}

impl Default for Sites {
    fn default() -> Self {
        Self {
            wikidata: "https://www.wikidata.org".to_owned(),
            commons: "https://commons.wikimedia.org".to_owned(),
            wikipedia: "https://{language}.wikipedia.org".to_owned(),
        }
    }
}

/// The widest a portrait is asked for.
const IMAGE_WIDTH: &str = "1200";
/// An introduction longer than this (none is, in practice) is cut at a paragraph.
const MAX_TEXT: usize = 12_000;

#[derive(Debug)]
pub struct Wikidata {
    web: Web,
    sites: Sites,
    /// Article languages, the preferred first.
    languages: Vec<String>,
}

impl Wikidata {
    /// `languages`: Wikipedia's codes ("en", "es"); a blank or odd one is dropped, since it
    /// becomes part of a host name.
    pub fn new(sites: Sites, languages: &[String], agent: &str, interval: Duration) -> Result<Self, ProviderError> {
        let plain = |l: &&String| !l.is_empty() && l.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
        let languages: Vec<String> = languages.iter().filter(plain).cloned().collect();
        if languages.is_empty() {
            return Err(ProviderError::permanent("no Wikipedia language is configured"));
        }
        Ok(Self { web: Web::new(Source::Wikidata, "Wikidata", agent, interval)?, sites, languages })
    }

    async fn item(&self, id: &str) -> Result<Option<Item>, SourceError> {
        // Only our languages' names and articles: a star's item lists hundreds.
        let wikis: Vec<String> = self.languages.iter().map(|l| wiki_of(l)).collect();
        let (wikis, languages) = (wikis.join("|"), self.languages.join("|"));
        let params = [
            ("action", "wbgetentities"),
            ("ids", id),
            ("props", "labels|claims|sitelinks"),
            ("sitefilter", wikis.as_str()),
            ("languages", languages.as_str()),
            ("format", "json"),
        ];
        let url = format!("{}/w/api.php", self.sites.wikidata);
        let Some(body) = self.web.text(self.web.http.get(url).query(&params)).await? else { return Ok(None) };
        let answer: Entities = self.web.parse(&body)?;
        // A redirected item is answered under its new id; a deleted one is marked `missing`.
        Ok(answer.entities.into_values().find(|e| e.missing.is_none()))
    }

    /// The introduction in the first preferred language that has an article.
    async fn article(&self, item: &Item) -> Result<Option<Article>, SourceError> {
        for language in &self.languages {
            let Some(link) = item.sitelinks.get(&wiki_of(language)) else { continue };
            let site = self.sites.wikipedia.replace("{language}", language);
            let params = [
                ("action", "query"),
                ("prop", "extracts|info"),
                ("inprop", "url"),
                ("exintro", "1"),
                ("explaintext", "1"),
                ("redirects", "1"),
                ("titles", link.title.as_str()),
                ("format", "json"),
                ("formatversion", "2"),
            ];
            let request = self.web.http.get(format!("{site}/w/api.php")).query(&params);
            let Some(body) = self.web.text(request).await? else { continue };
            let page = self.web.parse::<Pages>(&body)?.query.and_then(|q| q.pages.into_iter().next());
            if let Some((text, url)) = page.and_then(|p| Some((trimmed(&p.extract?)?, p.fullurl?))) {
                return Ok(Some(Article { text, url }));
            }
        }
        Ok(None)
    }

    /// A Commons file, scaled, with its author and licence.
    async fn file(&self, name: &str) -> Result<Option<Picture>, SourceError> {
        let title = format!("File:{name}");
        let params = [
            ("action", "query"),
            ("prop", "imageinfo"),
            ("iiprop", "url|extmetadata"),
            ("iiurlwidth", IMAGE_WIDTH),
            ("titles", title.as_str()),
            ("format", "json"),
            ("formatversion", "2"),
        ];
        let request = self.web.http.get(format!("{}/w/api.php", self.sites.commons)).query(&params);
        let Some(body) = self.web.text(request).await? else { return Ok(None) };
        let page = self.web.parse::<Pages>(&body)?.query.and_then(|q| q.pages.into_iter().next());
        let Some(info) = page.and_then(|p| p.imageinfo.into_iter().next()) else { return Ok(None) };
        let Some(url) = info.thumburl.or(info.url) else { return Ok(None) };
        let Some(bytes) = self.web.image(&url).await? else { return Ok(None) };
        let said = |key: &str| info.extmetadata.get(key).and_then(|m| m.value.as_str()).and_then(plain_text);
        Ok(Some(Picture {
            bytes,
            page: info.descriptionurl,
            credit: said("Artist"),
            licence: said("LicenseShortName"),
        }))
    }

    fn unsupported(&self, kind: RecordKind) -> SourceError {
        self.web.failed(ProviderError::new(RetryClass::Permanent, format!("{kind} records aren't looked up here")))
    }
}

/// Wikidata's name of a language's Wikipedia.
fn wiki_of(language: &str) -> String {
    format!("{}wiki", language.replace('-', "_"))
}

/// What is kept of a record: the parts of both answers that are read (an item's full document is
/// mostly statements about awards and identifiers, up to megabytes).
#[derive(Debug, Serialize, Deserialize)]
struct Kept {
    id: String,
    name: Option<String>,
    article: Option<Article>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Article {
    text: String,
    url: String,
}

impl Kept {
    fn record(self, reference: &RecordRef, payload: &str) -> Record {
        let (text, link) = match reference.kind {
            RecordKind::ReleaseGroup => {
                (FieldId::ReleaseGroup(ReleaseGroupField::Description), FieldId::ReleaseGroup(ReleaseGroupField::Link))
            }
            _ => (FieldId::Artist(ArtistField::Biography), FieldId::Artist(ArtistField::Link)),
        };
        let stated = self.article.into_iter().flat_map(|a| {
            let page = WebLink::new(WebLink::WIKIPEDIA, &a.url).map(|l| (link, l.to_string()));
            std::iter::once((text, a.text)).chain(page)
        });
        Record {
            reference: reference.clone(),
            facts: Facts { title: self.name, ..Facts::default() },
            tracks: Vec::new(),
            stated: stated.map(|(field, value)| Stated { field, value, share: Share::FULL }).collect(),
            related: Vec::new(),
            payload: payload.to_owned(),
        }
    }
}

impl MetadataSource for Wikidata {
    fn source(&self) -> Source {
        Source::Wikidata
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            kinds: &[RecordKind::Artist, RecordKind::ReleaseGroup],
            by_isrc: false,
            by_barcode: false,
            text_search: false,
        }
    }

    async fn by_id(&self, r: &RecordRef) -> Result<Option<Record>, SourceError> {
        if !matches!(r.kind, RecordKind::Artist | RecordKind::ReleaseGroup) {
            return Err(self.unsupported(r.kind));
        }
        if !is_item(r.external_id()) {
            return Ok(None);
        }
        let Some(item) = self.item(r.external_id()).await? else { return Ok(None) };
        let article = self.article(&item).await?;
        let name = self.languages.iter().find_map(|l| item.labels.get(l)).map(|l| l.value.clone());
        let kept = Kept { id: r.external_id().to_owned(), name, article };
        let payload = serde_json::to_string(&kept)
            .map_err(|e| self.web.failed(ProviderError::permanent(format!("keeping the answer: {e}"))))?;
        Ok(Some(kept.record(r, &payload)))
    }

    fn decode(&self, r: &RecordRef, payload: &str) -> Result<Record, SourceError> {
        Ok(self.web.parse::<Kept>(payload)?.record(r, payload))
    }

    /// Items are reached by a link, never searched: a name alone would pick the wrong Nirvana.
    fn candidates(&self, query: &Query, _: usize) -> impl Future<Output = Result<Vec<Record>, SourceError>> + Send {
        std::future::ready(Err(self.unsupported(query.kind)))
    }
}

impl PictureSource for Wikidata {
    fn source(&self) -> Source {
        Source::Wikidata
    }

    /// Artists only: album covers aren't free, so Commons has none.
    fn pictures(&self, r: &RecordRef) -> bool {
        (r.source, r.kind) == (Source::Wikidata, RecordKind::Artist)
    }

    async fn front(&self, r: &RecordRef) -> Result<Option<Picture>, SourceError> {
        if !PictureSource::pictures(self, r) || !is_item(r.external_id()) {
            return Ok(None);
        }
        let Some(item) = self.item(r.external_id()).await? else { return Ok(None) };
        match item.image() {
            Some(name) => self.file(&name).await,
            None => Ok(None),
        }
    }
}

/// `text` without its blank ends, cut at the last paragraph that fits; `None` when empty.
fn trimmed(text: &str) -> Option<String> {
    let text = text.trim();
    if text.len() <= MAX_TEXT {
        return (!text.is_empty()).then(|| text.to_owned());
    }
    let end = text.char_indices().map(|(i, _)| i).take_while(|i| *i <= MAX_TEXT).last()?;
    let cut = &text[..end];
    Some(cut.rsplit_once('\n').map_or(cut, |(head, _)| head).trim_end().to_owned())
}

/// Commons writes authors as HTML (a link to the photographer's page): the words of it.
fn plain_text(html: &str) -> Option<String> {
    let mut out = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            _ if inside => {}
            c if c.is_whitespace() => out.push(' '),
            c => out.push(c),
        }
    }
    let out = out.replace("&amp;", "&").replace("&quot;", "\"").replace("&#039;", "'");
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (!out.is_empty()).then_some(out)
}

// ───────────────────────────── the services' JSON ─────────────────────────────

#[derive(Debug, Deserialize)]
struct Entities {
    #[serde(default)]
    entities: BTreeMap<String, Item>,
}

/// Empty maps come as `[]` from this API (PHP), so they are read leniently.
#[derive(Debug, Deserialize)]
struct Item {
    missing: Option<serde_json::Value>,
    #[serde(default, deserialize_with = "map_or_empty")]
    labels: BTreeMap<String, Label>,
    #[serde(default, deserialize_with = "map_or_empty")]
    sitelinks: BTreeMap<String, SiteLink>,
    #[serde(default, deserialize_with = "map_or_empty")]
    claims: BTreeMap<String, serde_json::Value>,
}

impl Item {
    /// The `P18` image: the preferred statement, else the first that isn't deprecated.
    fn image(&self) -> Option<String> {
        let all = self.claims.get("P18")?.as_array()?;
        let ranked = |rank: &str| all.iter().find(|s| s["rank"] == rank);
        let chosen = ranked("preferred").or_else(|| ranked("normal"))?;
        chosen["mainsnak"]["datavalue"]["value"].as_str().map(str::to_owned)
    }
}

#[derive(Debug, Deserialize)]
struct Label {
    value: String,
}

#[derive(Debug, Deserialize)]
struct SiteLink {
    title: String,
}

fn map_or_empty<'de, D, T>(d: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let v = serde_json::Value::deserialize(d)?;
    if v.is_object() { serde_json::from_value(v).map_err(serde::de::Error::custom) } else { Ok(BTreeMap::new()) }
}

#[derive(Debug, Deserialize)]
struct Pages {
    query: Option<PageList>,
}

#[derive(Debug, Deserialize)]
struct PageList {
    #[serde(default)]
    pages: Vec<Page>,
}

#[derive(Debug, Deserialize)]
struct Page {
    extract: Option<String>,
    fullurl: Option<String>,
    #[serde(default)]
    imageinfo: Vec<ImageInfo>,
}

#[derive(Debug, Deserialize)]
struct ImageInfo {
    url: Option<String>,
    thumburl: Option<String>,
    descriptionurl: Option<String>,
    #[serde(default)]
    extmetadata: BTreeMap<String, Said>,
}

#[derive(Debug, Deserialize)]
struct Said {
    value: serde_json::Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authors_lose_their_markup() {
        assert_eq!(plain_text(r#"<a href="//x">Ana &amp; Co</a>"#).as_deref(), Some("Ana & Co"));
        assert_eq!(plain_text("<span></span>"), None);
    }

    #[test]
    fn long_texts_end_at_a_paragraph() {
        let para = "ñ".repeat(3_000);
        let text = format!("{para}\n{para}\n{para}");
        let cut = trimmed(&text).unwrap();
        assert!(cut.len() <= MAX_TEXT && cut.ends_with('ñ'));
        assert_eq!(cut.lines().count(), 1, "the second paragraph doesn't fit whole");
        assert_eq!(trimmed("  \n"), None);
    }
}
