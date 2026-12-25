//! Which recordings are versions of one song [G-019]: a concert's take, a demo, a remix point at the
//! song itself (`recording_relation`, `version_of`), so a song's page lists the others, a mix takes
//! one of them, and an upload shows the song's own cover (owner, 2026-12-22: a live upload stood in a
//! list beside the song it is, with nothing between them).
//!
//! A title that ends in its album's name ("Harbour - Tide Hall Sessions Volume 1") is read without it, and of
//! two recordings of one work (MusicBrainz) the longer title that begins with the other's is that song too.
//!
//! Worked out from titles, artists and albums whenever the library is identified, and at once for a
//! stream that gets its place. Only rows chorus made (`source = 'auto'`) are ever changed.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chorus_domain::catalog::SongTie;
use chorus_domain::change::{Change, Op};
use chorus_domain::entity::{Recording, Release, Track};
use chorus_domain::id::{Id, Uid};
use chorus_domain::identity::{HeardOn, RecordingFacts};
use chorus_domain::title::{RecordingVersion, Title};
use sqlx::sqlite::SqliteConnection;

use crate::browse::uid_of;
use crate::catalog::{opt_wire, wire};
use crate::identify::recording_candidates;
use crate::identify_pairs::Candidate;
use crate::{Result, Store, WriteTx};

/// How sure a same title by the same artist makes us that it is one song.
const BY_NAME: f64 = 0.8;

/// The same, where neither says it is a version of anything: another take of the song, or another song.
const BY_NAME_ONLY: f64 = 0.6;

/// Names many different pieces share: alike in title, they are still no versions of one song.
#[rustfmt::skip]
const NO_NAME: [&str; 23] = [
    "intro", "outro", "introduction", "interlude", "untitled", "encore", "drum solo", "tuning", "band introduction",
    "allegro", "adagio", "andante", "largo", "presto", "vivace", "moderato", "prelude", "fugue", "menuet", "menuetto",
    "aria", "overture", "finale",
];

/// What the versions among some recordings come to.
#[derive(Debug, Default)]
pub(crate) struct Kinship {
    /// The recordings looked at.
    of: Vec<i64>,
    /// Which kind of recording it is, where the row says otherwise.
    kinds: Vec<(i64, RecordingVersion)>,
    /// A version, the song it is one of, and whether only their name says so.
    pairs: BTreeMap<(i64, i64), bool>,
}

struct One {
    id: i64,
    version: RecordingVersion,
    owned: bool,
    known: bool,
    year: Option<i64>,
    releases: Vec<i64>,
}

/// The kind of recording by its title and its albums: a plain title on concert albums only is a
/// concert's take, whatever the title says (owner, 2026-12-22, *Radical Action*).
fn kind(stored: Option<RecordingVersion>, title: &Title, heard_on: HeardOn) -> RecordingVersion {
    use RecordingVersion::{Live, Original, Unknown};
    let stored = stored.unwrap_or(Original);
    match (stored, title.version(), heard_on) {
        (Original | Unknown, Original, HeardOn::Live) => Live,
        // It was one by its albums, and is on a studio album now.
        (Live, Original, HeardOn::Regular) => Original,
        (Original | Unknown, said, _) if said != Original => said,
        _ => stored,
    }
}

pub(crate) async fn kinship(conn: &mut SqliteConnection, only: Option<String>) -> Result<Kinship> {
    let rows = sqlx::query!(
        r#"SELECT r.id AS "id!: i64", r.version, r.owned AS "owned!: bool",
                  EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'recording' AND o.id = r.id AND o.field = 'version') AS "held!: bool",
                  (SELECT MIN(e.date_year) FROM track t JOIN release e ON e.id = t.release_id WHERE t.recording_id = r.id) AS "year?: i64"
           FROM recording r WHERE ?1 IS NULL OR r.id IN (SELECT value FROM json_each(?1))"#,
        only
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut rows: HashMap<i64, _> = rows.into_iter().map(|r| (r.id, r)).collect();
    let mut out = Kinship::default();
    let mut songs: HashMap<(i64, String), Vec<One>> = HashMap::new();
    let performances = performances(conn, only.as_deref()).await?;
    let cands = recording_candidates(conn, only).await?;
    let shorter = names_by_work(&cands, &performances);
    for c in cands {
        let Some(row) = rows.remove(&c.id) else { continue };
        out.of.push(c.id);
        let stored = opt_wire("recording", "version", row.version, RecordingVersion::parse)?;
        let is = if row.held {
            stored.unwrap_or(RecordingVersion::Original)
        } else {
            kind(stored, &c.facts.title, c.facts.heard_on)
        };
        if stored != Some(is) {
            out.kinds.push((c.id, is));
        }
        let core = song_name(&c.facts);
        for artist in &c.facts.artists {
            let key = (*artist, core.clone());
            let core = shorter.get(&key).unwrap_or(&core);
            if core.is_empty() || NO_NAME.contains(&core.as_str()) {
                continue;
            }
            songs.entry((*artist, core.clone())).or_default().push(One {
                id: c.id,
                version: is,
                owned: row.owned,
                known: !c.facts.mbids.is_empty(),
                year: row.year,
                releases: c.facts.releases.iter().map(|p| p.release).collect(),
            });
        }
    }
    for alike in songs.into_values() {
        out.pairs.extend(versions_of(&alike));
    }
    Ok(out)
}

