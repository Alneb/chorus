//! The day's artists to try: made once a day for each user, so that others come the next day.

use std::collections::HashMap;

use chorus_domain::entity::Artist;
use chorus_domain::id::{Mbid, UserId};
use chorus_domain::time::UnixMs;
use chorus_store::{Suggestion, SuggestionKind};
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::error::Result;
use crate::radio::Map;
use crate::recommend::{NamedArtist, Recommend, SuggestedArtist};
use crate::suggestions::{RESTED, day_of};

/// Artists kept for a day: as many as the shelf shows, so nobody rests who wasn't seen.
const A_DAY: usize = 20;
/// The artists a day's are taken from.
const POOL: usize = 200;

/// An artist as a day keeps them. Whether the library has them is looked up when they are shown.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept {
    mbid: Mbid<Artist>,
    name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeptSuggestion {
    artist: Kept,
    because: Vec<Kept>,
    sources: Vec<String>,
}

fn kept(a: NamedArtist) -> Kept {
    Kept { mbid: a.mbid, name: a.name }
}

/// Those not shown lately first, in their order; then the ones shown longest ago.
fn longest_ago_first(all: &mut [SuggestedArtist], shown: &HashMap<String, i64>) {
    all.sort_by_key(|a| shown.get(&a.artist.mbid.to_string()).copied().unwrap_or(i64::MIN));
}

