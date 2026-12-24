//! The identify stage of a scan: find artists and recordings that are one, and editions of one album
//! (rules in `chorus_domain::identity`).
//!
//! 1. Load what the index knows about every recording (or artist, or release group): ids, artists, title,
//!    length, releases.
//! 2. Bucket candidates: by a shared ISRC or MBID, and by (artists or first artist, title core). Only pairs within
//!    a bucket are judged, so the cost grows with the library, not its square.
//! 3. Judge each pair. Merges are applied per connected group, into one survivor (an MBID'd one
//!    first, then the oldest); each merged member gets its own journal event with the evidence
//!    that linked it. Pairs worth a question become review items, once.
//! 4. An open question the rules no longer ask (they decide it now, or one side went into another
//!    recording) is closed, so better rules clear the inbox at the next scan. It may be asked again
//!    when the facts turn doubtful again; a pair nobody judged (a bucket too large) stays open.
//! 5. Never again: a pair whose merge was undone, or whose review was rejected, is skipped.
//!
//! [`Store::identify`] does 1 to 3's reading and judging on a read connection: on a large library that
//! takes seconds, and whoever writes meanwhile (a play, a love) doesn't wait for it.
//!
//! Idempotent: a second run over an unchanged library merges nothing and opens nothing.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::pin::Pin;

use chorus_domain::curation::ReviewKind;
use chorus_domain::guests::Guests;
use chorus_domain::release::{PrimaryType, SecondaryType};
use chorus_domain::title::{Title, album_key, is_self_titled, mentions_remaster, without_album};
use chorus_metadata::rules::{
    self as identity, AlbumSays, Evidence, GroupFacts, HeardOn, Placement, RecordingFacts, Verdict,
};
use serde::Deserialize;
use serde_json::Value;
use sqlx::sqlite::SqliteConnection;

use crate::identify_artists::{Known, artists_judged};
pub(crate) use crate::identify_pairs::subjects;
use crate::identify_pairs::{Candidate, Judging, Links, joining, judge_buckets, links};
use crate::merge::{Actor, Decision, MergeKind};
use crate::misplaced::misplaced;
use crate::search::generation;
use crate::{Result, Store, WriteTx};

/// How sure a folder makes us of a tagless file's album: likely, but it is a guess about a file
/// that says nothing, so it is always also put to the owner.
const TAGLESS_CONFIDENCE: f64 = 0.8;

/// What one identify pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IdentifyReport {
    /// Two spellings of one artist (`identify_artists.rs`).
    pub artists_merged: u64,
    /// Names of several artists read as each of them (`joint_names.rs`).
    pub names_parted: u64,
    pub recordings_merged: u64,
    pub groups_merged: u64,
    /// Guessed albums (tagless files) joined to their folder's album, each with a review item, and
    /// editions that are only a part of a full one, or parts of one streamed album (`same_cover.rs`).
    pub releases_merged: u64,
    pub reviews_opened: u64,
    /// Open questions the rules don't ask any more.
    pub reviews_settled: u64,
    pub buckets_skipped: u64,
}

/// What judging one kind of thing changed.
struct Applied {
    merged: u64,
    opened: u64,
    settled: u64,
}

/// A known recording judged against facts that have no row yet ([`WriteTx::judge_against`]).
pub(crate) struct JudgedRecording {
    pub(crate) id: i64,
    pub(crate) uuid: String,
    pub(crate) verdict: Verdict,
    pub(crate) evidence: Vec<Evidence>,
}

fn ids(json: &str) -> Vec<i64> {
    let mut v: Vec<i64> = serde_json::from_str(json).unwrap_or_default();
    v.sort_unstable();
    v.dedup();
    v
}

fn texts(json: &str) -> Vec<String> {
    let mut v: Vec<String> = serde_json::from_str::<Vec<Value>>(json)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|x| x.as_str().map(str::to_owned))
        .collect();
    v.sort();
    v.dedup();
    v
}

/// One track of a recording, with its album, as `recording_candidates` reads them.
#[derive(Deserialize)]
struct OnAlbum {
    release: i64,
    disc: i64,
    number: Option<i64>,
    title: Option<String>,
    /// Its primary type.
    kind: Option<String>,
    types: Vec<String>,
    others: i64,
}

fn on_albums(json: &str) -> Result<Vec<OnAlbum>> {
    serde_json::from_str(json).map_err(|e| crate::merge::corrupt("track", &e))
}

impl OnAlbum {
    /// What it says about a song of this title. A single named after the song says nothing: that is
    /// also what a stream whose service named no album is given (`remote.rs`).
    fn says(&self, song: &str) -> AlbumSays {
        let single = self.kind.as_deref() == Some(PrimaryType::Single.as_str());
        if single && self.types.is_empty() && self.others == 0 && self.title.as_deref() == Some(song) {
            return AlbumSays::default();
        }
        AlbumSays {
            title: self.title.clone().unwrap_or_default(),
            types: self.types.iter().filter_map(|t| SecondaryType::parse(t)).collect(),
            others: self.others != 0,
        }
    }
}

/// What was found to be which MusicBrainz record of its own kind (`recording`, `release_group` or `artist`), by more than its name.
pub(crate) async fn linked_mbids(conn: &mut SqliteConnection, kind: &'static str) -> Result<Vec<(i64, String)>> {
    let sql = format!(
        "SELECT {kind}_id, external_id FROM source_link WHERE {kind}_id IS NOT NULL AND source = 'musicbrainz'
           AND kind = '{kind}' AND state = 'linked' AND method <> 'text' ORDER BY id"
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql)).fetch_all(conn).await?)
}

/// Whom a recording's credit names, in its order.
#[derive(sqlx::FromRow)]
struct Named {
    id: i64,
    artist: i64,
    name: String,
}

