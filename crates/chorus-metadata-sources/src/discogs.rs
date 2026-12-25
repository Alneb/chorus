//! Discogs (<https://www.discogs.com/developers>): releases, masters (our albums) and artists, asked for
//! when a person looks something up, and for the album of a file without tags.
//!
//! **Its terms decide what happens to an answer** (its API terms, 2026-12-16): it may not be shown when more
//! than six hours older than discogs.com's, nor kept longer than needed. So records come without a payload, which
//! is what gets a record kept: each look asks again, and only a link (an id) stays. "Data provided by Discogs."
//! with a link stands beside what is shown.
//!
//! The token is the server owner's own. It travels in a header, which the client drops when a redirect leaves
//! the host.
//!
//! [`pages`] has whole pages to read. An answer is kept in memory for an hour at most, so that going back to a page
//! asks nothing.

use std::fmt;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use chorus_domain::release::{PartialDate, parse_medium_format};
use chorus_domain::retry::RetryClass;
use chorus_metadata::lookup::{
    Capabilities, MetadataSource, Query, Record, Related, RelatedRecord, SourceError, Stated,
};
use chorus_metadata::model::{
    ArtistField, Facts, FieldId, RecordKind, RecordRef, ReleaseField, ReleaseGroupField, Share, Source,
};
use chorus_metadata::normal::Length;
use chorus_providers::http::ProviderError;
use reqwest::header::{AUTHORIZATION, HeaderValue};
use serde::Deserialize;

use crate::web::Web;

pub mod file;
pub mod monthly;
mod pages;
pub mod shelf;

pub const DEFAULT_BASE_URL: &str = "https://api.discogs.com";
/// Sixty requests a minute with a token.
pub const INTERVAL: Duration = Duration::from_millis(1_050);

/// How long an answer may be shown again; its terms allow six hours.
const AGAIN: Duration = Duration::from_secs(3_600);
/// Answers at hand; the oldest makes room.
const AT_HAND: usize = 40;

const KINDS: &[RecordKind] = &[RecordKind::Release, RecordKind::ReleaseGroup, RecordKind::Artist];

pub struct Discogs {
    web: Web,
    base: String,
    token: HeaderValue,
    /// Lately answered: when, the question, the answer.
    lately: Mutex<Vec<(Instant, String, String)>>,
}

/// Without the token.
impl fmt::Debug for Discogs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Discogs").field("base", &self.base).finish_non_exhaustive()
    }
}

impl Discogs {
    pub fn new(base: &str, token: &str, agent: &str, interval: Duration) -> Result<Self, ProviderError> {
        let web = Web::new(Source::Discogs, "Discogs", agent, interval)?;
        let mut token = HeaderValue::from_str(&format!("Discogs token={}", token.trim())).map_err(|_| {
            ProviderError::new(RetryClass::Permanent, "the Discogs token holds characters no token has".to_owned())
        })?;
        token.set_sensitive(true);
        Ok(Self { web, base: base.trim_end_matches('/').to_owned(), token, lately: Mutex::default() })
    }

    async fn ask(&self, path: &str, params: &[(&str, String)]) -> Result<Option<String>, SourceError> {
        let question = format!("{path} {params:?}");
        if let Some(told) = self.told(&question) {
            return Ok(Some(told));
        }
        let req = self.web.http.get(format!("{}{path}", self.base)).query(params);
        let told = self.web.text(req.header(AUTHORIZATION, self.token.clone())).await?;
        if let Some(body) = &told {
            let mut lately = self.lately.lock().unwrap_or_else(PoisonError::into_inner);
            if lately.len() >= AT_HAND {
                lately.remove(0);
            }
            lately.push((Instant::now(), question, body.clone()));
        }
        Ok(told)
    }

    fn told(&self, question: &str) -> Option<String> {
        let mut lately = self.lately.lock().unwrap_or_else(PoisonError::into_inner);
        lately.retain(|(at, ..)| at.elapsed() < AGAIN);
        lately.iter().find(|(_, q, _)| q == question).map(|(.., body)| body.clone())
    }
}

impl MetadataSource for Discogs {
    fn source(&self) -> Source {
        Source::Discogs
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { kinds: KINDS, by_isrc: false, by_barcode: true, text_search: true }
    }

    async fn by_id(&self, reference: &RecordRef) -> Result<Option<Record>, SourceError> {
        // An id of another source (a tag's MusicBrainz id) is no question for Discogs.
        let (Some(at), Ok(id)) = (path_of(reference.kind), reference.external_id().parse::<u64>()) else {
            return Ok(None);
        };
        let body = self.ask(&format!("/{at}/{id}"), &[]).await?;
        body.map(|b| self.decode(reference, &b)).transpose()
    }

