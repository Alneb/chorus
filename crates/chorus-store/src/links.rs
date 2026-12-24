//! Link management and the MusicBrainz lookup cache (the model is
//! docs/design/SCROBBLES.md §Link management and §Matching).
//!
//! * Reports: unlinked keys grouped with their listen counts (Alistral's `unlinked`), and every
//!   automatic link with its text and recording, for the services to score ("possibly wrong",
//!   Alistral's `wrong-mapping`).
//! * A person's decisions: link a key to a recording (`manual`, never overwritten by the
//!   resolver) or unlink it, optionally keeping it unlinked (`listen_link_block`). Every listen
//!   with the key is logged as changed, so clients sync; likes that followed the old link follow
//!   the new one, and ListenBrainz hears about it (feedback moves to the new MBID).
//! * `mb_lookup`: one row per text MusicBrainz was asked about, so it is never asked twice
//!   (a miss is asked again after a doubling wait, a day to 32 days).

use std::collections::HashMap;

use chorus_domain::change::{Change, Op};
use chorus_domain::id::{Id, ListenId, Mbid, RecordingId, UserId};
use chorus_domain::link::{Link, LinkMethod, StreamLookup, TextState};
use chorus_domain::listen::{ListenText, MessyKey};
use chorus_domain::matching::MbRecording;
use chorus_domain::time::{DurationMs, UnixMs};

use crate::scrobble::{corrupt, duration, raw_text};
use crate::{RecordingNames, Result, Store, UnlinkedKey, WriteTx};

/// A miss is asked about again after a day, doubling per miss…
const MB_RETRY_FIRST_MS: i64 = 24 * 3_600_000;
/// …up to 32 days (ListenBrainz's mapper backoff).
const MB_RETRY_MAX_MS: i64 = 32 * 24 * 3_600_000;

/// What MusicBrainz said about a text, as cached.
#[derive(Debug, Clone, PartialEq)]
pub enum MbCached {
    Matched { hit: MbRecording, score: f64, why: String },
    NoMatch { misses: u32, check_again_at: UnixMs },
}

/// An unlinked key with its listens counted (newest text shown).
#[derive(Debug, Clone, PartialEq)]
pub struct UnlinkedGroup {
    pub key: MessyKey,
    pub text: ListenText,
    pub listens: u64,
    pub first_at: UnixMs,
    pub last_at: UnixMs,
    /// A person unlinked it on purpose; the resolver leaves it alone.
    pub kept_unlinked: bool,
    /// The cached MusicBrainz answer, if MusicBrainz was asked.
    pub musicbrainz: Option<MbCached>,
    /// What the stream providers had for it, if they were asked.
    pub streams: Option<StreamLookup>,
}

impl UnlinkedGroup {
    pub fn state(&self) -> TextState {
        TextState::unlinked(self.kept_unlinked, self.streams)
    }
}

/// How many of a user's texts are in each state (the absent ones: none).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextProgress(HashMap<TextState, u64>);

impl TextProgress {
    pub fn of(&self, state: TextState) -> u64 {
        self.0.get(&state).copied().unwrap_or(0)
    }

    /// Texts with no song.
    pub fn unlinked(&self) -> u64 {
        self.0.iter().filter(|(s, _)| **s != TextState::Linked).map(|(_, n)| n).sum()
    }
}

fn looked_up(outcome: Option<String>) -> Result<Option<StreamLookup>> {
    outcome.map(|s| StreamLookup::parse(&s).ok_or_else(|| corrupt("listen_lookup", "outcome", s))).transpose()
}

/// An automatic link, for review.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewLink {
    pub key: MessyKey,
    pub text: ListenText,
    pub listens: u64,
    pub recording: RecordingId,
    pub method: LinkMethod,
    pub confidence: f64,
    pub why: String,
}

