//! Artists that are there twice, because two sources write their name differently (rules in
//! `chorus_domain::same_artist`). They are joined before the songs are judged: a song of "Joaquin" and the
//! same one of "Joaquín" are one only once the two are one artist.

use std::collections::{HashMap, HashSet};

use chorus_domain::same_artist::{ArtistFacts, judge_artists, loose_name, tells_an_album, words_of};
use chorus_domain::title::Title;
use chorus_metadata::rules::Verdict;
use serde::Deserialize;
use sqlx::sqlite::SqliteConnection;

use crate::Result;
use crate::identify::{Read, linked_mbids};
use crate::identify_pairs::{Candidate, judge_buckets};

/// An artist, and what decides which of two rows stays.
#[derive(Default)]
pub(crate) struct Known {
    pub(crate) facts: ArtistFacts,
    has_mbid: bool,
    owned: bool,
}

impl Known {
    /// The one MusicBrainz knows, then the one of the files, then the one with more songs.
    pub(crate) fn rank(&self) -> (bool, bool, usize) {
        (self.has_mbid, self.owned, self.facts.songs.len())
    }

    /// MusicBrainz or a person says they are two.
    pub(crate) fn is_not(&self, other: &Self) -> bool {
        let (a, b) = (&self.facts, &other.facts);
        let two_ids = !a.mbids.is_empty() && !b.mbids.is_empty() && !a.mbids.iter().any(|m| b.mbids.contains(m));
        two_ids || a.told_apart || b.told_apart
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    uuid: String,
    mbid: Option<String>,
    owned: bool,
    told_apart: bool,
    names: String,
}

async fn artists(conn: &mut SqliteConnection) -> Result<Vec<Candidate<Known>>> {
    let mut linked: HashMap<i64, Vec<String>> = HashMap::new();
    for (id, mbid) in linked_mbids(&mut *conn, "artist", None).await? {
        linked.entry(id).or_default().push(mbid);
    }
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT a.id, a.uuid, a.mbid, a.owned,
                a.disambiguation IS NOT NULL AND ifnull(json_extract(a.sources, '$.disambiguation'), '') = 'user' AS told_apart,
                (SELECT json_group_array(n.text) FROM artist_alias n
                  WHERE n.artist_id = a.id AND n.kind IN ('name', 'credited_as')) AS names
         FROM artist a ORDER BY a.id",
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut pages: HashMap<i64, Vec<String>> = HashMap::new();
    for (id, page) in crate::artist_page::artist_pages(&mut *conn).await? {
        pages.entry(id).or_default().push(page);
    }
    let known = |r: Row| -> Result<Candidate<Known>> {
        let mut mbids = linked.remove(&r.id).unwrap_or_default();
        let has_mbid = r.mbid.is_some();
        mbids.extend(r.mbid);
        let names = serde_json::from_str(&r.names).map_err(|e| crate::merge::corrupt("artist_alias", &e))?;
        let facts = ArtistFacts {
            names,
            mbids,
            pages: pages.remove(&r.id).unwrap_or_default(),
            told_apart: r.told_apart,
            ..ArtistFacts::default()
        };
        Ok(Candidate { id: r.id, uuid: r.uuid, facts: Known { facts, has_mbid, owned: r.owned } })
    };
    rows.into_iter().map(known).collect()
}

/// What an artist's kept MusicBrainz record says of its names.
#[derive(Deserialize)]
struct Listed {
    name: String,
    #[serde(default)]
    aliases: Vec<ListedName>,
}

#[derive(Deserialize)]
struct ListedName {
    name: String,
}

/// What the kept MusicBrainz record of an artist says it is called: its name, and the others marked as names. The
/// rest are misspellings, a character's name or a nickname ("Zelda" for the composer of its music).
#[derive(Deserialize)]
struct Called {
    name: String,
    #[serde(default)]
    aliases: Vec<CalledToo>,
}

#[derive(Deserialize)]
struct CalledToo {
    name: String,
    #[serde(rename = "type")]
    kind: Option<String>,
}

/// The names a kept record marks as the artist's own; none when it can't be read.
fn own_names(payload: &[u8]) -> Vec<String> {
    let record = crate::packed::unpack(payload).and_then(|t| serde_json::from_str::<Called>(&t).ok());
    let Some(Called { name, aliases }) = record else { return Vec::new() };
    let too = aliases.into_iter().filter(|a| a.kind.as_deref() == Some("Artist name")).map(|a| a.name);
    std::iter::once(name).chain(too).collect()
}

/// Every name MusicBrainz lists for the artists it knows here, but for one that two artists have: then it tells
/// neither.
async fn read_names(conn: &mut SqliteConnection, cands: &mut [Candidate<Known>]) -> Result<()> {
    let mut of: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, c) in cands.iter().enumerate() {
        c.facts.facts.mbids.iter().for_each(|m| of.entry(m).or_default().push(i));
    }
    let ids = serde_json::to_string(&of.keys().collect::<Vec<_>>()).unwrap_or_default();
    let records: Vec<(String, Vec<u8>)> = sqlx::query_as(
        "SELECT external_id, payload FROM source_record WHERE source = 'musicbrainz' AND kind = 'artist'
            AND external_id IN (SELECT value FROM json_each(?))",
    )
    .bind(ids)
    .fetch_all(conn)
    .await?;
    let mut called: Vec<(usize, String)> = Vec::new();
    // Whose each name is: a MusicBrainz id.
    let mut owners: HashMap<String, HashSet<String>> = HashMap::new();
    for (mbid, payload) in records {
        for name in own_names(&payload) {
            owners.entry(loose_name(&name)).or_default().insert(mbid.clone());
            called.extend(of.get(mbid.as_str()).into_iter().flatten().map(|i| (*i, name.clone())));
        }
    }
    for c in cands.iter() {
        let facts = &c.facts.facts;
        for name in &facts.names {
            if let Some(owners) = owners.get_mut(&loose_name(name)) {
                owners.extend(facts.mbids.iter().cloned());
            }
        }
    }
    called.retain(|(_, name)| owners.get(&loose_name(name)).is_some_and(|o| o.len() == 1));
    for (i, name) in called {
        cands[i].facts.facts.goes_by.push(name);
    }
    Ok(())
}