    fn decode(&self, reference: &RecordRef, payload: &str) -> Result<Record, SourceError> {
        Ok(match reference.kind {
            RecordKind::Artist => self.web.parse::<Artist>(payload)?.record(reference.clone()),
            kind => self.web.parse::<Release>(payload)?.record(reference.clone(), kind),
        })
    }

    async fn candidates(&self, query: &Query, limit: usize) -> Result<Vec<Record>, SourceError> {
        let f = &query.facts;
        let mut asked = vec![("per_page", limit.to_string())];
        let (kind, title) = (query.kind, f.title.clone());
        match (kind, &f.barcode, title) {
            (RecordKind::Release, Some(barcode), _) => {
                asked.extend([("type", "release".to_owned()), ("barcode", barcode.clone())]);
            }
            (RecordKind::Release | RecordKind::ReleaseGroup, _, Some(title)) => {
                let of = if kind == RecordKind::Release { "release" } else { "master" };
                asked.extend([("type", of.to_owned()), ("release_title", title)]);
                asked.extend(f.artists.first().map(|a| ("artist", a.clone())));
            }
            (RecordKind::Artist, _, Some(name)) => asked.extend([("type", "artist".to_owned()), ("q", name)]),
            _ => return Ok(Vec::new()),
        }
        let Some(body) = self.ask("/database/search", &asked).await? else { return Ok(Vec::new()) };
        let found: Found = self.web.parse(&body)?;
        Ok(found.results.into_iter().filter_map(|h| h.record(kind)).take(limit).collect())
    }
}

const fn path_of(kind: RecordKind) -> Option<&'static str> {
    match kind {
        RecordKind::Release => Some("releases"),
        RecordKind::ReleaseGroup => Some("masters"),
        RecordKind::Artist => Some("artists"),
        _ => None,
    }
}

#[derive(Debug, Deserialize)]
struct Found {
    #[serde(default)]
    results: Vec<Hit>,
}

/// A search row. Its title holds the artist too.
#[derive(Debug, Deserialize)]
struct Hit {
    id: u64,
    #[serde(default)]
    title: String,
    year: Option<String>,
    country: Option<String>,
    #[serde(default)]
    format: Vec<String>,
    #[serde(default)]
    label: Vec<String>,
    catno: Option<String>,
}

impl Hit {
    fn record(self, kind: RecordKind) -> Option<Record> {
        let reference = RecordRef::new(Source::Discogs, kind, self.id.to_string()).ok()?;
        if kind == RecordKind::Artist {
            let facts = Facts { title: Some(plain(&self.title)), ..Facts::default() };
            return Some(record(reference, facts));
        }
        // The first one: an album's own title may hold " - " too.
        let (artist, title) = match self.title.split_once(" - ") {
            Some((artist, title)) => (Some(plain(artist)), title.trim().to_owned()),
            None => (None, self.title.trim().to_owned()),
        };
        let facts = Facts {
            title: Some(title),
            credit: artist.clone(),
            artists: artist.into_iter().collect(),
            date: self.year.as_deref().and_then(PartialDate::parse),
            ..Facts::default()
        };
        let mut r = record(reference, facts);
        if kind == RecordKind::Release {
            let mut say = |f, v: Option<String>| say(&mut r.stated, FieldId::Release(f), v);
            say(ReleaseField::Country, self.country.as_deref().and_then(country));
            say(ReleaseField::Label, self.label.into_iter().next());
            say(ReleaseField::CatalogueNumber, self.catno);
            // The rest of the list describes the same thing: "Vinyl", "LP", "Reissue".
            say(ReleaseField::MediumFormat, self.format.first().and_then(|f| medium(f)));
        }
        Some(r)
    }
}

/// A release or a master: the fields read are the same, and a master leaves some out.
#[derive(Debug, Deserialize)]
struct Release {
    title: String,
    #[serde(default)]
    artists: Vec<Credited>,
    year: Option<i32>,
    released: Option<String>,
    country: Option<String>,
    #[serde(default)]
    labels: Vec<Label>,
    #[serde(default)]
    formats: Vec<Named>,
    #[serde(default)]
    identifiers: Vec<Identifier>,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    styles: Vec<String>,
    master_id: Option<u64>,
    #[serde(default)]
    tracklist: Vec<Line>,
}

#[derive(Debug, Deserialize)]
struct Credited {
    id: Option<u64>,
    name: String,
    /// The name as printed here, where it differs.
    #[serde(default)]
    anv: String,
    /// What stands between this name and the next.
    #[serde(default)]
    join: String,
}