/// What a recording's title calls the song: without its version, and without its album's name.
fn song_name(facts: &RecordingFacts) -> String {
    facts.less_album.clone().unwrap_or_else(|| facts.title.core_key()).into_string()
}

/// The works each recording performs whole.
async fn performances(conn: &mut SqliteConnection, only: Option<&str>) -> Result<HashMap<i64, Vec<i64>>> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT recording_id, work_id FROM recording_work
         WHERE kind = 'performance' AND (?1 IS NULL OR recording_id IN (SELECT value FROM json_each(?1)))",
    )
    .bind(only)
    .fetch_all(conn)
    .await?;
    let mut works: HashMap<i64, Vec<i64>> = HashMap::new();
    for (recording, work) in rows {
        works.entry(recording).or_default().push(work);
    }
    Ok(works)
}

/// For an artist's title that begins with the title of another recording of the same work: that shorter one.
/// Two parts of a work have neither's title in the other, and stay apart.
fn names_by_work(
    cands: &[Candidate<RecordingFacts>],
    performances: &HashMap<i64, Vec<i64>>,
) -> HashMap<(i64, String), String> {
    let mut of_work: BTreeMap<(i64, i64), BTreeSet<String>> = BTreeMap::new();
    for c in cands {
        let name = song_name(&c.facts);
        for work in performances.get(&c.id).into_iter().flatten().filter(|_| !name.is_empty()) {
            for artist in &c.facts.artists {
                of_work.entry((*work, *artist)).or_default().insert(name.clone());
            }
        }
    }
    let mut shorter = HashMap::new();
    for ((_, artist), names) in of_work {
        for name in &names {
            // In a sorted set the shortest beginning of a name comes first.
            if let Some(start) = names.iter().find(|n| *n != name && begins(name, n)) {
                shorter.insert((artist, name.clone()), start.clone());
            }
        }
    }
    shorter
}

