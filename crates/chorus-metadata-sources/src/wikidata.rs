//! Wikidata, Wikipedia and Wikimedia Commons as one source [G-102, G-247]: an artist's or album's
//! item (named by its MusicBrainz record's links) leads to the introduction of its Wikipedia article
//! and, for artists, to a portrait on Commons. Documented APIs, read 2026-12-12:
//! * `www.wikidata.org/w/api.php?action=wbgetentities` (labels, sitelinks, the `P18` image claim);
//! * `{language}.wikipedia.org/w/api.php?action=query&prop=extracts` (the introduction, as text);
//! * `commons.wikimedia.org/w/api.php?action=query&prop=imageinfo` (a scaled file, its author and
//!   licence).
//!
//! An artist MusicBrainz doesn't name yet is found by name ([`Wikidata::named`], read 2026-12-13):
//! `list=search` with `inlabel:"…" haswbstatement:P434` (items with a MusicBrainz artist id), the exact
//! name among their names, and then one of **our** albums by them (`haswbstatement:P175=…`). A name
//! alone would pick the wrong Nirvana: without such an album, or with two artists that have one, nobody
//! is found. Without a `P18` image, the article's free lead image stands in (`prop=pageimages`).
//!
//! A song is asked for as the **work** it performs, by MusicBrainz's id of it, which its item names
//! (`haswbstatement:P435=…`, read 2026-12-25): MusicBrainz's own link would cost a request more.
//!
//! No key. Wikimedia's User-Agent policy asks for a program name and a contact: MusicBrainz's
//! configured contact is sent. Article texts are CC BY-SA 4.0, pictures carry their own licences:
//! both are shown with their page, and pictures with their author.

use std::collections::BTreeMap;
use std::time::Duration;