/// The names MusicBrainz has for the artists that are there more than once, from the records kept of them.
async fn read_listed(
    conn: &mut SqliteConnection,
    cands: &mut [Candidate<Known>],
    shared: &[(&str, &[usize])],
) -> Result<()> {
    for (mbid, of) in shared {
        let kept: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT payload FROM source_record WHERE source = 'musicbrainz' AND kind = 'artist' AND external_id = ?",
        )
        .bind(*mbid)
        .fetch_optional(&mut *conn)
        .await?;
        // A record that can't be read says nothing: the two stay a question.
        let text = kept.and_then(|p| crate::packed::unpack(&p));
        let Some(record) = text.and_then(|t| serde_json::from_str::<Listed>(&t).ok()) else { continue };
        let names: Vec<String> =
            std::iter::once(record.name).chain(record.aliases.into_iter().map(|a| a.name)).collect();
        for i in *of {
            cands[*i].facts.facts.listed.push(((*mbid).to_owned(), names.clone()));
        }
    }
    Ok(())
}

/// The songs and albums of these artists: only of those with a namesake, so that a scan needn't read all.
async fn read_works(conn: &mut SqliteConnection, cands: &mut [Candidate<Known>], of: &HashSet<usize>) -> Result<()> {
    let at: HashMap<i64, usize> = of.iter().map(|i| (cands[*i].id, *i)).collect();
    let ids = crate::browse::id_list(&at.keys().copied().collect::<Vec<_>>())?;
    let songs: Vec<(i64, String, Option<i64>)> = sqlx::query_as(
        "SELECT p.artist_id, n.text, r.duration_ms FROM artist_credit_part p JOIN recording r ON r.credit_id = p.credit_id
           JOIN recording_alias n ON n.recording_id = r.id AND n.is_primary = 1
          WHERE p.artist_id IN (SELECT value FROM json_each(?))",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    for (artist, title, ms) in songs {
        let core = Title::parse(&title).core_key().into_string();
        cands[at[&artist]].facts.facts.songs.push((core, ms.and_then(|ms| u64::try_from(ms).ok())));
    }
    let albums: Vec<(i64, String)> = sqlx::query_as(
        "SELECT p.artist_id, n.text FROM artist_credit_part p JOIN release r ON r.credit_id = p.credit_id
           JOIN release_alias n ON n.release_id = r.id AND n.is_primary = 1
          WHERE p.artist_id IN (SELECT value FROM json_each(?))",
    )
    .bind(&ids)
    .fetch_all(conn)
    .await?;
    for (artist, title) in albums {
        let facts = &mut cands[at[&artist]].facts.facts;
        facts.albums.extend(tells_an_album(&title, &facts.names));
    }
    Ok(())
}

