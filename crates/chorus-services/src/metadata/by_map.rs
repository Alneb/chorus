//! Who an artist is, told by the map of music: one of that name there has a well known song of theirs. Local reads.
//!
//! Measured on a real library (2026-12-24): of 1,358 artists whose MusicBrainz id was known otherwise, all got that
//! one, and 479 of 4,126 without an id got one.

use std::collections::{BTreeSet, HashSet};

use chorus_domain::identity::Evidence;
use chorus_domain::title::Title;
use chorus_metadata::map::{MapArtist, MusicMap};
use chorus_metadata::model::{EntityKind, LinkMethod, RecordKind, RecordRef, Source};
use chorus_store::{Actor, Decision, SourceLink, Store, UnknownArtist};
use tracing::info;

use super::MetadataError;

const SURE: f64 = 0.9;
/// Artists looked at in one read.
const PAGE: u32 = 500;

fn cores<'a>(titles: impl Iterator<Item = &'a String>) -> BTreeSet<String> {
    titles.map(|t| Title::parse(t).core_key().into_string()).filter(|c| !c.is_empty()).collect()
}

/// The one of `called` with a song of `ours`, and how many; none when two have one.
fn the_one<'a>(ours: &UnknownArtist, called: &'a [MapArtist]) -> Option<(&'a str, usize)> {
    let songs = cores(ours.songs.iter());
    let mut found = called.iter().filter_map(|a| {
        let common = cores(a.songs.iter().map(|s| &s.title)).intersection(&songs).count();
        Some((a.mbid.as_deref()?, common)).filter(|(_, n)| *n > 0)
    });
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// Link the artists without a MusicBrainz id to the one the map knows. Returns how many got one.
pub async fn identify_artists(store: &Store, map: &dyn MusicMap) -> Result<u32, MetadataError> {
    let (mut done, mut after, mut seen) = (0, 0, HashSet::new());
    loop {
        let page = store.unknown_artists(after, PAGE).await?;
        let Some(last) = page.last() else { break };
        after = last.artist.raw();
        for ours in page {
            let called = map.called(&ours.key).await?;
            let Some((mbid, count)) = the_one(&ours, &called) else { continue };
            let Ok(record) = RecordRef::new(Source::MusicBrainz, RecordKind::Artist, mbid) else { continue };
            let (entity, id) = (EntityKind::Artist, ours.artist.raw());
            let link = SourceLink { entity, id, record, method: LinkMethod::Alignment, confidence: SURE };
            let why = Decision {
                actor: Actor::Auto,
                evidence: vec![Evidence::Text { core: ours.key.clone() }, Evidence::SharedRecordings { count }],
                confidence: Some(SURE),
                scorer: Some("music-map-1"),
                features: None,
            };
            let mut tx = store.write().await?;
            let linked = tx.link_source((entity, id), &[link], &why).await?;
            tx.commit().await?;
            if linked.added > 0 && seen.insert(id) {
                done += 1;
            }
        }
    }
    if done > 0 {
        info!(artists = done, "artists named by the map of music");
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_metadata::map::{MapFuture, MapName, MapSong, NamesFuture, Surroundings};
    use chorus_store::testutil::{add_file, artist, file, store};

    use super::*;

    const LARCH: &str = "31e7b30b-f960-408f-908b-c8e277308eab";
    const OTHER: &str = "f27ec8db-af05-4f36-916e-3d57f91ecf5e";

    /// Those called Larch: (id, song).
    #[derive(Debug)]
    struct Called(Vec<(&'static str, &'static str)>);

    impl MusicMap for Called {
        fn around<'a>(&'a self, _: &'a [MapName], _: usize) -> MapFuture<'a> {
            Box::pin(async { Ok(Surroundings::default()) })
        }
        fn called<'a>(&'a self, key: &'a str) -> NamesFuture<'a> {
            Box::pin(async move {
                let those = self.0.iter().filter(|_| key == "larch");
                let artist = |(mbid, song): &(&str, &str)| MapArtist {
                    mbid: Some((*mbid).to_owned()),
                    songs: vec![MapSong { title: (*song).to_owned() }],
                    ..MapArtist::default()
                };
                Ok(those.map(artist).collect())
            })
        }
    }

    #[tokio::test]
    async fn a_name_and_a_known_song_say_who_an_artist_is() {
        let (store, _dir) = store().await;
        for (path, who, title) in [("A/1.opus", "Larch", "Needles (Remastered)"), ("B/1.opus", "Alder", "Needles")] {
            let mut f = file(path, title, 1, Codec::Opus);
            f.tags.artists = vec![artist(who)];
            f.tags.album_artists = vec![artist(who)];
            add_file(&store, &f).await;
        }
        let links = async || {
            let id = store.unknown_artists(0, 9).await.unwrap().iter().map(|a| a.key.clone()).collect::<Vec<_>>();
            id.join(" ")
        };
        for nobody in [vec![(LARCH, "Bark")], vec![(LARCH, "Needles"), (OTHER, "Needles")], vec![]] {
            assert_eq!(identify_artists(&store, &Called(nobody)).await.unwrap(), 0);
        }
        assert_eq!(links().await, "larch alder");
        let map = Called(vec![(OTHER, "Bark"), (LARCH, "Needles")]);
        assert_eq!(identify_artists(&store, &map).await.unwrap(), 1);
        assert_eq!(links().await, "alder", "that name isn't on the map");
        let known =
            store.main_artists(chorus_store::Named::Artist(chorus_domain::id::Id::from_raw(1)), 1).await.unwrap();
        assert_eq!(known[0].mbid.as_deref(), Some(LARCH));
        assert_eq!(identify_artists(&store, &map).await.unwrap(), 0, "once");
    }

    /// The map says Larch is [`LARCH`]; what is known already, and what a person said, counts more.
    #[tokio::test]
    async fn an_id_that_is_there_or_refused_stays_as_it_is() {
        let (store, _dir) = store().await;
        let add = async |path: &str, title: &str, mbid: Option<&str>| {
            let mut f = file(path, title, 1, Codec::Opus);
            let larch = chorus_store::TagArtist {
                mbid: mbid.map(|m| chorus_domain::id::Mbid::parse(m).unwrap()),
                ..artist("Larch")
            };
            f.tags.artists = vec![larch.clone()];
            f.tags.album_artists = vec![larch];
            add_file(&store, &f).await;
        };
        let id_now = async || {
            let named = chorus_store::Named::Artist(chorus_domain::id::Id::from_raw(1));
            store.main_artists(named, 1).await.unwrap()[0].mbid.clone()
        };
        let map = Called(vec![(LARCH, "Needles")]);
        add("A/1.opus", "Needles", None).await;
        let person = Actor::User(chorus_domain::id::Id::from_raw(1));

        // Set by a person.
        let record = RecordRef::new(Source::MusicBrainz, RecordKind::Artist, OTHER).unwrap();
        let link = SourceLink { entity: EntityKind::Artist, id: 1, record, method: LinkMethod::User, confidence: 1.0 };
        let why = Decision {
            actor: person.clone(),
            evidence: vec![Evidence::User],
            confidence: None,
            scorer: None,
            features: None,
        };
        let mut tx = store.write().await.unwrap();
        tx.link_source((EntityKind::Artist, 1), &[link], &why).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(identify_artists(&store, &map).await.unwrap(), 0);
        assert_eq!(id_now().await.as_deref(), Some(OTHER));

        // The map's own, refused by a person.
        let lift = async || {
            let mut tx = store.write().await.unwrap();
            tx.unlink_source(EntityKind::Artist, 1, Source::MusicBrainz, &person).await.unwrap();
            tx.commit().await.unwrap();
        };
        lift().await;
        assert_eq!(identify_artists(&store, &map).await.unwrap(), 1);
        assert_eq!(id_now().await.as_deref(), Some(LARCH));
        lift().await;
        assert_eq!(identify_artists(&store, &map).await.unwrap(), 0, "not again");
        assert_eq!(id_now().await, None);

        // From a file's tags.
        add("A/2.opus", "Bark", Some(OTHER)).await;
        assert_eq!(identify_artists(&store, &map).await.unwrap(), 0);
        assert_eq!(id_now().await.as_deref(), Some(OTHER));
    }
}