#[derive(Debug, Deserialize)]
struct Label {
    name: String,
    catno: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Named {
    id: Option<u64>,
    name: String,
}

#[derive(Debug, Deserialize)]
struct Identifier {
    #[serde(rename = "type")]
    kind: String,
    value: String,
}

/// A line of the track list: a song, a heading, or a suite holding its parts.
#[derive(Debug, Deserialize)]
struct Line {
    #[serde(default)]
    position: String,
    #[serde(rename = "type_")]
    kind: Option<String>,
    title: String,
    #[serde(default)]
    duration: String,
    #[serde(default)]
    artists: Vec<Credited>,
    #[serde(default)]
    sub_tracks: Vec<Line>,
}

impl Release {
    fn record(self, reference: RecordRef, kind: RecordKind) -> Record {
        let (printed, artists) = credit(&self.artists);
        let date = self.released.as_deref().and_then(PartialDate::parse);
        let date = date.or_else(|| self.year.and_then(PartialDate::year_only));
        let barcode = self.identifiers.iter().find(|i| i.kind == "Barcode");
        let barcode: Option<String> =
            barcode.map(|b| b.value.chars().filter(char::is_ascii_digit).collect()).filter(|b: &String| !b.is_empty());
        let tracks = tracks(self.tracklist, printed.as_deref(), &artists);
        let facts = Facts {
            title: Some(self.title.clone()),
            credit: printed.clone(),
            artists,
            barcode: barcode.clone(),
            date,
            track_count: u32::try_from(tracks.len()).ok().filter(|n| *n > 0),
            ..Facts::default()
        };
        let mut r = Record { tracks, ..record(reference, facts) };
        let dated = date.map(|d| d.to_string());
        if kind == RecordKind::ReleaseGroup {
            let mut say = |f, v| say(&mut r.stated, FieldId::ReleaseGroup(f), v);
            say(ReleaseGroupField::Title, Some(self.title));
            say(ReleaseGroupField::FirstDate, dated);
            for genre in self.genres.into_iter().chain(self.styles) {
                say(ReleaseGroupField::Genre, Some(genre.to_lowercase()));
            }
        } else {
            let mut say = |f, v| say(&mut r.stated, FieldId::Release(f), v);
            say(ReleaseField::Title, Some(self.title.clone()));
            say(ReleaseField::Credit, printed);
            say(ReleaseField::Date, dated);
            say(ReleaseField::Country, self.country.as_deref().and_then(country));
            say(ReleaseField::Barcode, barcode);
            for l in self.labels {
                say(ReleaseField::Label, Some(plain(&l.name)));
                say(ReleaseField::CatalogueNumber, l.catno.filter(|c| c != "none"));
            }
            for f in &self.formats {
                say(ReleaseField::MediumFormat, medium(&f.name));
            }
            r.related.extend(
                self.master_id
                    .filter(|m| *m > 0)
                    .and_then(|m| related(Related::Group, RecordKind::ReleaseGroup, m, self.title, None)),
            );
        }
        r.related.extend(self.artists.into_iter().filter_map(|a| {
            let printed = Some(a.anv).filter(|v| !v.is_empty());
            related(Related::CreditedArtist, RecordKind::Artist, a.id?, plain(&a.name), printed)
        }));
        r
    }
}

#[derive(Debug, Deserialize)]
struct Artist {
    name: String,
    #[serde(default)]
    namevariations: Vec<String>,
    #[serde(default)]
    members: Vec<Named>,
    #[serde(default)]
    groups: Vec<Named>,
}

impl Artist {
    fn record(self, reference: RecordRef) -> Record {
        let name = plain(&self.name);
        let mut r = record(reference, Facts { title: Some(name.clone()), ..Facts::default() });
        say(&mut r.stated, FieldId::Artist(ArtistField::Name), Some(name));
        for other in self.namevariations {
            say(&mut r.stated, FieldId::Artist(ArtistField::Alias), Some(other));
        }
        let named = |relation, list: Vec<Named>| {
            list.into_iter().filter_map(move |a| related(relation, RecordKind::Artist, a.id?, plain(&a.name), None))
        };
        r.related = named(Related::Member, self.members).chain(named(Related::MemberOf, self.groups)).collect();
        r
    }
}

/// Without a payload, so it isn't kept (module docs).
fn record(reference: RecordRef, facts: Facts) -> Record {
    Record { reference, facts, tracks: Vec::new(), stated: Vec::new(), related: Vec::new(), payload: String::new() }
}

fn say(stated: &mut Vec<Stated>, field: FieldId, value: Option<String>) {
    let Some(value) = value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()) else { return };
    let s = Stated { field, value, share: Share::FULL };
    if !stated.contains(&s) {
        stated.push(s);
    }
}

fn related(
    relation: Related,
    kind: RecordKind,
    id: u64,
    name: String,
    credited_as: Option<String>,
) -> Option<RelatedRecord> {
    let reference = RecordRef::new(Source::Discogs, kind, id.to_string()).ok()?;
    Some(RelatedRecord { relation, reference, name, credited_as, share: Share::FULL })
}

