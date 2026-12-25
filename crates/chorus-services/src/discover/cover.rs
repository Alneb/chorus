//! The cover of a song that is only a stream: its provider's picture, fetched once when the song
//! gets its place in the library and kept with the fetched pictures (COVER-ART.md §Streams). Rows
//! of a search show theirs through the server too ([`found_path`]), kept in the art cache like any
//! cache entry, so a page shown again asks the provider nothing. Albums and artists the library
//! lacks show the picture their record has ([`Picture::of_record`], `Metadata::outside_picture`).

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use chorus_auth::{ServerKey, open_token, sign_token};
use chorus_domain::entity::{Release, ReleaseGroup};
use chorus_domain::id::{Id, Mbid};
use chorus_domain::retry::RetryClass;
use chorus_domain::source::Source;
use chorus_domain::stream::{ProviderId, RemoteRef, StreamRef};
/// What [`record_path`] names, for the adapters (which reach the metadata model through services).
pub use chorus_metadata::model::{RecordKind, RecordRef, Source as MbSource};
use chorus_providers::shops::ShopCover;
use chorus_providers::stream::cover::{CoverUrl, PLACEHOLDERS, SOUNDCLOUD};
use chorus_store::{NewPicture, PictureOf, Store, StreamToPicture};
use serde::{Deserialize, Serialize};
use tokio::task::JoinHandle;
use tracing::{debug, info};

use crate::art::{self, ArtCache};
use crate::discover::hits::kept_hits;
use crate::error::{Result as ServiceResult, ServiceError};
use crate::metadata::Metadata;

const PURPOSE: &str = "found-cover";

/// A picture a list may show: a stream provider's own, or the picture of a record a source lists
/// (owner, 2026-12-14: "all of discovery recommendations have no covers"). A record's picture comes
/// from the wired picture sources (`Metadata::outside_picture`: the Cover Art Archive's adapter,
/// fanart.tv, Wikidata, the catalogue file), with their pacing and "none" remembered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Picture {
    /// At `address` on the provider's own server (checked when signed and when opened).
    Provider { from: ProviderId, address: String },
    /// A music shop's picture of an album, at `address` on the shop's picture server (checked like a provider's).
    Shop { address: String },
    /// The front cover of this MusicBrainz release group (the Cover Art Archive's).
    CoverArt { mbid: Mbid<ReleaseGroup> },
    /// A catalogue album's or artist's picture, from the catalogue file's image tables: fetched from
    /// Spotify's image host only (`CataloguePictures`).
    Catalogue { kind: CatalogueKind, id: String },
    /// Any other record's picture: a MusicBrainz artist's (fanart.tv, Wikidata) or release's.
    Record { record: RecordRef },
}

/// What a [`Picture::Catalogue`] is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogueKind {
    Album,
    Artist,
}

impl Picture {
    pub fn provider(from: ProviderId, address: impl Into<String>) -> Self {
        Self::Provider { from, address: address.into() }
    }

    /// The picture of a record a source lists; `None` for a kind no picture source covers (a song).
    pub fn of_record(record: &RecordRef) -> Option<Self> {
        let id = record.external_id();
        match (record.source, record.kind) {
            (MbSource::MusicBrainz, RecordKind::ReleaseGroup) => {
                Mbid::parse(id).ok().map(|mbid| Self::CoverArt { mbid })
            }
            (MbSource::Catalogue | MbSource::Spotify, RecordKind::Album) => {
                Some(Self::Catalogue { kind: CatalogueKind::Album, id: id.to_owned() })
            }
            (MbSource::Catalogue | MbSource::Spotify, RecordKind::Artist) => {
                Some(Self::Catalogue { kind: CatalogueKind::Artist, id: id.to_owned() })
            }
            (MbSource::MusicBrainz, RecordKind::Release | RecordKind::Artist)
            | (MbSource::Wikidata, RecordKind::Artist) => Some(Self::Record { record: record.clone() }),
            _ => None,
        }
    }

