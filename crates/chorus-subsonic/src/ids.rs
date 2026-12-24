//! Subsonic ids are strings. chorus writes its public ids with
//! their kind as a prefix (`ar-<uuid>`, `al-<uuid>`, `tr-<uuid>`, `pl-<uuid>` for playlists), so one parameter can name any
//! entity, and [`SubsonicId::find`] gives back the typed row id that holds it today: an album id
//! can never be looked up as a track, and an id merged away since an app cached it is followed
//! to the survivor (Subsonic has no redirect to answer with).
//!
//! A song of a streaming provider that nobody used yet has no uuid. Its id is the stream itself
//! (`st-<provider>.<its id there>`), so it stays right for as long as an app keeps it, and names the
//! same song after the song got its row ([`crate::found`]). A service's album is `sa-…` and its artist `sr-…`, made the
//! same way; they never get a row.

use chorus_domain::entity::{Artist, Playlist, Release, Track};
use chorus_domain::id::{Id, Uid};
use chorus_domain::stream::{AlbumRef, ArtistRef, ProviderId, RemoteRef, StreamRef};
use chorus_services::model::HasUid;
use chorus_services::{ServiceError, Services};

use crate::internal;
use crate::response::SubsonicError;

/// A Subsonic id, resolved to the row that holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubsonicId {
    Artist(Id<Artist>),
    Album(Id<Release>),
    Track(Id<Track>),
    Playlist(Id<Playlist>),
}

/// The kind and uuid of a well-formed id (not yet looked up).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Parsed {
    Artist(Uid<Artist>),
    Album(Uid<Release>),
    Track(Uid<Track>),
    Playlist(Uid<Playlist>),
    Stream(StreamRef),
    /// An album or artist of a streaming provider.
    Page(RemoteRef),
}

fn parse(s: &str) -> Option<Parsed> {
    let (kind, rest) = s.split_once('-')?;
    match kind {
        "ar" => Uid::parse(rest).ok().map(Parsed::Artist),
        "al" => Uid::parse(rest).ok().map(Parsed::Album),
        "tr" => Uid::parse(rest).ok().map(Parsed::Track),
        // A cover's id also says which state of the playlist it shows ([`playlist_cover`]).
        "pl" => Uid::parse(rest.split_once('_').map_or(rest, |(id, _)| id)).ok().map(Parsed::Playlist),
        "st" => {
            let (provider, key) = elsewhere(rest)?;
            StreamRef::parse(provider, &key).ok().map(Parsed::Stream)
        }
        "sa" => {
            let (provider, key) = elsewhere(rest)?;
            AlbumRef::parse(provider, &key).ok().map(|a| Parsed::Page(RemoteRef::Album(a)))
        }
        "sr" => {
            let (provider, key) = elsewhere(rest)?;
            ArtistRef::parse(provider, &key).ok().map(|a| Parsed::Page(RemoteRef::Artist(a)))
        }
        _ => None,
    }
}

/// The provider and its name for a thing, from the end of an id.
fn elsewhere(rest: &str) -> Option<(ProviderId, String)> {
    let (provider, key) = rest.split_once('.')?;
    let provider = ProviderId::parse(provider)?;
    let key = if provider == ProviderId::Bandcamp { bandcamp_page(key) } else { key.to_owned() };
    Some((provider, key))
}

/// What [`elsewhere`] reads.
fn at_provider(provider: ProviderId, key: &str) -> String {
    format!("{provider}.{}", key.strip_prefix(HTTPS).unwrap_or(key).replace('/', "~"))
}

/// What every Bandcamp page starts with.
const HTTPS: &str = "https://";

/// The page in a Bandcamp song's id, where it has no slash: some apps make file names of ids.
fn bandcamp_page(key: &str) -> String {
    format!("{HTTPS}{}", key.replace('~', "/"))
}

impl SubsonicId {
    /// The row `s` names today; `None` for a malformed or unknown id.
    pub async fn find(svc: Services<'_>, s: &str) -> Result<Option<Self>, ServiceError> {
        async fn live<T: HasUid>(svc: Services<'_>, uid: Uid<T>) -> Result<Option<Id<T>>, ServiceError> {
            svc.ids().live(uid).await
        }
        Ok(match parse(s) {
            Some(Parsed::Artist(u)) => live(svc, u).await?.map(Self::Artist),
            Some(Parsed::Album(u)) => live(svc, u).await?.map(Self::Album),
            Some(Parsed::Track(u)) => live(svc, u).await?.map(Self::Track),
            Some(Parsed::Playlist(u)) => live(svc, u).await?.map(Self::Playlist),
            Some(Parsed::Stream(s)) => svc.library().track_of_stream(&s).await?.map(Self::Track),
            Some(Parsed::Page(_)) | None => None,
        })
    }
}