impl Recommend<'_> {
    /// Choose the day's artists for the user. How many there are.
    pub async fn prepare_artists(&self, map: Option<&Map>, user: UserId, now: UnixMs) -> Result<usize> {
        let mut all = self.artists_for(map, user, now, POOL).await?;
        let day = day_of(now);
        longest_ago_first(&mut all, &self.store.last_suggested(user, SuggestionKind::Artist, day - RESTED, day).await?);
        all.truncate(A_DAY);
        let list: Vec<Suggestion> = all
            .into_iter()
            .filter_map(|a| {
                let (artist, sources) = (a.artist.mbid, a.sources);
                let because = a.because.into_iter().map(kept).collect();
                let shown = KeptSuggestion { artist: kept(a.artist), because, sources: sources.clone() };
                let shown = serde_json::to_string(&shown).ok()?;
                Some(Suggestion { item: artist.to_string(), artist: Some(artist), shown, sources })
            })
            .collect();
        let n = self.keep(user, SuggestionKind::Artist, now, &list).await?;
        info!(user = user.raw(), artists = n, "artists to try");
        Ok(n)
    }

    /// The day's artists, the first `most`; chosen now while no recent day has any.
    pub async fn artists_to_try(
        &self,
        map: Option<&Map>,
        user: UserId,
        now: UnixMs,
        most: usize,
    ) -> Result<Vec<SuggestedArtist>> {
        let day = self.store.suggested_day(user, SuggestionKind::Artist).await?;
        if day.is_none_or(|d| d + 1 < day_of(now)) {
            return self.artists_for(map, user, now, most).await;
        }
        let all: Vec<KeptSuggestion> = self.kept(user, SuggestionKind::Artist, most).await?;
        let ids: Vec<Mbid<Artist>> =
            all.iter().flat_map(|s| std::iter::once(&s.artist).chain(&s.because)).map(|a| a.mbid).collect();
        let known = self.store.known_artists(&ids).await?;
        let named = |a: Kept| NamedArtist { known: known.get(&a.mbid).cloned(), mbid: a.mbid, name: a.name };
        let suggested = |s: KeptSuggestion| SuggestedArtist {
            artist: named(s.artist),
            because: s.because.into_iter().map(named).collect(),
            sources: s.sources,
        };
        Ok(all.into_iter().map(suggested).collect())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chorus_domain::id::DeviceId;
    use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
    use chorus_metadata::map::{MapFuture, MapName, MapNear, MusicMap, NearFuture, Surroundings};
    use chorus_store::testutil::{scrobbler, store};
    use chorus_store::{Store, WriteTx};

    use super::*;
    use crate::Services;

    const DAY_MS: i64 = 86_400_000;
    const NOW: UnixMs = UnixMs(20_000 * DAY_MS + 5);

    fn id(n: usize) -> Mbid<Artist> {
        Mbid::parse(&format!("{n:08}-1111-4111-8111-111111111111")).unwrap()
    }

    /// Two favourites far from each other, 1 and 2; forty artists near the first, five near the second.
    #[derive(Debug)]
    struct Two;

    impl MusicMap for Two {
        fn around<'a>(&'a self, _start: &'a [MapName], _most: usize) -> MapFuture<'a> {
            Box::pin(async { Ok(Surroundings::default()) })
        }

        fn near_each<'a>(&'a self, artists: &'a [String]) -> NearFuture<'a> {
            let of = |from: usize, to: usize, n: usize| MapNear {
                from: id(from).to_string(),
                from_name: format!("Favourite {from}"),
                to: id(to).to_string(),
                name: format!("Artist {to}"),
                near: 1.0 - f64::from(u32::try_from(n).unwrap()) / 100.0,
            };
            let all = (0..40).map(move |n| of(1, 100 + n, n)).chain((0..5).map(move |n| of(2, 200 + n, n)));
            Box::pin(async move { Ok(all.filter(|n| artists.contains(&n.from)).collect()) })
        }
    }

    async fn play(tx: &mut WriteTx, (user, client): (UserId, DeviceId), artist: usize, days: i64) {
        for day in 0..days {
            let mut text = ListenText::new("Somebody", &format!("Song {artist}"), None).unwrap();
            text.artist_mbids = vec![id(artist)];
            let at = UnixMs(NOW.0 - day * DAY_MS - i64::try_from(artist).unwrap() * 3_600_000);
            let l = NewListen { user, at, text, origin: ListenOrigin::External { client }, recording: None };
            tx.insert_listen(&l, None, None).await.unwrap();
        }
    }

    async fn listener() -> (Store, tempfile::TempDir, UserId) {
        let (store, dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let who = scrobbler(&mut tx).await;
        play(&mut tx, who, 1, 20).await;
        play(&mut tx, who, 2, 12).await;
        // Known already, near as they are.
        play(&mut tx, who, 100, 10).await;
        tx.dismiss_artist(who.0, id(200), true).await.unwrap();
        tx.commit().await.unwrap();
        (store, dir, who.0)
    }

    #[tokio::test]
    async fn the_map_suggests_who_is_played_by_the_same_people_from_each_side_and_says_why() {
        let (store, _dir, me) = listener().await;
        let svc = Services::new(&store).recommend();
        let map: Map = Arc::new(Two);
        assert_eq!(svc.artists_for(None, me, NOW, 20).await.unwrap(), [], "nobody else says anything");
        let all = svc.artists_for(Some(&map), me, NOW, 20).await.unwrap();
        let names: Vec<&str> = all.iter().map(|a| a.artist.name.as_str()).collect();
        // Three of a favourite at most; not the one they know, nor the one they turned away.
        assert_eq!(names, ["Artist 101", "Artist 102", "Artist 103", "Artist 201", "Artist 202", "Artist 203"]);
        assert_eq!(
            (all[0].because[0].name.as_str(), all[0].sources.as_slice()),
            ("Favourite 1", ["music_map".to_owned()].as_slice())
        );
        assert_eq!(all[3].because[0].name, "Favourite 2");
    }

    #[tokio::test]
    async fn a_day_keeps_its_artists_and_those_shown_longest_ago_come_back_first() {
        let (store, _dir, me) = listener().await;
        let svc = Services::new(&store).recommend();
        let map: Map = Arc::new(Two);
        let names = async |now| -> Vec<String> {
            svc.artists_to_try(None, me, now, 20).await.unwrap().into_iter().map(|a| a.artist.name).collect()
        };
        assert_eq!(svc.prepare_artists(Some(&map), me, NOW).await.unwrap(), 6);
        assert_eq!(names(NOW).await[0], "Artist 101", "kept: nobody asks the map again");
        // A no takes effect at once.
        let mut tx = store.write().await.unwrap();
        tx.dismiss_artist(me, id(101), true).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(names(NOW).await.len(), 5);
        // Two days without a new list: chosen then and there.
        assert_eq!(names(UnixMs(NOW.0 + 2 * DAY_MS)).await, [""; 0]);

        let of = |n| SuggestedArtist {
            artist: NamedArtist { mbid: id(n), name: n.to_string(), known: None },
            because: Vec::new(),
            sources: Vec::new(),
        };
        let mut all = [of(1), of(2), of(3), of(4)];
        longest_ago_first(&mut all, &HashMap::from([(id(1).to_string(), 9), (id(3).to_string(), 7)]));
        assert_eq!(all.map(|a| a.artist.name), ["2", "4", "3", "1"]);
    }
}
