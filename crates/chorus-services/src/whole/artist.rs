//! An artist's page: every album, ours with theirs (a source's discography, else a provider's).

use std::collections::HashSet;

use chorus_domain::entity::{Artist, Release};
use chorus_domain::id::{ArtistUid, Id, Mbid};
use chorus_domain::release::PartialDate;
use chorus_domain::stream::{ArtistRef, ProviderId, RemoteRef};
use chorus_domain::title::{RecordingVersion, Title};
use chorus_metadata::lookup::Record;
use chorus_metadata::model::{FieldId, RecordKind, RecordRef, ReleaseGroupField, Source};
use chorus_metadata::normal::NameKey;
use chorus_providers::stream::budget;
use chorus_providers::stream::{Kinds, RemoteArtist, RemoteHit, StreamError};
use chorus_store::{AlbumRow, Editions, KnownArtist, Store};

use super::pictures::record_picture;
use super::{
    ALBUMS_READ, AlbumAt, AlbumCard, ArtistAt, FullArtist, ListFrom, NAMED_ROWS, NAMESAKES, NEAR, NEWER_WAIT,
    SEARCH_WAIT, SOON, Whole, in_time, quietly, unanswered, unknown, within,
};
use crate::discover::cover::Picture;
use crate::discover::search::SearchStatus;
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
                // An artist the library knows has one page: its own.
                if let Some(uid) = self.ours_of(r).await? {
                    return self.artist_of_ours(uid, patience).await;
                }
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
        let hits = self.hits_of_name(name, &key).await?;
        let mut pages = self.pages_of(&hits, &key).await.into_iter();
        let mut at = None;
        let mut cards: Vec<AlbumCard> = Vec::new();
        let mut silent = None;
        for hit in hits {
            match &hit.target {
                RemoteRef::Artist(page) if NameKey::artist(&hit.title) == key => {
                    at = at.or_else(|| Some(page.clone()));
                    match pages.next() {
                        Some(Ok(mut page)) => {
                            // A label's page on Bandcamp lists the records of all its bands.
                            page.albums.retain(|a| {
                                a.target.provider() != ProviderId::Bandcamp
                                    || a.artists.iter().any(|n| NameKey::artist(n) == key)
                            });
                            cards.extend(remote_cards(page));
                        }
                        // YouTube has no artist pages, and a page may be gone.
                        None
                        | Some(Err(StreamError::Unsupported(..) | StreamError::NotFound | StreamError::Withheld(..))) =>
                            {}
                        Some(Err(e)) => silent = Some(e),
                    }
                }
                RemoteRef::Album(_) if hit.artists.iter().any(|a| NameKey::artist(a) == key) => {
                    cards.extend(album_card(hit, "album"));
                }
                _ => {}
            }
        }
        let at = at.ok_or_else(|| self.nobody_of_the_name())?;
        // A page without albums says there are none: not when nobody could tell.
        if let (true, Some(e)) = (cards.is_empty(), silent) {
            return Err(unanswered(e));
        }
        let mut seen = HashSet::new();
        cards.retain(|c| seen.insert(album_key(&c.title)));
        let from = ListFrom::Provider(at.provider());
        self.shelf(ArtistAt::Provider(at), name.to_owned(), cards, from, None, false).await
    }

    /// What the providers have to an artist's name. A page of YouTube Music's is enough to go on with: the slower
    /// ones are waited for only without it.
    async fn hits_of_name(&self, name: &str, key: &NameKey) -> Result<Vec<RemoteHit>> {
        let kinds = Kinds { tracks: false, albums: true, artists: true };
        let answer = self.discover.search(name, kinds, NAMED_ROWS, SOON).await?;
        let known = |h: &RemoteHit| {
            matches!(&h.target, RemoteRef::Artist(a) if a.provider() == ProviderId::YtMusic)
                && NameKey::artist(&h.title) == *key
        };
        let late = answer.providers.iter().any(|p| p.status == SearchStatus::Late);
        if !late || answer.hits.iter().any(known) {
            return Ok(without_namesakes(answer.hits, key));
        }
        // The same question goes on: nobody is asked twice.
        Ok(without_namesakes(self.discover.search(name, kinds, NAMED_ROWS, SEARCH_WAIT).await?.hits, key))
    }

    /// The pages of the artists of this name among `hits`, in their order, all asked for at once.
    async fn pages_of(&self, hits: &[RemoteHit], key: &NameKey) -> Vec<std::result::Result<RemoteArtist, StreamError>> {
        let of_name = hits.iter().filter(|h| NameKey::artist(&h.title) == *key);
        let asked: Vec<_> = of_name
            .filter_map(|h| if let RemoteRef::Artist(at) = &h.target { Some(at.clone()) } else { None })
            .map(|at| {
                let discover = self.discover.clone();
                let provider = at.provider();
                let page = async move { discover.artist(&at).await };
                (provider, tokio::spawn(budget::asked_by(budget::who(), page)))
            })
            .collect();
        let mut pages = Vec::with_capacity(asked.len());
        for (provider, page) in asked {
            pages.push(
                page.await.unwrap_or_else(|_| {
                    Err(StreamError::Unavailable(provider, "asking for the page broke off".into()))
                }),
            );
        }
        pages
    }

    /// The songs the artist of this name is known for, when no page of them is ours: from the first page that has
    /// any, else those a search finds under the name.
    pub(super) async fn songs_named(&self, name: &str) -> Result<(Vec<RemoteHit>, ProviderId)> {
        let key = NameKey::artist(name);
        let hits = self.hits_of_name(name, &key).await?;
        for page in self.pages_of(&hits, &key).await.into_iter().flatten() {
            if !page.songs.is_empty() {
                let from = page.target.provider();
                return Ok((page.songs, from));
            }
        }
        let kinds = Kinds { tracks: true, albums: false, artists: false };
        let mut songs = self.discover.search(name, kinds, NAMED_ROWS, SEARCH_WAIT).await?.hits;
        songs.retain(|h| h.artists.iter().any(|a| NameKey::artist(a) == key));
        let from = songs.first().map(|h| h.target.provider());
        match (from, self.discover.silence()) {
            (None, Some(why)) => Err(ServiceError::Conflict(why)),
            (from, _) => Ok((songs, from.unwrap_or(ProviderId::YtMusic))),
        }
    }

    /// No provider named the artist: nobody has them, or somebody didn't answer.
    fn nobody_of_the_name(&self) -> ServiceError {
        self.discover.silence().map_or(ServiceError::NotFound("artist"), ServiceError::Conflict)
    }

    async fn artist_of_ours(&self, uid: ArtistUid, patience: Patience) -> Result<FullArtist> {
        let id = self.store.resolve_uid(uid).await?.id().ok_or(ServiceError::NotFound("artist"))?;
        let row = self.store.artist(id).await?.ok_or(ServiceError::NotFound("artist"))?;
        let ours = self.store.albums_by_artist(id, Editions::Front).await?;
        let mut list = (Vec::new(), ListFrom::Ours);
        // Another list of theirs is still on its way: who asks again in a moment gets it too.
        let mut late = false;
        if let Some(m) = self.metadata {
            let asked = self.of_record(m, id, &ours, |m, r| async move { m.albums_of_record(&r).await });
            // The catalogue is a copy of one day, and not of everything: the rest is MusicBrainz's to say.
            let (store, m) = (self.store.clone(), self.metadata.cloned());
            let since = async move {
                let (Some(m), Some(record)) = (m, musicbrainz_artist(&store, id).await?) else { return Ok(Vec::new()) };
                m.albums_of_record(&record).await
            };
            let (answer, since) = match patience {
                Patience::Page => {
                    let since = tokio::spawn(since);
                    let answer = in_time(asked).await?;
                    // Only the catalogue's list is completed with it.
                    let wanted = matches!(&answer, Some(Some((_, Source::Catalogue))));
                    (answer, if wanted { within(NEWER_WAIT, since).await? } else { None })
                }
                Patience::Background => (quietly(asked.await)?, quietly(since.await)?),
            };
            let cards = |albums: Vec<Record>| albums.into_iter().filter_map(record_card).collect::<Vec<_>>();
            if let Some((albums, source)) = answer.flatten() {
                let albums = cards(albums);
                let rest = if source == Source::Catalogue {
                    late = since.is_none();
                    cards(since.unwrap_or_default())
                } else {
                    Vec::new()
                };
                list = (with_rest(albums, rest), ListFrom::Source(source));
            }
        }
        let complete = list.1 != ListFrom::Ours;
        // Nobody who lists everything knows them (yet): a provider's page has at least the main albums.
        let searches = patience == Patience::Page;
        let mut why = None;
        if !complete && searches {
            if let Some(page) = self.provider_artist(id, &row.name, &ours).await {
                crate::metadata::neighbours::page_names_soon(self.store, id, &page);
                let from = ListFrom::Provider(page.target.provider());
                list = (remote_cards(page), from);
            } else {
                why = self.discover.silence();
            }
        }
        let whole = self.shelf(ArtistAt::Ours(uid), row.name, list.0, list.1, Some(ours), complete && !late).await?;
        Ok(FullArtist { why, ..whole })
    }

    /// What the source that knows an artist of ours has to `ask` of them, and which source that is.
    pub(super) fn of_record<T, F, Q>(
        &self,
        m: &Metadata,
        artist: Id<Artist>,
        ours: &[AlbumRow],
        ask: Q,
    ) -> impl Future<Output = std::result::Result<Option<(T, Source)>, MetadataError>> + Send + 'static + use<T, F, Q>
    where
        T: Send + 'static,
        F: Future<Output = std::result::Result<T, MetadataError>> + Send + 'static,
        Q: FnOnce(Metadata, RecordRef) -> F + Send + 'static,
    {
        let (store, m) = (self.store.clone(), m.clone());
        let albums: Vec<Id<Release>> = ours.iter().take(ALBUMS_READ).map(|a| a.id).collect();
        async move {
            let Some(record) = record_of_artist(&store, &m, artist, &albums).await? else { return Ok(None) };
            let source = record.source;
            Ok(Some((ask(m, record).await?, source)))
        }
    }

    /// A provider's page of an artist of ours: the one a song of theirs told, else of the name. Names are shared, so the page must have an album of ours too.
    /// With no file of theirs here it need not: they came by a stream, maybe a single remix that no page lists as an
    /// album, and are found by name like anybody who isn't here ([`Self::artist_named`]).
    pub(super) async fn provider_artist(&self, id: Id<Artist>, name: &str, ours: &[AlbumRow]) -> Option<RemoteArtist> {
        let titles: Vec<_> = ours.iter().map(|a| album_key(&a.name)).collect();
        let has_ours =
            |p: &RemoteArtist| p.albums.iter().chain(&p.singles).any(|a| titles.contains(&album_key(&a.title)));
        if let Some(known) = self.store.page_of_artist(id).await.ok()?
            && let Ok(at) = ArtistRef::parse(ProviderId::YtMusic, &known.page)
            && let Ok(page) = self.discover.artist(&at).await
            && (!known.has_files || has_ours(&page))
        {
            return Some(page);
        }
        let kinds = Kinds { tracks: false, albums: false, artists: true };
        let answer = self.discover.search(name, kinds, 5, SEARCH_WAIT).await.ok()?;
        let mut first = None;
        for hit in answer.hits.iter().filter(|h| NameKey::artist(&h.title) == NameKey::artist(name)).take(NAMESAKES) {
            let RemoteRef::Artist(at) = &hit.target else { continue };
            let Ok(page) = self.discover.artist(at).await else { continue };
            if has_ours(&page) {
                return Some(page);
            }
            first = first.or(Some(page));
        }
        let first = first?;
        let held = self.store.files_held(&ours.iter().map(|a| a.id).collect::<Vec<_>>()).await.ok()?;
        held.values().all(|n| *n == 0).then_some(first)
    }

    /// The listed albums with ours in place ([`together`]), the latest first.
    async fn shelf(
        &self,
        at: ArtistAt,
        name: String,
        listed: Vec<AlbumCard>,
        list: ListFrom,
        ours: Option<Vec<AlbumRow>>,
        complete: bool,
    ) -> Result<FullArtist> {
        let near = if ours.is_none() { self.near(&at, &name).await? } else { Vec::new() };
        let ours = ours.unwrap_or_default();
        let files = self.store.files_held(&ours.iter().map(|r| r.id).collect::<Vec<_>>()).await?;
        let ours = ours.into_iter().map(|row| (files.get(&row.id).copied().unwrap_or(0), row)).collect();
        let mut albums = together(listed, ours);
        albums.sort_by(|a, b| {
            let dated = |c: &AlbumCard| c.date.map(|d| d.to_string());
            dated(b).cmp(&dated(a)).then_with(|| a.title.cmp(&b.title))
        });
        Ok(FullArtist { at, name, near, albums, list, complete, why: None })
    }

    /// The artists of ours beside one the library doesn't have, from the records kept already: nobody
    /// is asked. By their MusicBrainz id where the page has one, else by a name only one artist has.
    async fn near(&self, at: &ArtistAt, name: &str) -> Result<Vec<(Mbid<Artist>, KnownArtist)>> {
        let stated = match at {
            ArtistAt::Record(r) if r.source == Source::MusicBrainz => Mbid::parse(r.external_id()).ok(),
            _ => None,
        };
        let who = match stated {
            Some(id) => Some(id),
            None => self.store.neighbour_named(name).await?,
        };
        let Some(who) = who else { return Ok(Vec::new()) };
        Ok(self.store.ours_near(who, NEAR).await?)
    }
}

