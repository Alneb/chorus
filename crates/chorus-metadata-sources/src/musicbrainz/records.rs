//! MusicBrainz documents as [`Record`]s, and the [`MetadataSource`] over the client.
//!
//! A release document carries nearly everything a match and its claims need (tracks with their
//! recordings, ISRCs and lengths, labels, barcode, the release group), so one request per release
//! is enough. Search hits share its shape with fewer fields.

use chorus_domain::catalog::ArtistKind;
use chorus_domain::release::{PartialDate, parse_medium_format, parse_release_types};
use chorus_metadata::lookup::{
    Capabilities, MetadataSource, Query, Record, Related, RelatedRecord, SourceError, Stated,
};
use chorus_metadata::model::{
    ArtistField, Facts, FieldId, RecordKind, RecordRef, RecordingField, ReleaseField, ReleaseGroupField, Share, Source,
};
use chorus_metadata::normal::{Length, Title};
use chorus_metadata::relations::{ArtistTie, Performance, RecordingTie, Relations};
use chorus_metadata::weblink::WebLink;
use chorus_providers::http::ProviderError;
use serde::Deserialize;
use std::collections::BTreeMap;

use super::{MusicBrainz, WsIsrc, phrase};

/// Genres come along (CC BY-NC-SA, used by this server only) so MD4 needn't ask again.
const RELEASE_INC: &str = "recordings+artist-credits+isrcs+labels+release-groups+media+genres";
const RECORDING_INC: &str = "artist-credits+isrcs+releases+release-groups+genres";
const ARTIST_INC: &str = "aliases+artist-rels+url-rels+genres";
const GROUP_INC: &str = "url-rels+genres";
/// Tracks asked about in one search: enough to name an album, short enough for a URL.
const IDS_PER_QUERY: usize = 25;
/// The search server's page limit.
const MAX_PAGE: u32 = 100;