async fn credited(conn: &mut SqliteConnection, only: Option<&str>) -> Result<HashMap<i64, Vec<Named>>> {
    let rows: Vec<Named> = sqlx::query_as(
        "SELECT r.id, p.artist_id AS artist, p.credited_as AS name FROM recording r
           JOIN artist_credit_part p ON p.credit_id = r.credit_id
          WHERE ?1 IS NULL OR r.id IN (SELECT value FROM json_each(?1)) ORDER BY r.id, p.position",
    )
    .bind(only)
    .fetch_all(conn)
    .await?;
    let mut out: HashMap<i64, Vec<Named>> = HashMap::new();
    for n in rows {
        out.entry(n.id).or_default().push(n);
    }
    Ok(out)
}

/// What the index knows about these recordings (a JSON id list; `None`: every one), by id.
pub(crate) async fn recording_candidates(
    conn: &mut SqliteConnection,
    only: Option<String>,
) -> Result<Vec<Candidate<RecordingFacts>>> {
    let mut linked: HashMap<i64, Vec<String>> = HashMap::new();
    for (id, mbid) in linked_mbids(&mut *conn, "recording").await? {
        linked.entry(id).or_default().push(mbid);
    }
    let mut named = credited(&mut *conn, only.as_deref()).await?;
    let misplaced = misplaced(&mut *conn).await?;
    let rows = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", r.uuid AS "uuid!: String", r.duration_ms,
                      (SELECT text FROM recording_alias a WHERE a.recording_id = r.id AND a.is_primary = 1) AS "title?: String",
                      (SELECT json_group_array(p.artist_id) FROM artist_credit_part p WHERE p.credit_id = r.credit_id) AS "artists!: String",
                      (SELECT json_group_array(e.value) FROM external_id e WHERE e.recording_id = r.id AND e.namespace = 'isrc') AS "isrcs!: String",
                      (SELECT json_group_array(e.value) FROM external_id e WHERE e.recording_id = r.id AND e.namespace = 'mb') AS "mbids!: String",
                      (SELECT json_group_array(json_object('release', t.release_id, 'disc', m.position, 'number', t.position,
                                'title', (SELECT a.text FROM release_alias a WHERE a.release_id = t.release_id AND a.is_primary = 1),
                                'kind', g.primary_type, 'types', json(g.secondary_types),
                                'others', NOT EXISTS (SELECT 1 FROM artist_credit_part mine JOIN artist_credit_part theirs
                                  ON theirs.artist_id = mine.artist_id
                                  WHERE mine.credit_id = r.credit_id AND theirs.credit_id IN (rel.credit_id, g.credit_id))))
                         FROM track t JOIN medium m ON m.id = t.medium_id JOIN release rel ON rel.id = t.release_id
                         JOIN release_group g ON g.id = rel.release_group_id
                        WHERE t.recording_id = r.id) AS "albums!: String",
                      (SELECT group_concat(a.text, ' | ') FROM track t JOIN release_alias a ON a.release_id = t.release_id
                        WHERE t.recording_id = r.id) AS "release_titles?: String"
               FROM recording r WHERE ?1 IS NULL OR r.id IN (SELECT value FROM json_each(?1)) ORDER BY r.id"#,
            only
        )
        .fetch_all(&mut *conn)
        .await?;
    rows.into_iter()
        .map(|r| {
            let albums = on_albums(&r.albums)?;
            let title = r.title.as_deref().unwrap_or_default();
            let parsed = Title::parse(title);
            let credit = named.remove(&r.id).unwrap_or_default();
            let others: Vec<String> = credit.iter().skip(1).map(|n| n.name.clone()).collect();
            let says: Vec<AlbumSays> = albums.iter().map(|a| a.says(title)).collect();
            let facts = RecordingFacts {
                mbids: texts(&r.mbids),
                linked: linked.remove(&r.id).unwrap_or_default(),
                isrcs: texts(&r.isrcs),
                artists: ids(&r.artists),
                lead: credit.first().map(|n| n.artist),
                guests: Guests::of(&others, parsed.guests()),
                less_album: albums.iter().find_map(|a| without_album(&parsed, a.title.as_deref()?)),
                title: parsed,
                duration_ms: r.duration_ms.and_then(|d| u64::try_from(d).ok()),
                releases: albums
                    .iter()
                    .map(|a| Placement {
                        misplaced: misplaced.contains(&(a.release, r.id)),
                        ..Placement::at(a.release, a.number.map(|n| (a.disc, n)))
                    })
                    .collect(),
                heard_on: HeardOn::of(&says),
                albums: albums.iter().filter_map(|a| a.title.as_deref()).map(album_key).collect(),
                remastered: [r.title.as_deref(), r.release_titles.as_deref()]
                    .into_iter()
                    .flatten()
                    .any(mentions_remaster),
            };
            Ok(Candidate { id: r.id, uuid: r.uuid, facts })
        })
        .collect()
}

/// Every recording, judged against those it may be one with.
async fn recordings_judged(conn: &mut SqliteConnection) -> Result<Read<RecordingFacts>> {
    let cands = recording_candidates(conn, None).await?;
    let mut buckets: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, c) in cands.iter().enumerate() {
        let f = &c.facts;
        for v in &f.isrcs {
            buckets.entry(format!("isrc\u{1f}{v}")).or_default().push(i);
        }
        for v in f.mbids.iter().chain(&f.linked) {
            buckets.entry(format!("mb\u{1f}{v}")).or_default().push(i);
        }
        for name in f.title.names().into_iter().chain(f.less_album.clone()) {
            buckets.entry(format!("text\u{1f}{:?}\u{1f}{name}", f.artists)).or_default().push(i);
            // One credit may name a guest another leaves out.
            if let Some(lead) = f.lead {
                buckets.entry(format!("lead\u{1f}{lead}\u{1f}{name}")).or_default().push(i);
            }
        }
    }
    let judging = judge_buckets(&cands, buckets.into_values(), identity::judge_recordings);
    Ok(Read { cands, judging })
}

/// What tells whether an album's name says enough: its songs' lengths, its artist's name, and whether it was
/// only made up for a stream that named no album (its type is then said by no source).
#[derive(sqlx::FromRow)]
struct AlbumKind {
    id: i64,
    artist: Option<String>,
    stand_in: bool,
    lengths: String,
}

