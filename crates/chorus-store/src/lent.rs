//! Songs of an album that stand on another release here [G-480]: a single came out first and was kept, then
//! the album; the song is one recording with one track, and the album had a hole in its place. The album's
//! kept list (`album_list`) says which songs it has; each it lacks that is here on another release of the same
//! artist is lent to it (`lent_song`): shown, played and downloaded with it, and still the single's.
//!
//! * The song must be surely the listed one: the same title and version, and lengths that agree.
//! * The list must be of the edition here: each numbered song stands where the list has it.
//! * Of several, one with a file is lent before one that only streams.

use std::collections::{BTreeMap, HashMap, HashSet};

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::{Release, Track};
use chorus_domain::id::{Id, Uid};
use chorus_domain::title::Title;
use sqlx::sqlite::SqliteConnection;

use crate::album_list::{ListedSong, SAME_SONG_MS, same_title};
use crate::{Result, Store};

/// A song of another release in its place on an album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LentSong {
    pub disc: u32,
    pub number: u32,
    pub track: Uid<Track>,
}

/// Where a song is lent: release, disc, number.
type Place = (i64, i64, i64);

#[derive(sqlx::FromRow)]
struct Song {
    track: i64,
    recording: i64,
    release: i64,
    disc: i64,
    number: Option<i64>,
    title: String,
    ms: Option<i64>,
    artist: Option<i64>,
    filed: bool,
    playable: bool,
}

/// The songs of `list` that `here` lacks, each with the track of `others` that is it.
fn lent<'a>(
    here: &[&Song],
    list: &[ListedSong],
    others: &HashMap<(i64, String), Vec<&'a Song>>,
) -> Vec<(i64, i64, &'a Song)> {
    let Some(artist) = here.iter().find_map(|s| s.artist) else { return Vec::new() };
    let listed: BTreeMap<(i64, i64), &ListedSong> =
        list.iter().filter_map(|l| Some(((i64::from(l.disc.unwrap_or(1)), i64::from(l.number?)), l))).collect();
    let numbered = || here.iter().filter_map(|s| Some(((s.disc, s.number?), *s)));
    if !numbered().all(|(at, s)| listed.get(&at).is_some_and(|l| same_title(&l.title, &s.title))) {
        return Vec::new();
    }
    let taken: HashSet<(i64, i64)> = numbered().map(|(at, _)| at).collect();
    let mut used: HashSet<i64> = here.iter().map(|s| s.recording).collect();
    let mut out = Vec::new();
    for (&(disc, number), l) in &listed {
        if disc < 1
            || number < 1
            || taken.contains(&(disc, number))
            || here.iter().any(|s| same_title(&s.title, &l.title))
        {
            continue;
        }
        let Some(ms) = l.ms else { continue };
        let close = |s: &Song| s.ms.and_then(|x| u64::try_from(x).ok()).is_some_and(|x| x.abs_diff(ms) <= SAME_SONG_MS);
        let found = others
            .get(&(artist, core(&l.title)))
            .into_iter()
            .flatten()
            .filter(|s| !used.contains(&s.recording) && same_title(&s.title, &l.title) && close(s))
            .min_by_key(|s| (!s.filed, s.track));
        if let Some(s) = found {
            used.insert(s.recording);
            out.push((disc, number, *s));
        }
    }
    out
}

fn core(title: &str) -> String {
    Title::parse(title).core_key().into_string()
}