use chorus_domain::entity::Recording;
use chorus_domain::id::Mbid;
use chorus_domain::retry::RetryClass;
use chorus_metadata::lookup::{Capabilities, MetadataSource, Query, Record, SourceError, Stated};
use chorus_metadata::model::{ArtistField, Facts, FieldId, RecordKind, RecordRef, ReleaseGroupField, Share, Source};
use chorus_metadata::normal::{KeyKind, NameKey};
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
/// How many artists of one name are looked at.
const MAX_NAMESAKES: usize = 5;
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

    /// The artist called `name` who made one of `albums` (module docs).
    async fn named(&self, name: &str, albums: &[&str]) -> Result<Option<Record>, SourceError> {
        if albums.is_empty() {
            return Ok(None);
        }
        let namesakes = self.called(name, KeyKind::Artist, "P434").await?;
        // With more of them than are looked at, "the only one" would prove nothing.
        if namesakes.len() > MAX_NAMESAKES {
            return Ok(None);
        }
        let mut theirs = Vec::new();
        for id in namesakes {
            for album in albums {
                if !self.called(album, KeyKind::Text, &format!("P175={id}")).await?.is_empty() {
                    theirs.push(id);
                    break;
                }
            }
        }
        let [only] = &theirs[..] else { return Ok(None) };
        let Ok(reference) = RecordRef::new(Source::Wikidata, RecordKind::Artist, only.clone()) else { return Ok(None) };
        let kept = Kept { id: only.clone(), name: Some(name.to_owned()), article: None };
        Ok(Some(kept.record(&reference, "")))
    }

    /// The item of a MusicBrainz work; `None` when none names it, or several do.
    async fn item_of_work(&self, work: &str) -> Result<Option<String>, SourceError> {
        // It stands in the search language as it is.
        if Mbid::<Recording>::parse(work).is_err() {
            return Ok(None);
        }
        let mut items = self.search(&format!("haswbstatement:P435={work}")).await?;
        Ok(items.pop().filter(|_| items.is_empty()))
    }

    /// The items with this statement that are called exactly `name`: the search also finds names that
    /// only contain it ("Live" in "Live at Reading").
    async fn called(&self, name: &str, kind: KeyKind, statement: &str) -> Result<Vec<String>, SourceError> {
        let wanted = NameKey::new(name, kind);
        // A name without a letter ("!!!") would equal every other such name.
        if wanted.as_str().is_empty() {
            return Ok(Vec::new());
        }
        let found = self.search(&format!("inlabel:{} haswbstatement:{statement}", quoted(name))).await?;
        if found.is_empty() {
            return Ok(Vec::new());
        }
        let items = self.items(&found.join("|")).await?;
        Ok(items.into_iter().filter(|(_, i)| i.is_called(&wanted, kind)).map(|(id, _)| id).collect())
    }

    /// The first items matching a CirrusSearch query.
    async fn search(&self, query: &str) -> Result<Vec<String>, SourceError> {
        let params =
            [("action", "query"), ("list", "search"), ("srsearch", query), ("srlimit", "20"), ("format", "json")];
        let request = self.web.http.get(format!("{}/w/api.php", self.sites.wikidata)).query(&params);
        let Some(body) = self.web.text(request).await? else { return Ok(Vec::new()) };
        let hits = self.web.parse::<Found>(&body)?.query.map(|q| q.search).unwrap_or_default();
        Ok(hits.into_iter().map(|h| h.title).filter(|t| is_item(t)).collect())
    }

    async fn item(&self, id: &str) -> Result<Option<Item>, SourceError> {
        // A redirected item is answered under its new id; a deleted one is marked `missing`.
        Ok(self.items(id).await?.into_values().next())
    }

    /// The items with these ids (`Q1|Q2`), the missing ones left out.
    async fn items(&self, ids: &str) -> Result<BTreeMap<String, Item>, SourceError> {
        // Only our languages' names and articles: a star's item lists hundreds.
        let wikis: Vec<String> = self.languages.iter().map(|l| wiki_of(l)).collect();
        // `mul` holds a name that is the same in every language; it is then left out of the others.
        let (wikis, languages) = (wikis.join("|"), format!("{}|mul", self.languages.join("|")));
        let params = [
            ("action", "wbgetentities"),
            ("ids", ids),
            ("props", "labels|aliases|claims|sitelinks"),
            ("sitefilter", wikis.as_str()),
            ("languages", languages.as_str()),
            ("format", "json"),
        ];
        let url = format!("{}/w/api.php", self.sites.wikidata);
        let Some(body) = self.web.text(self.web.http.get(url).query(&params)).await? else {
            return Ok(BTreeMap::new());
        };
        let mut answer: Entities = self.web.parse(&body)?;
        answer.entities.retain(|_, e| e.missing.is_none());
        Ok(answer.entities)
    }

    /// The free lead image of the item's article, in the first language that has one.
    async fn lead_image(&self, item: &Item) -> Result<Option<String>, SourceError> {
        let asked = [("prop", "pageimages"), ("piprop", "name"), ("pilicense", "free")];
        self.in_an_article(item, &asked, |p| p.pageimage).await
    }

    /// The introduction in the first preferred language that has an article.
    async fn article(&self, item: &Item) -> Result<Option<Article>, SourceError> {
        let asked =
            [("prop", "extracts|info"), ("inprop", "url"), ("exintro", "1"), ("explaintext", "1"), ("redirects", "1")];
        self.in_an_article(item, &asked, |p| Some(Article { text: trimmed(&p.extract?)?, url: p.fullurl? })).await
    }

    /// What `read` finds in the item's articles, asked language by language.
    async fn in_an_article<T>(
        &self,
        item: &Item,
        asked: &[(&str, &str)],
        read: impl Fn(Page) -> Option<T> + Send,
    ) -> Result<Option<T>, SourceError> {
        for language in &self.languages {
            let Some(link) = item.sitelinks.get(&wiki_of(language)) else { continue };
            let site = self.sites.wikipedia.replace("{language}", language);
            if let Some(found) = self.page(&site, &link.title, asked).await?.and_then(&read) {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// One page of a wiki, with the properties asked for.
    async fn page(&self, site: &str, title: &str, asked: &[(&str, &str)]) -> Result<Option<Page>, SourceError> {
        let always = [("action", "query"), ("titles", title), ("format", "json"), ("formatversion", "2")];
        let request = self.web.http.get(format!("{site}/w/api.php")).query(&always).query(asked);
        let Some(body) = self.web.text(request).await? else { return Ok(None) };
        Ok(self.web.parse::<Pages>(&body)?.query.and_then(|q| q.pages.into_iter().next()))
    }

    /// A Commons file, scaled, with its author and licence.
    async fn file(&self, name: &str) -> Result<Option<Picture>, SourceError> {
        let asked = [("prop", "imageinfo"), ("iiprop", "url|extmetadata"), ("iiurlwidth", IMAGE_WIDTH)];
        let page = self.page(&self.sites.commons, &format!("File:{name}"), &asked).await?;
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

/// `text` as a phrase of the search language: a quote or backslash of its own can't end it.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace(['"', '\\'], " ").trim())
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
            RecordKind::Artist => (FieldId::Artist(ArtistField::Biography), FieldId::Artist(ArtistField::Link)),
            // A song's text is a description as an album's is.
            _ => {
                (FieldId::ReleaseGroup(ReleaseGroupField::Description), FieldId::ReleaseGroup(ReleaseGroupField::Link))
            }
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
            kinds: &[RecordKind::Artist, RecordKind::ReleaseGroup, RecordKind::Work],
            by_isrc: false,
            by_barcode: false,
            text_search: false,
        }
    }

    async fn by_id(&self, r: &RecordRef) -> Result<Option<Record>, SourceError> {
        let id = match r.kind {
            RecordKind::Artist | RecordKind::ReleaseGroup => Some(r.external_id().to_owned()).filter(|id| is_item(id)),
            RecordKind::Work => self.item_of_work(r.external_id()).await?,
            _ => return Err(self.unsupported(r.kind)),
        };
        let Some(id) = id else { return Ok(None) };
        let Some(item) = self.item(&id).await? else { return Ok(None) };
        let article = self.article(&item).await?;
        let name = self
            .languages
            .iter()
            .map(String::as_str)
            .chain(["mul"])
            .find_map(|l| item.labels.get(l))
            .map(|l| l.value.clone());
        let kept = Kept { id, name, article };
        let payload = serde_json::to_string(&kept)
            .map_err(|e| self.web.failed(ProviderError::permanent(format!("keeping the answer: {e}"))))?;
        Ok(Some(kept.record(r, &payload)))
    }

    fn decode(&self, r: &RecordRef, payload: &str) -> Result<Record, SourceError> {
        Ok(self.web.parse::<Kept>(payload)?.record(r, payload))
    }

    /// Only an artist, by name and the albums we have of them (`tracks`' release titles): none or one.
    async fn candidates(&self, query: &Query, _: usize) -> Result<Vec<Record>, SourceError> {
        if query.kind != RecordKind::Artist {
            return Err(self.unsupported(query.kind));
        }
        let Some(name) = query.facts.artists.first() else { return Ok(Vec::new()) };
        let albums: Vec<&str> = query.tracks.iter().filter_map(|t| t.release_title.as_deref()).collect();
        Ok(self.named(name, &albums).await?.into_iter().collect())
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
        let name = match item.image() {
            Some(name) => Some(name),
            None => self.lead_image(&item).await?,
        };
        match name {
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
    aliases: BTreeMap<String, Vec<Label>>,
    #[serde(default, deserialize_with = "map_or_empty")]
    sitelinks: BTreeMap<String, SiteLink>,
    #[serde(default, deserialize_with = "map_or_empty")]
    claims: BTreeMap<String, serde_json::Value>,
}

impl Item {
    /// Whether one of its names, in our languages, is this one.
    fn is_called(&self, name: &NameKey, kind: KeyKind) -> bool {
        let names = self.labels.values().chain(self.aliases.values().flatten());
        names.into_iter().any(|l| NameKey::new(&l.value, kind) == *name)
    }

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
struct Found {
    query: Option<Hits>,
}

#[derive(Debug, Deserialize)]
struct Hits {
    #[serde(default)]
    search: Vec<Hit>,
}

#[derive(Debug, Deserialize)]
struct Hit {
    title: String,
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
    pageimage: Option<String>,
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
