//! MusicBrainz as a [`MetadataSource`]: what is asked of the client, and in which words it searches.

use std::collections::BTreeMap;

use chorus_domain::identity::REVIEW_LENGTH_MS;
use chorus_metadata::lookup::{Capabilities, DiscFound, MetadataSource, Query, Record, SourceError};
use chorus_metadata::model::{Facts, RecordKind, RecordRef, Source};
use chorus_metadata::normal::{Title, spellings};
use chorus_metadata::relations::Relations;
use chorus_metadata::rules::album_title::album_title;
use chorus_providers::http::ProviderError;

use super::document::{
    Artist, ArtistPage, DiscPage, DiscRelease, Group, GroupPage, Recording, RecordingPage, Release, ReleasePage,
};
use super::ties::{artist_ties, recording_ties};
use super::{MAX_PAGE, MusicBrainz, any_of, is_whole, phrase};

/// Genres come along (CC BY-NC-SA, used by this server only) so MD4 needn't ask again.
const RELEASE_INC: &str = "recordings+artist-credits+isrcs+labels+release-groups+media+genres";
const RECORDING_INC: &str = "artist-credits+isrcs+releases+release-groups+genres";
const ARTIST_INC: &str = "aliases+artist-rels+url-rels+genres";
const GROUP_INC: &str = "url-rels+series-rels+genres";
/// What a recording is made of and performs, who took part (`artist-rels`) and who wrote its works
/// (`work-level-rels`): one request.
const RECORDING_RELATIONS: &str = "recording-rels+work-rels+artist-rels+work-level-rels";
/// The same of every recording on a release.
const RELEASE_RELATIONS: &str = "recordings+recording-level-rels+recording-rels+work-rels+artist-rels+work-level-rels";
/// Tracks asked about in one search: enough to name an album, short enough for a URL.
const IDS_PER_QUERY: usize = 25;
/// A recording further than this from our song's length is never ours: what the rules allow, and a second for lengths
/// written in whole ones.
const LENGTH_AROUND_MS: u64 = REVIEW_LENGTH_MS + 1_000;
/// Longer than any recording: a search for "from here on".
const LONGEST_MS: u64 = 999_999_999;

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
        if query.kind == RecordKind::Artist {
            return match query.facts.title.as_deref() {
                Some(name) => self.find_artists(name, limit).await,
                None => Ok(Vec::new()),
            };
        }
        if query.kind != RecordKind::Release {
            return Err(unsupported(query.kind));
        }
        if let Some(q) = barcode_query(&query.facts) {
            return self.find_releases(&q, limit).await;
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

    async fn candidates_of_any(&self, queries: &[Query]) -> Result<Option<Vec<Record>>, SourceError> {
        let all = |kind: RecordKind| queries.iter().all(|q| q.kind == kind);
        let words = |of: fn(&Facts) -> Option<String>| {
            let terms: Option<Vec<String>> = queries.iter().map(|q| Some(format!("({})", of(&q.facts)?))).collect();
            any_of(&terms?)
        };
        if all(RecordKind::Release) {
            let Some(query) = words(|f| barcode_query(f).or_else(|| text_query(f))) else { return Ok(None) };
            let page = self.releases_page(&query, MAX_PAGE).await?;
            let whole = is_whole(page.count, page.releases.len());
            return Ok(whole.then(|| page.releases.into_iter().filter_map(Release::record).collect()));
        }
        if all(RecordKind::Recording) {
            let Some(query) = words(recording_query) else { return Ok(None) };
            let page = self.recordings_page(&query, MAX_PAGE).await?;
            let whole = is_whole(page.count, page.recordings.len());
            return Ok(whole.then(|| page.recordings.into_iter().filter_map(Recording::record).collect()));
        }
        Ok(None)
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

    async fn of_disc(&self, disc_id: &str, barcode: Option<&str>) -> Result<Option<DiscFound>, SourceError> {
        // It becomes part of a path: only what a disc id is made of.
        if disc_id.len() != 28 || !disc_id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
            return Ok(None);
        }
        let Some(body) = self.entity("discid", disc_id, "release-groups").await.map_err(failed)? else {
            return Ok(None);
        };
        let page: DiscPage = super::parse(&body).map_err(failed)?;
        let best = page.releases.into_iter().min_by_key(|r| disc_rank(r, barcode));
        Ok(best.and_then(|r| {
            let medium = r.media.iter().find(|m| m.discs.iter().any(|d| d.id == disc_id));
            let disc = medium.and_then(|m| m.position).unwrap_or(1);
            let release = RecordRef::new(Source::MusicBrainz, RecordKind::Release, &r.id).ok()?;
            Some(DiscFound { release, disc })
        }))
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
            RecordKind::Release => ("release", RELEASE_RELATIONS),
            RecordKind::Recording => ("recording", RECORDING_RELATIONS),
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

/// Smallest first: the disc's own barcode, then an official release, one with a cover, the earliest.
fn disc_rank(r: &DiscRelease, barcode: Option<&str>) -> (bool, bool, bool, String) {
    let bare = |s: &str| s.trim_start_matches('0').to_owned();
    let ours = barcode.map(bare).filter(|b| !b.is_empty());
    let same = ours.is_some() && r.barcode.as_deref().map(bare) == ours;
    let official = r.status.as_deref() == Some("Official");
    let date = r.date.clone().filter(|d| !d.is_empty()).unwrap_or_else(|| "9999".into());
    (!same, !official, !r.cover_art_archive.front, date)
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

/// One song: by its ISRC, else by title and artist, and by length where it is known. A famous song is there hundreds of
/// times, and one page holds a hundred. Those of another length are left out, so one whose length nobody wrote there is found.
fn recording_query(f: &Facts) -> Option<String> {
    let isrc = f.isrcs.iter().find(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_alphanumeric()));
    if let Some(isrc) = isrc {
        return Some(format!("isrc:{isrc}"));
    }
    let title = Title::parse(f.title.as_deref()?);
    let length = f.length.map_or_else(String::new, |l| {
        let (least, most) = (l.ms.saturating_sub(LENGTH_AROUND_MS), l.ms.saturating_add(LENGTH_AROUND_MS));
        format!(" AND NOT (dur:[0 TO {}] OR dur:[{} TO {LONGEST_MS}])", least.saturating_sub(1), most.saturating_add(1))
    });
    Some(format!("{} AND ({}){length}", titled("recording", &title), by_any(f)?))
}

/// Any of the first few artists: whom MusicBrainz names first needn't be whom we do. By name and by the ids known,
/// as MusicBrainz may write the name in another script.
fn by_any(f: &Facts) -> Option<String> {
    let names = f.artists.iter().take(3).map(|a| format!("artist:{a} OR artistname:{a}", a = phrase(a)));
    // Unquoted, so only what is an id.
    let ids = f.artist_mbids.iter().filter(|id| chorus_domain::id::Mbid::<()>::parse(id).is_ok());
    let terms = names.chain(ids.take(3).map(|id| format!("arid:{id}")));
    let terms = terms.collect::<Vec<_>>().join(" OR ");
    (!terms.is_empty()).then_some(terms)
}

fn barcode_query(f: &Facts) -> Option<String> {
    let barcode = f.barcode.as_deref().filter(|b| !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit()))?;
    Some(format!("barcode:{barcode}"))
}

/// Title and artists. The title as the judge compares it: "Untrue (Deluxe Edition)" is filed under "Untrue", and a
/// soundtrack holds its film's name, whatever is written behind that.
fn text_query(f: &Facts) -> Option<String> {
    let title = album_title(f.title.as_deref()?);
    let title = titled("release", &title);
    Some(match by_any(f) {
        Some(artists) => format!("{title} AND ({artists})"),
        None => title,
    })
}

/// The title in `field`; either name of one written in two scripts ("雨 - Ame"), as MusicBrainz has only one of them,
/// and "Vol. 2" as "Volume 2" too.
fn titled(field: &str, title: &Title) -> String {
    let names: Vec<String> =
        title.searched().into_iter().flat_map(spellings).map(|name| format!("{field}:{}", phrase(&name))).collect();
    if names.len() > 1 { format!("({})", names.join(" OR ")) } else { names.concat() }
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
        Ok(self.releases_page(query, limit).await?.releases.into_iter().filter_map(Release::record).collect())
    }

    /// The artists called so, by any of their names.
    async fn find_artists(&self, name: &str, limit: usize) -> Result<Vec<Record>, SourceError> {
        let limit = u32::try_from(limit).unwrap_or(MAX_PAGE).clamp(1, MAX_PAGE);
        let query = format!("alias:{n} OR artist:{n}", n = phrase(name));
        let page: ArtistPage =
            super::parse(&self.find("artist", &query, limit).await.map_err(failed)?).map_err(failed)?;
        Ok(page.artists.into_iter().filter_map(Artist::record).collect())
    }

    async fn releases_page(&self, query: &str, limit: u32) -> Result<ReleasePage, SourceError> {
        super::parse(&self.find("release", query, limit).await.map_err(failed)?).map_err(failed)
    }

    async fn recordings_page(&self, query: &str, limit: u32) -> Result<RecordingPage, SourceError> {
        super::parse(&self.find("recording", query, limit).await.map_err(failed)?).map_err(failed)
    }

    async fn find_recordings(&self, query: &str, limit: usize) -> Result<Vec<Record>, SourceError> {
        let limit = u32::try_from(limit).unwrap_or(MAX_PAGE).clamp(1, MAX_PAGE);
        Ok(self.recordings_page(query, limit).await?.recordings.into_iter().filter_map(Recording::record).collect())
    }

    /// The releases holding the most of these tracks, from one recording search.
    async fn releases_by_track_ids(&self, ids: &[String], limit: usize) -> Result<Vec<Record>, SourceError> {
        let page = self.recordings_page(&ids.join(" OR "), MAX_PAGE).await?;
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
