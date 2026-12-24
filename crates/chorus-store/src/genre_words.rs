//! Genres from services where people tag music with any word (docs/design/GENRES.md) [G-330]: Last.fm's tags and
//! those of Bandcamp's pages. A word counts when a source with a list of genres (MusicBrainz, ListenBrainz, the
//! catalogue) called something here so; places, moods and names never become genres.
//!
//! They fill in: Last.fm is asked only about what nobody said anything of, what it said is forgotten after a while,
//! and a genre a person set for the artist stands before both.

use std::collections::HashMap;

use chorus_domain::entity::{Artist, Recording, Release};
use chorus_domain::genre::GenreKey;
use chorus_domain::id::Id;
use chorus_domain::time::UnixMs;
use chorus_metadata::model::{
    ArtistField, EntityKind, FieldId, RecordKind, RecordRef, RecordingField, ReleaseGroupField, Share, Source,
};
use chorus_metadata::words::Named;
use serde_json::json;

use crate::claim::{NewClaim, Origin};
use crate::genre::genre_key;
use crate::{LookupAnswer, Result, Store, StoreError, WriteTx};

/// Words read of one answer.
const READ: usize = 50;
/// A word used less than a tenth as often as the most used genre is a joke or a mistake.
const LEAST: u32 = 10;

/// What a service's words are about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordsAbout {
    Artist(Id<Artist>),
    /// Said of the whole album, whichever edition is here.
    Album(Id<Release>),
    Song(Id<Recording>),
}

/// Something of the library's no genre is known for, and what to ask for it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unplaced {
    pub about: WordsAbout,
    pub named: Named,
}

/// The files' songs added before `?3` that `track_genre` has nothing for.
const UNPLACED: &str = "unplaced AS (
    SELECT t.id, t.recording_id, t.title, r.id AS release_id, r.release_group_id, p.artist_id, p.credited_as AS artist
      FROM track t
      JOIN recording rec ON rec.id = t.recording_id AND rec.hidden = 0 AND rec.owned = 1 AND rec.created_at < ?3
      JOIN release r ON r.id = t.release_id AND r.hidden = 0 AND r.owned = 1
      JOIN artist_credit_part p ON p.credit_id = t.credit_id AND p.position = 0
     WHERE NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.recording_id = t.recording_id AND x.source <> 'user')
       AND NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.release_group_id = r.release_group_id AND x.source <> 'user')
       AND NOT EXISTS (SELECT 1 FROM entity_tag x WHERE x.artist_id = p.artist_id AND x.source <> 'user')
       AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'recording' AND o.id = t.recording_id AND o.field = 'genre')
       AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'release_group' AND o.id = r.release_group_id AND o.field = 'genre')
       AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'artist' AND o.id = p.artist_id AND o.field = 'genre'))";

impl Store {
    /// Up to `limit` albums, artists or songs with a song no genre is known for, added before `added_before`, that
    /// `source` wasn't asked about lately. Nothing for another kind.
    pub async fn unplaced(
        &self,
        source: Source,
        kind: RecordKind,
        now: UnixMs,
        added_before: UnixMs,
        limit: u32,
    ) -> Result<Vec<Unplaced>> {
        let of = match kind {
            RecordKind::ReleaseGroup => {
                "SELECT min(u.release_id), p.credited_as, a.text, g.uuid FROM unplaced u
                   JOIN release_group g ON g.id = u.release_group_id
                   JOIN release r ON r.id = u.release_id
                   JOIN artist_credit_part p ON p.credit_id = r.credit_id AND p.position = 0
                   JOIN release_alias a ON a.release_id = r.id AND a.is_primary = 1 GROUP BY g.id"
            }
            RecordKind::Artist => {
                "SELECT e.id, a.text, '', e.uuid FROM unplaced u JOIN artist e ON e.id = u.artist_id
                   JOIN artist_alias a ON a.artist_id = e.id AND a.is_primary = 1 GROUP BY e.id"
            }
            RecordKind::Recording => {
                "SELECT e.id, u.artist, u.title, e.uuid FROM unplaced u JOIN recording e ON e.id = u.recording_id
                  GROUP BY e.id"
            }
            _ => return Ok(Vec::new()),
        };
        let sql = format!(
            "WITH {UNPLACED}, named(id, artist, title, uuid) AS ({of})
             SELECT id, artist, title FROM named
              WHERE NOT EXISTS (SELECT 1 FROM lookup_cache c WHERE c.source = ?1 AND c.query_key = 'genres:' || uuid
                                AND coalesce(c.check_again_at, ?2 + 1) > ?2)
              ORDER BY id LIMIT ?4"
        );
        let rows: Vec<(i64, String, String)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(source.as_str())
            .bind(now.0)
            .bind(added_before.0)
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?;
        let named = |(id, artist, title): (i64, String, String)| match kind {
            RecordKind::ReleaseGroup => {
                Unplaced { about: WordsAbout::Album(Id::from_raw(id)), named: Named::Album { artist, title } }
            }
            RecordKind::Artist => {
                Unplaced { about: WordsAbout::Artist(Id::from_raw(id)), named: Named::Artist { artist } }
            }
            _ => Unplaced { about: WordsAbout::Song(Id::from_raw(id)), named: Named::Song { artist, title } },
        };
        Ok(rows.into_iter().map(named).collect())
    }

