//! Neighbours of artists that come from a service which doesn't speak in MusicBrainz ids, and the records kept of them:
//!
//! * [`SharedSongs`]: who is credited on the same songs, as the catalogue counts them: one format for the catalogue's
//!   answer, keyed by Spotify ids, and for the record, keyed by MusicBrainz ids once MusicBrainz said which artist each
//!   Spotify id is. Both read back with [`SharedSongs::record`].
//! * [`Liked`]: whom the same people play, as Last.fm and YouTube Music list them.

use chorus_domain::id::Mbid;
use serde::{Deserialize, Serialize};

use crate::lookup::{Record, Related, RelatedRecord};
use crate::model::{Facts, RecordKind, RecordRef, Share, Source};

/// One artist's neighbours by shared songs, the most shared first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedSongs {
    /// The artist's Spotify id.
    pub spotify: String,
    /// Songs credited to the artist, counted up to the catalogue's limit.
    pub credits: u32,
    pub near: Vec<Neighbour>,
}

/// An artist credited on some of the same songs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Neighbour {
    /// A MusicBrainz id when it is known, else the Spotify id.
    pub id: String,
    pub name: String,
    pub shared: u32,
}

impl SharedSongs {
    /// As a record of `reference`: the nearest at 1, the others by their share of its songs.
    /// Neighbours with a MusicBrainz id name a MusicBrainz artist, the others one of the catalogue.
    pub fn record(&self, reference: RecordRef) -> Record {
        let best = self.near.iter().map(|n| n.shared).max().unwrap_or(0);
        let related = self
            .near
            .iter()
            .filter(|n| n.shared > 0)
            .filter_map(|n| {
                let source = if Mbid::<()>::parse(&n.id).is_ok() { Source::MusicBrainz } else { Source::Catalogue };
                Some(RelatedRecord {
                    relation: Related::SharedSongs,
                    reference: RecordRef::new(source, RecordKind::Artist, n.id.clone()).ok()?,
                    name: n.name.clone(),
                    credited_as: None,
                    share: Share::of(n.shared, best),
                })
            })
            .collect();
        let payload = serde_json::to_string(self).unwrap_or_default();
        Record { reference, facts: Facts::default(), tracks: Vec::new(), stated: Vec::new(), related, payload }
    }

    /// A kept payload read back.
    pub fn read(payload: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(payload)
    }
}

/// An artist the same people play, as a service lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Liked {
    /// The MusicBrainz id the service gives, if any.
    pub mbid: Option<String>,
    pub name: String,
    /// How near, of 1000.
    pub near: u32,
}

impl Liked {
    /// What a service's list says of `reference`'s artist, the nearest at 1. Those without a MusicBrainz id, or without
    /// any nearness, are left out.
    pub fn record(reference: RecordRef, list: &[Self]) -> Record {
        let best = list.iter().map(|l| l.near).max().unwrap_or(0);
        let related = list
            .iter()
            .filter(|l| l.near > 0)
            .filter_map(|l| {
                let id = l.mbid.clone().filter(|id| Mbid::<()>::parse(id).is_ok())?;
                Some(RelatedRecord {
                    relation: Related::Similar,
                    reference: RecordRef::new(Source::MusicBrainz, RecordKind::Artist, id).ok()?,
                    name: l.name.clone(),
                    credited_as: None,
                    share: Share::of(l.near, best),
                })
            })
            .collect();
        let payload = serde_json::to_string(list).unwrap_or_default();
        Record { reference, facts: Facts::default(), tracks: Vec::new(), stated: Vec::new(), related, payload }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KODE9: &str = "a5e8e1fd-5a0c-4e8a-8b29-6c4e5c0f3a8e";

    fn near(id: &str, shared: u32) -> Neighbour {
        Neighbour { id: id.to_owned(), name: id.to_owned(), shared }
    }

    #[test]
    fn a_list_keeps_its_order_and_only_those_with_an_id() {
        let liked = |mbid: Option<&str>, near| Liked { mbid: mbid.map(str::to_owned), name: "x".into(), near };
        let reference = RecordRef::new(Source::LastFm, RecordKind::Artist, KODE9).unwrap();
        let list = [liked(Some(KODE9), 800), liked(None, 700), liked(Some(KODE9), 400), liked(Some("no id"), 300)];
        let shares: Vec<f64> = Liked::record(reference, &list).related.iter().map(|r| r.share.get()).collect();
        assert_eq!(shares, [1.0, 0.5]);
    }

    #[test]
    fn neighbours_are_read_back_by_the_id_they_have() {
        let songs = SharedSongs {
            spotify: "4Z8W4fKeB5YxbusRsdQVPb".to_owned(),
            credits: 40,
            near: vec![near(KODE9, 8), near("7jy3rLJdDQY21OgRLCZ9sD", 2), near("nobody", 0)],
        };
        let reference = RecordRef::new(Source::Catalogue, RecordKind::Artist, KODE9).unwrap();
        let record = songs.record(reference);
        let got: Vec<(Source, f64)> =
            record.related(Related::SharedSongs).map(|r| (r.reference.source, r.share.get())).collect();
        assert_eq!(got, [(Source::MusicBrainz, 1.0), (Source::Catalogue, 0.25)]);
        assert_eq!(SharedSongs::read(&record.payload).unwrap(), songs);
    }
}
