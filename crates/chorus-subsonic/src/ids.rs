//! Subsonic ids are strings. chorus prefixes its typed ids with their kind (`ar-12`, `al-3`,
//! `tr-40`) so one parameter can name any entity, and parsing gives back a typed `Id<T>`: an album
//! id can never be looked up as a track.

use chorus_domain::entity::{Artist, Release, Track};
use chorus_domain::id::Id;

/// A parsed Subsonic id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubsonicId {
    Artist(Id<Artist>),
    Album(Id<Release>),
    Track(Id<Track>),
}

impl SubsonicId {
    pub fn parse(s: &str) -> Option<Self> {
        let (kind, n) = s.split_once('-')?;
        let n: i64 = n.parse().ok().filter(|n| *n > 0)?;
        match kind {
            "ar" => Some(Self::Artist(Id::from_raw(n))),
            "al" => Some(Self::Album(Id::from_raw(n))),
            "tr" => Some(Self::Track(Id::from_raw(n))),
            _ => None,
        }
    }
}

pub fn artist(id: Id<Artist>) -> String {
    format!("ar-{}", id.raw())
}
pub fn album(id: Id<Release>) -> String {
    format!("al-{}", id.raw())
}
pub fn track(id: Id<Track>) -> String {
    format!("tr-{}", id.raw())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_refusals() {
        assert_eq!(SubsonicId::parse(&album(Id::from_raw(3))), Some(SubsonicId::Album(Id::from_raw(3))));
        assert_eq!(SubsonicId::parse("tr-40"), Some(SubsonicId::Track(Id::from_raw(40))));
        assert_eq!(SubsonicId::parse("40"), None);
        assert_eq!(SubsonicId::parse("tr-0"), None);
        assert_eq!(SubsonicId::parse("xx-1"), None);
        assert_eq!(SubsonicId::parse("tr--1"), None);
    }
}