impl MetadataSource for MusicBrainz {
    fn source(&self) -> Source {
        Source::MusicBrainz
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            kinds: &[RecordKind::Release, RecordKind::ReleaseGroup, RecordKind::Recording, RecordKind::Artist],
            by_isrc: true,
            by_barcode: true,
            text_search: true,
        }
    }

    async fn by_id(&self, reference: &RecordRef) -> Result<Option<Record>, SourceError> {
        let (entity, inc) = match reference.kind {
            RecordKind::Release => ("release", RELEASE_INC),
            RecordKind::Recording => ("recording", RECORDING_INC),
            RecordKind::Artist => ("artist", ARTIST_INC),
            RecordKind::ReleaseGroup => ("release-group", GROUP_INC),
            other => return Err(unsupported(other)),
        };
        let id = reference.external_id();
        // The id becomes part of a path: only a real MBID may.
        if chorus_domain::id::Mbid::<()>::parse(id).is_err() {
            return Ok(None);
        }
        match self.entity(entity, id, inc).await.map_err(failed)? {
            Some(body) => self.decode(reference, &body).map(Some),
            None => Ok(None),
        }
    }

    fn decode(&self, reference: &RecordRef, payload: &str) -> Result<Record, SourceError> {
        let read = |e: serde_json::Error| failed(ProviderError::transient(format!("unreadable answer: {e}")));
        let mut record = match reference.kind {
            RecordKind::Release => serde_json::from_str::<Release>(payload).map_err(read)?.record(),
            RecordKind::Recording => serde_json::from_str::<Recording>(payload).map_err(read)?.record(),
            RecordKind::Artist => serde_json::from_str::<Artist>(payload).map_err(read)?.record(),
            RecordKind::ReleaseGroup => serde_json::from_str::<Group>(payload).map_err(read)?.record(),
            other => return Err(unsupported(other)),
        }
        .ok_or_else(|| failed(ProviderError::permanent("an answer without an id")))?;
        payload.clone_into(&mut record.payload);
        Ok(record)
    }

    async fn candidates(&self, query: &Query, limit: usize) -> Result<Vec<Record>, SourceError> {
        if query.kind == RecordKind::Recording {
            return match recording_query(&query.facts) {
                Some(q) => self.find_recordings(&q, limit).await,
                None => Ok(Vec::new()),
            };
        }
        if query.kind != RecordKind::Release {
            return Err(unsupported(query.kind));
        }
        if let Some(barcode) = query.facts.barcode.as_deref().filter(|b| b.bytes().all(|c| c.is_ascii_digit())) {
            return self.find_releases(&format!("barcode:{barcode}"), limit).await;
        }
        let ids = track_ids(&query.tracks);
        if !ids.is_empty() {
            return self.releases_by_track_ids(&ids, limit).await;
        }
        match text_query(&query.facts) {
            Some(q) => self.find_releases(&q, limit).await,
            None => Ok(Vec::new()),
        }
    }

    /// An artist's albums are its release groups; an album's editions are its releases.
    async fn contents(&self, of: &RecordRef, limit: usize) -> Result<Vec<Record>, SourceError> {
        let id = of.external_id();
        if chorus_domain::id::Mbid::<()>::parse(id).is_err() {
            return Ok(Vec::new());
        }
        match of.kind {
            RecordKind::Artist => self.groups_of(id, limit).await,
            RecordKind::ReleaseGroup => self.find_releases(&format!("rgid:{id}"), limit).await,
            other => Err(unsupported(other)),
        }
    }

    async fn artists_at(&self, pages: &[String]) -> Result<Vec<(String, String)>, SourceError> {
        MusicBrainz::artists_at(self, pages).await.map_err(failed)
    }

    /// An artist's are in the record kept of them; an album's recordings are asked about together.
    async fn relations(&self, of: &RecordRef, kept: Option<&str>) -> Result<Option<Relations>, SourceError> {
        let id = of.external_id();
        if chorus_domain::id::Mbid::<()>::parse(id).is_err() {
            return Ok(None);
        }
        let (entity, inc) = match of.kind {
            RecordKind::Artist => ("artist", ARTIST_INC),
            RecordKind::Release => ("release", "recordings+recording-level-rels+recording-rels+work-rels"),
            RecordKind::Recording => ("recording", "recording-rels+work-rels"),
            other => return Err(unsupported(other)),
        };
        let asked;
        let body = if let Some(kept) = kept {
            kept
        } else {
            asked = self.entity(entity, id, inc).await.map_err(failed)?;
            let Some(body) = asked.as_deref() else { return Ok(None) };
            body
        };
        let mut out = Relations::default();
        match of.kind {
            RecordKind::Artist => {
                let artist: Artist = super::parse(body).map_err(failed)?;
                out.artists = artist_ties(artist.relations);
            }
            RecordKind::Release => {
                let release: Release = super::parse(body).map_err(failed)?;
                let tracks = release.media.into_iter().flat_map(|m| m.tracks);
                tracks.filter_map(|t| t.recording).for_each(|r| recording_ties(r, &mut out));
            }
            _ => recording_ties(super::parse(body).map_err(failed)?, &mut out),
        }
        Ok(Some(out))
    }
}

/// The kinds of an artist's relations we keep: MusicBrainz's word, ours, and whether ours reads the same way (theirs
/// goes from the person to the stage name, and from the member to the collaboration; ours the other way).
const ARTIST_TIES: [(&str, &str, bool); 8] = [
    ("member of band", "member_of", true),
    ("subgroup", "subgroup_of", true),
    ("artist rename", "renamed_to", true),
    ("founder", "founder_of", true),
    ("supporting musician", "supporting_musician_of", true),
    ("tribute", "tribute_to", true),
    ("collaboration", "collaboration", false),
    ("is person", "is_person", false),
];
/// The same of a recording's: MusicBrainz says an original "has a karaoke version".
const RECORDING_TIES: [(&str, &str, bool); 8] = [
    ("edit", "edit_of", true),
    ("remix", "remix_of", true),
    ("samples material", "samples", true),
    ("DJ-mix", "dj_mix_of", true),
    ("mashes up", "mashup_of", true),
    ("instrumental", "instrumental_of", false),
    ("a cappella", "a_cappella_of", false),
    ("karaoke", "karaoke_of", false),
];
/// The work types the store has a name for, beside the ones it files as "other".
const WORK_KINDS: [&str; 24] = [
    "song",
    "aria",
    "ballet",
    "cantata",
    "concerto",
    "etude",
    "incidental_music",
    "madrigal",
    "mass",
    "motet",
    "musical",
    "opera",
    "operetta",
    "oratorio",
    "overture",
    "partita",
    "quartet",
    "sonata",
    "song_cycle",
    "soundtrack",
    "suite",
    "symphonic_poem",
    "symphony",
    "zarzuela",
];