/// Every artist, judged against those of a like name, of one MusicBrainz id or of one page at YouTube Music.
pub(crate) async fn artists_judged(conn: &mut SqliteConnection) -> Result<Read<Known>> {
    let mut cands = artists(&mut *conn).await?;
    read_names(&mut *conn, &mut cands).await?;
    let mut buckets: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, c) in cands.iter().enumerate() {
        let facts = &c.facts.facts;
        let names = facts
            .names
            .iter()
            .chain(&facts.goes_by)
            .map(|n| loose_name(n))
            .filter(|n| !n.is_empty())
            .map(|n| format!("name\u{1f}{n}"));
        let words = facts.names.iter().map(|n| words_of(n)).filter(|w| !w.is_empty());
        let keys: HashSet<String> = names
            .chain(words.map(|w| format!("words\u{1f}{w}")))
            .chain(facts.mbids.iter().map(|m| format!("mb\u{1f}{m}")))
            .chain(facts.pages.iter().map(|p| format!("page\u{1f}{p}")))
            .collect();
        for key in keys {
            buckets.entry(key).or_default().push(i);
        }
    }
    let shared: Vec<(&str, &[usize])> = buckets
        .iter()
        .filter(|(_, of)| of.len() > 1)
        .filter_map(|(key, of)| Some((key.strip_prefix("mb\u{1f}")?, of.as_slice())))
        .collect();
    read_listed(&mut *conn, &mut cands, &shared).await?;
    let buckets: Vec<Vec<usize>> = buckets.into_values().filter(|b| b.len() > 1).collect();
    read_works(&mut *conn, &mut cands, &buckets.iter().flatten().copied().collect()).await?;
    // Five spellings of one composer are four questions, each beside the one with the most songs, not ten.
    let first = |b: &Vec<usize>| b.iter().copied().max_by_key(|i| (cands[*i].facts.rank(), std::cmp::Reverse(*i)));
    let firsts: HashSet<usize> = buckets.iter().filter_map(first).collect();
    let mut judging = judge_buckets(&cands, buckets, |a, b| judge_artists(&a.facts, &b.facts));
    judging
        .worth
        .retain(|j| !matches!(j.verdict, Verdict::Review { .. }) || firsts.contains(&j.a) || firsts.contains(&j.b));
    Ok(Read { cands, judging })
}

#[cfg(test)]
mod tests {
    use crate::identify::tests::{count, identify, kate};
    use crate::merge::Actor;
    use crate::testutil::{add_file, artist, store};
    use crate::{NewLocalFile, Store};

    fn by(name: &str, path: &str, album: &str, title: &str, ms: u64) -> NewLocalFile {
        let mut f = kate(path, album, title, ms);
        f.tags.artists = vec![artist(name)];
        f.tags.album_artists = vec![artist(name)];
        f
    }

    async fn artists(store: &Store) -> i64 {
        count(store, "SELECT COUNT(*) FROM artist").await
    }

    /// One artist, written with and without accents by two sources, was two with half the songs each; the
    /// song of both was there twice.
    #[tokio::test]
    async fn one_artist_written_two_ways_is_joined_by_a_song_of_both() {
        let (store, _dir) = store().await;
        add_file(&store, &by("Los Fároles", "A/1.opus", "Puerto", "Marea", 200_000)).await;
        add_file(&store, &by("Los Faroles", "B/1.opus", "Faro", "Marea", 201_000)).await;
        assert_eq!(artists(&store).await, 2);
        let r = identify(&store).await;
        assert_eq!((r.artists_merged, r.recordings_merged, r.reviews_opened), (1, 1, 0), "{r:?}");
        assert_eq!(artists(&store).await, 1);
        // Found by either name from now on.
        add_file(&store, &by("LOS FAROLES", "C/1.opus", "Niebla", "Niebla", 180_000)).await;
        assert_eq!(artists(&store).await, 1);
        assert_eq!(identify(&store).await.artists_merged, 0);
    }

    /// The surname first, or another "and": joined by a song of both, and nobody is asked without one.
    #[tokio::test]
    async fn the_same_words_in_another_order_are_joined_by_a_song_of_both() {
        for (a, b) in [("Hana Kato", "Kato, Hana"), ("Marea & Niebla", "Marea y Niebla")] {
            for (ms, merged) in [(201_000, 1), (260_000, 0)] {
                let (store, _dir) = store().await;
                add_file(&store, &by(a, "A/1.opus", "Puerto", "Faro", 200_000)).await;
                add_file(&store, &by(b, "B/1.opus", "Arena", "Faro", ms)).await;
                let r = identify(&store).await;
                assert_eq!((r.artists_merged, r.reviews_opened), (merged, 0), "{a} / {b}: {r:?}");
            }
        }
    }

    #[tokio::test]
    async fn two_artists_of_nearly_one_name_are_asked_about_once() {
        let (store, _dir) = store().await;
        add_file(&store, &by("Los Fároles", "A/1.opus", "Puerto", "Marea", 200_000)).await;
        add_file(&store, &by("Los Faroles", "B/1.opus", "Faro", "Niebla", 200_000)).await;
        let r = identify(&store).await;
        assert_eq!((r.artists_merged, r.reviews_opened), (0, 1), "{r:?}");
        let open = "SELECT COUNT(*) FROM review_item WHERE kind = 'merge_artists' AND state = 'open'";
        assert_eq!(count(&store, open).await, 1);
        assert_eq!((identify(&store).await.reviews_opened, artists(&store).await), (0, 2));
    }

