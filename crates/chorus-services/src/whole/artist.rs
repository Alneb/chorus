//! An artist's page: every album, ours with theirs (a source's discography, else a provider's).

use chorus_domain::entity::{Artist, Release};
use chorus_domain::id::{ArtistUid, Id};
use chorus_domain::release::PartialDate;
use chorus_domain::stream::{ProviderId, RemoteRef};
use chorus_metadata::lookup::Record;
use chorus_metadata::model::{FieldId, RecordKind, RecordRef, ReleaseGroupField, Source};
use chorus_metadata::normal::NameKey;
use chorus_providers::stream::{Kinds, RemoteArtist, RemoteHit};
use chorus_store::{AlbumRow, Editions, Store};

use super::pictures::record_picture;
use super::{
    ALBUMS_READ, AlbumAt, AlbumCard, ArtistAt, FullArtist, ListFrom, NAMED_ROWS, NAMESAKES, SEARCH_WAIT, Whole,
    in_time, quietly, unanswered, unknown,
};
use crate::discover::cover::Picture;
use crate::error::{Result, ServiceError};
use crate::metadata::albums::album_key;
use crate::metadata::{Metadata, MetadataError};

impl Whole<'_> {
    /// An artist with every album.
    pub async fn artist(&self, at: &ArtistAt) -> Result<FullArtist> {
        self.artist_with(at, Patience::Page).await
    }

    /// [`Whole::artist`] for background work: waits for the metadata sources however long they
    /// take, and never searches the streaming providers for an artist of ours (the day's albums
    /// to try read 40 artists; with a loaded MusicBrainz each fell back to provider searches, a
    /// burst that stalled the shared extractor on the live server, 2026-12-14).
    pub async fn artist_patiently(&self, at: &ArtistAt) -> Result<FullArtist> {
        self.artist_with(at, Patience::Background).await
    }

    async fn artist_with(&self, at: &ArtistAt, patience: Patience) -> Result<FullArtist> {
        match at {
            ArtistAt::Ours(uid) => self.artist_of_ours(*uid, patience).await,
            ArtistAt::Provider(p) => {
                let a = self.discover.artist(p).await.map_err(unanswered)?;
                let (name, from) = (a.name.clone(), ListFrom::Provider(p.provider()));
                // A provider's page shows its first albums, not all of them.
                self.shelf(at.clone(), name, remote_cards(a), from, None, false).await
            }
            ArtistAt::Record(r) => {
                let Some(m) = self.metadata else { return Err(ServiceError::NotFound("artist")) };
                let albums = m.albums_of_record(r).await.map_err(unknown)?;
                let name = albums.iter().find_map(|a| a.facts.artists.first().cloned());
                let name = match name {
                    Some(n) => Some(n),
                    // The catalogue knows an artist by their albums only.
                    None if r.source == Source::Catalogue => None,
                    None => m.record(r).await.map_err(unknown)?.and_then(|a| a.facts.title),
                };
                let name = name.ok_or(ServiceError::NotFound("artist"))?;
                let cards = albums.into_iter().filter_map(record_card).collect();
                self.shelf(at.clone(), name, cards, ListFrom::Source(r.source), None, true).await
            }
        }
    }

    /// The one page of the artist of this name, whoever named them: ours when the library knows the
    /// name, else everything the providers have to it, each album once (owner, 2026-12-14: an
    /// artist's page is chorus's, never a provider's).
    pub async fn artist_named(&self, name: &str) -> Result<FullArtist> {
        let key = NameKey::artist(name);
        if let Some(uid) = self.store.artist_of_name(&key).await? {
            return self.artist_of_ours(uid, Patience::Page).await;
        }
        let kinds = Kinds { tracks: false, albums: true, artists: true };
        let answer = self.discover.search(name, kinds, NAMED_ROWS, SEARCH_WAIT).await?;
        let mut at = None;
        let mut cards: Vec<AlbumCard> = Vec::new();
        for hit in answer.hits {
            match &hit.target {
                RemoteRef::Artist(page) if NameKey::artist(&hit.title) == key => {
                    at = at.or_else(|| Some(page.clone()));
                    // Bandcamp and SoundCloud have no artist pages to read: their albums come as rows.
                    if let Ok(page) = self.discover.artist(page).await {
                        cards.extend(remote_cards(page));
                    }
                }
                RemoteRef::Album(_) if hit.artists.iter().any(|a| NameKey::artist(a) == key) => {
                    cards.extend(album_card(hit, "album"));
                }
                _ => {}
            }
        }
        let at = at.ok_or(ServiceError::NotFound("artist"))?;
        let mut seen = std::collections::HashSet::new();
        cards.retain(|c| seen.insert(album_key(&c.title)));
        let from = ListFrom::Provider(at.provider());
        self.shelf(ArtistAt::Provider(at), name.to_owned(), cards, from, None, false).await
    }

    async fn artist_of_ours(&self, uid: ArtistUid, patience: Patience) -> Result<FullArtist> {
        let id = self.store.resolve_uid(uid).await?.id().ok_or(ServiceError::NotFound("artist"))?;
        let row = self.store.artist(id).await?.ok_or(ServiceError::NotFound("artist"))?;
        let ours = self.store.albums_by_artist(id, Editions::Front).await?;
        let mut list = (Vec::new(), ListFrom::Ours);
        if let Some(m) = self.metadata {
            let (store, m) = (self.store.clone(), m.clone());
            let albums: Vec<Id<Release>> = ours.iter().take(ALBUMS_READ).map(|a| a.id).collect();
            let asked = async move {
                let Some(record) = record_of_artist(&store, &m, id, &albums).await? else { return Ok(None) };
                Ok::<_, MetadataError>(Some((m.albums_of_record(&record).await?, record.source)))
            };
            let answer = match patience {
                Patience::Page => in_time(asked).await?.flatten(),
                Patience::Background => quietly(asked.await)?.flatten(),
            };
            if let Some((albums, source)) = answer {
                list = (albums.into_iter().filter_map(record_card).collect(), ListFrom::Source(source));
            }
        }
        let complete = list.1 != ListFrom::Ours;
        // Nobody who lists everything knows them (yet): a provider's page has at least the main albums.
        let searches = patience == Patience::Page;
        if !complete
            && searches
            && let Some((from, cards)) = self.provider_artist(&row.name, &ours).await
        {
            list = (cards, ListFrom::Provider(from));
        }
        self.shelf(ArtistAt::Ours(uid), row.name, list.0, list.1, Some(ours), complete).await
    }

    /// The albums on a provider's page of the artist of this name. Names are shared, so the page must
    /// have an album of ours too.
    async fn provider_artist(&self, name: &str, ours: &[AlbumRow]) -> Option<(ProviderId, Vec<AlbumCard>)> {
        let kinds = Kinds { tracks: false, albums: false, artists: true };
        let answer = self.discover.search(name, kinds, 5, SEARCH_WAIT).await.ok()?;
        let titles: Vec<_> = ours.iter().map(|a| album_key(&a.name)).collect();
        for hit in answer.hits.iter().filter(|h| NameKey::artist(&h.title) == NameKey::artist(name)).take(NAMESAKES) {
            let RemoteRef::Artist(at) = &hit.target else { continue };
            let Ok(page) = self.discover.artist(at).await else { continue };
            let cards = remote_cards(page);
            if cards.iter().any(|c| titles.contains(&album_key(&c.title))) {
                return Some((at.provider(), cards));
            }
        }
        None
    }

    /// The listed albums with ours in place: the same title, and no years that disagree. Albums of ours
    /// the list lacks are added.
    async fn shelf(
        &self,
        at: ArtistAt,
        name: String,
        mut albums: Vec<AlbumCard>,
        list: ListFrom,
        ours: Option<Vec<AlbumRow>>,
        complete: bool,
    ) -> Result<FullArtist> {
        let ours = ours.unwrap_or_default();
        let files = self.store.files_held(&ours.iter().map(|r| r.id).collect::<Vec<_>>()).await?;
        for row in ours {
            let held = files.get(&row.id).copied().unwrap_or(0);
            let year = |c: &AlbumCard| c.date.map(PartialDate::year);
            let near = |c: &AlbumCard| year(c).zip(row.year).is_none_or(|(a, b)| (a - b).abs() <= 1);
            let same = |c: &&mut AlbumCard| c.ours.is_none() && album_key(&c.title) == album_key(&row.name) && near(c);
            if let Some(card) = albums.iter_mut().find(same) {
                (card.ours, card.held) = (Some(row.uid), held);
                continue;
            }
            albums.push(AlbumCard {
                at: AlbumAt::Ours(row.uid),
                title: row.name,
                date: row.year.and_then(PartialDate::year_only),
                kind: None,
                tracks: Some(row.song_count),
                ours: Some(row.uid),
                held,
                thumbnail: None,
            });
        }
        albums.sort_by(|a, b| {
            let dated = |c: &AlbumCard| c.date.map(|d| d.to_string());
            dated(b).cmp(&dated(a)).then_with(|| a.title.cmp(&b.title))
        });
        Ok(FullArtist { at, name, albums, list, complete })
    }
}