async fn album_kinds(conn: &mut SqliteConnection) -> Result<HashMap<i64, AlbumKind>> {
    let rows: Vec<AlbumKind> = sqlx::query_as(
        "SELECT g.id,
                (SELECT p.credited_as FROM artist_credit_part p WHERE p.credit_id = g.credit_id AND p.position = 0) AS artist,
                ifnull(g.primary_type, '') = 'single' AND g.mbid IS NULL
                  AND json_extract(g.sources, '$.primary_type') IS NULL
                  AND NOT EXISTS (SELECT 1 FROM release o WHERE o.release_group_id = g.id AND o.owned = 1) AS stand_in,
                (SELECT json_group_array(rec.duration_ms) FROM release r JOIN track t ON t.release_id = r.id
                   JOIN recording rec ON rec.id = t.recording_id WHERE r.release_group_id = g.id) AS lengths
         FROM release_group g",
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|k| (k.id, k)).collect())
}

/// Every album, judged against those it may be an edition of.
async fn groups_judged(conn: &mut SqliteConnection) -> Result<Read<GroupFacts>> {
    // An album found to be one another row already stands for has no id of its own, only the link.
    let linked: HashMap<i64, String> = linked_mbids(&mut *conn, "release_group").await?.into_iter().collect();
    let kinds = album_kinds(&mut *conn).await?;
    let rows = sqlx::query!(
            r#"SELECT g.id AS "id!: i64", g.uuid AS "uuid!: String", g.mbid,
                      (SELECT a.text FROM release r JOIN release_alias a ON a.release_id = r.id AND a.is_primary = 1
                        WHERE r.release_group_id = g.id ORDER BY r.id = g.default_release_id DESC, r.id LIMIT 1) AS "title?: String",
                      (SELECT json_group_array(p.artist_id) FROM artist_credit_part p WHERE p.credit_id = g.credit_id) AS "artists!: String",
                      (SELECT json_group_array(t.recording_id) FROM release r JOIN track t ON t.release_id = r.id
                        WHERE r.release_group_id = g.id) AS "recordings!: String"
               FROM release_group g ORDER BY g.id"#
        )
        .fetch_all(conn)
        .await?;
    let cands: Vec<Candidate<GroupFacts>> = rows
        .into_iter()
        .map(|r| {
            let title = Title::parse(r.title.as_deref().unwrap_or_default());
            let kind = kinds.get(&r.id);
            let artist = kind.and_then(|k| k.artist.as_deref()).unwrap_or_default();
            Candidate {
                id: r.id,
                uuid: r.uuid,
                facts: GroupFacts {
                    mbid: r.mbid.or_else(|| linked.get(&r.id).cloned()),
                    artists: ids(&r.artists),
                    recordings: ids(&r.recordings),
                    lengths_ms: kind.and_then(|k| serde_json::from_str(&k.lengths).ok()).unwrap_or_default(),
                    self_titled: is_self_titled(title.core(), artist),
                    stand_in: kind.is_some_and(|k| k.stand_in),
                    title,
                },
            }
        })
        .collect();
    let mut buckets: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, c) in cands.iter().enumerate() {
        if let Some(m) = &c.facts.mbid {
            buckets.entry(format!("mb\u{1f}{m}")).or_default().push(i);
        }
        let core = c.facts.title.core_key();
        if !core.is_empty() {
            buckets.entry(format!("text\u{1f}{:?}\u{1f}{}", c.facts.artists, core.as_str())).or_default().push(i);
        }
    }
    let judging = judge_buckets(&cands, buckets.into_values(), identity::judge_groups);
    Ok(Read { cands, judging })
}

/// Everything of one kind read and judged, for [`WriteTx::apply`].
pub(crate) struct Read<F> {
    pub(crate) cands: Vec<Candidate<F>>,
    pub(crate) judging: Judging,
}

/// What reads and judges a kind, on the connection it is given.
type Judge<T> = for<'c> fn(&'c mut SqliteConnection) -> Pin<Box<dyn Future<Output = Result<T>> + Send + 'c>>;

/// Judged this often without the writer before it is held for the judging. Just after a start every job changes the
/// library, and judging it under the writer kept what people save waiting for seconds.
const TRIES: u32 = 4;

impl Store {
    /// What `judge` finds, and the writer to apply it with: the library is as it was judged.
    async fn judged<T>(&self, judge: Judge<T>) -> Result<(WriteTx, T)> {
        for _ in 0..TRIES {
            let (at, found) = {
                let mut conn = self.reader().acquire().await?;
                (generation(&mut conn).await?, judge(&mut conn).await?)
            };
            let mut tx = self.write().await?;
            if generation(tx.conn()).await? == at {
                return Ok((tx, found));
            }
        }
        let mut tx = self.write().await?;
        let found = judge(tx.conn()).await?;
        Ok((tx, found))
    }

    /// [`WriteTx::identify`], holding the writer only for what comes of it. What was judged is judged
    /// again when the library changed meanwhile, at last under the writer.
    pub async fn identify(&self) -> Result<IdentifyReport> {
        let mut report = IdentifyReport::default();
        let (mut tx, artists) = self.judged(|c| Box::pin(artists_judged(c))).await?;
        tx.apply_artists(artists, &mut report).await?;
        report.names_parted = tx.part_joint_names().await?;
        tx.commit().await?;

        let (mut tx, songs) = self.judged(|c| Box::pin(recordings_judged(c))).await?;
        tx.apply_recordings(songs, &mut report).await?;
        tx.commit().await?;

        let (mut tx, groups) = self.judged(|c| Box::pin(groups_judged(c))).await?;
        tx.apply_groups(groups, &mut report).await?;
        tx.identify_tagless(&mut report).await?;
        tx.join_by_cover(&mut report).await?;
        tx.join_fragments(&mut report).await?;
        tx.commit().await?;
        self.relate_versions().await?;
        Ok(report)
    }
}

