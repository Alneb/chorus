//! Songs an album has that are here on another release only [G-480]: a single came first and was kept, then the
//! album. It is one recording with one file, and the album had a hole in its place. The album's kept list
//! (`album_list`) says which songs it has; each it lacks that is here gets its own track on the album
//! (`track.listed`), of the same recording, so it plays, downloads and is marked as the single's does.
//!
//! * The song must be surely the listed one: same first artist, title and version, lengths that agree. One that
//!   differs (another mix, a live take) is another recording and is not put there.
//! * The list must be of the edition here: each numbered song stands where the list has it.
//! * Of several recordings, one with a file goes before one that only streams.

use std::collections::{BTreeMap, HashMap, HashSet};

use chorus_domain::change::{Change, Op};
use chorus_domain::id::Id;
use chorus_domain::title::{RecordingVersion, Title};
use sqlx::sqlite::SqliteConnection;

use crate::album_list::{ListedSong, SAME_SONG_MS};
use crate::{Result, Store};

/// Where a song belongs: release, disc, number.
type Place = (i64, i64, i64);

/// A title as songs are compared by it, read once: every song of the library is looked at after each scan.
#[derive(PartialEq, Eq)]
struct Name {
    core: String,
    version: RecordingVersion,
}

impl From<String> for Name {
    fn from(title: String) -> Self {
        let title = Title::parse(&title);
        Self { version: title.version(), core: title.core_key().into_string() }
    }
}

#[derive(sqlx::FromRow)]
struct Song {
    track: i64,
    recording: i64,
    release: i64,
    disc: i64,
    number: Option<i64>,
    #[sqlx(try_from = "String")]
    title: Name,
    ms: Option<i64>,
    artist: Option<i64>,
    filed: bool,
    playable: bool,
}

/// The songs that play, by first artist and title.
type Named<'a> = HashMap<i64, HashMap<&'a str, Vec<&'a Song>>>;

/// The songs of `list` that `here` lacks, each with the track of `others` that is it.
fn missing<'a>(here: &[&Song], list: &[ListedSong], others: &Named<'a>) -> Vec<(i64, i64, &'a Song)> {
    let Some(artist) = here.iter().find_map(|s| s.artist) else { return Vec::new() };
    let listed: BTreeMap<(i64, i64), (Name, Option<u64>)> = list
        .iter()
        .filter_map(|l| {
            let at = (i64::from(l.disc.unwrap_or(1)), i64::from(l.number?));
            Some((at, (Name::from(l.title.clone()), l.ms)))
        })
        .collect();
    let numbered = || here.iter().filter_map(|s| Some(((s.disc, s.number?), *s)));
    if !numbered().all(|(at, s)| listed.get(&at).is_some_and(|(name, _)| *name == s.title)) {
        return Vec::new();
    }
    let taken: HashSet<(i64, i64)> = numbered().map(|(at, _)| at).collect();
    let mut used: HashSet<i64> = here.iter().map(|s| s.recording).collect();
    let mut out = Vec::new();
    for (&(disc, number), (name, ms)) in &listed {
        if disc < 1 || number < 1 || taken.contains(&(disc, number)) || here.iter().any(|s| s.title == *name) {
            continue;
        }
        let Some(ms) = *ms else { continue };
        let close = |s: &Song| s.ms.and_then(|x| u64::try_from(x).ok()).is_some_and(|x| x.abs_diff(ms) <= SAME_SONG_MS);
        let found = others
            .get(&artist)
            .and_then(|named| named.get(name.core.as_str()))
            .into_iter()
            .flatten()
            .filter(|s| !used.contains(&s.recording) && s.title == *name && close(s))
            .min_by_key(|s| (!s.filed, s.track));
        if let Some(s) = found {
            used.insert(s.recording);
            out.push((disc, number, *s));
        }
    }
    out
}

/// The songs each album lacks and could have.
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
                ifnull(c.filed, 0) AS filed, c.recording_id IS NOT NULL AS playable
           FROM track t JOIN medium m ON m.id = t.medium_id JOIN recording rec ON rec.id = t.recording_id
           JOIN release r ON r.id = t.release_id
           LEFT JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
           LEFT JOIN (SELECT recording_id, MAX(kind = 'local') AS filed FROM copy WHERE playable = 1 GROUP BY recording_id) c
             ON c.recording_id = t.recording_id
          WHERE rec.hidden = 0 AND r.hidden = 0
          ORDER BY t.id",
    )
    .fetch_all(conn)
    .await?;
    let mut on: HashMap<i64, Vec<&Song>> = HashMap::new();
    let mut by_name = Named::new();
    for s in &songs {
        on.entry(s.release).or_default().push(s);
        if let Some(artist) = s.artist.filter(|_| s.playable) {
            by_name.entry(artist).or_default().entry(&s.title.core).or_default().push(s);
        }
    }
    let mut out = BTreeMap::new();
    for (release, list) in lists {
        let Ok(list) = serde_json::from_str::<Vec<ListedSong>>(&list) else { continue };
        let here = on.get(&release).map(Vec::as_slice).unwrap_or_default();
        for (disc, number, song) in missing(here, &list, &by_name) {
            out.insert((release, disc, number), song.track);
        }
    }
    Ok(out)
}

