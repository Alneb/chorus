//! Tracks that stand at another song's place. A download made while only an album's first singles were out
//! numbers them "1" and "2"; the album that came out later has them at 2 and 5. The files then share one
//! release, with two songs at its places 1 and 2, and each of the singles twice.
//!
//! A place holds one song. So where two are, and one of them has a place of its own on the same album, that
//! one is misplaced; and what it leaves may show the next.

use std::collections::{HashMap, HashSet};

use chorus_domain::title::Title;
use sqlx::sqlite::SqliteConnection;

use crate::Result;

/// A track by its release and recording.
type TrackKey = (i64, i64);

/// A numbered track of a release.
struct Placed {
    recording: i64,
    at: (i64, i64),
    /// Its title's core.
    song: String,
}

/// The recordings at another song's place on this release.
fn misplaced_on(tracks: &[Placed]) -> HashSet<i64> {
    let mut found: HashSet<i64> = HashSet::new();
    loop {
        let stands = |t: &&Placed| !found.contains(&t.recording);
        let elsewhere = |t: &Placed| tracks.iter().filter(stands).any(|o| o.song == t.song && o.at != t.at);
        let of_another =
            |t: &Placed| tracks.iter().filter(stands).any(|o| o.at == t.at && o.song != t.song && !elsewhere(o));
        let next: Vec<i64> =
            tracks.iter().filter(stands).filter(|t| elsewhere(t) && of_another(t)).map(|t| t.recording).collect();
        if next.is_empty() {
            return found;
        }
        found.extend(next);
    }
}

/// Every misplaced track; `only`: of the releases these recordings (ids in JSON) are on. Only the releases with two
/// songs at one place are read whole.
pub(crate) async fn misplaced(conn: &mut SqliteConnection, only: Option<&str>) -> Result<HashSet<TrackKey>> {
    // A stream placed under the writer asks for a few songs: the whole library isn't read for them.
    let those = if only.is_some() {
        "AND release_id IN (SELECT release_id FROM track WHERE recording_id IN (SELECT value FROM json_each(?1)))"
    } else {
        ""
    };
    let sql = format!(
        "SELECT t.release_id, t.recording_id, m.position, t.position, n.text
           FROM track t JOIN medium m ON m.id = t.medium_id
           JOIN recording_alias n ON n.recording_id = t.recording_id AND n.is_primary = 1
          WHERE t.position IS NOT NULL AND t.release_id IN
            (SELECT release_id FROM track WHERE position IS NOT NULL {those}
              GROUP BY medium_id, position HAVING COUNT(DISTINCT recording_id) > 1)"
    );
    let read = sqlx::query_as(sqlx::AssertSqlSafe(sql));
    let rows: Vec<(i64, i64, i64, i64, String)> =
        if only.is_some() { read.bind(only) } else { read }.fetch_all(conn).await?;
    let mut releases: HashMap<i64, Vec<Placed>> = HashMap::new();
    for (release, recording, disc, number, title) in rows {
        let song = Title::parse(&title).core_key().into_string();
        releases.entry(release).or_default().push(Placed { recording, at: (disc, number), song });
    }
    Ok(releases.iter().flat_map(|(r, tracks)| misplaced_on(tracks).into_iter().map(move |t| (*r, t))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identify::tests::{count, identify, kate};
    use crate::testutil::{add_file, store};

    fn found(tracks: &[(i64, i64, &str)]) -> Vec<i64> {
        let placed = |(recording, number, song): &(i64, i64, &str)| Placed {
            recording: *recording,
            at: (1, *number),
            song: (*song).to_owned(),
        };
        let mut found: Vec<i64> = misplaced_on(&tracks.iter().map(placed).collect::<Vec<_>>()).into_iter().collect();
        found.sort_unstable();
        found
    }

    #[test]
    fn a_song_at_anothers_place_that_has_its_own_is_misplaced() {
        // The album, and two of its singles as they were numbered before it was out.
        let album = [(1, 1, "harbour"), (2, 2, "marea"), (3, 3, "niebla"), (4, 5, "faro")];
        let early = [(11, 1, "marea"), (12, 2, "faro")];
        assert_eq!(found(&[&album[..], &early[..]].concat()), [11, 12]);
        assert_eq!(found(&album), Vec::<i64>::new());
        // Two editions in one row, each with an order of its own: nobody can tell which is right.
        assert_eq!(found(&[(1, 1, "a"), (2, 2, "b"), (3, 1, "b"), (4, 2, "a")]), Vec::<i64>::new());
        // Two songs called alike are two, each at its place.
        assert_eq!(found(&[(1, 1, "untitled"), (2, 2, "untitled")]), Vec::<i64>::new());
        // Another take at the same place isn't on the album twice.
        assert_eq!(found(&[(1, 1, "marea"), (2, 1, "marea at sea")]), Vec::<i64>::new());
    }

    /// Two files of an album's singles, numbered 1 and 2 before the album was out.
    #[tokio::test]
    async fn a_single_numbered_before_its_album_joins_the_albums_track() {
        let (store, _dir) = store().await;
        let add = async |path: &str, number: u32, title: &str, ms: u64| {
            let mut f = kate(path, "Harbour", title, ms);
            f.tags.track = Some(number);
            add_file(&store, &f).await;
        };
        // The early files came first, so theirs are the older rows.
        add("Early/01.opus", 1, "Marea", 308_354).await;
        add("Early/02.opus", 2, "Faro", 376_914).await;
        for (n, title, ms) in
            [(1, "Harbour", 282_054), (2, "Marea", 308_400), (3, "Niebla", 383_074), (4, "Faro", 377_000)]
        {
            add(&format!("Album/0{n}.opus"), n, title, ms).await;
        }
        assert_eq!(identify(&store).await.recordings_merged, 2);
        let at: Vec<(i64, String)> = sqlx::query_as("SELECT position, title FROM track ORDER BY position")
            .fetch_all(store.reader())
            .await
            .unwrap();
        let at: Vec<(i64, &str)> = at.iter().map(|(n, t)| (*n, t.as_str())).collect();
        assert_eq!(at, [(1, "Harbour"), (2, "Marea"), (3, "Niebla"), (4, "Faro")]);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM copy").await, 6, "no file is lost");
        assert_eq!(identify(&store).await.recordings_merged, 0);
    }
}