/// What every album should be lent now.
async fn wanted(conn: &mut SqliteConnection) -> Result<BTreeMap<Place, i64>> {
    let lists: Vec<(i64, String)> = sqlx::query_as(
        "SELECT a.release_id, a.songs FROM album_list a JOIN release r ON r.id = a.release_id
          WHERE a.songs IS NOT NULL AND r.hidden = 0
            AND json_array_length(a.songs) > (SELECT COUNT(*) FROM track t WHERE t.release_id = r.id)",
    )
    .fetch_all(&mut *conn)
    .await?;
    if lists.is_empty() {
        return Ok(BTreeMap::new());
    }
    let songs: Vec<Song> = sqlx::query_as(
        "SELECT t.id AS track, t.recording_id AS recording, t.release_id AS release, m.position AS disc,
                t.position AS number, t.title, ifnull(rec.duration_ms, t.duration_ms) AS ms, p.artist_id AS artist,
                EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.playable = 1 AND c.kind = 'local') AS filed,
                EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.playable = 1) AS playable
           FROM track t JOIN medium m ON m.id = t.medium_id JOIN recording rec ON rec.id = t.recording_id
           JOIN release r ON r.id = t.release_id
           LEFT JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
          WHERE rec.hidden = 0 AND r.hidden = 0
          ORDER BY t.id",
    )
    .fetch_all(conn)
    .await?;
    let mut on: HashMap<i64, Vec<&Song>> = HashMap::new();
    let mut by_name: HashMap<(i64, String), Vec<&Song>> = HashMap::new();
    for s in &songs {
        on.entry(s.release).or_default().push(s);
        if let Some(artist) = s.artist.filter(|_| s.playable) {
            by_name.entry((artist, core(&s.title))).or_default().push(s);
        }
    }
    let mut out = BTreeMap::new();
    for (release, list) in lists {
        let Ok(list) = serde_json::from_str::<Vec<ListedSong>>(&list) else { continue };
        let here = on.get(&release).map(Vec::as_slice).unwrap_or_default();
        for (disc, number, song) in lent(here, &list, &by_name) {
            out.insert((release, disc, number), song.track);
        }
    }
    Ok(out)
}

async fn kept(conn: &mut SqliteConnection) -> Result<BTreeMap<Place, i64>> {
    let rows: Vec<(i64, i64, i64, i64)> =
        sqlx::query_as("SELECT release_id, disc, number, track_id FROM lent_song").fetch_all(conn).await?;
    Ok(rows.into_iter().map(|(r, d, n, t)| ((r, d, n), t)).collect())
}