    /// The record whose picture this is; `None` for a provider's own and a shop's.
    pub fn record(&self) -> Option<RecordRef> {
        let (source, kind, id) = match self {
            Self::Provider { .. } | Self::Shop { .. } => return None,
            Self::Record { record } => return Some(record.clone()),
            Self::CoverArt { mbid } => (MbSource::MusicBrainz, RecordKind::ReleaseGroup, mbid.to_string()),
            Self::Catalogue { kind: CatalogueKind::Album, id } => (MbSource::Catalogue, RecordKind::Album, id.clone()),
            Self::Catalogue { kind: CatalogueKind::Artist, id } => {
                (MbSource::Catalogue, RecordKind::Artist, id.clone())
            }
        };
        RecordRef::new(source, kind, id).ok()
    }

    /// The picture, normalized, when it is one this server may fetch: a provider's own address, or a
    /// record a picture source covers (its id checked: never a path). `None` for anything else: the
    /// server fetches nothing it didn't find.
    fn checked(&self) -> Option<Self> {
        match self {
            Self::Provider { from, address } => {
                let cover = CoverUrl::parse(address, *from)?;
                Some(Self::Provider { from: *from, address: cover.address().to_owned() })
            }
            Self::Shop { address } => ShopCover::parse(address).map(|c| Self::Shop { address: c.address().to_owned() }),
            // `of_record` again: an id that isn't one (a path, a URL) names no record.
            other => Self::of_record(&other.record()?).filter(|p| p.record().is_some_and(|r| plain_id(&r))),
        }
    }
}

/// The record's id is one of its source's ids, never a path or an address: a MusicBrainz UUID, a
/// Wikidata item, a Spotify id (22 base62 characters).
fn plain_id(r: &RecordRef) -> bool {
    let id = r.external_id();
    match r.source {
        MbSource::MusicBrainz => Mbid::<Release>::parse(id).is_ok(),
        MbSource::Wikidata => {
            id.strip_prefix('Q').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        }
        MbSource::Catalogue | MbSource::Spotify => id.len() == 22 && id.bytes().all(|b| b.is_ascii_alphanumeric()),
        _ => false,
    }
}

/// Where this server shows a picture a list found; `None` when it isn't one this server may fetch.
/// The picture is in the signed token: the server fetches nothing it didn't find itself. The same
/// picture has the same address, so browsers keep it.
pub fn found_path(key: &ServerKey, picture: &Picture) -> Option<String> {
    let claims = serde_json::to_vec(&picture.checked()?).ok()?;
    Some(format!("/cover/found/{}", sign_token(key, PURPOSE, &claims)))
}

/// Where this server shows the picture of a record a source lists (a suggested artist, a catalogue
/// album): [`found_path`] of [`Picture::of_record`].
pub fn record_path(key: &ServerKey, record: &RecordRef) -> Option<String> {
    found_path(key, &Picture::of_record(record)?)
}

/// The picture behind a [`found_path`] token.
pub fn open_found(key: &ServerKey, token: &str) -> ServiceResult<Picture> {
    open_token(key, PURPOSE, token)
        .and_then(|p| serde_json::from_slice::<Picture>(&p).ok())
        .and_then(|p| p.checked())
        .ok_or_else(|| ServiceError::Refused("not a picture this server found".into()))
}

/// Its file in the art cache at the thumbnail size that covers `size`, fetched on the first ask
/// only (before, every page showing a found row or a MusicBrainz album fetched its picture from the
/// provider or the archive again). `Ok(None)`: nobody has one (remembered by the picture sources).
pub async fn fetch_found(
    art: &ArtCache,
    metadata: Option<&Metadata>,
    picture: &Picture,
    size: Option<u32>,
) -> Result<Option<PathBuf>, String> {
    let picture = picture.checked().ok_or("not a picture this server found")?;
    let edge = art::thumb_edge(size);
    if let Some(record) = picture.record() {
        let Some(m) = metadata else { return Ok(None) };
        let original = m.outside_picture(&record).await.map_err(|e| e.to_string())?;
        return Ok(match original {
            Some(o) => Some(art.sized(o, edge).await),
            None => None,
        });
    }
    let key = format!("found:{}:{edge:?}", serde_json::to_string(&picture).unwrap_or_default());
    if let Some(kept) = art.remembered(&key).await {
        return Ok(Some(kept));
    }
    if art.missed(&key) {
        return Ok(None);
    }
    let fetched = match &picture {
        Picture::Provider { from, address } => {
            let cover = CoverUrl::parse(address, *from).ok_or("not a provider's picture")?;
            edge.map_or(cover.clone(), |px| cover.at(px)).fetch().await
        }
        Picture::Shop { address } => {
            let cover = ShopCover::parse(address).ok_or("not a shop's picture")?;
            edge.map_or(cover.clone(), |px| cover.at(px)).fetch().await
        }
        Picture::CoverArt { .. } | Picture::Catalogue { .. } | Picture::Record { .. } => return Ok(None),
    };
    match fetched {
        Ok(bytes) => art.remember(&key, &bytes).await.map(Some).ok_or_else(|| "not a picture".to_owned()),
        // Gone at the provider: remembered, so it isn't asked again at every page load.
        Err(e) if e.class == RetryClass::Permanent => {
            art.miss(&key);
            Ok(None)
        }
        Err(e) => Err(e.message),
    }
}