    /// Whether `source`'s words about this were kept since `since`.
    pub async fn words_kept_since(&self, source: Source, about: WordsAbout, since: UnixMs) -> Result<bool> {
        let sql = format!(
            "SELECT EXISTS (SELECT 1 FROM ({}) w JOIN lookup_cache c ON c.source = ?2 AND c.query_key = 'genres:' || w.uuid
                             WHERE c.looked_up_at >= ?3)",
            about.filed().0
        );
        let q = sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(about.id()).bind(source.as_str()).bind(since.0);
        Ok(q.fetch_one(self.reader()).await?)
    }
}

impl WordsAbout {
    const fn id(self) -> i64 {
        match self {
            Self::Artist(id) => id.raw(),
            Self::Album(id) => id.raw(),
            Self::Song(id) => id.raw(),
        }
    }

    /// The query for its row and uuid, by the row id `?1`; what its answer and its genres are filed as.
    const fn filed(self) -> (&'static str, RecordKind, FieldId) {
        match self {
            Self::Artist(_) => {
                ("SELECT id, uuid FROM artist WHERE id = ?1", RecordKind::Artist, FieldId::Artist(ArtistField::Genre))
            }
            Self::Album(_) => (
                "SELECT g.id, g.uuid FROM release r JOIN release_group g ON g.id = r.release_group_id WHERE r.id = ?1",
                RecordKind::ReleaseGroup,
                FieldId::ReleaseGroup(ReleaseGroupField::Genre),
            ),
            Self::Song(_) => (
                "SELECT id, uuid FROM recording WHERE id = ?1",
                RecordKind::Recording,
                FieldId::Recording(RecordingField::Genre),
            ),
        }
    }
}

impl WriteTx {
    /// Keep the genres among `words` (each with how much it is used) as what `source` says of this, in place of what
    /// it said before. Returns how many there are.
    pub async fn put_words(&mut self, source: Source, about: WordsAbout, words: &[(String, u32)]) -> Result<usize> {
        let (sql, kind, field) = about.filed();
        let row: Option<(i64, String)> = sqlx::query_as(sql).bind(about.id()).fetch_optional(self.conn()).await?;
        let Some((entity, uuid)) = row else { return Ok(0) };
        let genres = self.genres_among(words).await?;
        let key = genre_key(&uuid);
        let reference = RecordRef::new(source, kind, key.clone()).map_err(|_| StoreError::Corrupt {
            table: field.entity().as_str(),
            column: "uuid",
            value: uuid,
        })?;
        let said: Vec<(&str, f64)> = genres.iter().map(|(name, share)| (name.as_str(), share.get())).collect();
        let row = self.put_payload(&reference, &json!(said).to_string()).await?;
        let claims: Vec<NewClaim> =
            genres.into_iter().map(|(value, share)| NewClaim { field, entity, value, source, share }).collect();
        self.put_claims(Origin::Record(row), &claims).await?;
        let answer = if claims.is_empty() { LookupAnswer::NotFound } else { LookupAnswer::Linked };
        self.put_lookup(source, &key, answer).await?;
        Ok(claims.len())
    }

