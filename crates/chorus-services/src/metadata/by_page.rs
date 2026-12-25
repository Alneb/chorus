//! Who an artist is, told by their page on Spotify [G-235]: the catalogue's record of a song linked here names its
//! artists with their pages, and MusicBrainz says whose a page is, many in one request. So it costs a fraction of a
//! search by name, and a name in another script or shared by several is no obstacle.
//!
//! The name on the page must be one of ours for the artist. Pages that lead to two artists say nothing.

use std::collections::{BTreeSet, HashMap};

use chorus_domain::identity::Evidence;
use chorus_metadata::lookup::Related;
use chorus_metadata::model::{EntityKind, LinkMethod, RecordKind, RecordRef, Source};
use chorus_metadata::normal::NameKey;
use chorus_metadata::weblink::WebLink;
use chorus_store::{Actor, ArtistOfSongs, Decision, LookupAnswer, SourceLink};
use tracing::info;

use super::by_map::NOBODY;
use super::{AnySource, Metadata, MetadataError};

const SURE: f64 = 0.9;

/// What a pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PagesReport {
    pub asked: u32,
    pub linked: u32,
    /// MusicBrainz is down or asked us to wait; the next pass continues.
    pub stopped: Option<String>,
}

impl PagesReport {
    /// More may be waiting.
    pub const fn is_full(&self, limit: u32) -> bool {
        self.stopped.is_none() && self.asked == limit
    }
}

impl Metadata {
    /// Link up to `limit` artists without a MusicBrainz id by their pages. Needs the catalogue and MusicBrainz.
    pub async fn artists_by_page(&self, limit: u32) -> Result<PagesReport, MetadataError> {
        let mut report = PagesReport::default();
        let (Ok(catalogue), Ok(musicbrainz)) = (self.source(Source::Catalogue), self.source(Source::MusicBrainz))
        else {
            return Ok(report);
        };
        let mut asked = Vec::new();
        for ours in self.store.artists_with_songs_at(Source::Catalogue, limit).await? {
            let pages = pages_of(catalogue, &ours).await?;
            asked.push((ours, pages));
        }
        let pages: BTreeSet<String> = asked.iter().flat_map(|(_, pages)| pages.iter().cloned()).collect();
        let whose: HashMap<String, String> = if pages.is_empty() {
            HashMap::new()
        } else {
            match musicbrainz.artists_at(&pages.into_iter().collect::<Vec<_>>()).await {
                Ok(found) => found.into_iter().collect(),
                Err(e) => {
                    let e = MetadataError::from(e);
                    if e.is_passing() {
                        report.stopped = Some(e.to_string());
                        return Ok(report);
                    }
                    return Err(e);
                }
            }
        };
        let mut tx = self.store.write().await?;
        for (ours, pages) in &asked {
            report.asked += 1;
            let theirs: BTreeSet<&String> = pages.iter().filter_map(|p| whose.get(p)).collect();
            let link = theirs.first().filter(|_| theirs.len() == 1).and_then(|mbid| link(ours, pages, mbid));
            let added = match link {
                Some((link, why)) => tx.link_source((link.entity, link.id), &[link], &why).await?.added > 0,
                None => false,
            };
            report.linked += u32::from(added);
            let answer = if added { LookupAnswer::Linked } else { LookupAnswer::NotFound };
            tx.put_lookup(Source::MusicBrainz, &ours.question, answer).await?;
        }
        tx.commit().await?;
        if report.asked > 0 {
            info!(asked = report.asked, linked = report.linked, "artists by their pages");
        }
        Ok(report)
    }
}

/// The pages of `ours`, by the catalogue's records of their songs.
async fn pages_of(catalogue: &dyn AnySource, ours: &ArtistOfSongs) -> Result<BTreeSet<String>, MetadataError> {
    let names: BTreeSet<String> = ours.names.iter().map(|n| NameKey::artist(n).into_string()).collect();
    let mut pages = BTreeSet::new();
    if names.iter().any(|n| NOBODY.contains(&n.as_str())) {
        return Ok(pages);
    }
    for song in &ours.songs {
        let Ok(song) = RecordRef::new(Source::Catalogue, RecordKind::Track, song.clone()) else { continue };
        let Some(record) = catalogue.fetch(&song).await? else { continue };
        for artist in record.related(Related::CreditedArtist) {
            let name = NameKey::artist(&artist.name).into_string();
            if !name.is_empty() && names.contains(&name) {
                pages.insert(WebLink::spotify_artist_page(artist.reference.external_id()));
            }
        }
    }
    Ok(pages)
}

fn link(ours: &ArtistOfSongs, pages: &BTreeSet<String>, mbid: &str) -> Option<(SourceLink, Decision)> {
    let record = RecordRef::new(Source::MusicBrainz, RecordKind::Artist, mbid).ok()?;
    let page = |value: &String| Evidence::Claim { source: Source::Catalogue, value: value.clone() };
    let why = Decision {
        actor: Actor::Auto,
        evidence: pages.iter().map(page).collect(),
        confidence: Some(SURE),
        scorer: Some("artist-page-1"),
        features: None,
    };
    let (entity, id) = (EntityKind::Artist, ours.artist.raw());
    Some((SourceLink { entity, id, record, method: LinkMethod::Alignment, confidence: SURE }, why))
}
