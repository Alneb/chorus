//! Every genre with its songs and albums, whole: the list of genres and what a device keeps of them (GENRES.md).
//! One read of `track_genre`, which works out each song's genres from every source's words: asked once for the
//! counts, once for the songs and once for the albums it took 3 s of a large library.

use std::collections::{HashMap, HashSet};

use chorus_domain::entity::Genre;
use chorus_domain::id::{Id, ReleaseUid, TrackUid};

use crate::browse::{u32_of, uid_of};
use crate::{GenreRow, Result, Store};

/// A genre with what [`Store::genre_tracks`] and [`Store::genre_albums`] list of it, whole.
#[derive(Debug, Clone)]
pub struct GenreContents {
    pub genre: GenreRow,
    pub tracks: Vec<TrackUid>,
    pub albums: Vec<ReleaseUid>,
}

/// A song with a genre: its place in the list of songs, and its edition's in the list of albums.
#[derive(sqlx::FromRow)]
struct Held {
    genre: i64,
    id: i64,
    track: String,
    song: i64,
    album: i64,
    release: i64,
    edition: String,
    shelf: i64,
    plays: bool,
    /// It has a file of its own here.
    filed: bool,
}

const HELD: &str = "WITH own AS MATERIALIZED (
       SELECT t.id, t.uuid AS track, t.recording_id AS song, r.release_group_id AS album, r.id AS release, r.uuid AS edition,
              rec.hidden = 0 AND rec.owned = 1
                AND EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND c.playable = 1) AS plays,
              EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.kind = 'local') AS filed,
              row_number() OVER (ORDER BY t.release_id, m.position, t.position IS NULL, t.position, t.id) AS place,
              dense_rank() OVER (ORDER BY ifnull(ra.sorts_as, ra.text) COLLATE NOCASE, r.id) AS shelf
         FROM release r
         JOIN track t ON t.release_id = r.id
         JOIN medium m ON m.id = t.medium_id
         JOIN recording rec ON rec.id = t.recording_id
         JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
        WHERE r.hidden = 0 AND r.owned = 1)
     SELECT DISTINCT tg.genre_id AS genre, o.id, o.place, o.track, o.song, o.album, o.release, o.edition, o.shelf, o.plays, o.filed
       FROM own o CROSS JOIN track_genre tg ON tg.track_id = o.id
      ORDER BY tg.genre_id, o.place";

fn contents(id: Id<Genre>, uid: String, name: String, held: &[Held]) -> Result<GenreContents> {
    let playing = || held.iter().filter(|h| h.plays);
    // A song of several editions of an album stands there once, as on the genre's page (`owned_in_order`).
    let mut songs: HashMap<(i64, i64), &Held> = HashMap::new();
    for h in playing() {
        let best = songs.entry((h.song, h.album)).or_insert(h);
        if (h.filed, best.id) > (best.filed, h.id) {
            *best = h;
        }
    }
    let albums: HashSet<_> = playing().map(|h| h.release).collect();
    let mut shelf: Vec<_> = held.iter().map(|h| (h.shelf, &h.edition)).collect();
    shelf.sort_unstable();
    shelf.dedup();
    let count = |n: usize| u32_of(i64::try_from(n).unwrap_or(i64::MAX));
    Ok(GenreContents {
        genre: GenreRow {
            id,
            uid: uid_of("genre", uid)?,
            name,
            songs: count(songs.len()),
            albums: count(albums.len()),
        },
        tracks: playing()
            .filter(|h| songs.get(&(h.song, h.album)).is_some_and(|best| best.id == h.id))
            .map(|h| uid_of("track", h.track.clone()))
            .collect::<Result<_>>()?,
        albums: shelf.into_iter().map(|(_, e)| uid_of("release", e.clone())).collect::<Result<_>>()?,
    })
}

/// What the genres of the songs rest on: another one whenever a genre, a song's words for it or the library changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct GenreStamp {
    library: i64,
    /// Edits by hand.
    edits: i64,
    tags: i64,
    newest_tag: i64,
    words: i64,
}

impl Store {
    /// The [`GenreStamp`] as of now: a thousandth of the time [`Self::genre_contents`] takes.
    pub async fn genre_stamp(&self) -> Result<GenreStamp> {
        Ok(sqlx::query_as(
            "SELECT ifnull((SELECT seq FROM change WHERE entity IN ('artist', 'release', 'recording', 'assets')
                             ORDER BY seq DESC LIMIT 1), 0) AS library,
                    ifnull((SELECT max(id) FROM event), 0) AS edits,
                    (SELECT count(*) FROM entity_tag) AS tags,
                    ifnull((SELECT max(id) FROM entity_tag), 0) AS newest_tag,
                    (SELECT count(*) FROM tag_genre) AS words",
        )
        .fetch_one(self.reader())
        .await?)
    }

    /// Every genre some song here has, by name, with its songs album by album and its albums by title. Hidden genres
    /// and hidden songs are left out.
    pub async fn genre_contents(&self) -> Result<Vec<GenreContents>> {
        let held: Vec<Held> = sqlx::query_as(HELD).fetch_all(self.reader()).await?;
        let named: Vec<(i64, String, String)> =
            sqlx::query_as("SELECT id, uuid, name FROM genre WHERE hidden = 0 ORDER BY name COLLATE NOCASE, id")
                .fetch_all(self.reader())
                .await?;
        let mut all = Vec::new();
        for (id, uid, name) in named {
            let from = held.partition_point(|h| h.genre < id);
            let to = held.partition_point(|h| h.genre <= id);
            let of = held.get(from..to).unwrap_or_default();
            if of.iter().any(|h| h.plays) {
                all.push(contents(Id::from_raw(id), uid, name, of)?);
            }
        }
        Ok(all)
    }

    /// Those genres, with only how much of the library has them.
    pub async fn genres(&self) -> Result<Vec<GenreRow>> {
        Ok(self.genre_contents().await?.into_iter().map(|g| g.genre).collect())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use crate::testutil::{add_file, file, store};

    /// What a device keeps of a genre is what the genre's own pages list, in their order.
    #[tokio::test]
    async fn a_genre_whole_is_what_its_pages_list() {
        let (store, _dir) = store().await;
        for (n, album, genres) in
            [(2, "Untrue", vec!["Dubstep"]), (1, "Untrue", vec!["Dubstep", "Ambient"]), (1, "Burial", vec!["Dubstep"])]
        {
            let mut f = file(&format!("Sync/Burial/{album}/{n}.opus"), &format!("{album} {n}"), n, Codec::Opus);
            f.tags.album = album.to_owned();
            f.tags.genres = genres.into_iter().map(str::to_owned).collect();
            add_file(&store, &f).await;
        }
        let all = store.genre_contents().await.unwrap();
        let counts: Vec<_> = all.iter().map(|g| (g.genre.name.as_str(), g.genre.songs, g.genre.albums)).collect();
        assert_eq!(counts, [("Ambient", 1, 1), ("Dubstep", 3, 2)]);
        for g in &all {
            let songs = store.genre_tracks(g.genre.id, 50, 0).await.unwrap();
            assert_eq!(g.tracks, songs.iter().map(|t| t.uid).collect::<Vec<_>>());
            let albums = store.genre_albums(g.genre.id, 50, 0).await.unwrap();
            assert_eq!(g.albums, albums.iter().map(|a| a.uid).collect::<Vec<_>>());
        }
    }
}
