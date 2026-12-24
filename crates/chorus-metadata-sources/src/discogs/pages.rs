//! Discogs' own pages, to read in chorus: albums, their editions, artists and labels, each leading to the others.

use chorus_metadata::lookup::SourceError;
use chorus_wire::discogs::{DiscogsFact, DiscogsList, DiscogsPage, DiscogsRef, DiscogsRow, DiscogsTrack};
use serde::Deserialize;
use serde_json::Value;

use super::{Discogs, plain};

const ROWS: u32 = 50;

/// The kinds of page, as addresses here and as paths of the API and of the site.
const KINDS: [(&str, &str, &str); 4] = [
    ("master", "masters", "master"),
    ("release", "releases", "release"),
    ("artist", "artists", "artist"),
    ("label", "labels", "label"),
];

impl Discogs {
    /// The page of this kind and id; `None`: there is no such page.
    pub async fn page(&self, kind: &str, id: u64) -> Result<Option<DiscogsPage>, SourceError> {
        let Some((kind, path, site)) = KINDS.into_iter().find(|k| k.0 == kind) else { return Ok(None) };
        let Some(body) = self.ask(&format!("/{path}/{id}"), &[]).await? else { return Ok(None) };
        let raw: Raw = self.web.parse(&body)?;
        let mut page = raw.page(kind);
        page.at = format!("{kind}/{id}");
        page.url = format!("https://www.discogs.com/{site}/{id}");
        Ok(Some(page))
    }

    /// An album's editions, or an artist's or a label's records, from page 1.
    pub async fn list(&self, kind: &str, id: u64, page: u32) -> Result<Option<DiscogsList>, SourceError> {
        let (path, order) = match kind {
            "master" => (format!("/masters/{id}/versions"), "released"),
            "artist" => (format!("/artists/{id}/releases"), "year"),
            "label" => (format!("/labels/{id}/releases"), "year"),
            _ => return Ok(None),
        };
        self.rows(&path, &[("sort", order.to_owned()), ("sort_order", "asc".to_owned())], page).await
    }

    /// Albums, artists and labels these words find.
    pub async fn search(&self, words: &str, page: u32) -> Result<DiscogsList, SourceError> {
        let found = self.rows("/database/search", &[("q", words.to_owned())], page).await?;
        Ok(found.unwrap_or_default())
    }

    async fn rows(&self, path: &str, by: &[(&str, String)], page: u32) -> Result<Option<DiscogsList>, SourceError> {
        let mut params = vec![("per_page", ROWS.to_string()), ("page", page.max(1).to_string())];
        params.extend(by.iter().cloned());
        let Some(body) = self.ask(path, &params).await? else { return Ok(None) };
        let list: Rows = self.web.parse(&body)?;
        let next = Some(list.pagination.page + 1).filter(|n| *n <= list.pagination.pages);
        Ok(Some(DiscogsList { items: list.items.into_iter().map(Row::read).collect(), next }))
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Pagination {
    page: u32,
    pages: u32,
}

#[derive(Debug, Deserialize)]
struct Rows {
    #[serde(default)]
    pagination: Pagination,
    #[serde(alias = "versions", alias = "releases", alias = "results", default)]
    items: Vec<Row>,
}

/// A line of any list: they share most names, and write some values as text, a number or a list.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Row {
    id: u64,
    #[serde(rename = "type")]
    kind: Option<String>,
    title: String,
    artist: Option<String>,
    role: Option<String>,
    year: Value,
    released: Value,
    country: Value,
    format: Value,
    label: Value,
    catno: Value,
}

impl Row {
    fn read(self) -> DiscogsRow {
        let kind = self.kind.as_deref().unwrap_or("release");
        let dated = Some(words(&self.released)).filter(|d| !d.is_empty()).unwrap_or_else(|| words(&self.year));
        let label = [words(&self.label), words(&self.catno).replace("none", "")].join(" ");
        let role = self.role.filter(|r| r != "Main").map(|r| spaced(&r));
        let note = [
            Some(dated),
            self.artist.map(|a| plain(&a)),
            Some(words(&self.country)),
            Some(words(&self.format)),
            Some(label),
            role,
        ];
        DiscogsRow {
            at: format!("{kind}/{}", self.id),
            title: if kind == "artist" { plain(&self.title) } else { self.title.trim().to_owned() },
            note: note
                .into_iter()
                .flatten()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty() && s != "0")
                .collect::<Vec<_>>()
                .join(" · "),
        }
    }
}

/// Text, a number, or a list of them, each once.
fn words(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        Value::Array(all) => {
            let mut said: Vec<String> = Vec::new();
            for one in all.iter().map(words) {
                if !said.contains(&one) {
                    said.push(one);
                }
            }
            said.join(", ")
        }
        _ => String::new(),
    }
}

