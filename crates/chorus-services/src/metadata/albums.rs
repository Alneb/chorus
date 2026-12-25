//! Whole albums and artists' albums from the metadata sources:
//! the Spotify catalogue file where it is present (local, at once), else MusicBrainz.

use std::collections::BTreeMap;

use chorus_domain::release::{PartialDate, ReleaseStatus};
use chorus_metadata::lookup::{Query, Record, Related};
use chorus_metadata::model::{EntityKind, Facts, FieldId, RecordKind, RecordRef, ReleaseField, Source};
use chorus_metadata::normal::{NameKey, Title, fold};
use chorus_metadata::rules::release::{PROOF_TRACKS, align, is_plain_album, same_title};
use chorus_store::ReleaseFacts;

use super::{Metadata, MetadataError};

/// Albums and editions read of one list.
const MOST_LISTED: usize = 300;
/// Our tracks asked about to find their album in the catalogue, and the albums then compared.
const TRACKS_ASKED: usize = 12;
const ALBUMS_READ: usize = 5;
const MAX_HITS: usize = 200;
/// Editions read of a search by an album's names (one request).
const NAMED_HITS: usize = 50;

/// An album title for comparing: without its edition words, case and accents.
pub(crate) fn album_key(title: &str) -> String {
    fold(Title::parse(title).core_key().as_str())
}

/// The albums that `named` are editions of, but for those `refused`: the plain ones if there are any, and at most
/// [`ALBUMS_READ`]. A band may have more that are called like itself, so one with an edition of our `year` goes first.
fn to_compare(named: &[Record], refused: &[RecordRef], year: Option<i32>) -> Vec<RecordRef> {
    let mut albums: BTreeMap<&str, (bool, bool, &RecordRef)> = BTreeMap::new();
    for hit in named {
        let Some(group) = hit.group().filter(|g| !refused.contains(&g.reference)) else { continue };
        let ours = year.is_some() && hit.facts.date.map(PartialDate::year) == year;
        let album = albums.entry(group.reference.external_id()).or_insert((false, false, &group.reference));
        album.0 |= is_plain_album(hit);
        album.1 |= ours;
    }
    let some_plain = albums.values().any(|(plain, ..)| *plain);
    let mut albums: Vec<_> = albums.into_values().filter(|(plain, ..)| *plain || !some_plain).collect();
    albums.sort_by_key(|(_, ours, _)| !ours);
    albums.into_iter().take(ALBUMS_READ).map(|(.., album)| album.clone()).collect()
}

/// An album found by its names alone.
#[derive(Debug, Clone)]
pub(crate) struct AlbumNamed {
    pub(crate) album: RecordRef,
    pub(crate) title: String,
    pub(crate) artist: String,
    /// Its first artist.
    pub(crate) by: Option<RecordRef>,
    pub(crate) date: Option<String>,
}

impl Metadata {
    /// The whole album `ours` is (or is a part of), with its tracks; `None` when no source says so surely.
    /// `by_name`: an album nobody linked is looked for by its names too ([`Self::album_by_name`]).
    pub(super) async fn whole_album(
        &self,
        ours: &ReleaseFacts,
        by_name: bool,
    ) -> Result<Option<Record>, MetadataError> {
        if let Some(found) = self.catalogue_album(&ours.query).await? {
            return Ok(Some(found));
        }
        if self.source(Source::MusicBrainz).is_err() {
            return Ok(None);
        }
        let mb = |kind, id: &str| RecordRef::new(Source::MusicBrainz, kind, id).ok();
        if let Some(edition) = ours.query.facts.mbid.as_deref().and_then(|id| mb(RecordKind::Release, id))
            && let Some(found) = self.record(&edition).await?
        {
            return Ok(Some(found));
        }
        let links = self.store.source_links(EntityKind::ReleaseGroup, ours.group).await?;
        let linked = links.into_iter().find(|l| !l.blocked && l.link.record.source == Source::MusicBrainz);
        match linked {
            Some(l) => self.album_of_record(&l.link.record).await,
            None if by_name => self.album_by_name(ours).await,
            None => Ok(None),
        }
    }