impl WriteTx {
    /// Run the passes: artists first, then recordings (shared recordings are what groups editions).
    pub async fn identify(&mut self) -> Result<IdentifyReport> {
        let mut report = IdentifyReport::default();
        let artists = artists_judged(self.conn()).await?;
        self.apply_artists(artists, &mut report).await?;
        report.names_parted = self.part_joint_names().await?;
        let songs = recordings_judged(self.conn()).await?;
        self.apply_recordings(songs, &mut report).await?;
        let groups = groups_judged(self.conn()).await?;
        self.apply_groups(groups, &mut report).await?;
        self.identify_tagless(&mut report).await?;
        self.join_by_cover(&mut report).await?;
        self.join_fragments(&mut report).await?;
        Ok(report)
    }

    /// The owner's "inherit + review": a release whose title was guessed (a file with no album
    /// tag, named after its folder) joins the one tagged release of that folder, and a review
    /// item asks to confirm it (rejecting undoes the merge). Nothing happens when the guessed
    /// release spans folders or its folder holds no tagged release, or several.
    async fn identify_tagless(&mut self, report: &mut IdentifyReport) -> Result<()> {
        let guessed = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", r.uuid AS "uuid!: String",
                      min(rtrim(f.path, replace(f.path, '/', ''))) AS "dir!: String", min(f.dir_id) AS "lib!: i64",
                      COUNT(DISTINCT f.dir_id || ':' || rtrim(f.path, replace(f.path, '/', ''))) AS "dirs!: i64"
               FROM release r
               JOIN release_alias a ON a.release_id = r.id AND a.is_primary = 1 AND a.source = 'inferred'
               JOIN track t ON t.release_id = r.id JOIN copy c ON c.track_id = t.id JOIN file f ON f.id = c.file_id
               GROUP BY r.id ORDER BY r.id"#
        )
        .fetch_all(self.conn())
        .await?;
        let refused = self.refused_pairs().await?;
        for g in guessed.into_iter().filter(|g| g.dirs == 1 && g.dir.ends_with('/')) {
            // The folder's files: "dir/" < path < "dir0", and no deeper '/'.
            let upper = format!("{}0", &g.dir[..g.dir.len() - 1]);
            let tagged = sqlx::query!(
                r#"SELECT DISTINCT r.id AS "id!: i64", r.uuid AS "uuid!: String"
                   FROM file f JOIN copy c ON c.file_id = f.id JOIN track t ON t.id = c.track_id
                   JOIN release r ON r.id = t.release_id
                   JOIN release_alias a ON a.release_id = r.id AND a.is_primary = 1
                   WHERE f.dir_id = ?4 AND f.path > ?1 AND f.path < ?2 AND instr(substr(f.path, length(?1) + 1), '/') = 0
                     AND r.id <> ?3 AND a.source <> 'inferred'"#,
                g.dir,
                upper,
                g.id,
                g.lib
            )
            .fetch_all(self.conn())
            .await?;
            let [target] = tagged.as_slice() else { continue };
            let subj = subjects(&g.uuid, &target.uuid);
            if refused.contains(&subj) {
                continue;
            }
            let folder = g.dir.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_owned();
            let evidence = vec![Evidence::SameFolder { folder }];
            let why = Decision {
                actor: Actor::Auto,
                features: Some(serde_json::to_value(&evidence).unwrap_or_default()),
                evidence: evidence.clone(),
                confidence: Some(TAGLESS_CONFIDENCE),
                scorer: Some(identity::RULE_SET),
            };
            let event = self.merge(MergeKind::Release, g.id, target.id, &why).await?;
            let (evidence, now) = (serde_json::to_string(&evidence).unwrap_or_default(), self.now().0);
            let review_uuid = crate::library::public_id();
            sqlx::query!(
                "INSERT INTO review_item (uuid, kind, subjects, evidence, features, scorer, confidence, created_at, event_id)
                 VALUES (?, 'merge_releases', ?, ?, ?, ?, ?, ?, ?)",
                review_uuid,
                subj,
                evidence,
                evidence,
                identity::RULE_SET,
                TAGLESS_CONFIDENCE,
                now,
                event
            )
            .execute(self.conn())
            .await?;
            report.releases_merged += 1;
            report.reviews_opened += 1;
        }
        Ok(())
    }

    /// The recordings among `ids` that are (or may be) the one `facts` describe, by the rules the
    /// scan's merges use: what a stream about to be added is judged against (`remote.rs`).
    pub(crate) async fn judge_against(&mut self, ids: &[i64], facts: &RecordingFacts) -> Result<Vec<JudgedRecording>> {
        let list = crate::browse::id_list(ids)?;
        Ok(recording_candidates(self.conn(), Some(list))
            .await?
            .into_iter()
            .map(|c| {
                let (verdict, evidence) = identity::judge_recordings(&c.facts, facts);
                JudgedRecording { id: c.id, uuid: c.uuid, verdict, evidence }
            })
            .filter(|j| j.verdict != Verdict::Distinct)
            .collect())
    }

    async fn apply_artists(&mut self, read: Read<Known>, report: &mut IdentifyReport) -> Result<()> {
        let Read { cands, judging } = read;
        report.buckets_skipped += judging.skipped.len() as u64;
        let keeps = |c: &Candidate<Known>| c.facts.rank();
        let conflict = |a: &Candidate<Known>, b: &Candidate<Known>| a.facts.is_not(&b.facts);
        let done = self.apply(MergeKind::Artist, ReviewKind::MergeArtists, &cands, judging, keeps, conflict).await?;
        report.artists_merged += done.merged;
        report.reviews_opened += done.opened;
        report.reviews_settled += done.settled;
        Ok(())
    }

    async fn apply_recordings(&mut self, read: Read<RecordingFacts>, report: &mut IdentifyReport) -> Result<()> {
        let Read { cands, judging } = read;
        report.buckets_skipped += judging.skipped.len() as u64;
        // The one at its own place, then the one that names every guest, so that neither is lost.
        let keeps = |c: &Candidate<RecordingFacts>| {
            let f = &c.facts;
            (!f.mbids.is_empty(), !f.releases.iter().any(|p| p.misplaced), f.artists.len())
        };
        let conflict = |a: &RecordingFacts, b: &RecordingFacts| {
            let known = !a.mbids.is_empty() && !b.mbids.is_empty();
            identity::two_tracks(a, b)
                || identity::guests_disagree(a, b)
                || (known && !a.mbids.iter().any(|m| b.mbids.contains(m)))
        };
        let done = self
            .apply(MergeKind::Recording, ReviewKind::MergeRecordings, &cands, judging, keeps, |a, b| {
                conflict(&a.facts, &b.facts)
            })
            .await?;
        report.recordings_merged += done.merged;
        report.reviews_opened += done.opened;
        report.reviews_settled += done.settled;
        Ok(())
    }

    async fn apply_groups(&mut self, read: Read<GroupFacts>, report: &mut IdentifyReport) -> Result<()> {
        let Read { cands, judging } = read;
        report.buckets_skipped += judging.skipped.len() as u64;
        let keeps = |c: &Candidate<GroupFacts>| c.facts.mbid.is_some();
        let conflict = |a: &Candidate<GroupFacts>, b: &Candidate<GroupFacts>| matches!((&a.facts.mbid, &b.facts.mbid), (Some(x), Some(y)) if x != y);
        let done =
            self.apply(MergeKind::ReleaseGroup, ReviewKind::GroupEditions, &cands, judging, keeps, conflict).await?;
        report.groups_merged += done.merged;
        report.reviews_opened += done.opened;
        report.reviews_settled += done.settled;
        Ok(())
    }

    /// Merge connected merge verdicts into one survivor each; open review items for the rest, and
    /// close the open ones no rule asks any more.
    async fn apply<F, K: Ord>(
        &mut self,
        kind: MergeKind,
        review_kind: ReviewKind,
        cands: &[Candidate<F>],
        judging: Judging,
        keeps: impl Fn(&Candidate<F>) -> K,
        conflict: impl Fn(&Candidate<F>, &Candidate<F>) -> bool,
    ) -> Result<Applied> {
        let refused = self.refused_pairs().await?;
        let Links { mut comps, why: link, one, reviews } = links(cands, &judging.worth, &refused);
        // MusicBrainz, a person or one release keeps these two apart, and no rule said they are one.
        let apart = |a: usize, b: usize| {
            !one.contains(&(a.min(b), a.max(b)))
                && (conflict(&cands[a], &cands[b]) || refused.contains(&subjects(&cands[a].uuid, &cands[b].uuid)))
        };
        let mut merged_away = BTreeSet::new();
        let mut merged = 0;
        for group in comps.groups().into_iter().filter(|g| g.len() > 1) {
            // The survivor: what `keeps` ranks first, else the oldest.
            let Some(survivor) = group.iter().copied().min_by_key(|i| std::cmp::Reverse(keeps(&cands[*i]))) else {
                continue;
            };
            for m in joining(&group, survivor, apart) {
                let (evidence, confidence) = link.get(&m).cloned().unwrap_or_default();
                let why = Decision::by_rule(evidence, confidence);
                self.merge(kind, cands[m].id, cands[survivor].id, &why).await?;
                merged_away.insert(m);
                merged += 1;
            }
        }

        let mut opened = 0;
        let mut asked = HashSet::new();
        for (j, confidence) in reviews {
            if merged_away.contains(&j.a) || merged_away.contains(&j.b) || comps.root(j.a) == comps.root(j.b) {
                continue;
            }
            let pair = [cands[j.a].uuid.as_str(), &cands[j.b].uuid];
            opened += self.open_review(review_kind.as_str(), pair, &j.evidence, confidence).await?;
            asked.insert(subjects(pair[0], pair[1]));
        }
        let index: HashMap<&str, usize> =
            (0..cands.len()).filter(|i| !merged_away.contains(i)).map(|i| (cands[i].uuid.as_str(), i)).collect();
        let settled =
            self.close_unasked(review_kind, |s, pair| !asked.contains(s) && !judging.left_out(&index, pair)).await?;
        Ok(Applied { merged, opened, settled })
    }

    /// Close the open questions of `kind` that are `settled` (given their subjects, as stored and as
    /// uuids). One that asks to confirm a merge already made is about no pair and stays.
    async fn close_unasked(&mut self, kind: ReviewKind, settled: impl Fn(&str, &[String]) -> bool) -> Result<u64> {
        let (kind, now) = (kind.as_str(), self.now().0);
        let open = sqlx::query!(
            r#"SELECT id AS "id!: i64", subjects AS "subjects!: String" FROM review_item
               WHERE kind = ? AND state = 'open' AND event_id IS NULL"#,
            kind
        )
        .fetch_all(self.conn())
        .await?;
        let mut close = Vec::new();
        for q in open {
            let pair: Vec<String> =
                serde_json::from_str(&q.subjects).map_err(|e| crate::merge::corrupt("review_item", &e))?;
            if settled(&q.subjects, &pair) {
                close.push(q.id);
            }
        }
        let close = crate::browse::id_list(&close)?;
        Ok(sqlx::query!(
            "UPDATE review_item SET state = 'expired', decided_at = ? WHERE id IN (SELECT value FROM json_each(?))",
            now,
            close
        )
        .execute(self.conn())
        .await?
        .rows_affected())
    }

    /// Ask the owner whether two things are one, unless that is open or a person has answered it (0
    /// then). A question that only expired, because the rules decided it or a side was gone, may come
    /// up again as a new one.
    pub(crate) async fn open_review(
        &mut self,
        kind: &str,
        pair: [&str; 2],
        evidence: &[Evidence],
        confidence: f64,
    ) -> Result<u64> {
        let subj = subjects(pair[0], pair[1]);
        let evidence = serde_json::to_string(evidence).unwrap_or_default();
        let (now, review_uuid) = (self.now().0, crate::library::public_id());
        Ok(sqlx::query!(
            "INSERT INTO review_item (uuid, kind, subjects, evidence, features, scorer, confidence, created_at)
             SELECT ?, ?, ?, ?, ?, ?, ?, ? WHERE NOT EXISTS
               (SELECT 1 FROM review_item WHERE kind = ? AND subjects = ? AND state <> 'expired')",
            review_uuid,
            kind,
            subj,
            evidence,
            evidence,
            identity::RULE_SET,
            confidence,
            now,
            kind,
            subj
        )
        .execute(self.conn())
        .await?
        .rows_affected())
    }
}