/// "TrackAppearance" as words.
fn spaced(role: &str) -> String {
    let mut said = String::new();
    for c in role.chars() {
        if c.is_ascii_uppercase() && said.ends_with(|b: char| b.is_ascii_lowercase()) {
            said.push(' ');
            said.push(c.to_ascii_lowercase());
        } else {
            said.push(c);
        }
    }
    said
}

/// Any of the four pages: each leaves out what it hasn't.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Raw {
    title: String,
    name: String,
    artists: Vec<Named>,
    released: Option<String>,
    year: Option<i64>,
    country: Option<String>,
    labels: Vec<Named>,
    companies: Vec<Named>,
    formats: Vec<Format>,
    identifiers: Vec<Identifier>,
    genres: Vec<String>,
    styles: Vec<String>,
    notes: Option<String>,
    profile: Option<String>,
    master_id: Option<u64>,
    tracklist: Vec<Line>,
    extraartists: Vec<Named>,
    community: Option<Community>,
    realname: Option<String>,
    namevariations: Vec<String>,
    aliases: Vec<Named>,
    members: Vec<Named>,
    groups: Vec<Named>,
    parent_label: Option<Named>,
    sublabels: Vec<Named>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Named {
    id: Option<u64>,
    name: String,
    anv: String,
    role: String,
    tracks: String,
    catno: String,
    entity_type_name: String,
    /// Of a member: still one.
    active: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Format {
    name: String,
    qty: String,
    text: String,
    descriptions: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Identifier {
    #[serde(rename = "type")]
    kind: String,
    value: String,
    description: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Line {
    position: String,
    #[serde(rename = "type_")]
    kind: String,
    title: String,
    duration: String,
    artists: Vec<Named>,
    extraartists: Vec<Named>,
    sub_tracks: Vec<Line>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Community {
    have: u64,
    want: u64,
    rating: Rating,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Rating {
    average: f64,
    count: u64,
}

impl Raw {
    fn page(self, kind: &str) -> DiscogsPage {
        let list = match kind {
            "master" => Some("Editions"),
            "artist" | "label" => Some("Records"),
            _ => None,
        };
        let mut facts = Facts::default();
        self.printed(&mut facts);
        self.about(&mut facts);
        let mut credits = Facts::default();
        for who in &self.extraartists {
            credits.add(&who.role, who.artist(Some(&who.tracks)));
        }
        let text = self.notes.or(self.profile).map(|t| unmarked(&t)).filter(|t| !t.is_empty());
        DiscogsPage {
            title: plain(if self.title.is_empty() { &self.name } else { &self.title }),
            by: self.artists.iter().map(|a| a.artist(None)).collect(),
            facts: facts.0,
            text,
            tracks: self.tracklist.into_iter().flat_map(Line::read).collect(),
            credits: credits.0,
            list: list.map(str::to_owned),
            ..DiscogsPage::default()
        }
    }

    /// What an album or an edition has printed on it.
    fn printed(&self, facts: &mut Facts) {
        let year = self.year.filter(|y| *y > 0).map(|y| y.to_string());
        // An unknown day is written "00".
        let released = self.released.as_deref().map(|d| d.replace("-00", "")).filter(|d| !d.is_empty());
        facts.text("Released", released.or(year));
        facts.text("Country", self.country.clone());
        for f in &self.formats {
            facts.text("Format", Some(f.said()));
        }
        for l in &self.labels {
            facts.add("Label", l.label(Some(&l.catno).filter(|c| *c != "none").map(String::as_str)));
        }
        facts.text("Genre", Some(self.genres.join(", ")));
        facts.text("Style", Some(self.styles.join(", ")));
        if let Some(album) = self.master_id.filter(|m| *m > 0) {
            let at = Some(format!("master/{album}"));
            facts.add("Album", DiscogsRef { name: "All editions".to_owned(), at, note: None });
        }
        for c in &self.companies {
            facts.add(&c.entity_type_name, c.label(Some(&c.catno)));
        }
        for i in &self.identifiers {
            let note = i.description.clone().filter(|d| !d.trim().is_empty());
            facts.add(&i.kind, DiscogsRef { name: i.value.clone(), at: None, note });
        }
        if let Some(c) = &self.community {
            let rated = format!("{:.2} of 5, by {}", c.rating.average, c.rating.count);
            facts.text("Rating", Some(rated).filter(|_| c.rating.count > 0));
            facts.text("Collectors", Some(format!("{} have it, {} want it", c.have, c.want)).filter(|_| c.have > 0));
        }
    }

    /// What is known of an artist or a label.
    fn about(&self, facts: &mut Facts) {
        facts.text("Real name", self.realname.clone());
        for (what, all) in [("Members", &self.members), ("Member of", &self.groups), ("Also", &self.aliases)] {
            for a in all {
                facts.add(what, a.artist(Some("no longer").filter(|_| a.active == Some(false))));
            }
        }
        facts.text("Also written", Some(self.namevariations.join(", ")));
        for (what, l) in
            self.parent_label.iter().map(|p| ("Part of", p)).chain(self.sublabels.iter().map(|s| ("Labels", s)))
        {
            facts.add(what, l.label(None));
        }
    }
}

/// Facts by kind, in the order each was first named.
#[derive(Debug, Default)]
struct Facts(Vec<DiscogsFact>);

impl Facts {
    fn add(&mut self, what: &str, value: DiscogsRef) {
        let what = what.trim();
        if value.name.trim().is_empty() || what.is_empty() {
            return;
        }
        match self.0.iter_mut().find(|f| f.what == what) {
            Some(f) if f.values.contains(&value) => {}
            Some(f) => f.values.push(value),
            None => self.0.push(DiscogsFact { what: what.to_owned(), values: vec![value] }),
        }
    }

    fn text(&mut self, what: &str, value: Option<String>) {
        self.add(what, DiscogsRef { name: value.unwrap_or_default(), at: None, note: None });
    }
}

impl Named {
    fn at(&self, kind: &str, name: String, note: Option<&str>) -> DiscogsRef {
        let note = note.map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
        DiscogsRef { name, at: self.id.filter(|i| *i > 0).map(|i| format!("{kind}/{i}")), note }
    }

    fn artist(&self, note: Option<&str>) -> DiscogsRef {
        self.at("artist", plain(if self.anv.is_empty() { &self.name } else { &self.anv }), note)
    }

    fn label(&self, note: Option<&str>) -> DiscogsRef {
        self.at("label", plain(&self.name), note)
    }
}

impl Format {
    /// "2 × Vinyl, LP, Album, 180g".
    fn said(&self) -> String {
        let many =
            if matches!(self.qty.as_str(), "" | "0" | "1") { String::new() } else { format!("{} × ", self.qty) };
        let rest = self.descriptions.iter().chain([&self.text]).map(String::as_str).filter(|s| !s.is_empty());
        many + &std::iter::once(self.name.as_str()).chain(rest).collect::<Vec<_>>().join(", ")
    }
}

impl Line {
    /// The line, then its parts.
    fn read(self) -> Vec<DiscogsTrack> {
        let mut credits = Facts::default();
        for a in &self.artists {
            credits.add("By", a.artist(None));
        }
        for a in &self.extraartists {
            credits.add(&a.role, a.artist(None));
        }
        let heading = self.kind == "heading" || !self.sub_tracks.is_empty();
        let line = DiscogsTrack {
            position: self.position,
            title: self.title,
            length: Some(self.duration).filter(|d| !d.is_empty()),
            credits: credits.0,
            heading,
        };
        std::iter::once(line).chain(self.sub_tracks.into_iter().flat_map(Self::read)).collect()
    }
}

/// Discogs' own markup as plain text: `[a=Name]` and `[url=…]words[/url]` keep their words, a bare id
/// (`[a123]`) has none.
fn unmarked(text: &str) -> String {
    let mut said = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('[') {
        said.push_str(before);
        let Some((tag, more)) = after.split_once(']').filter(|(tag, _)| is_mark(tag)) else {
            said.push('[');
            rest = after;
            continue;
        };
        if let Some((kind, name)) = tag.split_once('=')
            && kind != "url"
        {
            said.push_str(&plain(name));
        }
        rest = more;
    }
    said.push_str(rest);
    said.replace("\r\n", "\n").trim().to_owned()
}

fn is_mark(tag: &str) -> bool {
    let kind = tag.trim_start_matches('/').split('=').next().unwrap_or_default();
    let letters = kind.trim_end_matches(|c: char| c.is_ascii_digit());
    let short = matches!(letters, "a" | "l" | "r" | "m");
    (short && (letters != kind || tag.contains('='))) || (letters == kind && matches!(kind, "b" | "i" | "u" | "url"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_leaves_its_words() {
        assert_eq!(
            unmarked("With [a=Ada Moor (3)] on [l=Quay], see [url=http://x.org]here[/url]."),
            "With Ada Moor on Quay, see here."
        );
        assert_eq!(unmarked("[b]Loud[/b] [Bonus] [a12] end"), "Loud [Bonus]  end");
        assert_eq!(unmarked("open [ end"), "open [ end");
        assert_eq!(spaced("TrackAppearance"), "Track appearance");
    }
}
