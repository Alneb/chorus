//! Albums with most of their songs here and some missing [G-176]: from the numbers of the songs themselves, and
//! from the album's kept list where one was looked up (`album_list`). Nothing is asked of anybody.

use std::collections::{BTreeMap, HashMap};

use crate::album_list::{ListedSong, same_title};
use crate::{AlbumRow, Result, Store};

/// Fewer than this are songs somebody picked, not an album with holes.
const FEWEST: usize = 3;

/// A song of the album that has no file here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hole {
    pub disc: u32,
    pub number: u32,
    /// Its name, where it streams or a list of the album says it.
    pub title: Option<String>,
}

/// An album some of whose songs have no file here.
#[derive(Debug, Clone, PartialEq)]
pub struct HoledAlbum {
    pub album: AlbumRow,
    /// How many of its songs have a file.
    pub have: u32,
    pub holes: Vec<Hole>,
}

#[derive(sqlx::FromRow)]
struct Printed {
    release: i64,
    album: i64,
    disc: i64,
    number: i64,
    title: String,
    filed: bool,
    lossless: bool,
}

/// A song's place in an edition.
#[derive(Default)]
struct Place {
    title: Option<String>,
    filed: bool,
    lossless: bool,
}

pub(crate) struct Edition {
    pub(crate) id: i64,
    pub(crate) album: i64,
    pub(crate) have: usize,
    pub(crate) holes: Vec<Hole>,
    /// Every song that has a file has a lossless one.
    pub(crate) lossless: bool,
}

fn audited(sql: String) -> sqlx::AssertSqlSafe<String> {
    sqlx::AssertSqlSafe(sql)
}

/// What an edition lacks. `list` counts only when it names every song here as the album does: else it is of
/// another edition.
fn edition(of: &Printed, songs: &[Printed], list: &[ListedSong]) -> Edition {
    let mut places: BTreeMap<(u32, u32), Place> = BTreeMap::new();
    let mut top: BTreeMap<u32, u32> = BTreeMap::new();
    for s in songs {
        let (Ok(disc), Ok(number)) = (u32::try_from(s.disc), u32::try_from(s.number)) else { continue };
        let at = places.entry((disc, number)).or_default();
        at.title.get_or_insert_with(|| s.title.clone());
        at.filed |= s.filed;
        at.lossless |= s.lossless;
        let highest = top.entry(disc).or_default();
        *highest = number.max(*highest);
    }
    for (disc, highest) in top {
        for number in 1..highest {
            places.entry((disc, number)).or_default();
        }
    }
    let listed: HashMap<(u32, u32), &str> =
        list.iter().filter_map(|l| Some(((l.disc.unwrap_or(1), l.number?), l.title.as_str()))).collect();
    let same = |(at, place): (&(u32, u32), &Place)| {
        place.title.as_deref().is_none_or(|t| listed.get(at).is_some_and(|l| same_title(l, t)))
    };
    if !listed.is_empty() && places.iter().all(same) {
        for (at, title) in listed {
            places.entry(at).or_default().title.get_or_insert_with(|| title.to_owned());
        }
    }
    let have = places.values().filter(|p| p.filed).count();
    let lossless = have > 0 && places.values().all(|p| p.lossless || !p.filed);
    let missing = places.into_iter().filter(|(_, p)| !p.filed);
    let holes = missing.map(|((disc, number), p)| Hole { disc, number, title: p.title }).collect();
    Edition { id: of.release, album: of.album, have, holes, lossless }
}

