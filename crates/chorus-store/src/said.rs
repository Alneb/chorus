//! What a user said by hand of artists and genres, and what they hid (docs/design/RADIO.md).

use std::collections::HashMap;

use chorus_domain::entity::{Artist, Recording};
use chorus_domain::id::{Id, UserId};
use chorus_domain::rating::ExclusionScope;
use chorus_domain::time::UnixMs;

use crate::{Result, Store, WriteTx};

/// A hidden song and its title, or a hidden artist; and the artist's name.
type HiddenRow = (Option<i64>, Option<String>, Option<i64>, String);

/// What a user set for an artist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArtistSay {
    /// 1 more, -1 less, 0 nothing.
    pub say: i8,
    /// Plays before this were forgotten.
    pub counts_from: UnixMs,
}

/// Something the user hid from shuffle and radio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HiddenThing {
    Song { recording: Id<Recording>, title: String, artist: String },
    Artist { artist: Id<Artist>, name: String },
}

impl WriteTx {
    /// The user wants more or less of an artist, or takes that back (0).
    pub async fn say_artist(&mut self, user: UserId, artist: Id<Artist>, say: i8) -> Result<()> {
        sqlx::query(
            "INSERT INTO artist_say (user_id, artist_id, say) VALUES (?1, ?2, ?3)
             ON CONFLICT (user_id, artist_id) DO UPDATE SET say = excluded.say",
        )
        .bind(user.raw())
        .bind(artist.raw())
        .bind(i64::from(say.signum()))
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// What was forgotten of an artist counts again.
    pub async fn recall_artist(&mut self, user: UserId, artist: Id<Artist>) -> Result<()> {
        sqlx::query("UPDATE artist_say SET counts_from = 0 WHERE user_id = ? AND artist_id = ?")
            .bind(user.raw())
            .bind(artist.raw())
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// What the user set for genres is as if never said.
    pub async fn forget_genres(&mut self, user: UserId) -> Result<()> {
        sqlx::query("DELETE FROM genre_say WHERE user_id = ?").bind(user.raw()).execute(self.conn()).await?;
        Ok(())
    }

    /// What the plays of an artist said so far doesn't count any more. The plays themselves stay.
    pub async fn forget_artist(&mut self, user: UserId, artist: Id<Artist>) -> Result<()> {
        sqlx::query(
            "INSERT INTO artist_say (user_id, artist_id, counts_from) VALUES (?1, ?2, ?3)
             ON CONFLICT (user_id, artist_id) DO UPDATE SET say = 0, counts_from = excluded.counts_from",
        )
        .bind(user.raw())
        .bind(artist.raw())
        .bind(self.now().0)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// More or less of a genre, or neither (0).
    pub async fn say_genre(&mut self, user: UserId, genre: &str, say: i8) -> Result<()> {
        if say == 0 {
            sqlx::query("DELETE FROM genre_say WHERE user_id = ? AND genre = ?")
                .bind(user.raw())
                .bind(genre)
                .execute(self.conn())
                .await?;
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO genre_say (user_id, genre, say) VALUES (?1, ?2, ?3)
             ON CONFLICT (user_id, genre) DO UPDATE SET say = excluded.say",
        )
        .bind(user.raw())
        .bind(genre)
        .bind(i64::from(say.signum()))
        .execute(self.conn())
        .await?;
        Ok(())
    }
}

impl Store {
    /// What the user set for artists.
    pub async fn artist_says(&self, user: UserId) -> Result<HashMap<Id<Artist>, ArtistSay>> {
        let rows: Vec<(i64, i64, i64)> =
            sqlx::query_as("SELECT artist_id, say, counts_from FROM artist_say WHERE user_id = ?")
                .bind(user.raw())
                .fetch_all(self.reader())
                .await?;
        Ok(rows
            .into_iter()
            .map(|(a, say, from)| {
                (Id::from_raw(a), ArtistSay { say: i8::try_from(say).unwrap_or(0), counts_from: UnixMs(from) })
            })
            .collect())
    }

    /// The genres the user moved: more (1) or less (-1).
    pub async fn genre_says(&self, user: UserId) -> Result<Vec<(String, i8)>> {
        let rows: Vec<(String, i64)> =
            sqlx::query_as("SELECT genre, say FROM genre_say WHERE user_id = ? ORDER BY genre")
                .bind(user.raw())
                .fetch_all(self.reader())
                .await?;
        Ok(rows.into_iter().map(|(g, s)| (g, i8::try_from(s).unwrap_or(0))).collect())
    }

    /// What the user hid from shuffle and radio, the last one first.
    pub async fn hidden_things(&self, user: UserId) -> Result<Vec<HiddenThing>> {
        let rows: Vec<HiddenRow> = sqlx::query_as(
            "SELECT x.recording_id, (SELECT t.title FROM track t WHERE t.recording_id = x.recording_id ORDER BY t.id LIMIT 1), x.artist_id,
                    ifnull((SELECT l.text FROM artist_alias l WHERE l.is_primary = 1
                             AND l.artist_id = ifnull(x.artist_id, p.artist_id)), '')
               FROM exclusion x LEFT JOIN recording c ON c.id = x.recording_id
               LEFT JOIN artist_credit_part p ON p.credit_id = c.credit_id AND p.position = 0
              WHERE x.user_id = ?1 AND x.scope = ?2 AND x.release_group_id IS NULL
              ORDER BY x.created_at DESC, x.rowid DESC",
        )
        .bind(user.raw())
        .bind(ExclusionScope::ShuffleRadio.as_str())
        .fetch_all(self.reader())
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(recording, title, artist, name)| match (recording, artist) {
                (Some(r), _) => Some(HiddenThing::Song {
                    recording: Id::from_raw(r),
                    title: title.unwrap_or_default(),
                    artist: name,
                }),
                (None, Some(a)) => Some(HiddenThing::Artist { artist: Id::from_raw(a), name }),
                (None, None) => None,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::rating::Target;

    use super::*;
    use crate::queue::tests::two_tracks;
    use crate::radio::tests::burial;
    use crate::testutil::store;

    #[tokio::test]
    async fn what_a_user_says_is_kept_changed_and_forgotten() {
        let (store, _dir) = store().await;
        let (user, ..) = two_tracks(&store).await;
        let artist = burial(&store).await;
        let mut tx = store.write().await.unwrap();
        tx.say_artist(user, artist, 5).await.unwrap();
        tx.say_genre(user, "dubstep", -1).await.unwrap();
        tx.say_genre(user, "ambient", 1).await.unwrap();
        tx.say_genre(user, "ambient", 0).await.unwrap();
        tx.put_radio(user, "[1]").await.unwrap();
        tx.put_radio(user, "[2]").await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.artist_says(user).await.unwrap()[&artist], ArtistSay { say: 1, counts_from: UnixMs(0) });
        assert_eq!(store.genre_says(user).await.unwrap(), [("dubstep".to_owned(), -1)]);
        assert_eq!(store.radio(user).await.unwrap().as_deref(), Some("[2]"));

        let mut tx = store.write().await.unwrap();
        tx.forget_artist(user, artist).await.unwrap();
        tx.commit().await.unwrap();
        let said = store.artist_says(user).await.unwrap()[&artist];
        assert!(
            said.say == 0 && said.counts_from > UnixMs(0),
            "what was said goes, and the plays count from now: {said:?}"
        );
    }

    #[tokio::test]
    async fn an_artist_somebody_spoke_of_outlives_their_last_song() {
        let (store, _dir) = store().await;
        let (user, ..) = two_tracks(&store).await;
        let lone = "INSERT INTO artist (uuid, sort_name, created_at) VALUES (?, 'Lone', 0) RETURNING id";
        let mut tx = store.write().await.unwrap();
        let mut ids: Vec<i64> = Vec::new();
        for n in 1..=2_u128 {
            let uuid = uuid::Uuid::from_u128(n).to_string();
            ids.push(sqlx::query_scalar(lone).bind(uuid).fetch_one(tx.conn()).await.unwrap());
        }
        tx.say_artist(user, Id::from_raw(ids[0]), 1).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        let left: Vec<i64> = sqlx::query_scalar("SELECT id FROM artist WHERE sort_name = 'Lone'")
            .fetch_all(store.reader())
            .await
            .unwrap();
        assert_eq!(left, [ids[0]]);
    }

    #[tokio::test]
    async fn what_is_hidden_is_listed_with_its_names() {
        let (store, _dir) = store().await;
        let (user, a, _) = two_tracks(&store).await;
        let artist = burial(&store).await;
        let recording: i64 = sqlx::query_scalar("SELECT recording_id FROM track WHERE uuid = ?")
            .bind(a.to_string())
            .fetch_one(store.reader())
            .await
            .unwrap();
        let mut tx = store.write().await.unwrap();
        for target in [Target::Recording(Id::from_raw(recording)), Target::Artist(artist)] {
            tx.set_exclusion(user, ExclusionScope::ShuffleRadio, target, true).await.unwrap();
        }
        tx.commit().await.unwrap();
        let song =
            HiddenThing::Song { recording: Id::from_raw(recording), title: "Untitled".into(), artist: "Burial".into() };
        assert_eq!(
            store.hidden_things(user).await.unwrap(),
            [HiddenThing::Artist { artist, name: "Burial".into() }, song]
        );
    }
}