/// Our kind of this relation, and whether it reads from the record to the other.
fn tie(kinds: &[(&'static str, &'static str, bool)], r: &Relation) -> Option<(&'static str, bool)> {
    let (_, ours, same_way) = kinds.iter().find(|(theirs, ..)| *theirs == r.kind)?;
    Some((*ours, (r.direction.as_deref() != Some("backward")) == *same_way))
}

/// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`; a date with gaps says too little.
fn partial_date(s: Option<String>) -> Option<String> {
    s.filter(|d| {
        matches!(d.len(), 4 | 7 | 10)
            && d.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })
    })
}

fn work_kind(theirs: &str) -> String {
    let ours = theirs.to_lowercase().replace([' ', '-'], "_").replace('é', "e");
    if WORK_KINDS.contains(&ours.as_str()) { ours } else { "other".to_owned() }
}

fn artist_ties(relations: Vec<Relation>) -> Vec<ArtistTie> {
    let one = |r: Relation| {
        let (kind, outgoing) = tie(&ARTIST_TIES, &r)?;
        let (begin, end) = (partial_date(r.begin), partial_date(r.end));
        Some(ArtistTie { other: r.artist?.id, kind, outgoing, begin, end, attributes: r.attributes })
    };
    relations.into_iter().filter_map(one).collect()
}

/// What a recording's relations say, into `out`.
fn recording_ties(recording: Recording, out: &mut Relations) {
    let id = recording.id;
    for r in recording.relations {
        if let Some(other) = &r.recording
            && let Some((kind, outgoing)) = tie(&RECORDING_TIES, &r)
        {
            let (from, to) = if outgoing { (id.clone(), other.id.clone()) } else { (other.id.clone(), id.clone()) };
            out.ties.push(RecordingTie { from, to, kind });
        } else if r.kind == "performance"
            && let Some(work) = r.work
        {
            let marked = |mark: &str| r.attributes.iter().any(|a| a == mark);
            let kind = if marked("medley") {
                "medley"
            } else if marked("partial") {
                "partial"
            } else {
                "performance"
            };
            out.performances.push(Performance {
                recording: id.clone(),
                work: work.id,
                title: work.title,
                work_kind: work.kind.as_deref().map(work_kind),
                kind,
                live: marked("live"),
                cover: marked("cover"),
                instrumental: marked("instrumental"),
            });
        }
    }
    out.recordings.push(id);
}

fn failed(e: ProviderError) -> SourceError {
    SourceError { origin: Source::MusicBrainz, class: e.class, message: e.message }
}

fn unsupported(kind: RecordKind) -> SourceError {
    failed(ProviderError::permanent(format!("{kind} records aren't looked up here")))
}

/// One search term per track we know an id of: the recording's MBID, else its first ISRC. Only plain
/// ids: they go into a query unquoted.
fn track_ids(tracks: &[Facts]) -> Vec<String> {
    let plain = |s: &&String| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    tracks
        .iter()
        .filter_map(|t| {
            let mbid = t.mbid.as_ref().filter(plain).map(|m| format!("rid:{m}"));
            mbid.or_else(|| t.isrcs.iter().find(plain).map(|i| format!("isrc:{i}")))
        })
        .take(IDS_PER_QUERY)
        .collect()
}