/// A library recording's names, length and MBID (what a listen is scored against).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingFacts {
    pub names: RecordingNames,
    pub length: Option<DurationMs>,
    pub mbid: Option<Mbid<chorus_domain::entity::Recording>>,
}

/// What a person's link or unlink changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Relinked {
    /// The recording the key pointed at before.
    pub before: Option<RecordingId>,
    /// Listens with the key (each logged as changed).
    pub listens: u64,
    /// Likes that moved with the key.
    pub likes: u64,
}

fn key_of(s: &str) -> Result<MessyKey> {
    MessyKey::from_stored(s).ok_or_else(|| corrupt("listen", "messy_key", s))
}

fn count(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

fn split(s: Option<String>) -> Vec<String> {
    s.map(|s| s.split('\x1f').map(str::to_owned).collect()).unwrap_or_default()
}

/// A recording as the queries of its facts give it: several names in one text, `char(31)` between them.
#[derive(sqlx::FromRow)]
struct FactsRow {
    id: i64,
    duration_ms: Option<i64>,
    mbid: Option<String>,
    titles: Option<String>,
    artist: Option<String>,
    releases: Option<String>,
}

impl FactsRow {
    fn into_facts(self) -> Result<RecordingFacts> {
        let mbid = self.mbid.map(|m| Mbid::parse(&m).map_err(|_| corrupt("recording", "mbid", m))).transpose()?;
        Ok(RecordingFacts {
            names: RecordingNames {
                id: Id::from_raw(self.id),
                titles: split(self.titles),
                artist: self.artist.unwrap_or_default(),
                releases: split(self.releases),
            },
            length: duration(self.duration_ms),
            mbid,
        })
    }
}

fn mb_cached(
    outcome: Option<&str>,
    hit: Option<String>,
    score: Option<f64>,
    why: Option<String>,
    misses: Option<i64>,
    again: Option<i64>,
) -> Result<Option<MbCached>> {
    Ok(match outcome {
        None => None,
        Some("matched") => {
            let hit = hit.ok_or_else(|| corrupt("mb_lookup", "hit", "NULL"))?;
            let hit: MbRecording = serde_json::from_str(&hit).map_err(|_| corrupt("mb_lookup", "hit", hit))?;
            Some(MbCached::Matched { hit, score: score.unwrap_or(0.0), why: why.unwrap_or_default() })
        }
        Some("no_match") => Some(MbCached::NoMatch {
            misses: u32::try_from(misses.unwrap_or(0)).unwrap_or(0),
            check_again_at: UnixMs(again.unwrap_or(0)),
        }),
        Some(o) => return Err(corrupt("mb_lookup", "outcome", o)),
    })
}

impl Store {
    /// How far `user`'s texts are.
    pub async fn text_progress(&self, user: UserId) -> Result<TextProgress> {
        let u = user.raw();
        let rows = sqlx::query!(
            r#"SELECT EXISTS (SELECT 1 FROM listen_link k WHERE k.user_id = ?1 AND k.messy_key = g.messy_key) AS "linked!: bool",
                      EXISTS (SELECT 1 FROM listen_link_block b WHERE b.user_id = ?1 AND b.messy_key = g.messy_key) AS "kept!: bool",
                      s.outcome AS "streams?: String", COUNT(*) AS "n!: i64"
               FROM (SELECT DISTINCT messy_key FROM listen WHERE user_id = ?1) g
               LEFT JOIN listen_lookup s ON s.user_id = ?1 AND s.messy_key = g.messy_key
               GROUP BY 1, 2, 3"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        let mut progress = TextProgress::default();
        for r in rows {
            let state = if r.linked { TextState::Linked } else { TextState::unlinked(r.kept, looked_up(r.streams)?) };
            *progress.0.entry(state).or_default() += count(r.n);
        }
        Ok(progress)
    }

    /// `user`'s unlinked keys in `state` (`None`: all), most listened first. The page is chosen from
    /// the per-key aggregate (read from `listen_by_user_key_time` alone) before the newest text and
    /// the MusicBrainz answer are joined, so only the page's keys pay for them.
    pub async fn unlinked_groups(
        &self,
        user: UserId,
        state: Option<TextState>,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<UnlinkedGroup>> {
        let (u, limit, offset) = (user.raw(), i64::from(limit), i64::from(offset));
        let wanted = |s: TextState| state.is_none_or(|w| w == s);
        // The look-ups a text in `state` may have had; '' is none yet.
        let lookups = std::iter::once(None).chain(StreamLookup::ALL.iter().copied().map(Some));
        let lookups: Vec<&str> = lookups
            .filter(|l| wanted(TextState::unlinked(false, *l)))
            .map(|l| l.map_or("", StreamLookup::as_str))
            .collect();
        let lookups = serde_json::to_string(&lookups).map_err(|_| corrupt("listen_lookup", "outcome", "a list"))?;
        let kept = wanted(TextState::Kept);
        let rows = sqlx::query!(
            r#"SELECT g.messy_key AS "messy_key!: String", g.n AS "n!: i64", g.first_at AS "first_at!: i64",
                      g.last_at AS "last_at!: i64",
                      EXISTS (SELECT 1 FROM listen_link_block b WHERE b.user_id = ?1 AND b.messy_key = g.messy_key) AS "blocked!: bool",
                      t.artist, t.title, t.release, t.release_artist, t.track_number, t.duration_ms, t.recording_mbid,
                      t.release_mbid, t.artist_mbids, t.isrc, t.client,
                      m.outcome AS "outcome?: String", m.hit, m.score, m.why, m.misses AS "misses?: i64", m.check_again_at,
                      s.outcome AS "streams?: String"
               FROM (SELECT messy_key, COUNT(*) AS n, MIN(listened_at) AS first_at, MAX(listened_at) AS last_at, MAX(id) AS latest
                     FROM listen l WHERE l.user_id = ?1 GROUP BY messy_key
                     HAVING NOT EXISTS (SELECT 1 FROM listen_link k WHERE k.user_id = ?1 AND k.messy_key = l.messy_key)
                        AND CASE WHEN EXISTS (SELECT 1 FROM listen_link_block b WHERE b.user_id = ?1 AND b.messy_key = l.messy_key) THEN ?4
                            ELSE COALESCE((SELECT o.outcome FROM listen_lookup o WHERE o.user_id = ?1 AND o.messy_key = l.messy_key), '')
                                 IN (SELECT value FROM json_each(?5)) END
                     ORDER BY n DESC, last_at DESC, messy_key LIMIT ?2 OFFSET ?3) g
               JOIN listen t ON t.id = g.latest
               LEFT JOIN mb_lookup m ON m.messy_key = g.messy_key
               LEFT JOIN listen_lookup s ON s.user_id = ?1 AND s.messy_key = g.messy_key
               ORDER BY g.n DESC, g.last_at DESC, g.messy_key"#,
            u,
            limit,
            offset,
            kept,
            lookups
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let text = raw_text!(r).into_text("listen")?;
                let streams = looked_up(r.streams)?;
                Ok(UnlinkedGroup {
                    key: key_of(&r.messy_key)?,
                    text,
                    listens: count(r.n),
                    first_at: UnixMs(r.first_at),
                    last_at: UnixMs(r.last_at),
                    kept_unlinked: r.blocked,
                    musicbrainz: mb_cached(r.outcome.as_deref(), r.hit, r.score, r.why, r.misses, r.check_again_at)?,
                    streams,
                })
            })
            .collect()
    }

    /// Every link of `user`'s not made by a person, with the newest text of its key and the
    /// key's listen count (the services score them for the "possibly wrong" report).
    pub async fn links_for_review(&self, user: UserId) -> Result<Vec<ReviewLink>> {
        let u = user.raw();
        let rows = sqlx::query!(
            r#"SELECT k.messy_key, k.recording_id AS "recording!: i64", k.method, k.confidence, k.why, g.n AS "n!: i64",
                      t.artist, t.title, t.release, t.release_artist, t.track_number, t.duration_ms, t.recording_mbid,
                      t.release_mbid, t.artist_mbids, t.isrc, t.client
               FROM listen_link k
               JOIN (SELECT messy_key, COUNT(*) AS n, MAX(id) AS latest FROM listen WHERE user_id = ?1 GROUP BY messy_key) g
                 ON g.messy_key = k.messy_key
               JOIN listen t ON t.id = g.latest
               WHERE k.user_id = ?1 AND k.method != 'manual'
               ORDER BY k.confidence, g.n DESC"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let method = LinkMethod::parse(&r.method).ok_or_else(|| corrupt("listen_link", "method", &r.method))?;
                let text = raw_text!(r).into_text("listen")?;
                Ok(ReviewLink {
                    key: key_of(&r.messy_key)?,
                    text,
                    listens: count(r.n),
                    recording: Id::from_raw(r.recording),
                    method,
                    confidence: r.confidence,
                    why: r.why,
                })
            })
            .collect()
    }

    /// A library recording's names (its own title first), length and MBID.
    pub async fn recording_facts(&self, recording: RecordingId) -> Result<Option<RecordingFacts>> {
        let id = recording.raw();
        let r = sqlx::query!(
            r#"SELECT rec.id AS "id!: i64", rec.duration_ms, rec.mbid,
                      (SELECT group_concat(a.text, char(31) ORDER BY a.is_primary DESC, a.text) FROM recording_alias a WHERE a.recording_id = rec.id) AS "titles: String",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM artist_credit_part c WHERE c.credit_id = rec.credit_id) AS "artist: String",
                      (SELECT group_concat(ra.text, char(31)) FROM track t JOIN release_alias ra ON ra.release_id = t.release_id AND ra.is_primary = 1
                        WHERE t.recording_id = rec.id) AS "releases: String"
               FROM recording rec WHERE rec.id = ?"#,
            id
        )
        .fetch_optional(self.reader())
        .await?;
        r.map(|r| {
            let row = FactsRow {
                id: r.id,
                duration_ms: r.duration_ms,
                mbid: r.mbid,
                titles: r.titles,
                artist: r.artist,
                releases: r.releases,
            };
            row.into_facts()
        })
        .transpose()
    }

    /// [`Self::recording_facts`] of every song [`Self::links_for_review`] names, in one read: asked one by
    /// one, 11,000 of them kept the page waiting (owner, 2026-12-24).
    pub async fn facts_for_review(&self, user: UserId) -> Result<HashMap<RecordingId, RecordingFacts>> {
        let rows: Vec<FactsRow> = sqlx::query_as(
            "SELECT rec.id, rec.duration_ms, rec.mbid,
                    (SELECT group_concat(a.text, char(31) ORDER BY a.is_primary DESC, a.text) FROM recording_alias a WHERE a.recording_id = rec.id) AS titles,
                    (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM artist_credit_part c WHERE c.credit_id = rec.credit_id) AS artist,
                    (SELECT group_concat(ra.text, char(31)) FROM track t JOIN release_alias ra ON ra.release_id = t.release_id AND ra.is_primary = 1
                      WHERE t.recording_id = rec.id) AS releases
             FROM recording rec
             WHERE rec.id IN (SELECT k.recording_id FROM listen_link k WHERE k.user_id = ? AND k.method != 'manual')",
        )
        .bind(user.raw())
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|r| Ok((Id::from_raw(r.id), r.into_facts()?))).collect()
    }

    /// MusicBrainz's cached answer about this text.
    pub async fn mb_cached(&self, key: &MessyKey) -> Result<Option<MbCached>> {
        let k = key.as_str();
        let r = sqlx::query!(
            r#"SELECT outcome, hit, score, why, misses, check_again_at FROM mb_lookup WHERE messy_key = ?"#,
            k
        )
        .fetch_optional(self.reader())
        .await?;
        match r {
            Some(r) => mb_cached(Some(&r.outcome), r.hit, r.score, r.why, Some(r.misses), r.check_again_at),
            None => Ok(None),
        }
    }

    /// `user`'s unlinked keys (not kept unlinked) that MusicBrainz should be asked about at
    /// `now`: never asked, or a miss whose wait is over. The most listened first, one text each.
    pub async fn mb_work(&self, user: UserId, now: UnixMs, limit: u32) -> Result<Vec<UnlinkedKey>> {
        self.unlinked_by_mb_state(user, now, None, limit, false).await
    }

    /// `user`'s unlinked keys (not kept unlinked) MusicBrainz already matched: the library may
    /// have the recording by now (checked locally, without asking MusicBrainz again). By first listen, after `after`
    /// ([`UnlinkedKey::first`] of the page before).
    pub async fn mb_matched_unlinked(
        &self,
        user: UserId,
        after: Option<ListenId>,
        limit: u32,
    ) -> Result<Vec<UnlinkedKey>> {
        self.unlinked_by_mb_state(user, UnixMs(0), after, limit, true).await
    }

    async fn unlinked_by_mb_state(
        &self,
        user: UserId,
        now: UnixMs,
        after: Option<ListenId>,
        limit: u32,
        matched: bool,
    ) -> Result<Vec<UnlinkedKey>> {
        let (u, t, limit, matched) = (user.raw(), now.0, i64::from(limit), i64::from(matched));
        let after = after.map_or(0, ListenId::raw);
        let rows = sqlx::query!(
            r#"SELECT l.id AS "id!: i64", l.messy_key, l.artist, l.title, l.release, l.release_artist, l.track_number,
                      l.duration_ms, l.recording_mbid, l.release_mbid, l.artist_mbids, l.isrc, l.client
               FROM (SELECT MIN(l2.id) AS id, COUNT(*) AS n FROM listen l2 WHERE l2.user_id = ?1
                                AND NOT EXISTS (SELECT 1 FROM listen_link k WHERE k.user_id = l2.user_id AND k.messy_key = l2.messy_key)
                                AND NOT EXISTS (SELECT 1 FROM listen_link_block b WHERE b.user_id = l2.user_id AND b.messy_key = l2.messy_key)
                              GROUP BY l2.messy_key) g
               JOIN listen l ON l.id = g.id
               WHERE CASE WHEN ?3 THEN EXISTS (SELECT 1 FROM mb_lookup m WHERE m.messy_key = l.messy_key AND m.outcome = 'matched')
                          ELSE NOT EXISTS (SELECT 1 FROM mb_lookup m WHERE m.messy_key = l.messy_key
                                             AND (m.outcome = 'matched' OR m.check_again_at > ?2)) END
                 AND l.id > ?5
               ORDER BY CASE WHEN ?3 THEN 0 ELSE g.n END DESC, l.id LIMIT ?4"#,
            u,
            t,
            matched,
            limit,
            after
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let key = key_of(&r.messy_key)?;
                let text = raw_text!(r).into_text("listen")?;
                Ok(UnlinkedKey { first: Id::from_raw(r.id), key, text })
            })
            .collect()
    }
}

