//! Subsonic ids are strings. chorus writes its public ids with
//! their kind as a prefix (`ar-<uuid>`, `al-<uuid>`, `tr-<uuid>`, `pl-<uuid>` for playlists), so one parameter can name any
//! entity, and [`SubsonicId::find`] gives back the typed row id that holds it today: an album id
//! can never be looked up as a track, and an id merged away since an app cached it is followed
//! to the survivor (Subsonic has no redirect to answer with).

use chorus_domain::entity::{Artist, Playlist, Release, Track};
use chorus_domain::id::{Id, Uid};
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Parsed {
    Artist(Uid<Artist>),
    Album(Uid<Release>),
    Track(Uid<Track>),
    Playlist(Uid<Playlist>),
}

fn parse(s: &str) -> Option<Parsed> {
    let (kind, rest) = s.split_once('-')?;
    match kind {
        "ar" => Uid::parse(rest).ok().map(Parsed::Artist),
        "al" => Uid::parse(rest).ok().map(Parsed::Album),
        "tr" => Uid::parse(rest).ok().map(Parsed::Track),
        // A cover's id also says which state of the playlist it shows ([`playlist_cover`]).
        "pl" => Uid::parse(rest.split_once('_').map_or(rest, |(id, _)| id)).ok().map(Parsed::Playlist),
        _ => None,
    }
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
            None => None,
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
}