/// How long to wait for a cover: the song takes longer to resolve than its picture.
const COVER_WAIT: Duration = Duration::from_millis(1500);

/// [`keep_cover`], waiting only a moment: a slow picture arrives by itself later.
pub async fn keep_cover_soon(store: &Store, art: &ArtCache, release: Id<Release>, cover: CoverUrl) {
    let _ = tokio::time::timeout(COVER_WAIT, keep_cover_later(store, art, release, cover)).await;
}

/// [`keep_cover`] in the background.
pub(super) fn keep_cover_later(store: &Store, art: &ArtCache, release: Id<Release>, cover: CoverUrl) -> JoinHandle<()> {
    let (store, art) = (store.clone(), art.clone());
    tokio::spawn(async move { keep_cover(&store, &art, release, &cover).await })
}

/// Give `release` this picture, unless it has a cover of its own. A picture that can't be had is no failure
/// of the song: it plays without one, and the next time it is asked for tries again.
async fn keep_cover(store: &Store, art: &ArtCache, release: Id<Release>, cover: &CoverUrl) {
    if let Err(why) = fetch(store, art, release, cover).await {
        debug!(%why, release = release.raw(), "no cover for a stream");
    }
}

async fn fetch(store: &Store, art: &ArtCache, release: Id<Release>, cover: &CoverUrl) -> Result<(), String> {
    if art::cover_of_its_own(store, art, release, None).await.map_err(|e| e.to_string())?.is_some() {
        return Ok(());
    }
    let bytes = cover.fetch().await.map_err(|e| e.message)?;
    put(store, art, release, cover, &bytes).await
}

async fn put(
    store: &Store,
    art: &ArtCache,
    release: Id<Release>,
    cover: &CoverUrl,
    bytes: &[u8],
) -> Result<(), String> {
    let kept = art.keep(bytes).await.ok_or("not a picture")?;
    // Where it is from: a download asks there again, for the largest ([`best`]).
    let page = Some(cover.address().to_owned());
    let picture = NewPicture { hash: kept.hash, mime: kept.mime, size: kept.size, page, credit: None, licence: None };
    crate::services::write(store, async |tx| {
        tx.put_picture(PictureOf::Release(release), cover.from.into(), &picture).await
    })
    .await
    .map_err(|e| e.to_string())
}

/// How many streams one [`fill`] asks a picture for, and how long it waits between two.
const FILL_AT_ONCE: usize = 40;
const FILL_PACE: Duration = Duration::from_millis(500);

/// Where `s`'s picture may be, the best first: the address its search row named, else the pictures
/// YouTube has of every video (its picture server's; the video itself isn't looked up).
fn addresses(s: &StreamToPicture) -> Vec<CoverUrl> {
    let from = s.stream.provider();
    let rows = s.others.as_deref().map(kept_hits).unwrap_or_default();
    let named = rows.into_iter().find_map(|h| match h.target {
        RemoteRef::Track { stream, .. } if stream == s.stream => h.thumbnail,
        _ => None,
    });
    let video = s
        .stream
        .video()
        .map(|v| ["hq720", "mqdefault"].map(|size| format!("https://i.ytimg.com/vi/{}/{size}.jpg", v.as_str())));
    named.into_iter().chain(video.into_iter().flatten()).filter_map(|a| CoverUrl::parse(&a, from)).collect()
}