    /// MusicBrainz's album with our title and artist that has every song of ours (at least half, when
    /// three or more agree). Only one album may answer to that: with two, the one of our year, else
    /// neither. A real album goes before a single, a collection or a concert of the same name.
    async fn album_by_name(&self, ours: &ReleaseFacts) -> Result<Option<Record>, MetadataError> {
        let facts = &ours.query.facts;
        let Some(title) = &facts.title else { return Ok(None) };
        let refused = self.refused(ours, Source::MusicBrainz).await?;
        let year = facts.date.map(PartialDate::year);
        let mut sure: Vec<Record> = Vec::new();
        let named = self.releases_named(title, &facts.artists).await?;
        for album in to_compare(&named, &refused, year) {
            let Some(record) = self.album_of_record(&album).await? else { continue };
            let agreeing = align(&ours.query.tracks, &record.tracks).agreeing();
            let of = ours.query.tracks.len();
            if of > 0 && (agreeing == of || agreeing >= PROOF_TRACKS && agreeing * 2 >= of) {
                sure.push(record);
            }
        }
        if sure.len() > 1
            && let Some(year) = year
        {
            sure.retain(|r| r.facts.date.is_some_and(|d| d.year() == year));
        }
        Ok(if sure.len() == 1 { sure.pop() } else { None })
    }

    /// MusicBrainz's releases of this title that credit the first of these artists.
    pub(super) async fn releases_named(&self, title: &str, artists: &[String]) -> Result<Vec<Record>, MetadataError> {
        let Some(artist) = artists.first() else { return Ok(Vec::new()) };
        let asked = Facts { title: Some(title.to_owned()), artists: artists.to_vec(), ..Facts::default() };
        let asked = Query { kind: RecordKind::Release, facts: asked, tracks: Vec::new(), partial: false };
        let mut hits = self.source(Source::MusicBrainz)?.find(&asked, NAMED_HITS).await?;
        let artist = NameKey::artist(artist);
        hits.retain(|hit| {
            let by_them = hit.facts.artists.iter().any(|a| NameKey::artist(a) == artist)
                || hit.related(Related::CreditedArtist).any(|a| NameKey::artist(&a.name) == artist);
            by_them && same_title(&asked.facts, &hit.facts)
        });
        // "X" and its soundtrack are one title there, where only one of them is an album of theirs.
        let title = album_key(title);
        let exact = |hit: &Record| hit.facts.title.as_deref().is_some_and(|t| album_key(t) == title);
        if hits.iter().any(exact) {
            hits.retain(exact);
        }
        Ok(hits)
    }

    /// The album with this reference and its tracks. A MusicBrainz release group has none of its
    /// own: its first official edition stands for it, the one with the fewest tracks when several
    /// came out together.
    pub async fn album_of_record(&self, album: &RecordRef) -> Result<Option<Record>, MetadataError> {
        if album.kind != RecordKind::ReleaseGroup {
            return self.record(album).await;
        }
        let official = |r: &Record| {
            r.values(FieldId::Release(ReleaseField::Status)).next() == Some(ReleaseStatus::Official.as_str())
        };
        let dated = |r: &Record| r.facts.date.map_or_else(|| "9999".to_owned(), |d| d.to_string());
        let editions = self.listed(album).await?;
        let first = editions.iter().min_by_key(|r| (!official(r), dated(r), r.facts.track_count));
        match first {
            Some(r) => self.record(&r.reference).await,
            None => Ok(None),
        }
    }

    /// The artist's own albums, without their tracks.
    pub async fn albums_of_record(&self, artist: &RecordRef) -> Result<Vec<Record>, MetadataError> {
        self.listed(artist).await
    }

    /// The artist's songs, the most played first; the same song comes again for every album it is on.
    pub async fn songs_of_record(&self, artist: &RecordRef, limit: usize) -> Result<Vec<Record>, MetadataError> {
        Ok(self.source(artist.source)?.best_known(artist, limit).await?)
    }