/// What two cards of one album share: the title without its edition, and which version it names ("Red"
/// and "Red (Taylor's Version)" are two albums, a 2004 remix sold as an expanded edition is one).
fn same_key(title: &str) -> (String, RecordingVersion) {
    let t = Title::parse(title);
    (album_key(title), if t.has_edition_word() { RecordingVersion::Original } else { t.version() })
}

/// Each album once: a list names an album again for every edition, and ours has the year of our edition
/// (a remaster of 2011) where the list has the first one's. So ours is the listed album of its title and
/// near its year, else the only one of its title whatever the year; and one of ours that is only streamed
/// gives way to the same album beside it.
fn together(listed: Vec<AlbumCard>, mut ours: Vec<(u32, AlbumRow)>) -> Vec<AlbumCard> {
    let near = |a: Option<i32>, b: Option<i32>| a.zip(b).is_none_or(|(a, b)| (a - b).abs() <= 1);
    let year = |c: &AlbumCard| c.date.map(PartialDate::year);
    let small = |c: &AlbumCard| matches!(c.kind.as_deref(), Some("single" | "ep"));
    let mut albums: Vec<AlbumCard> = Vec::with_capacity(listed.len() + ours.len());
    for card in listed {
        let key = same_key(&card.title);
        let again = |c: &AlbumCard| same_key(&c.title) == key && small(c) == small(&card) && near(year(c), year(&card));
        if !albums.iter().any(again) {
            albums.push(card);
        }
    }
    let listed = albums.len();
    // The one with the most files stands for the album.
    ours.sort_by_key(|(held, _)| std::cmp::Reverse(*held));
    let mut rest = Vec::new();
    for (held, row) in ours {
        let key = same_key(&row.name);
        let mut free = albums.iter_mut().filter(|c| c.ours.is_none() && same_key(&c.title) == key);
        match free.find(|c| near(year(c), row.year)) {
            Some(card) => (card.ours, card.held) = (Some(row.uid), held),
            None => rest.push((held, row)),
        }
    }
    for (held, row) in rest {
        let key = same_key(&row.name);
        let titled: Vec<usize> = (0..albums.len()).filter(|i| same_key(&albums[*i].title) == key).collect();
        if let [only] = titled[..]
            && only < listed
            && albums[only].ours.is_none()
        {
            (albums[only].ours, albums[only].held) = (Some(row.uid), held);
            continue;
        }
        if held == 0 && titled.iter().any(|i| albums[*i].ours.is_some()) {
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
    albums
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
    Ok(musicbrainz_artist(store, artist).await?)
}

async fn musicbrainz_artist(store: &Store, artist: Id<Artist>) -> chorus_store::Result<Option<RecordRef>> {
    let mbid = store.artist_mbid(artist).await?;
    Ok(mbid.and_then(|id| RecordRef::new(Source::MusicBrainz, RecordKind::Artist, id.to_string()).ok()))
}

/// `listed`, and those of `other` that it lacks (owner, 2026-12-26: many albums were on no page). A title that is
/// listed is an edition or a later issue of the same, unless it came out after the whole list (owner, 2026-12-16).
fn with_rest(mut listed: Vec<AlbumCard>, other: Vec<AlbumCard>) -> Vec<AlbumCard> {
    let small = |c: &AlbumCard| matches!(c.kind.as_deref(), Some("single" | "ep"));
    let known: HashSet<_> = listed.iter().map(|c| (same_key(&c.title), small(c))).collect();
    let last = listed.iter().filter_map(|c| c.date).map(|d| d.to_string()).max();
    listed.extend(
        other
            .into_iter()
            .filter(|c| c.date.map(|d| d.to_string()) > last || !known.contains(&(same_key(&c.title), small(c)))),
    );
    listed
}

fn record_card(r: Record) -> Option<AlbumCard> {
    // A release can't be opened by its own page: only an album can.
    let opens = [RecordKind::Album, RecordKind::ReleaseGroup].contains(&r.reference.kind);
    // A concert or a collection says so before it says that it is an album.
    let kind = [ReleaseGroupField::SecondaryType, ReleaseGroupField::PrimaryType]
        .into_iter()
        .find_map(|field| r.values(FieldId::ReleaseGroup(field)).next().map(str::to_owned));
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

/// `hits` without the SoundCloud accounts that only share the name: anybody may take any name there. What an
/// account has counts when no other service knows the artist, and then only the first account's.
fn without_namesakes(mut hits: Vec<RemoteHit>, key: &NameKey) -> Vec<RemoteHit> {
    let is_there = |h: &RemoteHit| h.target.provider() == ProviderId::SoundCloud;
    let is_page = |h: &RemoteHit| matches!(h.target, RemoteRef::Artist(_)) && NameKey::artist(&h.title) == *key;
    let known = hits.iter().any(|h| is_page(h) && !is_there(h));
    let mut seen = false;
    hits.retain(|h| !is_there(h) || (!known && (!is_page(h) || !std::mem::replace(&mut seen, true))));
    hits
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

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;
    use chorus_domain::stream::ArtistRef;

    use super::*;

    fn listed(title: &str, year: i32, kind: &str) -> AlbumCard {
        AlbumCard {
            at: AlbumAt::Ours(Uid::from_u128(0)),
            title: title.into(),
            date: PartialDate::year_only(year),
            kind: Some(kind.into()),
            tracks: None,
            ours: None,
            held: 0,
            thumbnail: None,
        }
    }

    fn ours(n: u8, title: &str, year: Option<i32>, held: u32) -> (u32, AlbumRow) {
        let row = AlbumRow {
            id: Id::from_raw(i64::from(n)),
            uid: Uid::from_u128(u128::from(n)),
            name: title.into(),
            artist: "A".into(),
            artist_id: None,
            artist_uid: None,
            year,
            song_count: 9,
            duration_ms: 0,
            created_ms: 0,
            genres: vec![],
        };
        (held, row)
    }

    fn told(cards: &[AlbumCard]) -> Vec<(&str, bool, u32)> {
        cards.iter().map(|c| (c.title.as_str(), c.ours.is_some(), c.held)).collect()
    }

    /// Anybody may call an account at SoundCloud after a band.
    #[test]
    fn an_account_of_the_same_name_counts_only_when_nobody_else_knows_the_artist() {
        let page = |provider, id: &str| RemoteHit {
            target: RemoteRef::Artist(ArtistRef::parse(provider, id).unwrap()),
            title: "Kai Moreno".into(),
            version: RecordingVersion::Original,
            artists: Vec::new(),
            album: None,
            duration_ms: None,
            year: None,
            thumbnail: None,
            explicit: false,
            isrc: None,
            album_type: None,
            plays: None,
            pages: Vec::new(),
            album_page: None,
        };
        let key = NameKey::artist("Kai Moreno");
        let cloud = || vec![page(ProviderId::SoundCloud, "5"), page(ProviderId::SoundCloud, "6")];
        let keys = |hits: Vec<RemoteHit>| hits.iter().map(|h| h.target.key()).collect::<Vec<_>>();
        assert_eq!(keys(without_namesakes(cloud(), &key)), ["5"], "the first of them");
        let mut all = cloud();
        all.insert(1, page(ProviderId::YtMusic, "UCabc"));
        assert_eq!(keys(without_namesakes(all, &key)), ["UCabc"]);
    }

    #[test]
    fn what_the_catalogues_copy_lacks_is_added() {
        let copy = vec![listed("Alcalá Norte", 2024, "album"), listed("La Vida Cañón", 2023, "single")];
        let other = vec![
            listed("Alcalá Norte", 2024, "album"),
            listed("Dejémoslo como estaba", 2026, "album"),
            listed("Maqueta", 2019, "ep"),
            listed("La vida cañón", 2022, "single"),
        ];
        let titles: Vec<_> = with_rest(copy, other).into_iter().map(|c| c.title).collect();
        assert_eq!(titles, ["Alcalá Norte", "La Vida Cañón", "Dejémoslo como estaba", "Maqueta"]);
    }

    /// Artist pages showed albums twice (owner, 2026-12-16).
    #[test]
    fn an_album_is_on_the_page_once() {
        let list = || {
            vec![
                listed("Breakfast in America", 1979, "album"),
                listed("Breakfast in America (Deluxe Edition)", 1979, "album"),
                listed("Breakfast in America", 1979, "single"),
            ]
        };
        assert_eq!(together(list(), vec![]).len(), 2, "its editions are one, its single another");
        let mine = ours(1, "Breakfast in America (2010 Remaster)", Some(2010), 10);
        let single = listed("Crime of the Century", 1974, "album");
        let got = together(vec![list().remove(0), single], vec![mine]);
        assert_eq!(told(&got), [("Breakfast in America", true, 10), ("Crime of the Century", false, 0)]);
        let got =
            together(vec![], vec![ours(1, "Meliora (Deluxe Edition)", None, 0), ours(2, "Meliora", Some(2015), 9)]);
        assert_eq!(told(&got), [("Meliora", true, 9)], "streamed once, and here");
    }

    #[test]
    fn two_albums_of_one_title_stay_two() {
        let blue = || listed("Weezer", 1994, "album");
        let got = together(vec![blue(), listed("Weezer", 2001, "album")], vec![ours(1, "Weezer", Some(2001), 10)]);
        assert_eq!(told(&got), [("Weezer", false, 0), ("Weezer", true, 10)], "the year tells which is ours");
        let red = vec![ours(1, "Red", Some(2012), 0), ours(2, "Red (Taylor's Version)", Some(2021), 0)];
        assert_eq!(together(vec![], red).len(), 2);
        let both = vec![ours(1, "Weezer", Some(1994), 10), ours(2, "Weezer", Some(2008), 12)];
        assert_eq!(together(vec![blue()], both).len(), 2, "two of ours with files are both shown");
    }
}