    /// The words that are genres, as the library spells them, each with its share of the most used one's.
    async fn genres_among(&mut self, words: &[(String, u32)]) -> Result<Vec<(String, Share)>> {
        let mut used: HashMap<String, u32> = HashMap::new();
        for (word, n) in words.iter().take(READ) {
            if let Some(key) = GenreKey::new(word) {
                let most = used.entry(key.as_str().to_owned()).or_default();
                *most = (*most).max(*n);
            }
        }
        let keys: Vec<&String> = used.keys().collect();
        let known: Vec<(String, String)> = sqlx::query_as(
            "SELECT t.key, t.name FROM json_each(?) j JOIN tag t ON t.key = j.value
              WHERE EXISTS (SELECT 1 FROM entity_tag e WHERE e.tag_id = t.id
                            AND e.source IN ('musicbrainz', 'listenbrainz', 'spotify', 'provider'))
              ORDER BY t.key",
        )
        .bind(json!(keys).to_string())
        .fetch_all(self.conn())
        .await?;
        let genres: Vec<(String, u32)> =
            known.into_iter().filter_map(|(key, name)| Some((name, *used.get(&key)?))).collect();
        let most = genres.iter().map(|g| g.1).max().unwrap_or(0);
        let kept = genres.into_iter().filter(|(_, n)| n.saturating_mul(LEAST) >= most);
        Ok(kept.map(|(name, n)| (name, Share::of(n, most))).collect())
    }

    /// Forget up to `limit` answers of `source` from before `before`, with the genres they gave. Returns how many
    /// went. Its claims go too: they are the service's words, not history.
    pub async fn forget_words(&mut self, source: Source, before: UnixMs, limit: u32) -> Result<usize> {
        // The newest claim stays a while: its id would be given again, and a merge's undo names claims by id.
        let old: Vec<(i64, String)> = sqlx::query_as(
            "SELECT s.id, s.external_id FROM source_record s WHERE s.source = ?1 AND s.fetched_at < ?2
                AND NOT EXISTS (SELECT 1 FROM claim c WHERE c.record_id = s.id AND c.id = (SELECT max(id) FROM claim))
              ORDER BY s.id LIMIT ?3",
        )
        .bind(source.as_str())
        .bind(before.0)
        .bind(i64::from(limit))
        .fetch_all(self.conn())
        .await?;
        for (id, key) in &old {
            self.put_claims(Origin::Record(*id), &[]).await?;
            sqlx::query("DELETE FROM source_record WHERE id = ?").bind(id).execute(self.conn()).await?;
            sqlx::query("DELETE FROM lookup_cache WHERE source = ? AND query_key = ?")
                .bind(source.as_str())
                .bind(key)
                .execute(self.conn())
                .await?;
        }
        Ok(old.len())
    }

    /// Whether a person set the genres of the main artist of this song, or of a song of this album.
    pub(crate) async fn genres_by_hand(&mut self, kind: EntityKind, id: i64) -> Result<bool> {
        let from = match kind {
            EntityKind::Recording => "track t WHERE t.recording_id = ?",
            EntityKind::ReleaseGroup => "track t JOIN release r ON r.id = t.release_id WHERE r.release_group_id = ?",
            EntityKind::Artist | EntityKind::Release | EntityKind::Track => return Ok(false),
        };
        let sql = format!(
            "SELECT EXISTS (SELECT 1 FROM artist_credit_part p
                              JOIN user_override o ON o.entity = 'artist' AND o.id = p.artist_id AND o.field = 'genre'
                             WHERE p.position = 0 AND p.credit_id IN (SELECT t.credit_id FROM {from}))"
        );
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(id).fetch_one(self.conn()).await?)
    }

    /// The artist's songs and albums that people's words give a genre.
    pub(crate) async fn given_by_free_words(&mut self, artist: i64) -> Result<Vec<(FieldId, i64)>> {
        let rows: Vec<(bool, i64)> = sqlx::query_as(
            "WITH song AS (SELECT t.recording_id, t.release_id FROM artist_credit_part p JOIN track t ON t.credit_id = p.credit_id
                            WHERE p.artist_id = ? AND p.position = 0)
             SELECT 0, c.recording_id FROM song s JOIN claim c ON c.recording_id = s.recording_id AND c.field = 'genre'
              WHERE c.superseded_at IS NULL AND c.source IN ('lastfm', 'bandcamp')
             UNION
             SELECT 1, c.release_group_id FROM song s JOIN release r ON r.id = s.release_id
               JOIN claim c ON c.release_group_id = r.release_group_id AND c.field = 'genre'
              WHERE c.superseded_at IS NULL AND c.source IN ('lastfm', 'bandcamp')",
        )
        .bind(artist)
        .fetch_all(self.conn())
        .await?;
        let field = |album| {
            if album {
                FieldId::ReleaseGroup(ReleaseGroupField::Genre)
            } else {
                FieldId::Recording(RecordingField::Genre)
            }
        };
        Ok(rows.into_iter().map(|(album, id)| (field(album), id)).collect())
    }
}

#[cfg(test)]
#[path = "genre_words_tests.rs"]
mod tests;