/// Whether `name` is `start`, or goes on with another word.
fn begins(name: &str, start: &str) -> bool {
    name.strip_prefix(start).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

/// Each version among recordings of one name, with the one it is a version of: the song itself, or
/// where only versions are here the one that would play first. The song is the oldest plain one of the
/// library: an album of sessions that names its takes like the album's songs came later. Two plain
/// ones of one album are two songs.
fn versions_of(alike: &[One]) -> Vec<((i64, i64), bool)> {
    let plain = |o: &One| matches!(o.version, RecordingVersion::Original | RecordingVersion::Unknown);
    let rank = |o: &&One| {
        let age = std::cmp::Reverse(o.year.unwrap_or(i64::MAX));
        (plain(o), o.version == RecordingVersion::Original, o.owned, age, o.known, -o.id)
    };
    let Some(song) = alike.iter().max_by_key(rank) else { return Vec::new() };
    let together = |o: &One| o.releases.iter().any(|r| song.releases.contains(r));
    alike
        .iter()
        .filter(|o| o.id != song.id && !(plain(o) && together(o)))
        .map(|o| ((o.id, song.id), plain(o)))
        .collect()
}

impl Store {
    /// Work out every song's versions; how many rows changed.
    pub async fn relate_versions(&self) -> Result<u64> {
        let found = {
            let mut conn = self.reader().acquire().await?;
            kinship(&mut conn, None).await?
        };
        let mut tx = self.write().await?;
        let changed = tx.put_kinship(&found).await?;
        tx.commit().await?;
        Ok(changed)
    }

    /// The song each of `recordings` is a version of and the other versions of it here: what a page of
    /// any of them lists. The song first, then what has a file.
    pub(crate) async fn versions_here(&self, recordings: &str, hidden: bool) -> Result<HashMap<i64, Vec<VersionHere>>> {
        let rows = sqlx::query!(
            r#"WITH asked AS (
                 SELECT o.id AS asked, ifnull((SELECT x.to_recording FROM recording_relation x
                   WHERE x.from_recording = o.id AND x.kind = 'version_of' ORDER BY x.source = 'auto', x.to_recording LIMIT 1), o.id) AS song
                 FROM recording o WHERE o.id IN (SELECT value FROM json_each(?1))),
               kin AS (
                 SELECT asked, song, song AS id FROM asked
                 UNION SELECT a.asked, a.song, x.from_recording FROM asked a
                 JOIN recording_relation x ON x.to_recording = a.song AND x.kind = 'version_of')
               SELECT k.asked AS "asked!: i64", r.uuid AS "uid!: String", a.text AS "title!: String", r.version, r.duration_ms, r.owned AS "owned!: bool",
                      k.id = k.song AS "is_song!: bool",
                      (SELECT t.id FROM track t JOIN release e ON e.id = t.release_id WHERE t.recording_id = r.id AND e.hidden = 0
                         ORDER BY EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND c.playable = 1) DESC, e.owned DESC, t.id LIMIT 1) AS "track?: i64"
               FROM kin k JOIN recording r ON r.id = k.id JOIN recording_alias a ON a.recording_id = r.id AND a.is_primary = 1
               WHERE k.id <> k.asked AND (?2 OR r.hidden = 0)
               ORDER BY k.asked, k.id = k.song DESC, r.owned DESC, r.version, a.text, r.id"#,
            recordings,
            hidden
        )
        .fetch_all(self.reader())
        .await?;
        // Other artists' recordings of the same work: covers, and the song a cover is of.
        let covers: Vec<Kin> = sqlx::query_as(
            "SELECT DISTINCT w.recording_id AS asked, r.id, r.uuid AS uid, a.text AS title, r.version, r.duration_ms, r.owned,
                    (SELECT t.id FROM track t JOIN release e ON e.id = t.release_id WHERE t.recording_id = r.id AND e.hidden = 0
                       ORDER BY EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND c.playable = 1) DESC, e.owned DESC, t.id LIMIT 1) AS track
             FROM recording_work w JOIN recording_work o ON o.work_id = w.work_id AND o.recording_id <> w.recording_id
             JOIN recording mine ON mine.id = w.recording_id JOIN recording r ON r.id = o.recording_id
             JOIN recording_alias a ON a.recording_id = r.id AND a.is_primary = 1
             WHERE w.recording_id IN (SELECT value FROM json_each(?1)) AND w.kind <> 'medley' AND o.kind <> 'medley' AND (?2 OR r.hidden = 0)
               AND NOT EXISTS (SELECT 1 FROM artist_credit_part x JOIN artist_credit_part y ON y.artist_id = x.artist_id
                               WHERE x.credit_id = mine.credit_id AND y.credit_id = r.credit_id)
             ORDER BY w.recording_id, r.owned DESC, a.text, r.id",
        )
        .bind(recordings)
        .bind(hidden)
        .fetch_all(self.reader())
        .await?;
        let versions = rows.into_iter().map(|r| {
            let song = Kin {
                asked: r.asked,
                uid: r.uid,
                title: r.title,
                version: r.version,
                duration_ms: r.duration_ms,
                owned: r.owned,
                track: r.track,
            };
            (song, r.is_song)
        });
        let kin: Vec<(Kin, bool)> = versions.chain(covers.into_iter().map(|c| (c, false))).collect();
        let on = self.tracks_on(&kin.iter().filter_map(|(k, _)| k.track).collect::<Vec<_>>()).await?;
        let mut out: HashMap<i64, Vec<VersionHere>> = HashMap::new();
        for (k, is_song) in kin {
            out.entry(k.asked).or_default().push(k.here(&on, is_song)?);
        }
        Ok(out)
    }

    /// The songs here each of `recordings` was made from, or that were made from it: remixes, edits, samples and
    /// medleys [G-019].
    pub(crate) async fn related_here(&self, recordings: &str, hidden: bool) -> Result<HashMap<i64, Kindred>> {
        let rows: Vec<Tied> = sqlx::query_as(
            "WITH asked AS (SELECT value AS id FROM json_each(?1)),
             tie AS (
               SELECT from_recording AS asked, to_recording AS other, kind, 1 AS outgoing, 0 AS by_works FROM recording_relation
                 WHERE from_recording IN (SELECT id FROM asked)
               UNION ALL SELECT to_recording, from_recording, kind, 0, 0 FROM recording_relation
                 WHERE to_recording IN (SELECT id FROM asked)
               -- MusicBrainz says which works a medley is of.
               UNION ALL SELECT m.recording_id, p.recording_id, 'medley_of', 1, 1 FROM recording_work m
                 JOIN recording_work p ON p.work_id = m.work_id AND p.kind = 'performance'
                 WHERE m.recording_id IN (SELECT id FROM asked) AND m.kind = 'medley'
               UNION ALL SELECT p.recording_id, m.recording_id, 'medley_of', 0, 1 FROM recording_work p
                 JOIN recording_work m ON m.work_id = p.work_id AND m.kind = 'medley'
                 WHERE p.recording_id IN (SELECT id FROM asked) AND p.kind = 'performance')
             SELECT x.asked, x.kind, x.outgoing, r.uuid AS uid, a.text AS title, r.version, r.duration_ms, r.owned,
                    (SELECT t.id FROM track t JOIN release e ON e.id = t.release_id WHERE t.recording_id = r.id AND e.hidden = 0
                       ORDER BY EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND c.playable = 1) DESC, e.owned DESC, t.id LIMIT 1) AS track
             FROM tie x CROSS JOIN recording r ON r.id = x.other JOIN recording_alias a ON a.recording_id = r.id AND a.is_primary = 1
             WHERE x.kind <> 'version_of' AND (?2 OR r.hidden = 0)
               -- Of the works, the song itself as the same artist plays it, where chorus doesn't say it already.
               AND (x.by_works = 0 OR (
                 NOT EXISTS (SELECT 1 FROM recording_relation v WHERE v.kind = 'version_of' AND v.from_recording = IIF(x.outgoing, x.other, x.asked))
                 AND NOT EXISTS (SELECT 1 FROM recording_relation k WHERE k.kind = 'medley_of'
                                   AND k.from_recording = IIF(x.outgoing, x.asked, x.other) AND k.to_recording = IIF(x.outgoing, x.other, x.asked))
                 AND EXISTS (SELECT 1 FROM recording mine JOIN artist_credit_part c ON c.credit_id = mine.credit_id
                             JOIN artist_credit_part d ON d.artist_id = c.artist_id WHERE mine.id = x.asked AND d.credit_id = r.credit_id)))
             -- The songs of a medley stand as on its album: they are played in that order.
             ORDER BY x.asked, x.outgoing DESC, x.kind,
                      CASE WHEN x.kind = 'medley_of' AND x.outgoing = 1 THEN
                        (SELECT MIN(m.position * 1000 + t.position) FROM track o JOIN track t ON t.release_id = o.release_id
                           JOIN medium m ON m.id = t.medium_id WHERE o.recording_id = x.asked AND t.recording_id = x.other) END,
                      r.owned DESC, a.text, r.id",
        )
        .bind(recordings)
        .bind(hidden)
        .fetch_all(self.reader())
        .await?;
        let on = self.tracks_on(&rows.iter().filter_map(|t| t.song.track).collect::<Vec<_>>()).await?;
        let mut out: HashMap<i64, Kindred> = HashMap::new();
        for t in rows {
            let kin = out.entry(t.song.asked).or_default();
            let song = t.song.here(&on, false)?;
            match (t.kind.as_str(), t.outgoing) {
                ("medley_of", true) => kin.medley_songs.push(song),
                ("medley_of", false) => kin.medleys.push(song),
                (_, outgoing) => {
                    let tie = wire("recording_relation", "kind", t.kind, SongTie::parse)?;
                    kin.related.push(RelatedHere { tie, outgoing, song });
                }
            }
        }
        Ok(out)
    }

    /// The public id and the album of each of `tracks`.
    async fn tracks_on(&self, tracks: &[i64]) -> Result<HashMap<i64, (String, String)>> {
        let tracks = crate::browse::id_list(tracks)?;
        let rows = sqlx::query!(
            r#"SELECT t.id AS "id!: i64", t.uuid AS "uid!: String", n.text AS "album!: String" FROM track t
               JOIN release_alias n ON n.release_id = t.release_id AND n.is_primary = 1
               WHERE t.id IN (SELECT value FROM json_each(?))"#,
            tracks
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|r| (r.id, (r.uid, r.album))).collect())
    }

    /// The edition whose cover serves for `release`: when it is only an upload's own single and the
    /// upload is a version of a song that stands on an album, that album. A frame of a video says little
    /// of the song, cut square nothing.
    pub async fn cover_of_the_song(&self, release: Id<Release>) -> Result<Option<Id<Release>>> {
        let id = release.raw();
        Ok(sqlx::query_scalar!(
            r#"SELECT o.release_id AS "id!: i64" FROM track t
               JOIN recording_relation x ON x.from_recording = t.recording_id AND x.kind = 'version_of'
               JOIN track o ON o.recording_id = x.to_recording AND o.release_id <> t.release_id
               JOIN release e ON e.id = o.release_id
               WHERE t.release_id = ?1
                 AND (SELECT COUNT(*) FROM track n WHERE n.release_id = ?1) = 1
                 AND NOT EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND (c.kind <> 'remote' OR c.provider NOT IN ('youtube', 'soundcloud')))
               ORDER BY e.owned DESC, e.id LIMIT 1"#,
            id
        )
        .fetch_optional(self.reader())
        .await?
        .map(Id::from_raw))
    }
}

