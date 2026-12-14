//! The cover of a song that is only a stream: its provider's picture, fetched once when the song
//! gets its place in the library and kept with the fetched pictures (COVER-ART.md §Streams). Rows
//! of a search show theirs through the server too ([`found_path`]); nothing of those is kept.

use std::time::Duration;

use chorus_auth::{ServerKey, open_token, sign_token};
use chorus_domain::entity::{Release, ReleaseGroup};
use chorus_domain::id::{Id, Mbid};
use chorus_domain::source::Source;
use chorus_domain::stream::ProviderId;
use chorus_providers::http::{self, Answer, USER_AGENT};
use chorus_providers::stream::cover::CoverUrl;
use chorus_store::{NewPicture, PictureOf, Store};
use serde::{Deserialize, Serialize};
use tracing::debug;

use crate::art::{self, ArtCache};
use crate::error::{Result as ServiceResult, ServiceError};

const PURPOSE: &str = "found-cover";

/// The Cover Art Archive (METADATA.md, the small web sources): a MusicBrainz release group's front
/// cover, which a list from MusicBrainz itself has no picture for.
const COVER_ART_ARCHIVE: &str = "https://coverartarchive.org";

/// A picture a list may show: a stream provider's own, or the Cover Art Archive's front cover for a
/// MusicBrainz release group. Lists built from MusicBrainz or the catalogue file have no provider
/// picture of their own, and this is what they show instead (owner, 2026-12-14: "all of discovery
/// recommendations have no covers").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Picture {
    /// At `address` on the provider's own server (checked when signed and when opened).
    Provider { from: ProviderId, address: String },
    /// The front cover of this MusicBrainz release group.
    CoverArt { mbid: String },
}

impl Picture {
    pub fn provider(from: ProviderId, address: impl Into<String>) -> Self {
        Self::Provider { from, address: address.into() }
    }

    pub fn cover_art(mbid: impl Into<String>) -> Self {
        Self::CoverArt { mbid: mbid.into() }
    }

    /// The picture, normalized, when it is one this server may fetch: a provider's own address, or a
    /// release group's id. `None` for anything else: the server fetches nothing it didn't find.
    fn checked(&self) -> Option<Self> {
        match self {
            Self::Provider { from, address } => {
                let cover = CoverUrl::parse(address, *from)?;
                Some(Self::Provider { from: *from, address: cover.address().to_owned() })
            }
            Self::CoverArt { mbid } => {
                // MusicBrainz's canonical form, and never a path: only a release group's id.
                let id = Mbid::<ReleaseGroup>::parse(mbid).ok()?;
                Some(Self::CoverArt { mbid: id.to_string() })
            }
        }
    }
}

/// Where this server shows a picture a list found; `None` when it isn't one this server may fetch
/// (a provider's own address, or a release group's id). The picture is in the signed token: the
/// server fetches nothing it didn't find itself. The same picture has the same address, so browsers
/// keep it.
pub fn found_path(key: &ServerKey, picture: &Picture) -> Option<String> {
    let claims = serde_json::to_vec(&picture.checked()?).ok()?;
    Some(format!("/cover/found/{}", sign_token(key, PURPOSE, &claims)))
}

/// The picture behind a [`found_path`] token.
pub fn open_found(key: &ServerKey, token: &str) -> ServiceResult<Picture> {
    open_token(key, PURPOSE, token)
        .and_then(|p| serde_json::from_slice::<Picture>(&p).ok())
        .and_then(|p| p.checked())
        .ok_or_else(|| ServiceError::Refused("not a picture this server found".into()))
}

/// Its bytes and type, at the thumbnail size that covers `size`.
pub async fn fetch_found(picture: &Picture, size: Option<u32>) -> Result<(Vec<u8>, &'static str), String> {
    let bytes = match picture.checked().ok_or("not a picture this server found")? {
        Picture::Provider { from, address } => {
            let cover = CoverUrl::parse(&address, from).ok_or("not a provider's picture")?;
            let cover = art::thumb_edge(size).map_or(cover.clone(), |px| cover.at(px));
            cover.fetch().await.map_err(|e| e.message)?
        }
        Picture::CoverArt { mbid } => cover_art(&mbid, size).await?,
    };
    let mime = art::mime_of(&bytes).ok_or("not a picture")?;
    Ok((bytes, mime))
}

/// The Cover Art Archive's front cover at one of the sizes it serves (the smallest that covers
/// `size`). A release group without one is an error here; the client shows a blank.
async fn cover_art(mbid: &str, size: Option<u32>) -> Result<Vec<u8>, String> {
    let edge = match art::thumb_edge(size) {
        Some(e) if e > 500 => 1200,
        Some(e) if e > 250 => 500,
        _ => 250,
    };
    let url = format!("{COVER_ART_ARCHIVE}/release-group/{mbid}/front-{edge}");
    // The archive answers with a redirect to archive.org: a client that follows a few.
    let client = http::follower(USER_AGENT).map_err(|e| e.message)?;
    let answer = client.get(&url).send().await.map_err(|e| e.to_string())?;
    http::read_bytes(answer, Answer::Image, "the Cover Art Archive").await.map_err(|e| e.message)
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

    /// A release group's cover is a picture too, but only a release group's id names it.
    #[test]
    fn a_release_groups_cover_is_signed_and_only_a_release_group_id_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let key = ServerKey::load_or_create(&dir.path().join("a")).unwrap();
        let mbid = "1e76ebec-2eae-4dfb-bd93-1f8ce125a712";
        let picture = Picture::cover_art(mbid);
        let path = found_path(&key, &picture).expect("a release group's cover");
        let token = path.strip_prefix("/cover/found/").unwrap();
        assert_eq!(open_found(&key, token).unwrap(), picture);
        assert_eq!(found_path(&key, &Picture::cover_art("not an id")), None);
        assert_eq!(found_path(&key, &Picture::cover_art("ytmusic:abc")), None);
        assert_eq!(found_path(&key, &Picture::cover_art("../../etc/passwd")), None);
        // Upper case or braces round-trip to MusicBrainz's canonical form.
        let shouted = Picture::cover_art("1E76EBEC-2EAE-4DFB-BD93-1F8CE125A712");
        let token = found_path(&key, &shouted).unwrap().strip_prefix("/cover/found/").unwrap().to_owned();
        assert_eq!(open_found(&key, &token).unwrap(), picture);
    }
}
