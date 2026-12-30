//! Which unlinked listen texts to look up at the stream providers, and what was found
//! (docs/design/SCROBBLES.md §"Texts not in the library").

use std::collections::{BTreeSet, HashMap};

use chorus_domain::id::{Id, UserId};
use chorus_domain::key::NameKey;
use chorus_domain::link::StreamLookup;
use chorus_domain::listen::{ListenText, MessyKey};
use chorus_domain::matching::MbRecording;
use chorus_domain::time::UnixMs;

use crate::scrobble::raw_text;
use crate::{Result, Store, StoreError, WriteTx};

/// An unlinked text waiting for a stream lookup, and whose listens it names.
#[derive(Debug, Clone, PartialEq)]
pub struct TextToLookUp {
    pub user: UserId,
    pub key: MessyKey,
    pub text: ListenText,
}

/// When a text looked up before is due again: last tried before these.
#[derive(Debug, Clone, Copy)]
pub struct RetryBefore {
    /// It was answered (nothing, or nothing sure).
    pub answered: UnixMs,
    /// It broke off, which says nothing about the song.
    pub failed: UnixMs,
}

impl Store {
    /// Unlinked texts of everybody to look a stream up for: never tried, last tried before
    /// `retry.answered` (before `retry.failed` when the look-up broke off), or tried before
    /// MusicBrainz told what the text is (it brings the length a sure match needs). The never tried
    /// come first, of them those MusicBrainz has answered about (the others would be looked up
    /// twice), then what was played in the last year, then the most listened. Texts a person keeps unlinked are left out. Each says the length its listens
    /// usually say, as whatever judges the link later goes by that one.
    pub async fn texts_to_look_up(&self, retry: RetryBefore, limit: u32) -> Result<Vec<TextToLookUp>> {
        let (answered, failed, limit) = (retry.answered.0, retry.failed.0, i64::from(limit));
        let rows = sqlx::query!(
            r#"SELECT g.user_id AS "user!: i64", g.messy_key AS "messy_key!: String", l.artist, l.title, l.release,
                      l.release_artist, l.track_number, l.duration_ms, l.recording_mbid, l.release_mbid, l.artist_mbids,
                      l.isrc, l.client
               FROM (SELECT a.user_id, a.messy_key, COUNT(*) AS n, MAX(a.id) AS latest,
                            MAX(a.listened_at) > unixepoch('now', '-1 year') * 1000 AS lately FROM listen a
                     GROUP BY a.user_id, a.messy_key
                     HAVING NOT EXISTS (SELECT 1 FROM listen_link k WHERE k.user_id = a.user_id AND k.messy_key = a.messy_key)
                        AND NOT EXISTS (SELECT 1 FROM listen_link_block b WHERE b.user_id = a.user_id AND b.messy_key = a.messy_key)) g
               JOIN listen l ON l.id = g.latest
               LEFT JOIN listen_lookup t ON t.user_id = g.user_id AND t.messy_key = g.messy_key
               WHERE t.tried_at IS NULL OR t.tried_at < CASE t.outcome WHEN 'failed' THEN ?3 ELSE ?1 END
                  OR EXISTS (SELECT 1 FROM mb_lookup m WHERE m.messy_key = g.messy_key AND m.outcome = 'matched'
                               AND m.looked_up_at > t.tried_at)
               ORDER BY t.tried_at IS NOT NULL, NOT EXISTS (SELECT 1 FROM mb_lookup m WHERE m.messy_key = g.messy_key),
                 g.lately DESC, g.n DESC, g.latest DESC LIMIT ?2"#,
            answered,
            limit,
            failed
        )
        .fetch_all(self.reader())
        .await?;
        let mut lengths = HashMap::new();
        for user in rows.iter().map(|r| r.user).collect::<BTreeSet<_>>() {
            let keys = rows.iter().filter(|r| r.user == user).map(|r| r.messy_key.as_str());
            lengths.insert(user, self.usual_lengths(Id::from_raw(user), keys).await?);
        }
        rows.into_iter()
            .map(|r| {
                let length = lengths.get(&r.user).and_then(|of| of.get(&r.messy_key)).copied();
                let key = MessyKey::from_stored(&r.messy_key).ok_or_else(|| StoreError::Corrupt {
                    table: "listen",
                    column: "messy_key",
                    value: r.messy_key.clone(),
                })?;
                let user = Id::from_raw(r.user);
                let mut text = raw_text!(r).into_text("listen")?;
                text.duration = length;
                Ok(TextToLookUp { user, key, text })
            })
            .collect()
    }
}

impl Store {
    /// Every name of the one artist called `name` here; none when several are.
    pub async fn artist_names(&self, name: &str) -> Result<Vec<String>> {
        let key = NameKey::artist(name);
        let key = key.as_str();
        Ok(sqlx::query_scalar!(
            r#"SELECT b.text FROM artist_alias b
               WHERE b.artist_id IN (SELECT a.artist_id FROM artist_alias a WHERE a.key = ?1) AND b.kind <> 'search_hint'
                 AND (SELECT COUNT(DISTINCT a.artist_id) FROM artist_alias a WHERE a.key = ?1) = 1"#,
            key
        )
        .fetch_all(self.reader())
        .await?)
    }
}

impl WriteTx {
    /// MusicBrainz's answer about a text with more told of it (the artists' other names): worth looking
    /// its stream up once more.
    pub async fn put_mb_names(&mut self, key: &MessyKey, hit: &MbRecording) -> Result<()> {
        let (k, now) = (key.as_str(), self.now().0);
        let json =
            serde_json::to_string(hit).map_err(|e| crate::scrobble::corrupt("mb_lookup", "hit", e.to_string()))?;
        sqlx::query!(
            "UPDATE mb_lookup SET hit = ?, looked_up_at = ? WHERE messy_key = ? AND outcome = 'matched'",
            json,
            now,
            k
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Remember a stream lookup for a text (see [`Store::texts_to_look_up`]). When nothing has its song, the
    /// guess of before goes.
    pub async fn note_text_lookup(&mut self, user: UserId, key: &MessyKey, outcome: StreamLookup) -> Result<()> {
        let (u, k, outcome, now) = (user.raw(), key.as_str(), outcome.as_str(), self.now().0);
        sqlx::query!(
            "INSERT INTO listen_lookup (user_id, messy_key, tried_at, outcome) VALUES (?, ?, ?, ?)
             ON CONFLICT (user_id, messy_key) DO UPDATE SET tried_at = excluded.tried_at, outcome = excluded.outcome",
            u,
            k,
            now,
            outcome
        )
        .execute(self.conn())
        .await?;
        sqlx::query!(
            "DELETE FROM text_guess WHERE user_id = ?1 AND messy_key = ?2 AND ?3 = 'no_result'",
            u,
            k,
            outcome
        )
        .execute(self.conn())
        .await?;
        Ok(())
    }
}