/// A version of the song, or a recording of the same work by somebody else, as it is read.
#[derive(sqlx::FromRow)]
struct Kin {
    asked: i64,
    uid: String,
    title: String,
    version: Option<String>,
    duration_ms: Option<i64>,
    owned: bool,
    track: Option<i64>,
}

impl Kin {
    /// `on`: the public id and the album of its track.
    fn here(self, on: &HashMap<i64, (String, String)>, is_song: bool) -> Result<VersionHere> {
        let on = self.track.and_then(|t| on.get(&t)).cloned();
        Ok(VersionHere {
            uid: uid_of("recording", self.uid)?,
            title: self.title,
            version: opt_wire("recording", "version", self.version, RecordingVersion::parse)?,
            duration_ms: self.duration_ms.and_then(|d| u64::try_from(d).ok()),
            owned: self.owned,
            is_song,
            track: on.as_ref().map(|(t, _)| uid_of("track", t.clone())).transpose()?,
            album: on.map(|(_, album)| album),
        })
    }
}

/// A song something was made from, or that was made from something, as it is read.
#[derive(sqlx::FromRow)]
struct Tied {
    kind: String,
    outgoing: bool,
    #[sqlx(flatten)]
    song: Kin,
}

/// A song here that another was made from, or that was made from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelatedHere {
    pub tie: SongTie,
    /// The recording asked for is the one made from this song.
    pub outgoing: bool,
    pub song: VersionHere,
}