    async fn listed(&self, of: &RecordRef) -> Result<Vec<Record>, MetadataError> {
        if let Some(known) = self.lists.get(of) {
            return Ok(known);
        }
        let found = self.source(of.source)?.inside(of, MOST_LISTED).await?;
        self.lists.put(of.clone(), found.clone());
        Ok(found)
    }

    /// MusicBrainz's album of this title by the artist, a real album before a single or a collection of the same name.
    /// Several artists together count as named when their credit has the same letters. `None` too without MusicBrainz.
    pub(crate) async fn album_named(&self, artist: &str, title: &str) -> Result<Option<AlbumNamed>, MetadataError> {
        let Ok(source) = self.source(Source::MusicBrainz) else { return Ok(None) };
        let facts = Facts { title: Some(title.to_owned()), artists: vec![artist.to_owned()], ..Facts::default() };
        let asked = Query { kind: RecordKind::Release, facts, tracks: Vec::new(), partial: false };
        let letters = |s: &str| fold(s).chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        let (wanted, by, together) = (album_key(title), NameKey::artist(artist), letters(artist));
        let theirs = |hit: &Record| {
            let named = hit.facts.artists.iter().any(|a| NameKey::artist(a) == by)
                || hit.related(Related::CreditedArtist).any(|a| NameKey::artist(&a.name) == by);
            named || letters(&hit.facts.artists.concat()) == together
        };
        let mut hits = source.find(&asked, NAMED_HITS).await?;
        hits.retain(|h| h.facts.title.as_deref().is_some_and(|t| album_key(t) == wanted) && theirs(h));
        let best = hits.iter().find(|h| is_plain_album(h) && h.group().is_some());
        let Some(hit) = best.or_else(|| hits.iter().find(|h| h.group().is_some())) else { return Ok(None) };
        Ok(hit.group().map(|group| AlbumNamed {
            album: group.reference.clone(),
            title: hit.facts.title.clone().unwrap_or_else(|| title.to_owned()),
            artist: hit.facts.artists.join(", "),
            by: hit.related(Related::CreditedArtist).next().map(|a| a.reference.clone()),
            date: hit.facts.date.map(|d| d.to_string()),
        }))
    }

    /// The catalogue's album with this song of the artist, for its cover: the one named `album` before any other.
    pub(crate) async fn catalogue_album_with(
        &self,
        artist: &str,
        title: &str,
        album: Option<&str>,
    ) -> Result<Option<RecordRef>, MetadataError> {
        let Ok(source) = self.source(Source::Catalogue) else { return Ok(None) };
        let facts = Facts { title: Some(title.to_owned()), artists: vec![artist.to_owned()], ..Facts::default() };
        let asked = Query { kind: RecordKind::Track, facts, tracks: Vec::new(), partial: false };
        let (song, by, wanted) = (album_key(title), NameKey::artist(artist), album.map(album_key));
        let hits = source.find(&asked, NAMED_HITS).await?;
        let theirs = hits.iter().filter(|h| {
            h.facts.title.as_deref().is_some_and(|t| album_key(t) == song)
                && h.facts.artists.iter().any(|a| NameKey::artist(a) == by)
        });
        let albums: Vec<_> = theirs.filter_map(Record::group).collect();
        let named = albums.iter().find(|a| wanted.as_ref().is_some_and(|w| album_key(&a.name) == *w));
        Ok(named.or_else(|| albums.first()).map(|a| a.reference.clone()))
    }

    /// The artist who made this album of ours, as the catalogue knows them: found through the
    /// album's songs, never by the name alone.
    pub async fn catalogue_artist(&self, ours: &Query) -> Result<Option<RecordRef>, MetadataError> {
        let Some(album) = self.catalogue_album(ours).await? else { return Ok(None) };
        let named = |name: &str| ours.facts.artists.iter().any(|a| NameKey::artist(a) == NameKey::artist(name));
        let artist = album.related(Related::CreditedArtist).find(|a| named(&a.name)).map(|a| a.reference.clone());
        Ok(artist)
    }

