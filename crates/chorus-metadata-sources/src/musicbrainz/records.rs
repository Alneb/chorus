//! MusicBrainz documents as [`Record`]s.
//!
//! A release document carries nearly everything a match and its claims need (tracks with their
//! recordings, ISRCs and lengths, labels, barcode, the release group), so one request per release
//! is enough.

use chorus_domain::catalog::ArtistKind;
use chorus_domain::release::{PartialDate, parse_medium_format, parse_release_types};
use chorus_metadata::lookup::{Record, Related, RelatedRecord, Stated};
use chorus_metadata::model::{
    ArtistField, Facts, FieldId, RecordKind, RecordRef, RecordingField, ReleaseField, ReleaseGroupField, Share, Source,
};
use chorus_metadata::normal::Length;
use chorus_metadata::series::SeriesPlace;
use chorus_metadata::weblink::WebLink;

use super::WsIsrc;
use super::document::{Artist, Credit, Group, Recording, Relation, Release, Track, Voted};

fn mb(kind: RecordKind, id: &str) -> Option<RecordRef> {
    RecordRef::new(Source::MusicBrainz, kind, id).ok()
}

fn some(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

/// Collects what a record states, skipping what it leaves empty.
#[derive(Default)]
struct Statements(Vec<Stated>);

impl Statements {
    fn add(&mut self, field: FieldId, value: Option<String>) {
        self.add_share(field, value, Share::FULL);
    }

    fn add_share(&mut self, field: FieldId, value: Option<String>, share: Share) {
        if let Some(value) = some(value) {
            let s = Stated { field, value, share };
            if !self.0.contains(&s) {
                self.0.push(s);
            }
        }
    }

    /// The pages a record links to, except ones that are gone.
    fn links(&mut self, field: FieldId, relations: &[Relation]) {
        for r in relations.iter().filter(|r| !r.ended) {
            let link = r.url.as_ref().and_then(|u| WebLink::new(&r.kind, &u.resource));
            self.add(field, link.map(|l| l.to_string()));
        }
    }

    fn genres(&mut self, field: FieldId, genres: &[Voted]) {
        for (name, share) in shares(genres) {
            self.add_share(field, Some(name), share);
        }
    }
}

/// Each genre with its votes as a share of the most voted one's. A genre voted down (a count of
/// zero or less) is not said.
fn shares(genres: &[Voted]) -> Vec<(String, Share)> {
    let votes = |v: &Voted| u32::try_from(v.count).ok().filter(|n| *n > 0);
    let top = genres.iter().filter_map(votes).max().unwrap_or(1);
    genres.iter().filter_map(|g| Some((g.name.clone(), Share::of(votes(g)?, top)))).collect()
}

/// A credit as printed, its names, and the artists it names.
fn credit(parts: &[Credit]) -> (Option<String>, Vec<String>, Vec<RelatedRecord>) {
    let printed: String = parts.iter().flat_map(|c| [c.name.as_str(), c.joinphrase.as_str()]).collect();
    let related = parts
        .iter()
        .filter_map(|c| {
            let a = c.artist.as_ref()?;
            Some(RelatedRecord {
                relation: Related::CreditedArtist,
                reference: mb(RecordKind::Artist, &a.id)?,
                name: a.name.clone(),
                credited_as: (a.name != c.name).then(|| c.name.clone()),
                share: Share::FULL,
            })
        })
        .collect();
    (some(Some(printed)), parts.iter().map(|c| c.name.clone()).collect(), related)
}

fn isrcs(list: Vec<WsIsrc>) -> Vec<String> {
    list.into_iter()
        .map(|i| match i {
            WsIsrc::Plain(s) | WsIsrc::Object { id: s } => s.to_uppercase(),
        })
        .collect()
}

/// "Pseudo-Release" → `pseudo`; the others by name.
fn status(s: &str) -> Option<String> {
    let s = s.to_lowercase();
    let s = s.strip_suffix("-release").unwrap_or(&s);
    chorus_domain::release::ReleaseStatus::parse(s).map(|s| s.as_str().to_owned())
}

impl Release {
    pub(super) fn track_total(&self) -> u32 {
        self.track_count.unwrap_or_else(|| self.media.iter().filter_map(|m| m.track_count).sum())
    }

    pub(super) fn record(self) -> Option<Record> {
        let reference = mb(RecordKind::Release, &self.id)?;
        let total = self.track_total();
        let (printed, artists, mut related) = credit(&self.artist_credit);
        let date = self.date.as_deref().and_then(PartialDate::parse);
        let mut stated = Statements::default();
        let mut say = |f, v| stated.add(FieldId::Release(f), v);
        say(ReleaseField::Title, Some(self.title.clone()));
        say(ReleaseField::Credit, printed.clone());
        say(ReleaseField::Date, date.map(|d| d.to_string()));
        say(ReleaseField::Country, self.country.filter(|c| c.len() == 2));
        say(ReleaseField::Status, self.status.as_deref().and_then(status));
        say(ReleaseField::Barcode, self.barcode.clone());
        say(ReleaseField::Mbid, Some(self.id));
        for l in self.label_info {
            say(ReleaseField::Label, l.label.map(|l| l.name));
            say(ReleaseField::CatalogueNumber, l.catalog_number);
        }
        for m in &self.media {
            say(
                ReleaseField::MediumFormat,
                m.format.as_deref().and_then(parse_medium_format).map(|f| f.as_str().to_owned()),
            );
        }
        if let Some(g) = self.group {
            g.say(&mut stated);
            related.extend(mb(RecordKind::ReleaseGroup, &g.id).map(|reference| RelatedRecord {
                relation: Related::Group,
                reference,
                name: g.title,
                credited_as: None,
                share: Share::FULL,
            }));
        }
        let tracks: Vec<Facts> = self
            .media
            .into_iter()
            .enumerate()
            .flat_map(|(i, m)| {
                let disc = m.position.or_else(|| u32::try_from(i + 1).ok());
                m.tracks.into_iter().map(move |t| t.facts(disc))
            })
            .collect();
        let facts = Facts {
            title: Some(self.title),
            credit: printed,
            artists,
            barcode: some(self.barcode),
            date,
            track_count: (total > 0).then_some(total),
            release_title: some(self.disambiguation),
            ..Facts::default()
        };
        Some(Record { reference, facts, tracks, stated: stated.0, related, payload: String::new() })
    }
}

impl Group {
    /// What both documents that carry a release group (its own and its releases') say of it.
    fn say(&self, stated: &mut Statements) {
        let mut say = |f, v| stated.add(FieldId::ReleaseGroup(f), v);
        // "Mixtape/Street" is our `mixtape`; its "/" would split the list.
        let words: Vec<&str> = self
            .primary_type
            .iter()
            .chain(&self.secondary_types)
            .map(|t| if t == "Mixtape/Street" { "Mixtape" } else { t.as_str() })
            .collect();
        let (primary, secondary) = parse_release_types(&words);
        say(ReleaseGroupField::Title, Some(self.title.clone()));
        say(ReleaseGroupField::Mbid, Some(self.id.clone()));
        say(ReleaseGroupField::PrimaryType, primary.map(|p| p.as_str().to_owned()));
        let dated = |d: &String| d.len() >= 4 && d.bytes().take(4).all(|b| b.is_ascii_digit());
        say(ReleaseGroupField::FirstDate, self.first_release_date.clone().filter(dated));
        for s in secondary {
            say(ReleaseGroupField::SecondaryType, Some(s.as_str().to_owned()));
        }
        stated.genres(FieldId::ReleaseGroup(ReleaseGroupField::Genre), &self.genres);
        stated.links(FieldId::ReleaseGroup(ReleaseGroupField::Link), &self.relations);
        for r in self.relations.iter().filter(|r| r.kind == "part of") {
            let number = r.values.get("number").map(String::as_str);
            let place = r.series.as_ref().and_then(|s| SeriesPlace::new(&s.id, &s.name, number));
            stated.add(FieldId::ReleaseGroup(ReleaseGroupField::Series), place.map(|p| p.to_string()));
        }
    }

    pub(super) fn record(self) -> Option<Record> {
        let reference = mb(RecordKind::ReleaseGroup, &self.id)?;
        let mut stated = Statements::default();
        self.say(&mut stated);
        let date = self.first_release_date.as_deref().and_then(PartialDate::parse);
        let facts = Facts { title: Some(self.title), date, ..Facts::default() };
        Some(Record {
            reference,
            facts,
            tracks: Vec::new(),
            stated: stated.0,
            related: Vec::new(),
            payload: String::new(),
        })
    }
}

impl Track {
    fn facts(self, disc: Option<u32>) -> Facts {
        let recording = self.recording;
        // A track printed without its own credit has the recording's.
        let (credit_of_recording, length) =
            recording.as_ref().map(|r| (credit(&r.artist_credit), r.length)).unwrap_or_default();
        let own = credit(&self.artist_credit);
        let (printed, artists, _) = if own.0.is_some() { own } else { credit_of_recording };
        let genres = recording.as_ref().map(|r| shares(&r.genres)).unwrap_or_default();
        let (mbid, isrcs) = recording.map(|r| (Some(r.id), isrcs(r.isrcs))).unwrap_or_default();
        Facts {
            title: Some(self.title),
            credit: printed,
            artists,
            mbid,
            isrcs,
            length: self.length.or(length).map(Length::millis),
            disc,
            track_position: self.position,
            genres,
            ..Facts::default()
        }
    }
}

impl Recording {
    pub(super) fn record(self) -> Option<Record> {
        let reference = mb(RecordKind::Recording, &self.id)?;
        let (printed, artists, mut related) = credit(&self.artist_credit);
        let isrcs = isrcs(self.isrcs);
        let mut stated = Statements::default();
        let mut say = |f, v| stated.add(FieldId::Recording(f), v);
        say(RecordingField::Title, Some(self.title.clone()));
        say(RecordingField::Credit, printed.clone());
        say(RecordingField::Length, self.length.map(|l| l.to_string()));
        say(RecordingField::Mbid, Some(self.id.clone()));
        for i in &isrcs {
            say(RecordingField::Isrc, Some(i.clone()));
        }
        stated.genres(FieldId::Recording(RecordingField::Genre), &self.genres);
        related.extend(self.releases.iter().filter_map(|r| r.group.as_ref()).filter_map(|g| {
            let reference = mb(RecordKind::ReleaseGroup, &g.id)?;
            Some(RelatedRecord {
                relation: Related::Group,
                reference,
                name: g.title.clone(),
                credited_as: None,
                share: Share::FULL,
            })
        }));
        let facts = Facts {
            title: Some(self.title),
            credit: printed,
            artists,
            mbid: Some(self.id),
            isrcs,
            length: self.length.map(Length::millis),
            ..Facts::default()
        };
        Some(Record { reference, facts, tracks: Vec::new(), stated: stated.0, related, payload: String::new() })
    }
}

impl Artist {
    pub(super) fn record(self) -> Option<Record> {
        let reference = mb(RecordKind::Artist, &self.id)?;
        let mut stated = Statements::default();
        let mut say = |f, v| stated.add(FieldId::Artist(f), v);
        say(ArtistField::Name, Some(self.name.clone()));
        say(ArtistField::SortName, self.sort_name);
        let kind = self.kind.as_deref().map(str::to_lowercase);
        say(ArtistField::Kind, kind.as_deref().and_then(ArtistKind::parse).map(|k| k.as_str().to_owned()));
        say(ArtistField::Disambiguation, self.disambiguation);
        say(ArtistField::Mbid, Some(self.id));
        for a in self.aliases {
            say(ArtistField::Alias, Some(a.name));
        }
        stated.genres(FieldId::Artist(ArtistField::Genre), &self.genres);
        stated.links(FieldId::Artist(ArtistField::Link), &self.relations);
        let related = self
            .relations
            .into_iter()
            .filter(|r| r.kind == "member of band")
            .filter_map(|r| {
                let a = r.artist?;
                // Read from the band, its members point at it ("backward").
                let relation =
                    if r.direction.as_deref() == Some("backward") { Related::Member } else { Related::MemberOf };
                Some(RelatedRecord {
                    relation,
                    reference: mb(RecordKind::Artist, &a.id)?,
                    name: a.name,
                    credited_as: None,
                    share: Share::FULL,
                })
            })
            .collect();
        let facts = Facts { title: Some(self.name), ..Facts::default() };
        Some(Record { reference, facts, tracks: Vec::new(), stated: stated.0, related, payload: String::new() })
    }
}