/// What a song has to do with the others here, but for its versions.
#[derive(Debug, Default)]
pub(crate) struct Kindred {
    pub related: Vec<RelatedHere>,
    /// The songs it is a medley of, in their order.
    pub medley_songs: Vec<VersionHere>,
    /// The medleys it is in.
    pub medleys: Vec<VersionHere>,
}

/// Each song in one of the two lists: what was made of it says more than that it is another version. The song itself
/// stays among the versions, where a page names it.
pub(crate) fn said_once(
    mut versions: Vec<VersionHere>,
    mut related: Vec<RelatedHere>,
) -> (Vec<VersionHere>, Vec<RelatedHere>) {
    related.retain(|r| !versions.iter().any(|v| v.is_song && v.uid == r.song.uid));
    versions.retain(|v| !related.iter().any(|r| r.song.uid == v.uid));
    (versions, related)
}

/// Another recording of a song that is here: a version of it, or somebody's cover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionHere {
    pub uid: Uid<Recording>,
    pub title: String,
    pub version: Option<RecordingVersion>,
    pub duration_ms: Option<u64>,
    pub owned: bool,
    /// The song itself; the others are versions of it.
    pub is_song: bool,
    /// What plays it.
    pub track: Option<Uid<Track>>,
    pub album: Option<String>,
}

/// Every recording an artist is credited on, with its title.
pub(crate) async fn titles_of(conn: &mut SqliteConnection, artist: i64) -> Result<Vec<(i64, String)>> {
    let rows = sqlx::query!(
        r#"SELECT r.id AS "id!: i64", a.text AS "title!: String" FROM recording r
           JOIN recording_alias a ON a.recording_id = r.id AND a.is_primary = 1
           WHERE r.credit_id IN (SELECT credit_id FROM artist_credit_part WHERE artist_id = ?)"#,
        artist
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.id, r.title)).collect())
}

impl WriteTx {
    /// A new recording's own versions, at once.
    pub(crate) async fn relate_recording(&mut self, recording: Id<Recording>, artist: i64) -> Result<()> {
        let id = recording.raw();
        let rows = titles_of(self.conn(), artist).await?;
        let names: Vec<(i64, String)> =
            rows.iter().map(|(r, title)| (*r, Title::parse(title).core_key().into_string())).collect();
        let Some((_, name)) = names.iter().find(|(r, name)| *r == id && !name.is_empty()) else { return Ok(()) };
        // Its album or its work may tell that it is a shorter title's song: all that begin alike are looked at.
        let shorter = names.iter().map(|(_, n)| n).filter(|n| !n.is_empty() && begins(name, n));
        let start = shorter.min_by_key(|n| n.len()).unwrap_or(name);
        let alike: Vec<i64> = names.iter().filter(|(_, n)| begins(n, start)).map(|(r, _)| *r).collect();
        let found = kinship(self.conn(), Some(crate::browse::id_list(&alike)?)).await?;
        self.put_kinship(&found).await?;
        Ok(())
    }