/// The song an id names, or that there is none.
pub(crate) async fn song(svc: Services<'_>, raw: &str) -> Result<Id<Track>, SubsonicError> {
    match SubsonicId::find(svc, raw).await.map_err(|e| internal(&e))? {
        Some(SubsonicId::Track(id)) => Ok(id),
        _ => Err(SubsonicError::not_found("song")),
    }
}

pub fn artist(id: Uid<Artist>) -> String {
    format!("ar-{id}")
}
pub fn album(id: Uid<Release>) -> String {
    format!("al-{id}")
}
pub fn track(id: Uid<Track>) -> String {
    format!("tr-{id}")
}
pub fn playlist(id: Uid<Playlist>) -> String {
    format!("pl-{id}")
}
/// The id of a song that only a provider has yet.
pub fn stream(at: &StreamRef) -> String {
    format!("st-{}", at_provider(at.provider(), &at.key()))
}
/// The id of a provider's album.
pub fn found_album(at: &AlbumRef) -> String {
    format!("sa-{}", at_provider(at.provider(), at.key()))
}
/// The id of a provider's artist.
pub fn found_artist(at: &ArtistRef) -> String {
    format!("sr-{}", at_provider(at.provider(), at.key()))
}
/// The album or artist of a provider that a [`found_album`] or [`found_artist`] id names.
pub fn page_of(s: &str) -> Option<RemoteRef> {
    match parse(s) {
        Some(Parsed::Page(at)) => Some(at),
        _ => None,
    }
}
/// The stream a [`stream`] id names.
pub fn stream_of(s: &str) -> Option<StreamRef> {
    match parse(s) {
        Some(Parsed::Stream(at)) => Some(at),
        _ => None,
    }
}
/// The `coverArt` of a playlist: another one after every change of it, since apps keep a picture by its id.
pub fn playlist_cover(id: Uid<Playlist>, revision: u64) -> String {
    format!("pl-{id}_{revision}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_refusals() {
        let u = Uid::<Release>::from_u128(0x7e57_0012);
        assert_eq!(parse(&album(u)), Some(Parsed::Album(u)));
        let t = "tr-0190f3a4-7b2c-7d3e-8f40-123456789abc";
        assert_eq!(parse(t), Some(Parsed::Track(Uid::parse("0190f3a4-7b2c-7d3e-8f40-123456789abc").unwrap())));
        let p = Uid::<Playlist>::from_u128(0x7e57_0013);
        assert_eq!(parse(&playlist(p)), Some(Parsed::Playlist(p)));
        assert_eq!(parse("40"), None);
        assert_eq!(parse("tr-40"), None, "row ids are no longer ids");
        assert_eq!(parse("tr-00000000-0000-0000-0000-000000000000"), None);
        assert_eq!(parse("xx-0190f3a4-7b2c-7d3e-8f40-123456789abc"), None);
    }

    #[test]
    fn a_found_pages_id_is_its_page() {
        let album = AlbumRef::parse(ProviderId::YtMusic, "MPREb_abcdefghijk").unwrap();
        assert_eq!(found_album(&album), "sa-ytmusic.MPREb_abcdefghijk");
        assert_eq!(page_of("sa-ytmusic.MPREb_abcdefghijk"), Some(RemoteRef::Album(album)));
        let page = AlbumRef::parse(ProviderId::Bandcamp, "https://caribouband.bandcamp.com/album/swim").unwrap();
        assert_eq!(page_of(&found_album(&page)), Some(RemoteRef::Album(page)));
        let band = ArtistRef::parse(ProviderId::Bandcamp, "https://caribouband.bandcamp.com").unwrap();
        assert_eq!(page_of(&found_artist(&band)), Some(RemoteRef::Artist(band)));
        for wrong in ["sa-", "sa-youtube.4IJI6soiQhI", "sr-ytmusic", "st-ytmusic.4IJI6soiQhI"] {
            assert_eq!(page_of(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_found_songs_id_is_its_stream() {
        let is = |provider, key: &str, id: &str| {
            let at = StreamRef::parse(provider, key).unwrap();
            assert_eq!(stream(&at), id);
            assert_eq!(stream_of(id), Some(at));
        };
        is(ProviderId::YtMusic, "4IJI6-oi_hI", "st-ytmusic.4IJI6-oi_hI");
        is(ProviderId::YouTube, "4IJI6soiQhI", "st-youtube.4IJI6soiQhI");
        is(ProviderId::SoundCloud, "123456", "st-soundcloud.123456");
        let page = "https://caribouband.bandcamp.com/track/odessa-2";
        is(ProviderId::Bandcamp, page, "st-bandcamp.caribouband.bandcamp.com~track~odessa-2");
        for wrong in ["st-", "st-ytmusic", "st-ytmusic.", "st-ytmusic.short", "st-elsewhere.4IJI6soiQhI", "4IJI6soiQhI"]
        {
            assert_eq!(stream_of(wrong), None, "{wrong}");
        }
    }
}
