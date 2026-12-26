//! What was suggested to whom, and when (`suggestion`).

use std::collections::{HashMap, HashSet};

use chorus_domain::entity::Artist;
use chorus_domain::id::{Mbid, UserId};
use chorus_domain::rating::ExclusionScope;

use crate::{Result, Store, StoreError, WriteTx};

/// Days a suggestion is remembered.
const REMEMBERED: i64 = 400;

chorus_domain::wire_enum! {
    pub enum SuggestionKind {
        Album = "album",
        Song = "song",
        /// A new release of an artist the user likes.
        Release = "release",
        /// One that isn't out yet.
        Coming = "coming",
        /// An artist to try.
        Artist = "artist",
    }
}

/// A thing suggested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// An album's or a new release's page address; a song's MusicBrainz recording; an artist's MusicBrainz id.
    pub item: String,
    pub artist: Option<Mbid<Artist>>,
    /// What a shelf shows of it, as JSON.
    pub shown: String,
    /// Who proposed it.
    pub sources: Vec<String>,
}

/// A song a user knows ([`Store::already_met`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Met {
    /// As it was submitted; empty for one that was only turned away.
    pub title: String,
    pub recording: Option<String>,
    pub artist: Option<Mbid<Artist>>,
}

impl WriteTx {
    /// The day's suggestions, in their order, in place of any the day already had.
    pub async fn put_suggestions(
        &mut self,
        user: UserId,
        kind: SuggestionKind,
        day: i64,
        list: &[Suggestion],
    ) -> Result<()> {
        let (user, kind) = (user.raw(), kind.as_str());
        let old = day - REMEMBERED;
        sqlx::query!(
            "DELETE FROM suggestion WHERE user_id = ? AND kind = ? AND (day = ? OR day < ?)",
            user,
            kind,
            day,
            old
        )
        .execute(self.conn())
        .await?;
        for (place, s) in (0_i64..).zip(list) {
            let artist = s.artist.map(|a| a.to_string());
            let sources = serde_json::Value::from(s.sources.clone()).to_string();
            sqlx::query!(
                "INSERT INTO suggestion (user_id, kind, day, place, item, artist_mbid, shown, sources)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                user,
                kind,
                day,
                place,
                s.item,
                artist,
                s.shown,
                sources
            )
            .execute(self.conn())
            .await?;
        }
        Ok(())
    }

    /// What one of the latest suggestions shows, found after its day's list was made.
    pub async fn show_suggestion(&mut self, user: UserId, kind: SuggestionKind, item: &str, shown: &str) -> Result<()> {
        sqlx::query(
            "UPDATE suggestion SET shown = ?4 WHERE user_id = ?1 AND kind = ?2 AND item = ?3
                AND day = (SELECT max(day) FROM suggestion WHERE user_id = ?1 AND kind = ?2)",
        )
        .bind(user.raw())
        .bind(kind.as_str())
        .bind(item)
        .bind(shown)
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

impl Store {
    /// The newest day's suggestions, without those by artists the user turned away since: dismissed, or "Never play
    /// this artist again".
    pub async fn suggestions(&self, user: UserId, kind: SuggestionKind) -> Result<Vec<Suggestion>> {
        let rows: Vec<(String, Option<String>, String, String)> = sqlx::query_as(
            "SELECT item, artist_mbid, shown, sources
               FROM suggestion s WHERE user_id = ?1 AND kind = ?2
                 AND day = (SELECT max(day) FROM suggestion WHERE user_id = ?1 AND kind = ?2)
                 AND NOT EXISTS (SELECT 1 FROM dismissed_artist d WHERE d.user_id = ?1 AND d.mbid = s.artist_mbid)
                 AND NOT EXISTS (SELECT 1 FROM artist a JOIN exclusion x ON x.artist_id = a.id
                                  WHERE a.mbid = s.artist_mbid AND x.user_id = ?1 AND x.scope = ?3)
               ORDER BY place",
        )
        .bind(user.raw())
        .bind(kind.as_str())
        .bind(ExclusionScope::Recommendations.as_str())
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|(item, artist, shown, sources)| {
                let bad =
                    |column, value: &str| StoreError::Corrupt { table: "suggestion", column, value: value.to_owned() };
                let artist = artist.map(|a| Mbid::parse(&a).map_err(|_| bad("artist_mbid", &a))).transpose()?;
                let sources = serde_json::from_str(&sources).map_err(|_| bad("sources", &sources))?;
                Ok(Suggestion { item, artist, shown, sources })
            })
            .collect()
    }

    /// What the user heard by these artists, or as one of these recordings, whether the library has it or not; and
    /// the recordings among them they never want to hear.
    pub async fn already_met(&self, user: UserId, recordings: &[&str], artists: &[Mbid<Artist>]) -> Result<Vec<Met>> {
        let json = |e| sqlx::Error::Encode(Box::new(e));
        let artists: Vec<String> = artists.iter().map(ToString::to_string).collect();
        let rows: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT DISTINCT title, recording_mbid, artist_mbids ->> 0 FROM listen WHERE user_id = ?1
                AND (recording_mbid IN (SELECT value FROM json_each(?2))
                     OR artist_mbids ->> 0 IN (SELECT value FROM json_each(?3)))
             UNION
             SELECT DISTINCT l.title, l.recording_mbid, a.mbid FROM artist a
               JOIN artist_credit_part p ON p.artist_id = a.id AND p.position = 0 JOIN recording c ON c.credit_id = p.credit_id
               JOIN listen_link k ON k.user_id = ?1 AND k.recording_id = c.id
               JOIN listen l ON l.user_id = ?1 AND l.messy_key = k.messy_key
              WHERE a.mbid IN (SELECT value FROM json_each(?3))
             UNION
             SELECT '', c.mbid, NULL FROM exclusion x JOIN recording c ON c.id = x.recording_id
              WHERE x.user_id = ?1 AND c.mbid IN (SELECT value FROM json_each(?2))",
        )
        .bind(user.raw())
        .bind(serde_json::to_string(recordings).map_err(json)?)
        .bind(serde_json::to_string(&artists).map_err(json)?)
        .fetch_all(self.reader())
        .await?;
        // What a client submitted is kept as it came: an id that isn't one is none.
        let met = |(title, recording, artist): (String, Option<String>, Option<String>)| Met {
            title,
            recording,
            artist: artist.and_then(|a| Mbid::parse(&a).ok()),
        };
        Ok(rows.into_iter().map(met).collect())
    }