    /// Write what differs, and tell the clients of each song it changes.
    pub(crate) async fn put_kinship(&mut self, found: &Kinship) -> Result<u64> {
        let mut touched = BTreeSet::new();
        for (id, version) in &found.kinds {
            let version = version.as_str();
            let n =
                sqlx::query!("UPDATE recording SET version = ? WHERE id = ?", version, id).execute(self.conn()).await?;
            if n.rows_affected() > 0 {
                touched.insert(*id);
            }
        }
        let list = crate::browse::id_list(&found.of)?;
        let had = sqlx::query!(
            r#"SELECT from_recording AS "from!: i64", to_recording AS "to!: i64" FROM recording_relation
               WHERE kind = 'version_of' AND source = 'auto' AND from_recording IN (SELECT value FROM json_each(?))"#,
            list
        )
        .fetch_all(self.conn())
        .await?;
        let had: BTreeSet<(i64, i64)> = had.into_iter().map(|r| (r.from, r.to)).collect();
        // Of a song nobody looked at here (a duet's, by its other artist) nothing is known.
        let of: BTreeSet<i64> = found.of.iter().copied().collect();
        for (from, to) in had.iter().filter(|p| !found.pairs.contains_key(p) && of.contains(&p.1)) {
            sqlx::query!(
                "DELETE FROM recording_relation WHERE from_recording = ? AND to_recording = ? AND kind = 'version_of' AND source = 'auto'",
                from,
                to
            )
            .execute(self.conn())
            .await?;
            touched.extend([*from, *to]);
        }
        for ((from, to), by_name) in found.pairs.iter().filter(|(p, _)| !had.contains(p)) {
            let sure = if *by_name { BY_NAME_ONLY } else { BY_NAME };
            // One of the two may have gone into another recording since they were read.
            let n = sqlx::query!(
                "INSERT OR IGNORE INTO recording_relation (from_recording, to_recording, kind, source, confidence)
                 SELECT a.id, b.id, 'version_of', 'auto', ?3 FROM recording a JOIN recording b ON b.id = ?2 WHERE a.id = ?1",
                from,
                to,
                sure
            )
            .execute(self.conn())
            .await?;
            if n.rows_affected() > 0 {
                touched.extend([*from, *to]);
            }
        }
        // The pages of the song's other versions name them too.
        let list = crate::browse::id_list(&touched.iter().copied().collect::<Vec<_>>())?;
        let kin = sqlx::query_scalar!(
            r#"SELECT DISTINCT from_recording AS "id!: i64" FROM recording_relation
               WHERE kind = 'version_of' AND to_recording IN (SELECT value FROM json_each(?))"#,
            list
        )
        .fetch_all(self.conn())
        .await?;
        for id in touched.iter().copied().chain(kin).collect::<BTreeSet<_>>() {
            self.record(Change::Recording { id: Id::from_raw(id), op: Op::Upsert });
        }
        Ok(touched.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identify::tests::{count, identify, kate};
    use crate::testutil::{add_file, store};

    async fn relations(store: &Store) -> Vec<(String, String)> {
        sqlx::query_as(
            "SELECT a.text, b.text FROM recording_relation x
             JOIN recording_alias a ON a.recording_id = x.from_recording AND a.is_primary = 1
             JOIN recording_alias b ON b.recording_id = x.to_recording AND b.is_primary = 1 ORDER BY 1, 2",
        )
        .fetch_all(store.reader())
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn versions_point_at_the_song_and_the_albums_stay_apart() {
        let (store, _dir) = store().await;
        add_file(&store, &kate("A/1.flac", "Youth", "Harlem", 200_000)).await;
        add_file(&store, &kate("B/1.flac", "The Lake Sessions Volume 3", "Harlem (Live)", 240_000)).await;
        add_file(&store, &kate("C/1.flac", "Odds", "Harlem (Demo)", 190_000)).await;
        add_file(&store, &kate("D/1.flac", "Youth", "Another", 100_000)).await;
        identify(&store).await;
        store.relate_versions().await.unwrap();
        let of = |a: &str| (a.to_owned(), "Harlem".to_owned());
        assert_eq!(relations(&store).await, [of("Harlem (Demo)"), of("Harlem (Live)")]);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release_group").await, 3, "songs are related, albums aren't");
        assert_eq!(store.relate_versions().await.unwrap(), 0, "nothing new the second time");
    }

    /// "Cry for Judas" (owner, 2026-12-24): the album's name behind the title hid that it is that song.
    #[tokio::test]
    async fn a_title_with_its_albums_name_or_the_same_work_is_the_song() {
        let (store, _dir) = store().await;
        add_file(&store, &kate("A/1.flac", "Youth", "Harlem", 200_000)).await;
        add_file(
            &store,
            &kate(
                "B/1.flac",
                "The Lake Hall Sessions: Volumes 1 and 2",
                "Harlem - Lake Hall Sessions Volume 1",
                240_000,
            ),
        )
        .await;
        add_file(&store, &kate("C/1.flac", "Again", "Harlem - Versión 2004", 210_000)).await;
        add_file(&store, &kate("D/1.flac", "Again", "Harlem Nights", 180_000)).await;
        store.relate_versions().await.unwrap();
        let of = |a: &str| (a.to_owned(), "Harlem".to_owned());
        assert_eq!(relations(&store).await, [of("Harlem - Lake Hall Sessions Volume 1")]);
        sqlx::query("INSERT INTO work (id, uuid, created_at) VALUES (1, '00000000-0000-7000-8000-000000000001', 0)")
            .execute(&store.writer)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO recording_work (recording_id, work_id, kind)
             SELECT DISTINCT recording_id, 1, 'performance' FROM recording_alias WHERE text IN ('Harlem', 'Harlem - Versión 2004')",
        )
        .execute(&store.writer)
        .await
        .unwrap();
        store.relate_versions().await.unwrap();
        assert_eq!(relations(&store).await, [of("Harlem - Lake Hall Sessions Volume 1"), of("Harlem - Versión 2004")]);
        assert_eq!(store.relate_versions().await.unwrap(), 0, "nothing new the second time");
    }

    /// What MusicBrainz says was made of what stands on both songs' pages, once.
    #[tokio::test]
    async fn a_remix_and_a_sample_are_named_on_both_pages() {
        let (store, _dir) = store().await;
        add_file(&store, &kate("A/1.flac", "Youth", "Harlem", 200_000)).await;
        add_file(&store, &kate("B/1.flac", "Odds", "Harlem (Remix)", 240_000)).await;
        add_file(&store, &kate("C/1.flac", "Later", "Another", 100_000)).await;
        store.relate_versions().await.unwrap();
        let id = async |title: &str| {
            count(&store, &format!("SELECT recording_id FROM recording_alias WHERE text = '{title}'")).await
        };
        let (song, remix, other) = (id("Harlem").await, id("Harlem (Remix)").await, id("Another").await);
        for (from, to, kind) in [(remix, song, "remix_of"), (other, song, "samples")] {
            sqlx::query("INSERT INTO recording_relation (from_recording, to_recording, kind, source) VALUES (?, ?, ?, 'musicbrainz')")
                .bind(from)
                .bind(to)
                .bind(kind)
                .execute(&store.writer)
                .await
                .unwrap();
        }
        let page = async |id: i64| {
            let hidden = chorus_domain::catalog::HiddenRows::Exclude;
            let p = store.recording_detail(Id::from_raw(id), hidden).await.unwrap().unwrap();
            let related: Vec<_> = p.related.iter().map(|r| (r.tie.said(r.outgoing), r.song.title.clone())).collect();
            (p.versions.into_iter().map(|v| v.title).collect::<Vec<_>>(), related)
        };
        let of = |said: &'static str, title: &str| (said, title.to_owned());
        assert_eq!(
            page(song).await,
            (vec![], vec![of("Remixes", "Harlem (Remix)"), of("Sampled by", "Another")]),
            "a remix isn't listed a second time as another version"
        );
        assert_eq!(page(remix).await, (vec!["Harlem".to_owned()], vec![]), "its head names the song already");
        assert_eq!(page(other).await, (vec![], vec![of("Samples", "Harlem")]));
    }

    #[tokio::test]
    async fn a_medley_names_its_songs_in_their_order_and_they_name_it() {
        let (store, _dir) = store().await;
        let on = |path: &str, title: &str, n: u32| {
            let mut f = kate(path, "Evening", title, 200_000 + u64::from(n));
            f.tags.track = Some(n);
            f
        };
        for (path, title, n) in [("L/1.flac", "Youth", 1), ("L/2.flac", "Harlem", 2), ("L/3.flac", "Youth Harlem", 3)] {
            add_file(&store, &on(path, title, n)).await;
        }
        sqlx::query(
            "INSERT INTO recording_relation (from_recording, to_recording, kind, source)
             SELECT m.recording_id, s.recording_id, 'medley_of', 'auto' FROM recording_alias m JOIN recording_alias s
             ON m.text = 'Youth Harlem' AND s.text IN ('Youth', 'Harlem')",
        )
        .execute(&store.writer)
        .await
        .unwrap();
        let page = async |title: &str| {
            let id = count(&store, &format!("SELECT recording_id FROM recording_alias WHERE text = '{title}'")).await;
            let hidden = chorus_domain::catalog::HiddenRows::Exclude;
            let p = store.recording_detail(Id::from_raw(id), hidden).await.unwrap().unwrap();
            assert_eq!(p.related, [], "{title}: a medley is told apart from what was made of a song");
            let titles = |of: Vec<VersionHere>| of.into_iter().map(|v| v.title).collect::<Vec<_>>();
            (titles(p.medley_songs), titles(p.medleys))
        };
        let none = Vec::<String>::new;
        assert_eq!(page("Youth Harlem").await, (vec!["Youth".to_owned(), "Harlem".to_owned()], none()));
        assert_eq!(page("Harlem").await, (none(), vec!["Youth Harlem".to_owned()]));
        // MusicBrainz says it through the works.
        sqlx::raw_sql(
            "DELETE FROM recording_relation;
             INSERT INTO work (id, uuid, created_at)
               VALUES (1, '00000000-0000-7000-8000-000000000001', 0), (2, '00000000-0000-7000-8000-000000000002', 0);
             INSERT INTO recording_work (recording_id, work_id, kind)
               SELECT DISTINCT recording_id, IIF(text = 'Youth', 1, 2), 'performance' FROM recording_alias WHERE text IN ('Youth', 'Harlem')
               UNION SELECT DISTINCT recording_id, w.id, 'medley' FROM recording_alias, work w WHERE text = 'Youth Harlem'",
        )
        .execute(&store.writer)
        .await
        .unwrap();
        assert_eq!(page("Youth Harlem").await, (vec!["Youth".to_owned(), "Harlem".to_owned()], none()));
        assert_eq!(page("Youth").await, (none(), vec!["Youth Harlem".to_owned()]));
    }

    #[tokio::test]
    async fn a_plain_title_on_a_live_album_is_live() {
        let (store, _dir) = store().await;
        add_file(&store, &kate("A/1.flac", "Radical (Live)", "Red", 380_000)).await;
        store.relate_versions().await.unwrap();
        let version = "SELECT COUNT(*) FROM recording WHERE version = 'live'";
        assert_eq!(count(&store, version).await, 1);
        sqlx::query("UPDATE release_alias SET text = 'Radical'").execute(&store.writer).await.unwrap();
        store.relate_versions().await.unwrap();
        assert_eq!(count(&store, version).await, 0, "and not when the album isn't one after all");
    }

    #[tokio::test]
    async fn many_pieces_are_called_intro() {
        let (store, _dir) = store().await;
        add_file(&store, &kate("A/1.flac", "One", "Intro", 60_000)).await;
        add_file(&store, &kate("B/1.flac", "Two", "Intro (Live)", 70_000)).await;
        store.relate_versions().await.unwrap();
        assert_eq!(relations(&store).await, []);
    }

    /// A duet that is a version of one artist's song stays one when the other artist gets a song of that
    /// name: only the other's songs are looked at then.
    #[tokio::test]
    async fn a_duet_keeps_its_song_when_its_other_artist_is_looked_at() {
        let (store, _dir) = store().await;
        let by = |path: &str, album: &str, title: &str, artists: &[&str]| {
            let mut f = kate(path, album, title, 200_000);
            f.tags.artists = artists.iter().map(|a| crate::testutil::artist(a)).collect();
            for a in f.tags.artists.iter_mut().rev().skip(1) {
                a.join = " & ".into();
            }
            f.tags.album_artists = f.tags.artists.iter().take(1).cloned().collect();
            f
        };
        add_file(&store, &by("A/1.flac", "Youth", "Harlem", &["Kate Bush"])).await;
        add_file(&store, &by("B/1.flac", "Together", "Harlem (Live)", &["Kate Bush", "Talco"])).await;
        store.relate_versions().await.unwrap();
        let duet = [("Harlem (Live)".to_owned(), "Harlem".to_owned())];
        assert_eq!(relations(&store).await, duet);
        let talco = count(
            &store,
            "SELECT id FROM artist WHERE id IN (SELECT artist_id FROM artist_credit_part WHERE credited_as = 'Talco')",
        )
        .await;
        let live = count(&store, "SELECT recording_id FROM recording_alias WHERE text = 'Harlem (Live)'").await;
        let mut tx = store.write().await.unwrap();
        tx.relate_recording(Id::from_raw(live), talco).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(relations(&store).await, duet);
    }

    /// The owner's Talco song (2026-12-22): an upload of a festival is the song, live, whatever else
    /// its title says; it points at the file here and shows that album's cover.
    #[tokio::test]
    async fn an_upload_is_read_by_the_songs_its_artist_has() {
        use chorus_domain::stream::{ProviderId, StreamRef};
        use chorus_domain::time::DurationMs;

        let (store, _dir) = store().await;
        let mut f = kate("T/1.flac", "Mazel Tov", "Danza dell'autunno rosa", 272_000);
        f.tags.artists = vec![crate::testutil::artist("Talco")];
        f.tags.album_artists = f.tags.artists.clone();
        add_file(&store, &f).await;
        let written = "Danza dell'autunno rosa - Directo Revenidas 2024 - Vilaxoán - 4K";
        let upload = crate::NewStream {
            stream: StreamRef::parse(ProviderId::YouTube, "4IJI6soiQhI").unwrap(),
            title: written.into(),
            artists: vec![crate::testutil::artist("Talco")],
            album: None,
            year: None,
            duration: Some(DurationMs(243_000)),
            place: crate::TrackPlace::default(),
            explicit: false,
        };
        let mut tx = store.write().await.unwrap();
        let placed = tx.materialise_stream(&upload).await.unwrap();
        tx.commit().await.unwrap();
        let song = store
            .recording_detail(placed.recording, chorus_domain::catalog::HiddenRows::Exclude)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(song.title, "Danza dell'autunno rosa (Directo Revenidas 2024, Vilaxoán)");
        assert_eq!(song.version, Some(RecordingVersion::Live));
        assert_eq!(
            song.versions.iter().map(|v| (v.title.as_str(), v.is_song)).collect::<Vec<_>>(),
            [("Danza dell'autunno rosa", true)]
        );
        let kept = format!("SELECT COUNT(*) FROM recording_alias WHERE text = '{}'", written.replace('\'', "''"));
        assert_eq!(count(&store, &kept).await, 1, "what the uploader wrote stays");
        let single: i64 = sqlx::query_scalar("SELECT release_id FROM track WHERE id = ?")
            .bind(placed.track.raw())
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert!(store.cover_of_the_song(Id::from_raw(single)).await.unwrap().is_some());
    }
}
