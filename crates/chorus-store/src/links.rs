//! Link management and the MusicBrainz lookup cache (the model is
//! docs/design/SCROBBLES.md §Link management and §Matching).
//!
//! * Reports: unlinked keys grouped with their listen counts (Alistral's `unlinked`), and every
//!   automatic link with its text and recording, for the services to score ("possibly wrong",
//!   Alistral's `wrong-mapping`).
//! * What a person decides, and what the resolver changes its mind about, is in [`decisions`].
//! * What MusicBrainz said of each text is kept in [`musicbrainz`].

use std::collections::HashMap;

use chorus_domain::id::{Id, ListenId, Mbid, RecordingId, UserId};
use chorus_domain::link::{LinkMethod, StreamLookup, TextState};
use chorus_domain::listen::{ListenText, MessyKey};
use chorus_domain::matching::LENGTH_GRACE_MS;
use chorus_domain::time::{DurationMs, UnixMs};

use musicbrainz::mb_cached;

use crate::scrobble::{RawText, corrupt, duration, first_texts, raw_text};
use crate::{RecordingNames, Result, Store, UnlinkedKey};

mod decisions;
mod musicbrainz;

pub use decisions::Relinked;
pub use musicbrainz::MbCached;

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

fn told_lengths(rows: Vec<(String, i64)>) -> HashMap<String, DurationMs> {
    rows.into_iter().filter_map(|(key, ms)| Some((key, DurationMs(u64::try_from(ms).ok()?)))).collect()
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
        let mut lengths = self.usual_lengths(user, rows.iter().map(|r| r.messy_key.as_str())).await?;
        lengths.extend(self.fitting_lengths(user).await?);
        rows.into_iter()
            .map(|r| {
                let method = LinkMethod::parse(&r.method).ok_or_else(|| corrupt("listen_link", "method", &r.method))?;
                let mut text = raw_text!(r).into_text("listen")?;
                text.duration = lengths.get(&r.messy_key).copied();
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

    /// Listens read as the first of an unlinked text, each with the length its text usually says.
    pub(crate) async fn unlinked_texts(
        &self,
        user: UserId,
        rows: Vec<(i64, String, RawText)>,
    ) -> Result<Vec<UnlinkedKey>> {
        let lengths = self.usual_lengths(user, rows.iter().map(|(_, key, _)| key.as_str())).await?;
        rows.into_iter()
            .map(|(id, key, raw)| {
                let mut text = raw.into_text("listen")?;
                text.duration = lengths.get(&key).copied();
                Ok(UnlinkedKey { first: Id::from_raw(id), key: key_of(&key)?, text })
            })
            .collect()
    }

    /// The length `user`'s listens of each of these texts say most often, the newest first: one app says none and
    /// another a video's, and what links a text must judge it by the same length as what takes the link back.
    pub(crate) async fn usual_lengths(
        &self,
        user: UserId,
        keys: impl Iterator<Item = &str>,
    ) -> Result<HashMap<String, DurationMs>> {
        let keys = serde_json::to_string(&keys.collect::<Vec<_>>()).unwrap_or_default();
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT messy_key, duration_ms FROM
               (SELECT messy_key, duration_ms, ROW_NUMBER() OVER (PARTITION BY messy_key ORDER BY COUNT(*) DESC, MAX(id) DESC) AS nth
                FROM listen WHERE user_id = ?1 AND duration_ms > 0 AND messy_key IN (SELECT value FROM json_each(?2))
                GROUP BY messy_key, duration_ms)
             WHERE nth = 1",
        )
        .bind(user.raw())
        .bind(keys)
        .fetch_all(self.reader())
        .await?;
        Ok(told_lengths(rows))
    }

    /// For the texts whose listens don't agree on a length: the one that is the linked song's, if any says it. Some apps
    /// say 6:00 for whatever is longer, and that mustn't outvote the ones that know.
    async fn fitting_lengths(&self, user: UserId) -> Result<HashMap<String, DurationMs>> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT k.messy_key, MAX(l.duration_ms) FROM listen_link k
             JOIN recording r ON r.id = k.recording_id
             JOIN listen l ON l.user_id = k.user_id AND l.messy_key = k.messy_key
             WHERE k.user_id = ?1 AND l.duration_ms > 0 AND abs(l.duration_ms - r.duration_ms) <= ?2
             GROUP BY k.messy_key",
        )
        .bind(user.raw())
        .bind(i64::try_from(LENGTH_GRACE_MS).unwrap_or(i64::MAX))
        .fetch_all(self.reader())
        .await?;
        Ok(told_lengths(rows))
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

    /// `user`'s unlinked keys (not kept unlinked) that MusicBrainz should be asked about at
    /// `now`: never asked, or a miss whose wait is over. Loves without a listen first, half of `limit` at most, then the
    /// most listened, one text each.
    pub async fn mb_work(&self, user: UserId, now: UnixMs, limit: u32) -> Result<Vec<UnlinkedKey>> {
        let mut work = self.loves_for_musicbrainz(user, now, limit.div_ceil(2)).await?;
        let rest = limit.saturating_sub(u32::try_from(work.len()).unwrap_or(limit));
        work.extend(self.unlinked_by_mb_state(user, now, None, rest, false).await?);
        Ok(work)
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
        self.unlinked_texts(user, first_texts!(rows)).await
    }
}
