//! What was suggested to whom, and when (`suggestion`).

use std::collections::HashSet;

use chorus_domain::entity::Artist;
use chorus_domain::id::{Mbid, UserId};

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
    }
}

/// A thing suggested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// An album's or a new release's page address; a song's MusicBrainz recording.
    pub item: String,
    pub artist: Option<Mbid<Artist>>,
    /// What a shelf shows of it, as JSON.
    pub shown: String,
    /// Who proposed it.
    pub sources: Vec<String>,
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
}

impl Store {
    /// The newest day's suggestions, without those by artists the user dismissed since.
    pub async fn suggestions(&self, user: UserId, kind: SuggestionKind) -> Result<Vec<Suggestion>> {
        let (user, kind) = (user.raw(), kind.as_str());
        sqlx::query!(
            r#"SELECT item AS "item!: String", artist_mbid AS "artist: String", shown AS "shown!: String", sources AS "sources!: String"
               FROM suggestion s WHERE user_id = ?1 AND kind = ?2
                 AND day = (SELECT max(day) FROM suggestion WHERE user_id = ?1 AND kind = ?2)
                 AND NOT EXISTS (SELECT 1 FROM dismissed_artist d WHERE d.user_id = ?1 AND d.mbid = s.artist_mbid)
               ORDER BY place"#,
            user,
            kind
        )
        .fetch_all(self.reader())
        .await?
        .into_iter()
        .map(|r| {
            let bad = |column, value: &str| StoreError::Corrupt { table: "suggestion", column, value: value.to_owned() };
            let artist = r.artist.map(|a| Mbid::parse(&a).map_err(|_| bad("artist_mbid", &a))).transpose()?;
            let sources = serde_json::from_str(&r.sources).map_err(|_| bad("sources", &r.sources))?;
            Ok(Suggestion { item: r.item, artist, shown: r.shown, sources })
        })
        .collect()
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
}