/// One song: by its ISRC, else by title and artist.
fn recording_query(f: &Facts) -> Option<String> {
    let isrc = f.isrcs.iter().find(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_alphanumeric()));
    if let Some(isrc) = isrc {
        return Some(format!("isrc:{isrc}"));
    }
    let title = Title::parse(f.title.as_deref()?);
    Some(format!("recording:{} AND ({})", phrase(title.core()), by_any(&f.artists)?))
}

/// Any of the first few artists: whom MusicBrainz names first needn't be whom we do.
fn by_any(artists: &[String]) -> Option<String> {
    let terms = artists.iter().take(3).map(|a| format!("artist:{a} OR artistname:{a}", a = phrase(a)));
    let terms = terms.collect::<Vec<_>>().join(" OR ");
    (!terms.is_empty()).then_some(terms)
}

/// Title and artists. The title without its decorations: "Untrue (Deluxe Edition)" is filed
/// under "Untrue", and the judge compares the rest.
fn text_query(f: &Facts) -> Option<String> {
    let title = Title::parse(f.title.as_deref()?);
    let title = phrase(title.core());
    Some(match by_any(&f.artists) {
        Some(artists) => format!("release:{title} AND ({artists})"),
        None => format!("release:{title}"),
    })
}

impl MusicBrainz {
    async fn groups_of(&self, artist: &str, limit: usize) -> Result<Vec<Record>, SourceError> {
        let mut found: Vec<Group> = Vec::new();
        while found.len() < limit {
            let of = ("artist", artist);
            let body = self.browse("release-group", of, MAX_PAGE, found.len()).await.map_err(failed)?;
            let page: GroupPage = super::parse(&body).map_err(failed)?;
            let empty = page.groups.is_empty();
            found.extend(page.groups);
            if empty || found.len() >= page.total {
                break;
            }
        }
        Ok(found.into_iter().take(limit).filter_map(Group::record).collect())
    }

    async fn find_releases(&self, query: &str, limit: usize) -> Result<Vec<Record>, SourceError> {
        let limit = u32::try_from(limit).unwrap_or(MAX_PAGE).clamp(1, MAX_PAGE);
        let body = self.find("release", query, limit).await.map_err(failed)?;
        let page: ReleasePage = super::parse(&body).map_err(failed)?;
        Ok(page.releases.into_iter().filter_map(Release::record).collect())
    }

    async fn find_recordings(&self, query: &str, limit: usize) -> Result<Vec<Record>, SourceError> {
        let limit = u32::try_from(limit).unwrap_or(MAX_PAGE).clamp(1, MAX_PAGE);
        let body = self.find("recording", query, limit).await.map_err(failed)?;
        let page: RecordingPage = super::parse(&body).map_err(failed)?;
        Ok(page.recordings.into_iter().filter_map(Recording::record).collect())
    }

    /// The releases holding the most of these tracks, from one recording search.
    async fn releases_by_track_ids(&self, ids: &[String], limit: usize) -> Result<Vec<Record>, SourceError> {
        let body = self.find("recording", &ids.join(" OR "), MAX_PAGE).await.map_err(failed)?;
        let page: RecordingPage = super::parse(&body).map_err(failed)?;
        // By id, so equal counts keep one order.
        let mut found: BTreeMap<String, (usize, Release)> = BTreeMap::new();
        for r in page.recordings.into_iter().flat_map(|r| r.releases) {
            found.entry(r.id.clone()).or_insert((0, r)).0 += 1;
        }
        let mut found: Vec<(usize, Release)> = found.into_values().collect();
        // Most tracks first; then the release with the fewest other tracks (the album, not a box).
        found.sort_by_key(|(n, r)| (std::cmp::Reverse(*n), r.track_total()));
        Ok(found.into_iter().take(limit).filter_map(|(_, r)| r.record()).collect())
    }
}

// ───────────────────────────── the web service's JSON ─────────────────────────────

#[derive(Debug, Deserialize)]
struct ReleasePage {
    #[serde(default)]
    releases: Vec<Release>,
}