    /// The catalogue album most of our tracks are on. It must have our title, or so many of our
    /// tracks that the list is its own proof.
    async fn catalogue_album(&self, ours: &Query) -> Result<Option<Record>, MetadataError> {
        let Ok(source) = self.source(Source::Catalogue) else { return Ok(None) };
        let wanted = album_key(ours.facts.title.as_deref().unwrap_or_default());
        let mut votes: BTreeMap<String, (bool, usize)> = BTreeMap::new();
        for track in ours.tracks.iter().take(TRACKS_ASKED) {
            let facts = match track.isrcs.first() {
                Some(isrc) => Facts { isrcs: vec![isrc.clone()], ..Facts::default() },
                None => Facts { title: track.title.clone(), artists: track.artists.clone(), ..Facts::default() },
            };
            let asked = Query { kind: RecordKind::Track, facts, tracks: Vec::new(), partial: false };
            let mut albums: BTreeMap<String, bool> = BTreeMap::new();
            for hit in source.find(&asked, MAX_HITS).await? {
                let fits = align(std::slice::from_ref(track), std::slice::from_ref(&hit.facts)).agreeing() == 1;
                if let Some(album) = hit.group().filter(|_| fits) {
                    albums.insert(album.reference.external_id().to_owned(), album_key(&album.name) == wanted);
                }
            }
            for (album, titled) in albums {
                votes.entry(album).or_insert((titled, 0)).1 += 1;
            }
        }
        let mut likely: Vec<(String, (bool, usize))> = votes.into_iter().collect();
        likely.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut best: Option<(usize, Record)> = None;
        for (id, (titled, _)) in likely.into_iter().take(ALBUMS_READ) {
            let Ok(reference) = RecordRef::new(Source::Catalogue, RecordKind::Album, id) else { continue };
            let Some(album) = self.record(&reference).await? else { continue };
            let agreeing = align(&ours.tracks, &album.tracks).agreeing();
            let sure = agreeing * 2 >= ours.tracks.len() && (titled || agreeing >= PROOF_TRACKS);
            // The most of our tracks, then the fewest others: the album, not its deluxe edition.
            let better = best.as_ref().is_none_or(|(n, b)| {
                (agreeing, std::cmp::Reverse(album.tracks.len())) > (*n, std::cmp::Reverse(b.tracks.len()))
            });
            if sure && better {
                best = Some((agreeing, album));
            }
        }
        Ok(best.map(|b| b.1))
    }
}

#[cfg(test)]
mod tests {
    use chorus_metadata::lookup::RelatedRecord;
    use chorus_metadata::model::Share;

    use super::*;

    fn edition(album: &str, year: i32) -> Record {
        let reference = |kind, id: &str| RecordRef::new(Source::MusicBrainz, kind, id).unwrap();
        Record {
            reference: reference(RecordKind::Release, &format!("{album}-{year}")),
            facts: Facts { date: PartialDate::year_only(year), ..Facts::default() },
            tracks: Vec::new(),
            stated: Vec::new(),
            related: vec![RelatedRecord {
                relation: Related::Group,
                reference: reference(RecordKind::ReleaseGroup, album),
                name: "Larch".to_owned(),
                credited_as: None,
                share: Share::FULL,
            }],
            payload: String::new(),
        }
    }

    #[test]
    fn of_many_albums_of_one_name_that_of_our_year_is_compared_first() {
        let years = [("a", 1994), ("b", 2001), ("c", 2005), ("d", 2008), ("e", 2016), ("f", 2019), ("f", 2021)];
        let named: Vec<Record> = years.iter().map(|(album, year)| edition(album, *year)).collect();
        let ids = |refused: &[RecordRef], year| {
            let albums = to_compare(&named, refused, year);
            albums.iter().map(RecordRef::external_id).collect::<String>()
        };
        assert_eq!(ids(&[], Some(2019)), "fabcd", "each album once");
        assert_eq!(ids(&[], None), "abcde");
        let refused = [RecordRef::new(Source::MusicBrainz, RecordKind::ReleaseGroup, "f").unwrap()];
        assert_eq!(ids(&refused, Some(2019)), "abcde");
    }
}
