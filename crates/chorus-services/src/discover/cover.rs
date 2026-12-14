//! The cover of a song that is only a stream: its provider's picture, fetched once when the song
//! gets its place in the library and kept with the fetched pictures (COVER-ART.md §Streams). Rows
//! of a search show theirs through the server too ([`found_path`]), kept in the art cache like any
//! cache entry, so a page shown again asks the provider nothing. Albums and artists the library
//! lacks show the picture their record has ([`record_path`], `Metadata::outside_picture`).

use std::time::Duration;

use chorus_auth::{ServerKey, open_token, sign_token};
use chorus_domain::entity::Release;
use chorus_domain::id::Id;
use chorus_domain::source::Source;
use chorus_domain::stream::ProviderId;
use chorus_metadata::model::{RecordKind, RecordRef, Source as MbSource};
use chorus_providers::stream::cover::CoverUrl;
use chorus_store::{NewPicture, PictureOf, Store};
use tracing::debug;

use crate::art::{self, ArtCache};
use crate::error::{Result as ServiceResult, ServiceError};

const PURPOSE: &str = "found-cover";
const RECORD_PURPOSE: &str = "record-picture";

/// Where this server shows a picture a provider named; `None` when it isn't from a provider's own
/// server. The address carries the picture's, signed: the server fetches nothing it didn't find
/// itself. The same picture has the same address, so browsers keep it.
pub fn found_path(key: &ServerKey, picture: &str, from: ProviderId) -> Option<String> {
    let cover = CoverUrl::parse(picture, from)?;
    let claims = serde_json::to_vec(&(from, cover.address())).ok()?;
    Some(format!("/cover/found/{}", sign_token(key, PURPOSE, &claims)))
}

/// The picture behind a [`found_path`] token.
pub fn open_found(key: &ServerKey, token: &str) -> ServiceResult<CoverUrl> {
    open_token(key, PURPOSE, token)
        .and_then(|p| serde_json::from_slice::<(ProviderId, String)>(&p).ok())
        .and_then(|(from, url)| CoverUrl::parse(&url, from))
        .ok_or_else(|| ServiceError::Refused("not a picture this server found".into()))
}

/// Its file in the art cache at the thumbnail size that covers `size`, fetched on the first ask
/// only (before, every page showing a search row fetched its picture from the provider again).
pub async fn fetch_found(art: &ArtCache, cover: &CoverUrl, size: Option<u32>) -> Result<std::path::PathBuf, String> {
    let cover = art::thumb_edge(size).map_or_else(|| cover.clone(), |px| cover.at(px));
    let key = format!("found:{}", cover.address());
    if let Some(kept) = art.remembered(&key) {
        return Ok(kept);
    }
    let bytes = cover.fetch().await.map_err(|e| e.message)?;
    art.remember(&key, &bytes).await.ok_or_else(|| "not a picture".to_owned())
}

/// Where this server shows the picture of a record it doesn't have (an album on an artist's page, a
/// suggested artist); `None` for a kind of record no picture source covers. Signed, so the server
/// asks its sources about nothing it didn't list itself; the same record has the same address.
pub fn record_path(key: &ServerKey, record: &RecordRef) -> Option<String> {
    let pictured = matches!(
        (record.source, record.kind),
        (MbSource::MusicBrainz, RecordKind::Release | RecordKind::ReleaseGroup | RecordKind::Artist)
            | (MbSource::Wikidata, RecordKind::Artist)
            | (MbSource::Catalogue | MbSource::Spotify, RecordKind::Album | RecordKind::Artist)
    );
    let claims = serde_json::to_vec(record).ok().filter(|_| pictured)?;
    Some(format!("/cover/record/{}", sign_token(key, RECORD_PURPOSE, &claims)))
}

/// The record behind a [`record_path`] token.
pub fn open_record(key: &ServerKey, token: &str) -> ServiceResult<RecordRef> {
    open_token(key, RECORD_PURPOSE, token)
        .and_then(|p| serde_json::from_slice::<RecordRef>(&p).ok())
        .ok_or_else(|| ServiceError::Refused("not a picture this server listed".into()))
}

