//! The identify stage of a scan: find recordings that are one, and editions of one album
//! (REFACTOR-base-schema.md §5.5, §6; rules in `chorus_domain::identity`).
//!
//! 1. Load what the index knows about every recording (or release group): ids, artists, title,
//!    length, releases.
//! 2. Bucket candidates: by a shared ISRC or MBID, and by (artists, title core). Only pairs within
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

use chorus_domain::curation::ReviewKind;
use chorus_domain::release::{PrimaryType, SecondaryType};
use chorus_domain::title::{Title, album_key, mentions_remaster};
use chorus_metadata::rules::{
    self as identity, AlbumSays, Evidence, GroupFacts, HeardOn, Placement, RecordingFacts, Verdict,
};
use serde::Deserialize;
use serde_json::Value;
use sqlx::sqlite::SqliteConnection;

use crate::merge::{Actor, Decision, MergeKind};
use crate::search::generation;
use crate::{Result, Store, WriteTx};

/// A bucket larger than this is not judged pair by pair (a title like "Intro" by one artist
/// across 300 albums); its pairs would be noise. Logged by the caller through the report.
const MAX_BUCKET: usize = 64;

/// How sure a folder makes us of a tagless file's album: likely, but it is a guess about a file
/// that says nothing, so it is always also put to the owner.
const TAGLESS_CONFIDENCE: f64 = 0.8;

/// How sure it is that an edition whose every song is on a longer one is that one.
const PARTIAL_CONFIDENCE: f64 = 0.9;

/// What one identify pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IdentifyReport {
    pub recordings_merged: u64,
    pub groups_merged: u64,
    /// Guessed albums (tagless files) joined to their folder's album, each with a review item, and
    /// editions that are only a part of a full one.
    pub releases_merged: u64,
    pub reviews_opened: u64,
    /// Open questions the rules don't ask any more.
    pub reviews_settled: u64,
    pub buckets_skipped: u64,
}

/// One candidate: its row id and uuid, plus the facts the rules read.
struct Candidate<F> {
    id: i64,
    uuid: String,
    facts: F,
}

/// A judged pair, by index into the candidate list.
struct Judged {
    a: usize,
    b: usize,
    verdict: Verdict,
    evidence: Vec<Evidence>,
}

/// What judging the buckets came to.
#[derive(Default)]
struct Judging {
    /// The pairs that are, or may be, one.
    worth: Vec<Judged>,
    /// Every pair judged, whatever came of it.
    seen: HashSet<(usize, usize)>,
    /// The buckets too large to judge.
    skipped: Vec<HashSet<usize>>,
}