impl Store {
    /// Lend every album the songs it lacks that stand on another release here. Returns how many albums changed.
    pub async fn lend_songs(&self) -> Result<usize> {
        let differs = {
            let mut conn = self.reader().acquire().await?;
            wanted(&mut conn).await? != kept(&mut conn).await?
        };
        // Nearly always nothing changed: the writer isn't held to find that out.
        if !differs {
            return Ok(0);
        }
        let mut tx = self.write().await?;
        let (want, had) = (wanted(tx.conn()).await?, kept(tx.conn()).await?);
        let mut changed = HashSet::new();
        for (at, _) in had.iter().filter(|(at, track)| want.get(at) != Some(track)) {
            sqlx::query("DELETE FROM lent_song WHERE release_id = ? AND disc = ? AND number = ?")
                .bind(at.0)
                .bind(at.1)
                .bind(at.2)
                .execute(tx.conn())
                .await?;
            changed.insert(at.0);
        }
        for (at, track) in want.iter().filter(|(at, track)| had.get(at) != Some(track)) {
            sqlx::query("INSERT INTO lent_song (release_id, disc, number, track_id) VALUES (?, ?, ?, ?)")
                .bind(at.0)
                .bind(at.1)
                .bind(at.2)
                .bind(track)
                .execute(tx.conn())
                .await?;
            changed.insert(at.0);
        }
        for release in &changed {
            let there: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM release WHERE id = ?)")
                .bind(release)
                .fetch_one(tx.conn())
                .await?;
            if there {
                tx.record(Change::Release { id: Id::from_raw(*release), op: Op::Upsert });
            }
        }
        tx.commit().await?;
        Ok(changed.len())
    }

    /// The songs these editions are lent, in the album's order. Only tracks that are still there and shown.
    pub async fn lent_songs(&self, releases: &[Id<Release>]) -> Result<HashMap<Id<Release>, Vec<LentSong>>> {
        let ids = crate::browse::id_list(&releases.iter().map(|r| r.raw()).collect::<Vec<_>>())?;
        let rows: Vec<(i64, i64, i64, String)> = sqlx::query_as(
            "SELECT l.release_id, l.disc, l.number, t.uuid FROM lent_song l JOIN track t ON t.id = l.track_id
               JOIN recording rec ON rec.id = t.recording_id JOIN release r ON r.id = t.release_id
              WHERE l.release_id IN (SELECT value FROM json_each(?)) AND rec.hidden = 0 AND r.hidden = 0
              ORDER BY l.release_id, l.disc, l.number",
        )
        .bind(ids)
        .fetch_all(self.reader())
        .await?;
        let mut out: HashMap<Id<Release>, Vec<LentSong>> = HashMap::new();
        for (release, disc, number, track) in rows {
            let (Ok(disc), Ok(number)) = (u32::try_from(disc), u32::try_from(number)) else { continue };
            let track = crate::browse::uid_of("track", track)?;
            out.entry(Id::from_raw(release)).or_default().push(LentSong { disc, number, track });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, artist, file, store};

    /// The owner's report (2026-12-23): the single was kept, the album came later without it.
    async fn single_and_album(listed_ms: u64) -> (Store, tempfile::TempDir, Id<Release>, String) {
        let (store, dir) = store().await;
        for (album, title, n) in [("Marea", "Marea", 1), ("Puerto", "Faro", 1), ("Puerto", "Niebla", 3)] {
            let mut f = file(&format!("{album}/{n}.opus"), title, n, Codec::Opus);
            f.tags.album = album.into();
            f.tags.artists = vec![artist("Los Faroles")];
            f.tags.album_artists = vec![artist("Los Faroles")];
            f.duration = Some(chorus_domain::time::DurationMs(200_000));
            add_file(&store, &f).await;
        }
        let find = "SELECT release_id FROM release_alias WHERE text = 'Puerto'";
        let album = Id::from_raw(sqlx::query_scalar(find).fetch_one(store.reader()).await.unwrap());
        let single = "SELECT t.uuid FROM track t WHERE t.title = 'Marea'";
        let track: String = sqlx::query_scalar(single).fetch_one(store.reader()).await.unwrap();
        let song = |n: u32, title: &str, ms| ListedSong {
            disc: Some(1),
            number: Some(n),
            title: title.into(),
            ms: Some(ms),
            ..ListedSong::default()
        };
        let list = [song(1, "Faro", 200_000), song(2, "Marea", listed_ms), song(3, "Niebla", 200_000)];
        let mut tx = store.write().await.unwrap();
        tx.put_album_list(album, Some(("musicbrainz", "x", list.as_slice()))).await.unwrap();
        tx.commit().await.unwrap();
        (store, dir, album, track)
    }

    #[tokio::test]
    async fn an_album_is_lent_the_song_that_stands_on_its_single() {
        let (store, _dir, album, track) = single_and_album(201_000).await;
        assert_eq!(store.lend_songs().await.unwrap(), 1);
        let lent = store.lent_songs(&[album]).await.unwrap().remove(&album).unwrap();
        assert_eq!(lent.len(), 1);
        assert_eq!((lent[0].disc, lent[0].number, lent[0].track.to_string()), (1, 2, track));
        assert_eq!(store.lend_songs().await.unwrap(), 0, "nothing to do again");
        // The album has the song itself now.
        let mut f = file("Puerto/2.opus", "Marea", 2, Codec::Opus);
        f.tags.album = "Puerto".into();
        f.tags.artists = vec![artist("Los Faroles")];
        f.tags.album_artists = vec![artist("Los Faroles")];
        add_file(&store, &f).await;
        assert_eq!(store.lend_songs().await.unwrap(), 1);
        assert!(store.lent_songs(&[album]).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_song_of_another_length_is_not_lent() {
        let (store, _dir, album, _) = single_and_album(320_000).await;
        assert_eq!(store.lend_songs().await.unwrap(), 0);
        assert!(store.lent_songs(&[album]).await.unwrap().is_empty());
    }
}