const fn source(p: ProviderId) -> Source {
    match p {
        ProviderId::YtMusic => Source::YouTubeMusic,
        ProviderId::YouTube => Source::YouTube,
        ProviderId::SoundCloud => Source::SoundCloud,
        ProviderId::Bandcamp => Source::BandcampStream,
    }
}

/// How long to wait for a cover: the song takes longer to resolve than its picture.
const COVER_WAIT: Duration = Duration::from_millis(1500);

/// [`keep_cover`], waiting only a moment: a slow picture arrives by itself later.
pub async fn keep_cover_soon(store: &Store, art: &ArtCache, release: Id<Release>, cover: CoverUrl) {
    let (store, art) = (store.clone(), art.clone());
    let kept = tokio::spawn(async move { keep_cover(&store, &art, release, &cover).await });
    let _ = tokio::time::timeout(COVER_WAIT, kept).await;
}

/// Give `release` this picture, unless it has a cover. A picture that can't be had is no failure
/// of the song: it plays without one, and the next time it is asked for tries again.
async fn keep_cover(store: &Store, art: &ArtCache, release: Id<Release>, cover: &CoverUrl) {
    if let Err(why) = fetch(store, art, release, cover).await {
        debug!(%why, release = release.raw(), "no cover for a stream");
    }
}

async fn fetch(store: &Store, art: &ArtCache, release: Id<Release>, cover: &CoverUrl) -> Result<(), String> {
    if art::cover(store, art, release, None).await.map_err(|e| e.to_string())?.is_some() {
        return Ok(());
    }
    let bytes = cover.fetch().await.map_err(|e| e.message)?;
    let kept = art.keep(&bytes).await.ok_or("not a picture")?;
    let picture =
        NewPicture { hash: kept.hash, mime: kept.mime, size: kept.size, page: None, credit: None, licence: None };
    crate::services::write(store, async |tx| {
        tx.put_picture(PictureOf::Release(release), source(cover.from), &picture).await
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a picture this server found is fetched, and only from a provider's own server.
    #[test]
    fn a_found_pictures_address_opens_to_that_picture_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let key = ServerKey::load_or_create(&dir.path().join("a")).unwrap();
        let other = ServerKey::load_or_create(&dir.path().join("b")).unwrap();
        let picture = "https://yt3.googleusercontent.com/abc=w120-h120-l90-rj";
        let path = found_path(&key, picture, ProviderId::YtMusic).unwrap();
        assert_eq!(
            found_path(&key, picture, ProviderId::YtMusic).as_ref(),
            Some(&path),
            "one address, so browsers keep it"
        );
        let token = path.strip_prefix("/cover/found/").unwrap();
        assert_eq!(open_found(&key, token).unwrap(), CoverUrl::parse(picture, ProviderId::YtMusic).unwrap());
        assert!(open_found(&other, token).is_err());
        assert!(open_found(&key, "bm9wZQ.00").is_err());
        assert_eq!(found_path(&key, "https://example.org/x.jpg", ProviderId::YtMusic), None);
    }

    /// A record's picture address opens to that record, signed by this server only; a kind no
    /// picture source covers has none.
    #[test]
    fn a_records_picture_address_opens_to_that_record() {
        let dir = tempfile::tempdir().unwrap();
        let key = ServerKey::load_or_create(&dir.path().join("a")).unwrap();
        let other = ServerKey::load_or_create(&dir.path().join("b")).unwrap();
        let group = RecordRef::new(MbSource::MusicBrainz, RecordKind::ReleaseGroup, "8bc0a4a2-6b4b-3e4a-9d8e-1c2c3c4c5c6c").unwrap();
        let path = record_path(&key, &group).unwrap();
        assert_eq!(record_path(&key, &group), Some(path.clone()), "one address, so browsers keep it");
        let token = path.strip_prefix("/cover/record/").unwrap();
        assert_eq!(open_record(&key, token).unwrap(), group);
        assert!(open_record(&other, token).is_err());
        let song = RecordRef::new(MbSource::MusicBrainz, RecordKind::Recording, "x").unwrap();
        assert_eq!(record_path(&key, &song), None);
        let album = RecordRef::new(MbSource::Catalogue, RecordKind::Album, "4aawyAB9vmqN3uQ7FjRGTy").unwrap();
        assert!(record_path(&key, &album).is_some());
    }
}