#[cfg(test)]
#[path = "identify_apart_tests.rs"]
mod apart_tests;

#[cfg(test)]
pub(crate) mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::time::DurationMs;

    use super::*;
    use crate::Store;
    use crate::identify_pairs::MAX_BUCKET;
    use crate::testutil::{add_file, artist, file, store};

    pub(crate) fn kate(path: &str, album: &str, title: &str, ms: u64) -> crate::NewLocalFile {
        let mut f = file(path, title, 3, Codec::Opus);
        f.tags.album = album.into();
        f.tags.artists = vec![artist("Kate Bush")];
        f.tags.album_artists = vec![artist("Kate Bush")];
        f.duration = Some(DurationMs(ms));
        f
    }

    pub(crate) async fn identify(store: &Store) -> IdentifyReport {
        store.identify().await.unwrap()
    }

    pub(crate) async fn count(store: &Store, sql: &str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned())).fetch_one(store.reader()).await.unwrap()
    }

    /// A file with no album or artist tags: the scanner's guesses (album = folder name).
    fn tagless(path: &str, title: &str) -> crate::NewLocalFile {
        let mut f = file(path, title, 1, Codec::Aac);
        let folder = path.rsplit('/').nth(1).unwrap_or_default();
        f.tags.album = folder.into();
        f.tags.artists = vec![artist("Unknown artist")];
        f.tags.album_artists = vec![artist("Unknown artist")];
        f.tags.track = None;
        f.tags.edition.album_from = crate::AlbumFrom::Path;
        f
    }

    fn bob(path: &str, title: &str, n: u32) -> crate::NewLocalFile {
        let mut f = file(path, title, n, Codec::Opus);
        f.tags.album = "Live at Montreux".into();
        f.tags.artists = vec![artist("Bob James")];
        f.tags.album_artists = vec![artist("Bob James")];
        f
    }

    const MONTREUX: &str = "Originals/Downloads/Bob James - Live At Montreux";

    /// homeserver: an untagged video beside the tagged album. The owner's "inherit +
    /// review": it joins the album at once, and a review item asks to confirm.
    #[tokio::test]
    async fn a_tagless_file_joins_its_folders_album_and_asks() {
        let (store, _dir) = store().await;
        add_file(
            &store,
            &tagless(&format!("{MONTREUX}/Bob James - Live At Montreux - Nightcrawler.mp4"), "Nightcrawler"),
        )
        .await;
        add_file(
            &store,
            &bob(&format!("{MONTREUX}/Bob James - Live At Montreux - Nightcrawler.opus"), "Night Crawler", 1),
        )
        .await;
        add_file(&store, &bob(&format!("{MONTREUX}/02.opus"), "Westchester Lady", 2)).await;
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 2);
        let r = identify(&store).await;
        assert_eq!((r.releases_merged, r.reviews_opened), (1, 1), "{r:?}");
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 1);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release_group").await, 1, "the guessed group went with it");
        assert_eq!(count(&store, "SELECT COUNT(*) FROM track").await, 3);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM medium").await, 1, "one disc: the guessed one was emptied");
        let title: String = sqlx::query_scalar("SELECT text FROM release_alias WHERE is_primary = 1")
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert_eq!(title, "Live at Montreux", "the tagged title stays primary");
        assert_eq!(
            count(&store, "SELECT COUNT(*) FROM review_item WHERE kind = 'merge_releases' AND state = 'open' AND event_id IS NOT NULL")
                .await,
            1
        );
        assert_eq!(identify(&store).await, IdentifyReport::default(), "idempotent");
    }

    /// Rejecting the item undoes the merge exactly, and the pair is never joined again.
    #[tokio::test]
    async fn rejecting_a_tagless_join_undoes_it_for_good() {
        let (store, _dir) = store().await;
        add_file(&store, &tagless(&format!("{MONTREUX}/x.mp4"), "Nightcrawler")).await;
        add_file(&store, &bob(&format!("{MONTREUX}/01.opus"), "Night Crawler", 1)).await;
        // Which songs are a concert's is worked out anew each time, from the album's name: no part of the merge.
        store.relate_versions().await.unwrap();
        let before = crate::merge::tests::dump(&store).await;
        identify(&store).await;
        let item: i64 = sqlx::query_scalar("SELECT id FROM review_item").fetch_one(store.reader()).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let out =
            tx.decide_review(chorus_domain::id::Id::from_raw(item), crate::ReviewVerdict::Reject, owner).await.unwrap();
        tx.commit().await.unwrap();
        assert!(matches!(out, crate::ReviewOutcome::Undone { .. }), "{out:?}");
        assert_eq!(crate::merge::tests::dump(&store).await, before, "every row back as it was");
        assert_eq!(count(&store, "SELECT COUNT(*) FROM redirect").await, 0);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM match_label WHERE label = 0").await, 1, "one negative label");
        assert_eq!(identify(&store).await, IdentifyReport::default(), "never joined again");
    }

    /// Accepting keeps the merge; a folder with two tagged albums adopts nothing.
    #[tokio::test]
    async fn accepting_keeps_it_and_an_ambiguous_folder_is_left_alone() {
        let (store, _dir) = store().await;
        add_file(&store, &tagless(&format!("{MONTREUX}/x.mp4"), "Nightcrawler")).await;
        add_file(&store, &bob(&format!("{MONTREUX}/01.opus"), "Night Crawler", 1)).await;
        identify(&store).await;
        let item: i64 = sqlx::query_scalar("SELECT id FROM review_item").fetch_one(store.reader()).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
        let out =
            tx.decide_review(chorus_domain::id::Id::from_raw(item), crate::ReviewVerdict::Accept, owner).await.unwrap();
        tx.commit().await.unwrap();
        assert!(matches!(out, crate::ReviewOutcome::Confirmed { .. }), "{out:?}");
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 1);

        let jl = "SORT/Downloads/Jordan Lake Sessions 2";
        add_file(&store, &tagless(&format!("{jl}/y.ogg"), "Something")).await;
        for (n, album) in
            [(1, "The Jordan Lake Sessions: Volumes 1 and 2"), (2, "The Jordan Lake Sessions: Volumes 3 and 4")]
        {
            let mut f = bob(&format!("{jl}/{n}.opus"), &format!("Song {n}"), n);
            f.tags.album = album.into();
            add_file(&store, &f).await;
        }
        assert_eq!(identify(&store).await.releases_merged, 0, "two tagged albums: no guess");
    }

    /// Kate Bush "Cloudbusting" vs "- 2018 Remaster", 1 s apart, different ISRCs.
    #[tokio::test]
    async fn a_remaster_merges_and_its_editions_group() {
        let (store, _dir) = store().await;
        // Both have all they should, a first song and nothing else: pieces of one album would become one.
        for (path, album, title, ms) in [
            ("Sync/KB/HoL/01.opus", "Hounds of Love", "Cloudbusting", 309_000),
            ("Sync/KB/HoL18/01.opus", "Hounds of Love (2018 Remaster)", "Cloudbusting - 2018 Remaster", 310_000),
        ] {
            let mut f = kate(path, album, title, ms);
            f.tags.track = Some(1);
            add_file(&store, &f).await;
        }
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release_group").await, 2);
        let r = identify(&store).await;
        assert_eq!((r.recordings_merged, r.groups_merged, r.reviews_opened), (1, 1, 0), "{r:?}");
        assert_eq!(count(&store, "SELECT COUNT(*) FROM recording").await, 1);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 2, "editions stay separate");
        assert_eq!(count(&store, "SELECT COUNT(DISTINCT release_group_id) FROM release").await, 1);
        let ev: String = sqlx::query_scalar("SELECT evidence FROM event WHERE kind = 'merge' ORDER BY id LIMIT 1")
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert!(ev.contains("\"duration\"") && ev.contains("cloudbusting"), "{ev}");
        assert_eq!(identify(&store).await, IdentifyReport::default(), "idempotent");
    }

    #[tokio::test]
    async fn doubtful_pairs_become_one_review_item() {
        let (store, _dir) = store().await;
        add_file(&store, &kate("Sync/KB/A/03.opus", "Hounds of Love", "Cloudbusting", 309_000)).await;
        add_file(&store, &kate("Sync/KB/B/03.opus", "The Whole Story", "Cloudbusting", 313_500)).await;
        let r = identify(&store).await;
        assert_eq!((r.recordings_merged, r.reviews_opened), (0, 1), "{r:?}");
        assert_eq!(identify(&store).await.reviews_opened, 0, "asked once");
        let kind: String = sqlx::query_scalar("SELECT kind FROM review_item").fetch_one(store.reader()).await.unwrap();
        assert_eq!(kind, "merge_recordings");
    }

    #[tokio::test]
    async fn an_undone_merge_is_never_redone() {
        let (store, _dir) = store().await;
        add_file(&store, &kate("Sync/KB/A/03.opus", "Hounds of Love", "Cloudbusting", 309_000)).await;
        add_file(&store, &kate("Sync/KB/B/03.opus", "The Whole Story", "Cloudbusting", 309_500)).await;
        assert_eq!(identify(&store).await.recordings_merged, 1);
        let event: i64 =
            sqlx::query_scalar("SELECT id FROM event WHERE kind = 'merge'").fetch_one(store.reader()).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(count(&store, "SELECT COUNT(*) FROM recording").await, 2);
        assert_eq!(identify(&store).await.recordings_merged, 0);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM recording").await, 2);
    }

    /// Still Fools (owner, 2026-12-15): the song streamed first, with no track number, then its album
    /// arrived as files. It must be one row, number 1, with both copies on it.
    #[tokio::test]
    async fn a_stream_of_an_albums_song_joins_its_track() {
        let (store, _dir) = store().await;
        let fools = || vec![artist("Still Fools")];
        let mut tx = store.write().await.unwrap();
        tx.materialise_stream(&crate::NewStream {
            stream: "ytmusic:4IJI6soiQhI".parse().unwrap(),
            title: "Lord of Light".into(),
            artists: fools(),
            album: Some("Still Fools".into()),
            year: Some(2016),
            duration: Some(DurationMs(333_000)),
            place: crate::TrackPlace::default(),
        })
        .await
        .unwrap();
        tx.commit().await.unwrap();
        for (n, title, ms) in [(1, "Lord Of Light", 332_000), (2, "Higher Into The Fire", 344_000)] {
            let mut f = file(&format!("Bought/Still Fools/{n}.flac"), title, n, Codec::Flac);
            f.tags.album = "Still Fools".into();
            f.tags.artists = fools();
            f.tags.album_artists = fools();
            f.duration = Some(DurationMs(ms));
            add_file(&store, &f).await;
        }
        assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, 1, "one album");
        let before = crate::merge::tests::dump(&store).await;
        identify(&store).await;
        assert_eq!(count(&store, "SELECT COUNT(*) FROM track").await, 2, "no second Lord of Light");
        assert_eq!(count(&store, "SELECT COUNT(*) FROM track WHERE position IS NULL").await, 0, "it kept its number");
        let copies = "SELECT COUNT(*) FROM copy c JOIN track t ON t.id = c.track_id WHERE t.position = 1";
        assert_eq!(count(&store, copies).await, 2, "the file and the stream");
        assert_eq!(identify(&store).await, IdentifyReport::default(), "idempotent");
        let event = "SELECT id FROM event WHERE kind = 'merge' AND undone_by IS NULL ORDER BY id DESC LIMIT 1";
        let event = count(&store, event).await;
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(crate::merge::tests::dump(&store).await, before, "taken back whole");
    }

    /// Open questions from an older rule set go when the rules decide the pair themselves.
    #[tokio::test]
    async fn a_question_the_rules_now_decide_is_closed() {
        let (store, _dir) = store().await;
        add_file(&store, &kate("KB/A/03.opus", "Hounds of Love", "Cloudbusting", 309_000)).await;
        add_file(&store, &kate("KB/B/03.opus", "The Whole Story", "Cloudbusting", 313_000)).await;
        assert_eq!(identify(&store).await.reviews_opened, 1);
        rename_album(&store, "The Whole Story", "Greatest Hits").await;
        let r = identify(&store).await;
        assert_eq!((r.recordings_merged, r.reviews_opened, r.reviews_settled), (1, 0, 1), "{r:?}");
        assert_eq!(store.open_reviews().await.unwrap(), 0);
        let why: String = sqlx::query_scalar("SELECT evidence FROM event WHERE kind = 'merge'")
            .fetch_one(store.reader())
            .await
            .unwrap();
        assert!(why.contains("compilation"), "the journal says why: {why}");
    }

    async fn rename_album(store: &Store, from: &str, to: &str) {
        let mut tx = store.write().await.unwrap();
        sqlx::query("UPDATE release_alias SET text = ? WHERE text = ?")
            .bind(to)
            .bind(from)
            .execute(tx.conn())
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }

    /// A question the rules closed comes back when the facts turn doubtful again; one a person
    /// answered never does.
    #[tokio::test]
    async fn an_expired_question_is_asked_again_and_a_rejected_one_is_not() {
        let (store, _dir) = store().await;
        add_file(&store, &kate("KB/A/03.opus", "Hounds of Love", "Cloudbusting", 309_000)).await;
        add_file(&store, &kate("KB/B/03.opus", "The Whole Story", "Cloudbusting", 313_000)).await;
        assert_eq!(identify(&store).await.reviews_opened, 1);
        // Taken for a concert, the rules keep it apart by themselves.
        rename_album(&store, "The Whole Story", "Live in Paris").await;
        let r = identify(&store).await;
        assert_eq!((r.recordings_merged, r.reviews_opened, r.reviews_settled), (0, 0, 1), "{r:?}");
        rename_album(&store, "Live in Paris", "The Whole Story").await;
        let r = identify(&store).await;
        assert_eq!((r.reviews_opened, r.reviews_settled), (1, 0), "{r:?}");
        assert_eq!(store.open_reviews().await.unwrap(), 1);
        assert_eq!(identify(&store).await.reviews_opened, 0, "asked once");

        let mut tx = store.write().await.unwrap();
        sqlx::query("UPDATE review_item SET state = 'rejected', decided_at = 1 WHERE state = 'open'")
            .execute(tx.conn())
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(identify(&store).await.reviews_opened, 0, "a person's answer is final");
    }

    /// A title on more recordings than are judged pair by pair: its open question was not answered,
    /// so it stays.
    #[tokio::test]
    async fn a_question_nobody_judged_stays_open() {
        let (store, _dir) = store().await;
        add_file(&store, &kate("KB/A/03.opus", "Hounds of Love", "Cloudbusting", 309_000)).await;
        add_file(&store, &kate("KB/B/03.opus", "The Whole Story", "Cloudbusting", 313_000)).await;
        assert_eq!(identify(&store).await.reviews_opened, 1);
        for i in 0..u64::try_from(MAX_BUCKET).unwrap() {
            let f = kate(&format!("KB/more{i}/03.opus"), &format!("Album {i}"), "Cloudbusting", 400_000 + i * 10_000);
            add_file(&store, &f).await;
        }
        let r = identify(&store).await;
        // By its artists and by its lead artist.
        assert_eq!((r.buckets_skipped, r.reviews_settled), (2, 0), "{r:?}");
        assert_eq!(store.open_reviews().await.unwrap(), 1);
    }

    /// "Untitled" twice on one album stays two songs, however close their lengths.
    #[tokio::test]
    async fn two_tracks_of_one_album_never_merge() {
        let (store, _dir) = store().await;
        let mut a = kate("Sync/KB/A/01.opus", "Album", "Untitled", 60_000);
        a.tags.track = Some(1);
        let mut b = kate("Sync/KB/A/02.opus", "Album", "Untitled", 60_100);
        b.tags.track = Some(2);
        add_file(&store, &a).await;
        add_file(&store, &b).await;
        let r = identify(&store).await;
        assert_eq!((r.recordings_merged, r.reviews_opened), (0, 0), "{r:?}");
    }

    /// An upload filed as a single called like the owned album of its artist, too long or short to be a song
    /// of it, is not asked about; one as long as the album's song is.
    #[tokio::test]
    async fn an_upload_called_like_an_album_is_asked_about_only_when_it_may_be_its_song() {
        use chorus_domain::stream::{ProviderId, StreamRef};
        let upload = |id: &str, ms| crate::NewStream {
            stream: StreamRef::parse(ProviderId::SoundCloud, id).unwrap(),
            title: "Paper Moon".into(),
            artists: vec![artist("Kate Bush")],
            album: None,
            year: None,
            duration: Some(DurationMs(ms)),
            place: crate::TrackPlace::default(),
        };
        for (id, ms, asked) in [("132761225", 169_000, 0), ("132761226", 241_000, 1)] {
            // Each beside the album alone: two uploads of one name would be one song (G-479).
            let (store, _dir) = crate::testutil::store().await;
            add_file(&store, &kate("a/1.opus", "Paper Moon", "Harbour", 240_000)).await;
            let mut tx = store.write().await.unwrap();
            tx.materialise_stream(&upload(id, ms)).await.unwrap();
            tx.commit().await.unwrap();
            identify(&store).await;
            let open = "SELECT COUNT(*) FROM review_item WHERE state = 'open' AND kind = 'group_editions'";
            assert_eq!(count(&store, open).await, asked, "{ms}");
        }
    }
}