impl WriteTx {
    /// Whether a person keeps `key` unlinked for `user`.
    pub(crate) async fn kept_unlinked(&mut self, user: UserId, key: &MessyKey) -> Result<bool> {
        let (u, k) = (user.raw(), key.as_str());
        let n = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM listen_link_block WHERE user_id = ? AND messy_key = ?) AS "b!: bool""#,
            u,
            k
        )
        .fetch_one(self.conn())
        .await?;
        Ok(n)
    }

    async fn listen_ids(&mut self, user: UserId, key: &MessyKey) -> Result<Vec<i64>> {
        let (u, k) = (user.raw(), key.as_str());
        Ok(sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM listen WHERE user_id = ? AND messy_key = ?"#, u, k)
            .fetch_all(self.conn())
            .await?)
    }

    /// A person links `key` to `recording` (method `manual`: the resolver never changes it, and
    /// a "keep unlinked" mark is lifted). Every listen with the key is logged as changed; likes
    /// that followed the old link move to the new recording, and unlinked likes of the text are
    /// linked. `None` when the user has nothing with this key.
    pub async fn link_manually(
        &mut self,
        user: UserId,
        key: &MessyKey,
        recording: RecordingId,
        why: &str,
    ) -> Result<Option<Relinked>> {
        let ids = self.listen_ids(user, key).await?;
        if ids.is_empty() && !self.key_has_likes(user, key).await? {
            return Ok(None);
        }
        let link =
            Link::new(recording, LinkMethod::Manual, why).map_err(|e| corrupt("listen_link", "why", e.to_string()))?;
        let before = self.linked(user, key).await?;
        let likes = match before {
            Some(old) if old != recording => self.move_key_likes(user, key, old, Some(recording)).await?,
            _ => 0,
        };
        self.link_key(user, key, &link).await?;
        Ok(Some(Relinked { before, listens: ids.len() as u64, likes }))
    }

    /// The resolver found a better answer for `key` than `from`: the link moves, and likes that followed it
    /// too. Nothing changes when the link isn't the resolver's own any more, or no longer points at `from`.
    pub async fn move_link(&mut self, user: UserId, key: &MessyKey, from: RecordingId, link: &Link) -> Result<bool> {
        if !self.take_own_link(user, key, from).await? {
            return Ok(false);
        }
        self.move_key_likes(user, key, from, Some(link.found.target)).await?;
        self.link_key(user, key, link).await
    }

    /// The resolver no longer takes `from` for `key`'s song: the link goes, the likes that followed it are
    /// unlinked likes again, and the text is looked up anew. Nothing changes as in [`Self::move_link`].
    pub async fn drop_link(&mut self, user: UserId, key: &MessyKey, from: RecordingId) -> Result<bool> {
        if !self.take_own_link(user, key, from).await? {
            return Ok(false);
        }
        self.move_key_likes(user, key, from, None).await?;
        sqlx::query("DELETE FROM listen_lookup WHERE user_id = ? AND messy_key = ?")
            .bind(user.raw())
            .bind(key.as_str())
            .execute(self.conn())
            .await?;
        for id in self.listen_ids(user, key).await? {
            self.record(Change::Listen { user, id: Id::from_raw(id), op: Op::Upsert });
        }
        Ok(true)
    }

    /// Delete the link of `key` to `from`, when the resolver made it.
    async fn take_own_link(&mut self, user: UserId, key: &MessyKey, from: RecordingId) -> Result<bool> {
        let gone = sqlx::query(
            "DELETE FROM listen_link WHERE user_id = ? AND messy_key = ? AND recording_id = ?
               AND method NOT IN ('manual', 'library')",
        )
        .bind(user.raw())
        .bind(key.as_str())
        .bind(from.raw())
        .execute(self.conn())
        .await?;
        Ok(gone.rows_affected() > 0)
    }

    /// A person removes `key`'s link. With `keep`, the key is also kept unlinked (the resolver
    /// won't link it again); without, the resolver may find a link on its next pass. Likes that
    /// followed the link become unlinked likes again. `None` when the user has nothing with this
    /// key.
    pub async fn unlink(&mut self, user: UserId, key: &MessyKey, keep: bool) -> Result<Option<Relinked>> {
        let ids = self.listen_ids(user, key).await?;
        if ids.is_empty() && !self.key_has_likes(user, key).await? {
            return Ok(None);
        }
        let (u, k, now) = (user.raw(), key.as_str(), self.now().0);
        let before = self.linked(user, key).await?;
        sqlx::query!("DELETE FROM listen_link WHERE user_id = ? AND messy_key = ?", u, k).execute(self.conn()).await?;
        if keep {
            sqlx::query!(
                "INSERT OR IGNORE INTO listen_link_block (user_id, messy_key, decided_at) VALUES (?, ?, ?)",
                u,
                k,
                now
            )
            .execute(self.conn())
            .await?;
        } else {
            sqlx::query!("DELETE FROM listen_link_block WHERE user_id = ? AND messy_key = ?", u, k)
                .execute(self.conn())
                .await?;
        }
        let likes = match before {
            Some(old) => self.move_key_likes(user, key, old, None).await?,
            None => 0,
        };
        if before.is_some() {
            for id in &ids {
                self.record(Change::Listen { user, id: Id::from_raw(*id), op: Op::Upsert });
            }
        }
        Ok(Some(Relinked { before, listens: ids.len() as u64, likes }))
    }

    async fn key_has_likes(&mut self, user: UserId, key: &MessyKey) -> Result<bool> {
        let (u, k) = (user.raw(), key.as_str());
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM liked WHERE user_id = ? AND messy_key = ?) AS "b!: bool""#,
            u,
            k
        )
        .fetch_one(self.conn())
        .await?)
    }

    /// Cache MusicBrainz's accepted recording for this text, and send the loves that waited for it.
    pub async fn put_mb_match(&mut self, key: &MessyKey, hit: &MbRecording, score: f64, why: &str) -> Result<()> {
        let (k, m, now) = (key.as_str(), hit.mbid.to_string(), self.now().0);
        let json = serde_json::to_string(hit).map_err(|e| corrupt("mb_lookup", "hit", e.to_string()))?;
        sqlx::query!(
            r#"INSERT INTO mb_lookup (messy_key, outcome, recording_mbid, hit, score, why, misses, looked_up_at, check_again_at)
               VALUES (?1, 'matched', ?2, ?3, ?4, ?5, 0, ?6, NULL)
               ON CONFLICT (messy_key) DO UPDATE SET outcome = 'matched', recording_mbid = ?2, hit = ?3, score = ?4, why = ?5,
                   misses = 0, looked_up_at = ?6, check_again_at = NULL"#,
            k,
            m,
            json,
            score,
            why,
            now
        )
        .execute(self.conn())
        .await?;
        self.tell_lb_about_match(key, hit.mbid).await
    }

    /// Cache that MusicBrainz had nothing good enough for this text; ask again after a day,
    /// doubling per miss up to 32 days. Returns when.
    pub async fn put_mb_miss(&mut self, key: &MessyKey) -> Result<UnixMs> {
        let k = key.as_str();
        let now = self.now().0;
        let misses = sqlx::query_scalar!(
            r#"SELECT misses AS "m!: i64" FROM mb_lookup WHERE messy_key = ? AND outcome = 'no_match'"#,
            k
        )
        .fetch_optional(self.conn())
        .await?
        .unwrap_or(0)
            + 1;
        let shift = u32::try_from((misses - 1).clamp(0, 6)).unwrap_or(6);
        let wait = MB_RETRY_FIRST_MS.saturating_mul(1 << shift).min(MB_RETRY_MAX_MS);
        let again = now.saturating_add(wait);
        sqlx::query!(
            r#"INSERT INTO mb_lookup (messy_key, outcome, recording_mbid, hit, score, why, misses, looked_up_at, check_again_at)
               VALUES (?1, 'no_match', NULL, NULL, NULL, NULL, ?2, ?3, ?4)
               ON CONFLICT (messy_key) DO UPDATE SET outcome = 'no_match', recording_mbid = NULL, hit = NULL, score = NULL,
                   why = NULL, misses = ?2, looked_up_at = ?3, check_again_at = ?4"#,
            k,
            misses,
            now,
            again
        )
        .execute(self.conn())
        .await?;
        Ok(UnixMs(again))
    }
}