impl Store {
    /// Every edition here with at least `fewest` files, and what it lacks: of all albums, or of these only.
    pub(crate) async fn filed_editions(&self, albums: Option<&[i64]>, fewest: usize) -> Result<Vec<Edition>> {
        let of = if albums.is_some() { "AND r.release_group_id IN (SELECT value FROM json_each(?1))" } else { "" };
        let sql = format!(
            "SELECT r.id AS release, r.release_group_id AS album, m.position AS disc, t.position AS number, t.title,
                    EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND c.kind = 'local' AND c.playable = 1) AS filed,
                    EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = t.recording_id AND c.kind = 'local'
                            AND c.playable = 1 AND c.lossless = 1) AS lossless
             FROM release r JOIN track t ON t.release_id = r.id JOIN medium m ON m.id = t.medium_id
             WHERE r.owned = 1 AND r.hidden = 0 AND t.position > 0 {of}
             ORDER BY r.id"
        );
        let mut asked = sqlx::query_as(audited(sql));
        if let Some(albums) = albums {
            asked = asked.bind(crate::browse::id_list(albums)?);
        }
        let songs: Vec<Printed> = asked.fetch_all(self.reader()).await?;
        let releases: Vec<i64> = songs.chunk_by(|a, b| a.release == b.release).map(|c| c[0].release).collect();
        let lists: Vec<(i64, String)> = sqlx::query_as(
            "SELECT release_id, songs FROM album_list
             WHERE songs IS NOT NULL AND release_id IN (SELECT value FROM json_each(?))",
        )
        .bind(crate::browse::id_list(&releases)?)
        .fetch_all(self.reader())
        .await?;
        let lists: HashMap<i64, String> = lists.into_iter().collect();
        let mut found = Vec::new();
        for songs in songs.chunk_by(|a, b| a.release == b.release) {
            let of = &songs[0];
            if songs.iter().filter(|s| s.filed).count() < fewest {
                continue;
            }
            let list = lists.get(&of.release).and_then(|l| serde_json::from_str::<Vec<ListedSong>>(l).ok());
            found.push(edition(of, songs, &list.unwrap_or_default()));
        }
        Ok(found)
    }

    /// The albums at least half of which is here as files, but not all: the fewest missing songs first. Of several
    /// editions the one that lacks least; none when one is whole.
    pub async fn holed_albums(&self) -> Result<Vec<HoledAlbum>> {
        let mut best: HashMap<i64, Edition> = HashMap::new();
        for one in self.filed_editions(None, FEWEST).await? {
            if best.get(&one.album).is_none_or(|b| one.holes.len() < b.holes.len()) {
                best.insert(one.album, one);
            }
        }
        let mut found: Vec<Edition> =
            best.into_values().filter(|e| !e.holes.is_empty() && e.holes.len() <= e.have).collect();
        found.sort_by_key(|e| (e.holes.len(), e.id));
        let full = |(e, album): (Edition, AlbumRow)| HoledAlbum {
            album,
            have: u32::try_from(e.have).unwrap_or(u32::MAX),
            holes: e.holes,
        };
        Ok(self.with_albums(found, |e| e.id).await?.into_iter().map(full).collect())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use chorus_domain::audio::Codec;
    use chorus_domain::id::Id;

    use super::*;
    use crate::testutil::{add_file, file, store};

    async fn album(store: &Store, name: &str, numbers: &[u32]) -> i64 {
        for n in numbers {
            let mut song = file(&format!("Sync/{name}/{n}.opus"), &format!("Song {n}"), *n, Codec::Opus);
            song.tags.album = name.into();
            add_file(store, &song).await;
        }
        let sql = "SELECT release_id FROM release_alias WHERE text = ?";
        sqlx::query_scalar(sql).bind(name).fetch_one(store.reader()).await.unwrap()
    }

    #[tokio::test]
    async fn an_album_says_which_songs_it_lacks() {
        let (store, _dir) = store().await;
        album(&store, "Whole", &[1, 2, 3, 4]).await;
        album(&store, "Picked", &[2, 9]).await;
        album(&store, "Mostly missing", &[1, 2, 12]).await;
        album(&store, "Two gone", &[1, 3, 5]).await;
        let tail = album(&store, "Tail gone", &[1, 2, 3]).await;
        let other = album(&store, "Another edition", &[1, 2, 3]).await;
        let list = |first: &str| {
            let song =
                |n: u32, title: &str| ListedSong { number: Some(n), title: title.into(), ..ListedSong::default() };
            vec![song(1, first), song(2, "Song 2"), song(3, "Song 3"), song(4, "The Last")]
        };
        let mut tx = store.write().await.unwrap();
        tx.put_album_list(Id::from_raw(tail), Some(("x", "1", &list("Song 1")))).await.unwrap();
        tx.put_album_list(Id::from_raw(other), Some(("x", "2", &list("Something else")))).await.unwrap();
        tx.commit().await.unwrap();

        let found = store.holed_albums().await.unwrap();
        let said: Vec<_> = found
            .iter()
            .map(|a| {
                let holes: Vec<_> = a.holes.iter().map(|h| (h.number, h.title.as_deref())).collect();
                (a.album.name.as_str(), a.have, holes)
            })
            .collect();
        assert_eq!(said, [("Tail gone", 3, vec![(4, Some("The Last"))]), ("Two gone", 3, vec![(2, None), (4, None)])]);
        let discs: HashSet<u32> = found.iter().flat_map(|a| &a.holes).map(|h| h.disc).collect();
        assert_eq!(discs, HashSet::from([1]));
    }
}