impl Judging {
    /// Whether this pair (uuids; `index` holds the candidates still there) belonged together in a
    /// bucket but was never judged.
    fn left_out(&self, index: &HashMap<&str, usize>, pair: &[String]) -> bool {
        let [a, b] = pair else { return false };
        let (Some(&a), Some(&b)) = (index.get(a.as_str()), index.get(b.as_str())) else { return false };
        !self.seen.contains(&(a.min(b), a.max(b))) && self.skipped.iter().any(|s| s.contains(&a) && s.contains(&b))
    }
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

/// The pair's subjects as stored in `review_item` and `match_label`: sorted uuids.
fn subjects(a: &str, b: &str) -> String {
    let mut v = [a, b];
    v.sort_unstable();
    serde_json::to_string(&v).unwrap_or_default()
}

/// Union-find over candidate indexes.
struct Components(Vec<usize>);

impl Components {
    fn new(n: usize) -> Self {
        Self((0..n).collect())
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    /// The indexes by what they are joined to, each group in order.
    fn groups(&mut self) -> Vec<Vec<usize>> {
        let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
        for i in 0..self.0.len() {
            members.entry(self.root(i)).or_default().push(i);
        }
        members.into_values().collect()
    }

    fn join(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.root(a), self.root(b));
        if ra != rb {
            self.0[ra.max(rb)] = ra.min(rb);
        }
    }
}

/// Judge every pair of every bucket once.
fn judge_buckets<F>(
    cands: &[Candidate<F>],
    buckets: impl IntoIterator<Item = Vec<usize>>,
    judge: impl Fn(&F, &F) -> (Verdict, Vec<Evidence>),
) -> Judging {
    let mut out = Judging::default();
    for bucket in buckets {
        if bucket.len() < 2 {
            continue;
        }
        if bucket.len() > MAX_BUCKET {
            out.skipped.push(bucket.into_iter().collect());
            continue;
        }
        for (i, &a) in bucket.iter().enumerate() {
            for &b in &bucket[i + 1..] {
                let pair = (a.min(b), a.max(b));
                if !out.seen.insert(pair) {
                    continue;
                }
                let (verdict, evidence) = judge(&cands[pair.0].facts, &cands[pair.1].facts);
                if verdict != Verdict::Distinct {
                    out.worth.push(Judged { a: pair.0, b: pair.1, verdict, evidence });
                }
            }
        }
    }
    out
}

/// What the index knows about these recordings (a JSON id list; `None`: every one), by id.
async fn recording_candidates(
    conn: &mut SqliteConnection,
    only: Option<String>,
) -> Result<Vec<Candidate<RecordingFacts>>> {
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
        .fetch_all(conn)
        .await?;
    rows.into_iter()
        .map(|r| {
            let albums = on_albums(&r.albums)?;
            let title = r.title.as_deref().unwrap_or_default();
            let says: Vec<AlbumSays> = albums.iter().map(|a| a.says(title)).collect();
            let facts = RecordingFacts {
                mbids: texts(&r.mbids),
                isrcs: texts(&r.isrcs),
                artists: ids(&r.artists),
                title: Title::parse(title),
                duration_ms: r.duration_ms.and_then(|d| u64::try_from(d).ok()),
                releases: albums
                    .iter()
                    .map(|a| Placement { release: a.release, at: a.number.map(|n| (a.disc, n)) })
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
        for v in &f.mbids {
            buckets.entry(format!("mb\u{1f}{v}")).or_default().push(i);
        }
        let core = f.title.core_key();
        if !core.is_empty() {
            let key = format!("text\u{1f}{:?}\u{1f}{}", f.artists, core.as_str());
            buckets.entry(key).or_default().push(i);
        }
    }
    let judging = judge_buckets(&cands, buckets.into_values(), identity::judge_recordings);
    Ok(Read { cands, judging })
}

/// Every album, judged against those it may be an edition of.
async fn groups_judged(conn: &mut SqliteConnection) -> Result<Read<GroupFacts>> {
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
        .map(|r| Candidate {
            id: r.id,
            uuid: r.uuid,
            facts: GroupFacts {
                mbid: r.mbid,
                artists: ids(&r.artists),
                title: Title::parse(r.title.as_deref().unwrap_or_default()),
                recordings: ids(&r.recordings),
            },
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
struct Read<F> {
    cands: Vec<Candidate<F>>,
    judging: Judging,
}

impl Store {
    /// [`WriteTx::identify`], holding the writer only for what comes of it. What was judged is judged
    /// again under the writer when the library changed meanwhile.
    pub async fn identify(&self) -> Result<IdentifyReport> {
        let mut report = IdentifyReport::default();
        let (at, songs) = {
            let mut conn = self.reader().acquire().await?;
            (generation(&mut conn).await?, recordings_judged(&mut conn).await?)
        };
        let mut tx = self.write().await?;
        let songs = if generation(tx.conn()).await? == at { songs } else { recordings_judged(tx.conn()).await? };
        tx.apply_recordings(songs, &mut report).await?;
        tx.commit().await?;

        let (at, groups) = {
            let mut conn = self.reader().acquire().await?;
            (generation(&mut conn).await?, groups_judged(&mut conn).await?)
        };
        let mut tx = self.write().await?;
        let groups = if generation(tx.conn()).await? == at { groups } else { groups_judged(tx.conn()).await? };
        tx.apply_groups(groups, &mut report).await?;
        tx.identify_tagless(&mut report).await?;
        tx.identify_partial(&mut report).await?;
        tx.commit().await?;
        Ok(report)
    }
}

impl WriteTx {
    /// Run both passes: recordings first (shared recordings are what groups editions).
    pub async fn identify(&mut self) -> Result<IdentifyReport> {
        let mut report = IdentifyReport::default();
        let songs = recordings_judged(self.conn()).await?;
        self.apply_recordings(songs, &mut report).await?;
        let groups = groups_judged(self.conn()).await?;
        self.apply_groups(groups, &mut report).await?;
        self.identify_tagless(&mut report).await?;
        self.identify_partial(&mut report).await?;
        Ok(report)
    }

    /// An edition that is only a part of another one of its album, and says nothing of itself (no
    /// MusicBrainz id, no edition word), goes into it, so its files become further copies of the full
    /// edition's songs (owner, 2026-12-22: eight downloads of *Radical Action* beside the three CDs).
    async fn identify_partial(&mut self, report: &mut IdentifyReport) -> Result<()> {
        let parts = sqlx::query!(
            r#"SELECT p.id AS "id!: i64", p.uuid AS "uuid!: String", w.id AS "whole!: i64", w.uuid AS "whole_uuid!: String",
                      a.text AS "title!: String",
                      (SELECT COUNT(*) FROM track t WHERE t.release_id = p.id) AS "tracks!: i64",
                      (SELECT COUNT(*) FROM track t WHERE t.release_id = w.id) AS "of!: i64"
               FROM release p
               JOIN release_alias a ON a.release_id = p.id AND a.is_primary = 1
               JOIN release w ON w.release_group_id = p.release_group_id AND w.id <> p.id
               JOIN release_group g ON g.id = p.release_group_id
               WHERE p.mbid IS NULL AND p.disambiguation IS NULL AND p.hidden = 0 AND w.hidden = 0 AND w.owned >= p.owned
                 AND (p.barcode IS NULL OR p.barcode IS w.barcode)
                 AND NOT (g.default_pinned = 1 AND g.default_release_id = p.id)
                 AND EXISTS (SELECT 1 FROM track t WHERE t.release_id = p.id)
                 AND NOT EXISTS (SELECT 1 FROM track t WHERE t.release_id = p.id
                       AND NOT EXISTS (SELECT 1 FROM track o WHERE o.release_id = w.id AND o.recording_id = t.recording_id))
               ORDER BY p.id, w.mbid IS NULL, 7 DESC, w.id"#
        )
        .fetch_all(self.conn())
        .await?;
        let refused = self.refused_pairs().await?;
        let mut gone = HashSet::new();
        for p in parts {
            let says_more = Title::parse(&p.title).has_edition_word() || mentions_remaster(&p.title);
            if p.tracks >= p.of || says_more || gone.contains(&p.id) || gone.contains(&p.whole) {
                continue;
            }
            if refused.contains(&subjects(&p.uuid, &p.whole_uuid)) {
                continue;
            }
            let evidence = vec![Evidence::SharedRecordings { count: usize::try_from(p.tracks).unwrap_or_default() }];
            let why = Decision {
                actor: Actor::Auto,
                features: Some(serde_json::to_value(&evidence).unwrap_or_default()),
                evidence,
                confidence: Some(PARTIAL_CONFIDENCE),
                scorer: Some(identity::RULE_SET),
            };
            self.merge(MergeKind::Release, p.id, p.whole, &why).await?;
            gone.insert(p.id);
            report.releases_merged += 1;
        }
        Ok(())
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

    /// Pairs never to merge again: undone merges and rejected reviews.
    async fn refused_pairs(&mut self) -> Result<HashSet<String>> {
        let rows = sqlx::query_scalar!(
            r#"SELECT subjects AS "s!: String" FROM match_label WHERE label = 0
               UNION SELECT subjects FROM review_item WHERE state = 'rejected'"#
        )
        .fetch_all(self.conn())
        .await?;
        Ok(rows.into_iter().collect())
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

    async fn apply_recordings(&mut self, read: Read<RecordingFacts>, report: &mut IdentifyReport) -> Result<()> {
        let Read { cands, judging } = read;
        report.buckets_skipped += judging.skipped.len() as u64;
        let has_mbid = |c: &Candidate<RecordingFacts>| !c.facts.mbids.is_empty();
        let conflict = |a: &RecordingFacts, b: &RecordingFacts| {
            !a.mbids.is_empty() && !b.mbids.is_empty() && !a.mbids.iter().any(|m| b.mbids.contains(m))
        };
        let done = self
            .apply(MergeKind::Recording, ReviewKind::MergeRecordings, &cands, judging, has_mbid, |a, b| {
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
        let has_mbid = |c: &Candidate<GroupFacts>| c.facts.mbid.is_some();
        let conflict = |a: &Candidate<GroupFacts>, b: &Candidate<GroupFacts>| matches!((&a.facts.mbid, &b.facts.mbid), (Some(x), Some(y)) if x != y);
        let done =
            self.apply(MergeKind::ReleaseGroup, ReviewKind::GroupEditions, &cands, judging, has_mbid, conflict).await?;
        report.groups_merged += done.merged;
        report.reviews_opened += done.opened;
        report.reviews_settled += done.settled;
        Ok(())
    }

    /// Merge connected merge verdicts into one survivor each; open review items for the rest, and
    /// close the open ones no rule asks any more.
    async fn apply<F>(
        &mut self,
        kind: MergeKind,
        review_kind: ReviewKind,
        cands: &[Candidate<F>],
        judging: Judging,
        has_mbid: impl Fn(&Candidate<F>) -> bool,
        conflict: impl Fn(&Candidate<F>, &Candidate<F>) -> bool,
    ) -> Result<Applied> {
        let refused = self.refused_pairs().await?;
        let mut comps = Components::new(cands.len());
        let mut link: HashMap<usize, (Vec<Evidence>, f64)> = HashMap::new();
        let mut reviews = Vec::new();
        for j in &judging.worth {
            if refused.contains(&subjects(&cands[j.a].uuid, &cands[j.b].uuid)) {
                continue;
            }
            match j.verdict {
                Verdict::Merge { confidence } => {
                    comps.join(j.a, j.b);
                    for i in [j.a, j.b] {
                        link.entry(i).or_insert_with(|| (j.evidence.clone(), confidence));
                    }
                }
                Verdict::Review { confidence } => reviews.push((j, confidence)),
                Verdict::Distinct => {}
            }
        }

        let mut merged_away = BTreeSet::new();
        let mut merged = 0;
        for group in comps.groups().into_iter().filter(|g| g.len() > 1) {
            // The survivor: one MusicBrainz knows, else the oldest.
            let survivor = group.iter().copied().find(|i| has_mbid(&cands[*i])).unwrap_or(group[0]);
            for &m in group.iter().filter(|m| **m != survivor) {
                if conflict(&cands[m], &cands[survivor]) {
                    // Linked only through others, and MusicBrainz keeps these two apart.
                    continue;
                }
                let (evidence, confidence) = link.get(&m).cloned().unwrap_or_default();
                let why = Decision {
                    actor: Actor::Auto,
                    features: Some(serde_json::to_value(&evidence).unwrap_or_default()),
                    evidence,
                    confidence: Some(confidence),
                    scorer: Some(identity::RULE_SET),
                };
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
pub(crate) mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::time::DurationMs;

    use super::*;
    use crate::Store;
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

    /// homeserver (research/08): an untagged video beside the tagged album. The owner's "inherit +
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

    /// The owner's *Radical Action*: a few downloads beside the full album are its songs' further
    /// copies; what says it is another edition stays one.
    #[tokio::test]
    async fn a_part_of_an_edition_goes_into_it() {
        const LONDON: &str = "Live in London";
        for (part, releases) in [("Live in London (Live)", 1), ("Live in London (Deluxe Edition)", 2)] {
            let (store, _dir) = store().await;
            let numbered = |path: &str, album: &str, title: &str, n: u32, ms| {
                let mut f = kate(path, album, title, ms);
                f.tags.track = Some(n);
                f
            };
            add_file(&store, &numbered("CDs/L/1.flac", LONDON, "Cloudbusting", 1, 309_000)).await;
            add_file(&store, &numbered("CDs/L/2.flac", LONDON, "The Big Sky", 2, 280_000)).await;
            add_file(&store, &numbered("Sync/L/1.opus", part, "Cloudbusting - Live", 1, 309_500)).await;
            identify(&store).await;
            assert_eq!(count(&store, "SELECT COUNT(*) FROM release").await, releases, "{part}");
            assert_eq!(count(&store, "SELECT COUNT(*) FROM recording").await, 2, "{part}");
            assert_eq!(count(&store, "SELECT COUNT(*) FROM copy").await, 3, "{part}: no file is lost");
        }
    }

    /// research/09: Kate Bush "Cloudbusting" vs "- 2018 Remaster", 1 s apart, different ISRCs.
    #[tokio::test]
    async fn a_remaster_merges_and_its_editions_group() {
        let (store, _dir) = store().await;
        add_file(&store, &kate("Sync/KB/HoL/03.opus", "Hounds of Love", "Cloudbusting", 309_000)).await;
        add_file(
            &store,
            &kate("Sync/KB/HoL18/03.opus", "Hounds of Love (2018 Remaster)", "Cloudbusting - 2018 Remaster", 310_000),
        )
        .await;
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
        assert_eq!((r.buckets_skipped, r.reviews_settled), (1, 0), "{r:?}");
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
}