#[derive(Debug, Deserialize)]
struct GroupPage {
    #[serde(rename = "release-group-count", default)]
    total: usize,
    #[serde(rename = "release-groups", default)]
    groups: Vec<Group>,
}

#[derive(Debug, Deserialize)]
struct RecordingPage {
    #[serde(default)]
    recordings: Vec<Recording>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Release {
    id: String,
    #[serde(default)]
    title: String,
    status: Option<String>,
    date: Option<String>,
    country: Option<String>,
    barcode: Option<String>,
    disambiguation: Option<String>,
    track_count: Option<u32>,
    #[serde(default)]
    artist_credit: Vec<Credit>,
    #[serde(rename = "release-group")]
    group: Option<Group>,
    #[serde(default)]
    label_info: Vec<LabelInfo>,
    #[serde(default)]
    media: Vec<Medium>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Group {
    id: String,
    #[serde(default)]
    title: String,
    primary_type: Option<String>,
    #[serde(default)]
    secondary_types: Vec<String>,
    first_release_date: Option<String>,
    #[serde(default)]
    genres: Vec<Voted>,
    /// Only in a release group's own document.
    #[serde(default)]
    relations: Vec<Relation>,
}

/// A genre of MusicBrainz's curated list, with how many editors chose it.
#[derive(Debug, Deserialize)]
struct Voted {
    name: String,
    #[serde(default)]
    count: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct LabelInfo {
    catalog_number: Option<String>,
    label: Option<Named>,
}

#[derive(Debug, Deserialize)]
struct Named {
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Medium {
    position: Option<u32>,
    format: Option<String>,
    track_count: Option<u32>,
    #[serde(default)]
    tracks: Vec<Track>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Track {
    position: Option<u32>,
    #[serde(default)]
    title: String,
    length: Option<u64>,
    #[serde(default)]
    artist_credit: Vec<Credit>,
    recording: Option<Recording>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Recording {
    id: String,
    #[serde(default)]
    title: String,
    length: Option<u64>,
    #[serde(default)]
    artist_credit: Vec<Credit>,
    #[serde(default)]
    isrcs: Vec<WsIsrc>,
    #[serde(default)]
    releases: Vec<Release>,
    #[serde(default)]
    genres: Vec<Voted>,
    /// Only when they were asked for.
    #[serde(default)]
    relations: Vec<Relation>,
}

/// A recording another one names.
#[derive(Debug, Deserialize)]
struct RecordingStub {
    id: String,
}

#[derive(Debug, Deserialize)]
struct WorkStub {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Credit {
    name: String,
    #[serde(default)]
    joinphrase: String,
    artist: Option<ArtistStub>,
}

#[derive(Debug, Deserialize)]
struct ArtistStub {
    id: String,
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Artist {
    id: String,
    name: String,
    sort_name: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    disambiguation: Option<String>,
    #[serde(default)]
    aliases: Vec<Named>,
    #[serde(default)]
    relations: Vec<Relation>,
    #[serde(default)]
    genres: Vec<Voted>,
}

#[derive(Debug, Deserialize)]
struct Relation {
    #[serde(rename = "type")]
    kind: String,
    direction: Option<String>,
    artist: Option<ArtistStub>,
    url: Option<Page>,
    recording: Option<RecordingStub>,
    work: Option<WorkStub>,
    begin: Option<String>,
    end: Option<String>,
    #[serde(default)]
    attributes: Vec<String>,
    /// The page is gone or the membership over.
    #[serde(default)]
    ended: bool,
}

#[derive(Debug, Deserialize)]
struct Page {
    resource: String,
}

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
    fn track_total(&self) -> u32 {
        self.track_count.unwrap_or_else(|| self.media.iter().filter_map(|m| m.track_count).sum())
    }

    fn record(self) -> Option<Record> {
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
    }

    fn record(self) -> Option<Record> {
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
    fn record(self) -> Option<Record> {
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
    fn record(self) -> Option<Record> {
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