    /// The last day the user got suggestions of this kind.
    pub async fn suggested_day(&self, user: UserId, kind: SuggestionKind) -> Result<Option<i64>> {
        let (user, kind) = (user.raw(), kind.as_str());
        let day = sqlx::query_scalar!(
            r#"SELECT max(day) AS "day: i64" FROM suggestion WHERE user_id = ? AND kind = ?"#,
            user,
            kind
        )
        .fetch_one(self.reader())
        .await?;
        Ok(day)
    }

    /// What was suggested to the user before `day`, from `since` on, each with the last day it was.
    pub async fn last_suggested(
        &self,
        user: UserId,
        kind: SuggestionKind,
        since: i64,
        day: i64,
    ) -> Result<HashMap<String, i64>> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT item, max(day) FROM suggestion WHERE user_id = ? AND kind = ? AND day >= ? AND day < ? GROUP BY item",
        )
        .bind(user.raw())
        .bind(kind.as_str())
        .bind(since)
        .bind(day)
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// What was suggested to the user on `day` or later.
    pub async fn suggested_since(&self, user: UserId, kind: SuggestionKind, day: i64) -> Result<HashSet<String>> {
        let (user, kind) = (user.raw(), kind.as_str());
        let items = sqlx::query_scalar!(
            "SELECT item FROM suggestion WHERE user_id = ? AND kind = ? AND day >= ?",
            user,
            kind,
            day
        )
        .fetch_all(self.reader())
        .await?;
        Ok(items.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::store;

    #[tokio::test]
    async fn the_newest_day_is_shown_and_a_no_takes_effect_at_once() {
        const KODE9: &str = "22222222-2222-4222-8222-222222222222";
        let (store, _dir) = store().await;
        let of = |item: &str, artist: Option<&str>| Suggestion {
            item: item.into(),
            artist: artist.map(|a| Mbid::parse(a).unwrap()),
            shown: "{}".into(),
            sources: vec!["listenbrainz".into()],
        };
        let mut tx = store.write().await.unwrap();
        let me = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        tx.put_suggestions(me, SuggestionKind::Song, 100, &[of("old", None)]).await.unwrap();
        tx.put_suggestions(me, SuggestionKind::Song, 101, &[of("twice", None)]).await.unwrap();
        tx.put_suggestions(me, SuggestionKind::Song, 101, &[of("a", Some(KODE9)), of("b", None)]).await.unwrap();
        tx.commit().await.unwrap();
        let items = async || -> Vec<String> {
            store.suggestions(me, SuggestionKind::Song).await.unwrap().into_iter().map(|s| s.item).collect()
        };
        assert_eq!(items().await, ["a", "b"]);
        assert_eq!(store.suggestions(me, SuggestionKind::Album).await.unwrap(), []);
        assert_eq!(store.suggested_day(me, SuggestionKind::Song).await.unwrap(), Some(101));
        assert_eq!(store.suggested_since(me, SuggestionKind::Song, 101).await.unwrap().len(), 2);
        let mut tx = store.write().await.unwrap();
        tx.dismiss_artist(me, Mbid::parse(KODE9).unwrap(), true).await.unwrap();
        tx.put_suggestions(me, SuggestionKind::Album, 101, &[of("album", None)]).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(items().await, ["b"]);
    }

    /// "Never play this artist again" is an exclusion: it too counts before the next day's list.
    #[tokio::test]
    async fn an_artist_turned_away_leaves_the_days_list() {
        const BURIAL: &str = "9ddce51c-2b75-4b3e-ac8c-1db09e7c89c6";
        let (store, _dir) = store().await;
        let burial = Mbid::parse(BURIAL).unwrap();
        let mut f = crate::testutil::file("Sync/a.opus", "Archangel", 1, chorus_domain::audio::Codec::Opus);
        for a in f.tags.artists.iter_mut().chain(&mut f.tags.album_artists) {
            a.mbid = Some(burial);
        }
        crate::testutil::add_file(&store, &f).await;
        let artist = crate::radio::tests::burial(&store).await;
        let mut tx = store.write().await.unwrap();
        let me = tx.create_user(&chorus_domain::user::UserName::parse("me").unwrap(), false).await.unwrap();
        let theirs = Suggestion {
            item: "a".into(),
            artist: Some(burial),
            shown: "{}".into(),
            sources: vec!["catalogue".into()],
        };
        tx.put_suggestions(me, SuggestionKind::Album, 101, std::slice::from_ref(&theirs)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.suggestions(me, SuggestionKind::Album).await.unwrap(), [theirs]);
        let mut tx = store.write().await.unwrap();
        let target = chorus_domain::rating::Target::Artist(artist);
        tx.set_exclusion(me, ExclusionScope::Recommendations, target, true).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.suggestions(me, SuggestionKind::Album).await.unwrap(), []);
    }
}