/// Give streamed editions without a picture their provider's, the newest first; returns how many got one.
/// A song without a picture anywhere is asked for once a day.
pub async fn fill(store: &Store, art: &ArtCache) -> ServiceResult<u32> {
    for nothing in PLACEHOLDERS {
        let gone = crate::services::write(store, async |tx| tx.drop_pictures_at(nothing).await).await?;
        if gone > 0 {
            info!(gone, "covers that showed nothing are gone");
        }
    }
    let (mut asked, mut found, mut done) = (0, 0, HashSet::new());
    for s in store.streams_to_picture().await? {
        let key = format!("stream-cover:{}", s.stream);
        let covers = addresses(&s);
        let nowhere = covers.is_empty() && !matches!(s.stream, StreamRef::SoundCloud(_));
        if nowhere || done.contains(&s.release) || art.missed(&key) {
            continue;
        }
        if asked == FILL_AT_ONCE {
            break;
        }
        asked += 1;
        match look(store, art, &s, covers).await {
            Some(true) => {
                found += 1;
                done.insert(s.release);
            }
            Some(false) => art.miss(&key),
            None => {}
        }
    }
    Ok(found)
}

/// [`first_of`] these, else of what SoundCloud says the song's picture is: most of its songs have no row that
/// named one.
async fn look(store: &Store, art: &ArtCache, s: &StreamToPicture, covers: Vec<CoverUrl>) -> Option<bool> {
    let got = first_of(store, art, s.release, covers).await;
    let (Some(false), StreamRef::SoundCloud(song)) = (got, &s.stream) else { return got };
    tokio::time::sleep(FILL_PACE).await;
    match CoverUrl::of_soundcloud(SOUNDCLOUD, *song).await {
        Ok(cover) => first_of(store, art, s.release, cover.into_iter().collect()).await,
        Err(e) if e.class == RetryClass::Permanent => Some(false),
        Err(e) => {
            debug!(error = %e.message, "SoundCloud doesn't say a song's picture now");
            None
        }
    }
}

/// Give `release` the first of `covers` there is: whether it got one. `None`: a server doesn't answer now.
async fn first_of(store: &Store, art: &ArtCache, release: Id<Release>, covers: Vec<CoverUrl>) -> Option<bool> {
    for cover in covers {
        tokio::time::sleep(FILL_PACE).await;
        match cover.fetch().await {
            Ok(bytes) => {
                let put = put(store, art, release, &cover, &bytes).await;
                return Some(
                    put.inspect_err(|why| debug!(%why, release = release.raw(), "a stream's picture can't be kept"))
                        .is_ok(),
                );
            }
            Err(e) if e.class == RetryClass::Permanent => {}
            Err(e) => {
                debug!(error = %e.message, "a stream's picture can't be had now");
                return None;
            }
        }
    }
    Some(false)
}