/// The artist in the catalogue, known by their albums here; else in MusicBrainz, by id.
async fn record_of_artist(
    store: &Store,
    m: &Metadata,
    artist: Id<Artist>,
    albums: &[Id<Release>],
) -> Result<Option<RecordRef>, MetadataError> {
    for album in albums {
        let Some(facts) = store.release_facts(album.raw()).await? else { continue };
        if let Some(found) = m.catalogue_artist(&facts.query).await? {
            return Ok(Some(found));
        }
    }
    let mbid = store.artist_mbid(artist).await?;
    Ok(mbid.and_then(|id| RecordRef::new(Source::MusicBrainz, RecordKind::Artist, id.to_string()).ok()))
}

fn record_card(r: Record) -> Option<AlbumCard> {
    // A release can't be opened by its own page: only an album can.
    let opens = [RecordKind::Album, RecordKind::ReleaseGroup].contains(&r.reference.kind);
    let kind = r.values(FieldId::ReleaseGroup(ReleaseGroupField::PrimaryType)).next().map(str::to_owned);
    opens.then(|| AlbumCard {
        kind,
        title: r.facts.title.unwrap_or_default(),
        date: r.facts.date,
        tracks: r.facts.track_count,
        thumbnail: record_picture(&r.reference),
        at: AlbumAt::Record(r.reference),
        ours: None,
        held: 0,
    })
}

fn remote_cards(a: RemoteArtist) -> Vec<AlbumCard> {
    let albums = a.albums.into_iter().filter_map(|h| album_card(h, "album"));
    albums.chain(a.singles.into_iter().filter_map(|h| album_card(h, "single"))).collect()
}

fn album_card(h: RemoteHit, kind: &str) -> Option<AlbumCard> {
    let RemoteRef::Album(at) = h.target else { return None };
    let from = at.provider();
    Some(AlbumCard {
        at: AlbumAt::Provider(at),
        title: h.title,
        date: h.year.and_then(PartialDate::year_only),
        kind: Some(h.album_type.map_or_else(|| kind.to_owned(), |t| t.to_lowercase())),
        tracks: None,
        ours: None,
        held: 0,
        thumbnail: h.thumbnail.map(|address| Picture::provider(from, address)),
    })
}

/// Who waits for an artist's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Patience {
    /// A person: the sources get [`SOURCE_WAIT`], then the providers are asked.
    Page,
    /// A background job: the sources get all the time they need; no provider is asked.
    Background,
}