impl Store {
    /// Give every album a track of the songs it lacks that are here on another release. Returns how many it gave.
    pub async fn place_listed_songs(&self) -> Result<usize> {
        let any = {
            let mut conn = self.reader().acquire().await?;
            !wanted(&mut conn).await?.is_empty()
        };
        // Nearly always nothing is missing: the writer isn't held to find that out.
        if !any {
            return Ok(0);
        }
        let mut tx = self.write().await?;
        let want = wanted(tx.conn()).await?;
        for ((release, disc, number), track) in &want {
            sqlx::query(
                "INSERT INTO medium (release_id, position) VALUES (?, ?) ON CONFLICT (release_id, position) DO NOTHING",
            )
            .bind(release)
            .bind(disc)
            .execute(tx.conn())
            .await?;
            let recording: i64 = sqlx::query_scalar(
                "INSERT INTO track (uuid, release_id, medium_id, recording_id, position, number, title, credit_id, duration_ms, listed)
                 SELECT ?1, ?2, m.id, t.recording_id, ?4, ?4, t.title, t.credit_id, t.duration_ms, 1
                   FROM track t JOIN medium m ON m.release_id = ?2 AND m.position = ?3 WHERE t.id = ?5
                 RETURNING recording_id",
            )
            .bind(crate::library::public_id())
            .bind(release)
            .bind(disc)
            .bind(number)
            .bind(track)
            .fetch_one(tx.conn())
            .await?;
            tx.record(Change::Release { id: Id::from_raw(*release), op: Op::Upsert });
            tx.record(Change::Recording { id: Id::from_raw(recording), op: Op::Upsert });
        }
        tx.commit().await?;
        Ok(want.len())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::copy_rule::Network;
    use chorus_domain::entity::Release;

    use super::*;
    use crate::testutil::{add_file, artist, file, store};

    fn song(album: &str, title: &str, n: u32) -> crate::NewLocalFile {
        let mut f = file(&format!("{album}/{n}.opus"), title, n, Codec::Opus);
        f.tags.album = album.into();
        f.tags.artists = vec![artist("Los Faroles")];
        f.tags.album_artists = vec![artist("Los Faroles")];
        f.duration = Some(chorus_domain::time::DurationMs(200_000));
        f
    }

    /// The owner's report (2026-12-23): the single was kept, the album came later without it.
    async fn single_and_album(listed_ms: u64) -> (Store, tempfile::TempDir, Id<Release>) {
        let (store, dir) = store().await;
        for (album, title, n) in [("Marea", "Marea", 1), ("Puerto", "Faro", 1), ("Puerto", "Niebla", 3)] {
            add_file(&store, &song(album, title, n)).await;
        }
        let find = "SELECT release_id FROM release_alias WHERE text = 'Puerto'";
        let album = Id::from_raw(sqlx::query_scalar(find).fetch_one(store.reader()).await.unwrap());
        let listed = |n: u32, title: &str, ms| ListedSong {
            disc: Some(1),
            number: Some(n),
            title: title.into(),
            ms: Some(ms),
            ..ListedSong::default()
        };
        let list = [listed(1, "Faro", 200_000), listed(2, "Marea", listed_ms), listed(3, "Niebla", 200_000)];
        let mut tx = store.write().await.unwrap();
        tx.put_album_list(album, Some(("musicbrainz", "x", list.as_slice()))).await.unwrap();
        tx.commit().await.unwrap();
        (store, dir, album)
    }

    async fn settle(store: &Store) {
        let mut tx = store.write().await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn the_single_and_the_album_play_one_file() {
        let (store, _dir, album) = single_and_album(201_000).await;
        assert_eq!(store.place_listed_songs().await.unwrap(), 1);
        assert_eq!(store.place_listed_songs().await.unwrap(), 0, "once");
        settle(&store).await;
        let mut tx = store.write().await.unwrap();
        let rows = tx.rows_to_number(album.raw()).await.unwrap();
        assert!(rows.iter().all(|r| !r.loose), "a song the list placed is no stream to be moved or replaced");
        drop(tx);
        let songs = store.album_tracks(album).await.unwrap();
        let printed: Vec<_> = songs.iter().map(|t| (t.number, t.title.as_str())).collect();
        assert_eq!(printed, [(Some(1), "Faro"), (Some(2), "Marea"), (Some(3), "Niebla")]);
        let chosen = store.playable_tracks(&[songs[1].recording]).await.unwrap().remove(&songs[1].recording).unwrap();
        assert_eq!(chosen.id, songs[1].id, "the album stands for the song, before the single");
        let other = "SELECT id FROM track WHERE recording_id = ?1 AND listed = 0";
        let single = sqlx::query_scalar(other).bind(songs[1].recording.raw()).fetch_one(store.reader()).await;
        let single = Id::<chorus_domain::entity::Track>::from_raw(single.unwrap());
        let from = async |id| store.best_source(id, None, Network::Any).await.unwrap();
        assert_eq!(from(songs[1].id).await, from(single).await);
        assert!(from(single).await.is_some());
        assert_eq!(store.holed_albums().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn a_song_that_differs_keeps_its_own_file() {
        let (store, _dir, album) = single_and_album(320_000).await;
        assert_eq!(store.place_listed_songs().await.unwrap(), 0);
        assert_eq!(store.album_tracks(album).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn it_goes_with_the_last_file_of_the_song() {
        let (store, _dir, album) = single_and_album(201_000).await;
        store.place_listed_songs().await.unwrap();
        let gone =
            "UPDATE copy SET status = 'missing' WHERE file_id IN (SELECT id FROM file WHERE path = 'Marea/1.opus')";
        let mut tx = store.write().await.unwrap();
        sqlx::query(gone).execute(tx.conn()).await.unwrap();
        tx.commit().await.unwrap();
        settle(&store).await;
        assert!(store.album_tracks(album).await.unwrap().iter().all(|t| t.title != "Marea"));
    }
}