/// `release`'s cover as large as its provider has it, when the cover it shows is a provider's: for a
/// song's file. `None`: it isn't, or the provider doesn't answer (the cover it shows serves).
pub async fn best(store: &Store, art: &ArtCache, release: Id<Release>) -> Option<Vec<u8>> {
    if !art::sources(store, art, release).await.ok()?.is_empty() {
        return None;
    }
    let of = store.release_pictures(release).await.ok()?.into_iter().next()?;
    let from = ProviderId::ALL.iter().copied().find(|p| Source::from(*p) == of.source)?;
    let bytes = CoverUrl::parse(of.page.as_deref()?, from)?.best().fetch().await;
    let bytes = bytes.map_err(|e| debug!(error = %e.message, "the largest cover can't be had")).ok()?;
    art::mime_of(&bytes).map(|_| bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_streams_picture_is_the_one_its_row_named_or_its_videos() {
        let of = |stream: &str, others: Option<&str>| {
            let s = StreamToPicture {
                release: Id::from_raw(1),
                stream: stream.parse().unwrap(),
                others: others.map(str::to_owned),
            };
            addresses(&s).iter().map(|c| c.address().to_owned()).collect::<Vec<_>>()
        };
        let video =
            ["https://i.ytimg.com/vi/4IJI6soiQhI/hq720.jpg", "https://i.ytimg.com/vi/4IJI6soiQhI/mqdefault.jpg"];
        assert_eq!(of("youtube:4IJI6soiQhI", None), video);
        let row = r#"[{"s":"soundcloud:12","k":"song","t":"A","a":["B"],"i":0,"p":"https://i1.sndcdn.com/a.jpg"}]"#;
        assert_eq!(of("soundcloud:12", Some(row)), ["https://i1.sndcdn.com/a.jpg"]);
        // Another song's row says nothing of this one.
        assert_eq!(of("soundcloud:13", Some(row)), Vec::<String>::new());
        assert_eq!(of("youtube:4IJI6soiQhI", Some(row)), video);
    }

    /// Only a picture this server found is fetched, and only from a provider's own server.
    #[test]
    fn a_found_pictures_address_opens_to_that_picture_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let key = ServerKey::load_or_create(&dir.path().join("a")).unwrap();
        let other = ServerKey::load_or_create(&dir.path().join("b")).unwrap();
        let picture = Picture::provider(ProviderId::YtMusic, "https://yt3.googleusercontent.com/abc=w120-h120-l90-rj");
        let path = found_path(&key, &picture).unwrap();
        assert_eq!(found_path(&key, &picture).as_ref(), Some(&path), "one address, so browsers keep it");
        let token = path.strip_prefix("/cover/found/").unwrap();
        // The address is kept at the provider's largest size (`CoverUrl`'s own normalization).
        let kept = Picture::provider(ProviderId::YtMusic, "https://yt3.googleusercontent.com/abc=w1000-h1000-l90-rj");
        assert_eq!(open_found(&key, token).unwrap(), kept);
        assert!(open_found(&other, token).is_err());
        assert!(open_found(&key, "bm9wZQ.00").is_err());
        assert_eq!(found_path(&key, &Picture::provider(ProviderId::YtMusic, "https://example.org/x.jpg")), None);
    }

    /// A record's picture is a picture too, but only a real id names it.
    #[test]
    fn a_records_picture_is_signed_and_only_a_real_id_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let key = ServerKey::load_or_create(&dir.path().join("a")).unwrap();
        let other = ServerKey::load_or_create(&dir.path().join("b")).unwrap();
        let rg = |id: &str| RecordRef::new(MbSource::MusicBrainz, RecordKind::ReleaseGroup, id);
        let group = rg("1e76ebec-2eae-4dfb-bd93-1f8ce125a712").unwrap();
        let path = record_path(&key, &group).expect("a release group's cover");
        assert_eq!(record_path(&key, &group).as_ref(), Some(&path), "one address, so browsers keep it");
        let token = path.strip_prefix("/cover/found/").unwrap();
        let picture = open_found(&key, token).unwrap();
        assert!(matches!(picture, Picture::CoverArt { .. }));
        assert_eq!(picture.record(), Some(group));
        assert!(open_found(&other, token).is_err());
        // The JSON shape of main's first tokens (`{"cover_art":{"mbid":"…"}}`) still opens.
        let old = br#"{"cover_art":{"mbid":"1e76ebec-2eae-4dfb-bd93-1f8ce125a712"}}"#;
        assert_eq!(open_found(&key, &sign_token(&key, PURPOSE, old)).unwrap(), picture);
        let bad = br#"{"cover_art":{"mbid":"../../etc/passwd"}}"#;
        assert!(open_found(&key, &sign_token(&key, PURPOSE, bad)).is_err());
        // A catalogue album and a MusicBrainz artist; a song has no picture.
        let album = RecordRef::new(MbSource::Catalogue, RecordKind::Album, "4aawyAB9vmqN3uQ7FjRGTy").unwrap();
        let token = record_path(&key, &album).unwrap().strip_prefix("/cover/found/").unwrap().to_owned();
        assert_eq!(
            open_found(&key, &token).unwrap(),
            Picture::Catalogue { kind: CatalogueKind::Album, id: "4aawyAB9vmqN3uQ7FjRGTy".into() }
        );
        let fake = Picture::Catalogue { kind: CatalogueKind::Album, id: "https://evil.example/x".into() };
        assert_eq!(found_path(&key, &fake), None, "a catalogue id is never an address");
        let artist =
            RecordRef::new(MbSource::MusicBrainz, RecordKind::Artist, "b38225b8-8e5f-42aa-bcdc-7bae5b5bdab3").unwrap();
        assert!(record_path(&key, &artist).is_some());
        let song = RecordRef::new(MbSource::MusicBrainz, RecordKind::Recording, "x").unwrap();
        assert_eq!(record_path(&key, &song), None);
    }
}