    /// A composer in two scripts, both of whom MusicBrainz knows as one, was a question to the owner.
    #[tokio::test]
    async fn two_names_musicbrainz_lists_for_one_artist_are_one() {
        let id = "31e7b30b-f960-408f-908b-c8e277308eab";
        for (listed, merged, asked) in [("加藤花", 1, 0), ("Somebody Else", 0, 1)] {
            let (store, _dir) = store().await;
            add_file(&store, &by("Hana Kato", "A/1.opus", "Puerto", "Marea", 200_000)).await;
            add_file(&store, &by("加藤 花", "B/1.opus", "Faro", "Niebla", 230_000)).await;
            let mut tx = store.write().await.unwrap();
            sqlx::query(
                "INSERT INTO source_link (artist_id, source, kind, external_id, state, method, confidence, decided_at)
                 SELECT id, 'musicbrainz', 'artist', ?, 'linked', 'alignment', 0.9, 0 FROM artist",
            )
            .bind(id)
            .execute(tx.conn())
            .await
            .unwrap();
            let record = serde_json::json!({"id": id, "name": "Hana Kato", "aliases": [{"name": listed}]}).to_string();
            sqlx::query(
                "INSERT INTO source_record (source, kind, external_id, payload, fetched_at)
                 VALUES ('musicbrainz', 'artist', ?, ?, 0)",
            )
            .bind(id)
            .bind(crate::packed::pack(&record))
            .execute(tx.conn())
            .await
            .unwrap();
            tx.commit().await.unwrap();
            let r = identify(&store).await;
            assert_eq!((r.artists_merged, r.reviews_opened), (merged, asked), "{listed}");
        }
    }

    /// Only one of the two is known to MusicBrainz, whose record names the other. 16 pairs of a real library
    /// (2026-12-24), all right; by names of other kinds ("Zelda" for a composer) some were wrong.
    #[tokio::test]
    async fn a_name_in_another_script_that_musicbrainz_lists_is_the_same_artist() {
        let id = "31e7b30b-f960-408f-908b-c8e277308eab";
        for (kind, twice, merged) in [
            (Some("Artist name"), false, 1),
            (Some("Search hint"), false, 0),
            (None, false, 0),
            (Some("Artist name"), true, 0),
        ] {
            let (store, _dir) = store().await;
            add_file(&store, &by("加藤 花", "A/1.opus", "Puerto", "Marea", 200_000)).await;
            add_file(&store, &by("Hana Kato", "B/1.opus", "Faro", "Niebla", 230_000)).await;
            add_file(&store, &by("Somebody Else", "C/1.opus", "Mar", "Arena", 210_000)).await;
            let mut tx = store.write().await.unwrap();
            let other = "f27ec8db-af05-4f36-916e-3d57f91ecf5e";
            for (name, mbid) in [("加藤 花", id), ("Somebody Else", other)].into_iter().take(1 + usize::from(twice))
            {
                sqlx::query(
                    "UPDATE artist SET mbid = ? WHERE id = (SELECT artist_id FROM artist_alias WHERE text = ?)",
                )
                .bind(mbid)
                .bind(name)
                .execute(tx.conn())
                .await
                .unwrap();
                let record =
                    serde_json::json!({"id": mbid, "name": name, "aliases": [{"name": "Hana Kato", "type": kind}]});
                sqlx::query(
                    "INSERT INTO source_record (source, kind, external_id, payload, fetched_at)
                     VALUES ('musicbrainz', 'artist', ?, ?, 0)",
                )
                .bind(mbid)
                .bind(crate::packed::pack(&record.to_string()))
                .execute(tx.conn())
                .await
                .unwrap();
            }
            tx.commit().await.unwrap();
            let r = identify(&store).await;
            assert_eq!((r.artists_merged, r.reviews_opened), (merged, 0), "{kind:?}, listed twice: {twice}");
        }
    }

    #[tokio::test]
    async fn artists_parted_again_stay_two() {
        let (store, _dir) = store().await;
        add_file(&store, &by("Los Fároles", "A/1.opus", "Puerto", "Marea", 200_000)).await;
        add_file(&store, &by("Los Faroles", "B/1.opus", "Puerto", "Niebla", 200_000)).await;
        assert_eq!(identify(&store).await.artists_merged, 1, "an album of both");
        let event: i64 = sqlx::query_scalar("SELECT id FROM event WHERE json_extract(payload, '$.entity') = 'artist'")
            .fetch_one(store.reader())
            .await
            .unwrap();
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!((identify(&store).await.artists_merged, artists(&store).await), (0, 2));
    }
}
