//! What a listen is scored against when its link is made or reviewed: a recording's names, length and MBID.

use std::collections::HashMap;

use chorus_domain::id::{Id, Mbid, RecordingId, UserId};
use chorus_domain::time::DurationMs;

use crate::scrobble::{corrupt, duration};
use crate::{RecordingNames, Result, Store};

/// A library recording's names, length and MBID (what a listen is scored against).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingFacts {
    pub names: RecordingNames,
    pub length: Option<DurationMs>,
    pub mbid: Option<Mbid<chorus_domain::entity::Recording>>,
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

impl Store {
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
}