/// A name without Discogs' own marks: "Nirvana (2)" is the second one so called, "Prince*" a spelling of the name.
fn plain(name: &str) -> String {
    let name = name.trim().trim_end_matches('*');
    let numbered = name.strip_suffix(')').and_then(|n| n.rsplit_once(" ("));
    match numbered {
        Some((before, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => before.to_owned(),
        _ => name.to_owned(),
    }
}

/// The credit as printed, and its names.
fn credit(artists: &[Credited]) -> (Option<String>, Vec<String>) {
    let names: Vec<String> = artists.iter().map(|a| plain(if a.anv.is_empty() { &a.name } else { &a.anv })).collect();
    let mut printed = String::new();
    for (i, (name, a)) in names.iter().zip(artists).enumerate() {
        printed.push_str(name);
        if i + 1 < names.len() {
            match a.join.trim() {
                "" | "," => printed.push_str(", "),
                word => {
                    printed.push(' ');
                    printed.push_str(word);
                    printed.push(' ');
                }
            }
        }
    }
    (Some(printed).filter(|p| !p.is_empty()), names)
}

/// The songs of a track list; the parts of a suite, where they are listed, instead of the suite.
fn tracks(list: Vec<Line>, credit_of_all: Option<&str>, artists: &[String]) -> Vec<Facts> {
    let songs = list.into_iter().flat_map(|l| if l.sub_tracks.is_empty() { vec![l] } else { l.sub_tracks });
    let mut on = (1, 0);
    songs
        .filter(|l| l.kind.as_deref().is_none_or(|k| k == "track"))
        .map(|l| {
            let disc = disc_of(&l.position).unwrap_or(1);
            on = if disc == on.0 { (disc, on.1 + 1) } else { (disc, 1) };
            let (own, names) = credit(&l.artists);
            Facts {
                title: Some(l.title),
                artists: if own.is_some() { names } else { artists.to_vec() },
                credit: own.or_else(|| credit_of_all.map(str::to_owned)),
                length: length(&l.duration),
                disc: Some(disc),
                track_position: Some(on.1),
                ..Facts::default()
            }
        })
        .collect()
}

/// "2-7", "CD2-7" and "2.7" are on disc 2; "A1" and "7" don't say.
fn disc_of(position: &str) -> Option<u32> {
    let (disc, song) = position.trim().split_once(['-', '.'])?;
    let digits = disc.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    song.starts_with(|c: char| c.is_ascii_digit()).then_some(())?;
    digits.parse().ok().filter(|d| *d > 0)
}

/// "4:05", "1:02:03".
fn length(s: &str) -> Option<Length> {
    let mut seconds = 0_u64;
    for part in s.trim().split(':') {
        seconds = seconds.checked_mul(60)?.checked_add(part.parse().ok()?)?;
    }
    (seconds > 0).then(|| Length::seconds(seconds))
}

fn medium(name: &str) -> Option<String> {
    // "File" is a download; "All Media" and "Box Set" say how the rest is packed.
    let of = parse_medium_format(name).filter(|_| !matches!(name, "All Media" | "Box Set"))?;
    Some(of.as_str().to_owned())
}

/// Discogs writes countries out; those most records come from, as their two letters.
const COUNTRIES: [(&str, &str); 17] = [
    ("US", "US"),
    ("UK", "GB"),
    ("Europe", "XE"),
    ("Worldwide", "XW"),
    ("Australia", "AU"),
    ("Belgium", "BE"),
    ("Brazil", "BR"),
    ("Canada", "CA"),
    ("France", "FR"),
    ("Germany", "DE"),
    ("Italy", "IT"),
    ("Japan", "JP"),
    ("Mexico", "MX"),
    ("Netherlands", "NL"),
    ("Portugal", "PT"),
    ("Spain", "ES"),
    ("Sweden", "SE"),
];

fn country(name: &str) -> Option<String> {
    COUNTRIES.iter().find(|(n, _)| *n == name).map(|(_, code)| (*code).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_loses_discogs_own_marks_only() {
        assert_eq!(plain("Nirvana (2)"), "Nirvana");
        assert_eq!(plain("Prince*"), "Prince");
        assert_eq!(plain("Sunn O)))"), "Sunn O)))");
        assert_eq!(plain("Kruder (Live)"), "Kruder (Live)");
    }

    #[test]
    fn positions_name_a_disc_only_when_they_do() {
        assert_eq!([disc_of("2-7"), disc_of("CD2-7"), disc_of("3.1")], [Some(2), Some(2), Some(3)]);
        assert_eq!([disc_of("A1"), disc_of("7"), disc_of(""), disc_of("DVD-1")], [None; 4]);
        assert_eq!(length("1:02:03"), Some(Length::seconds(3_723)));
        assert_eq!([length(""), length("0:00"), length("?")], [None; 3]);
    }
}
