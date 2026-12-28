//! Smart playlists [G-117]: their rules, the facts the rules ask about, and their entries
//! (`chorus_domain::smart` decides which songs are in).

use std::collections::HashMap;

use chorus_domain::change::Op;
use chorus_domain::id::{Id, PlaylistFolderId, PlaylistId, RecordingId, UserId};
use chorus_domain::playlist::{Access, EntryMatch, PlaylistKind, SortKey};
use chorus_domain::smart::{SmartRules, SongFacts};
use chorus_domain::time::UnixMs;

use crate::browse::u32_of;
use crate::playlist_entry::corrupt;
use crate::{EntryFacts, NewEntry, Result, Store, StoreError, WriteTx};

/// A smart playlist to fill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartPlaylist {
    pub id: PlaylistId,
    pub owner: UserId,
    pub rules: SmartRules,
}

/// What of a person's songs some rule asks about and costs a read of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Asked {
    pub genres: bool,
    pub composers: bool,
}

/// A credit as printed, and every name its artists go by there.
#[derive(Default)]
struct Credit {
    printed: String,
    names: Vec<String>,
}

fn read(rules: &str) -> Result<SmartRules> {
    serde_json::from_str(rules).map_err(|_| StoreError::Corrupt {
        table: "playlist",
        column: "rules",
        value: rules.to_owned(),
    })
}

fn written(rules: &SmartRules) -> Result<String> {
    rules.check().map_err(|e| StoreError::Refused(e.to_string()))?;
    serde_json::to_string(rules).map_err(|e| sqlx::Error::Encode(Box::new(e)).into())
}

impl Store {
    /// The rules of a playlist; `None`: it has none.
    pub async fn smart_rules(&self, playlist: PlaylistId) -> Result<Option<SmartRules>> {
        let p = playlist.raw();
        let rules = sqlx::query_scalar!("SELECT rules FROM playlist WHERE id = ?", p)
            .fetch_optional(self.reader())
            .await?
            .flatten();
        rules.as_deref().map(read).transpose()
    }

    /// Every smart playlist to fill, one person's together.
    pub async fn smart_playlists(&self) -> Result<Vec<SmartPlaylist>> {
        let rows = sqlx::query!(
            r#"SELECT p.id AS "id!: i64", p.owner_id AS "owner!: i64", p.rules AS "rules!: String" FROM playlist p
               JOIN user u ON u.id = p.owner_id AND u.disabled_at IS NULL
               WHERE p.kind = 'smart' AND p.retired = 0 ORDER BY p.owner_id, p.id"#
        )
        .fetch_all(self.reader())
        .await?;
        // One playlist's rules that can't be read (written by a newer chorus) don't keep the others from filling.
        Ok(rows
            .into_iter()
            .filter_map(|r| match read(&r.rules) {
                Ok(rules) => Some(SmartPlaylist { id: Id::from_raw(r.id), owner: Id::from_raw(r.owner), rules }),
                Err(e) => {
                    tracing::warn!(playlist = r.id, error = %e, "a smart playlist stays as it is");
                    None
                }
            })
            .collect())
    }

    /// The songs a person's smart playlists draw from, with what a rule can ask: the library's, and the
    /// streamed ones they played, love or saved the album of. Not the hidden ones, those they hate, or what can't play.
    pub async fn smart_songs(&self, user: UserId, asked: Asked) -> Result<Vec<SongFacts>> {
        let u = user.raw();
        let elsewhere = crate::browse::id_list(&self.kept_songs_elsewhere(user).await?)?;
        let rows = sqlx::query!(
            r#"WITH mine AS MATERIALIZED (
                   SELECT id FROM recording WHERE owned = 1
                   UNION SELECT recording_id FROM liked WHERE user_id = ?1 AND recording_id IS NOT NULL AND feeling = 'love'
                   UNION SELECT recording_id FROM listen_link WHERE user_id = ?1
                   UNION SELECT x.recording_id FROM star s JOIN release y ON y.release_group_id = s.release_group_id AND y.hidden = 0
                                                           JOIN track x ON x.release_id = y.id
                         WHERE s.user_id = ?1)
               SELECT rec.id AS "id!: i64", t.title AS "title!: String", t.credit_id AS "credit!: i64",
                      r.credit_id AS "album_credit!: i64", ra.text AS "album!: String",
                      (SELECT y.year FROM release_year y WHERE y.release_id = r.id) AS "year?: i64",
                      m.position AS "disc!: i64", t.position AS number, rec.duration_ms, rec.owned AS "owned!: bool",
                      rec.created_at AS "added!: i64",
                      EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = rec.id AND c.playable = 1 AND c.lossless = 1) AS "lossless!: bool"
               FROM mine JOIN recording rec ON rec.id = mine.id AND rec.hidden = 0
               JOIN track t ON t.recording_id = rec.id
               JOIN release r ON r.id = t.release_id AND r.hidden = 0
               JOIN release_group g ON g.id = r.release_group_id
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               JOIN medium m ON m.id = t.medium_id
               WHERE (EXISTS (SELECT 1 FROM copy c WHERE c.recording_id = rec.id AND c.playable = 1)
                      OR rec.id IN (SELECT value FROM json_each(?2)))
                 AND NOT EXISTS (SELECT 1 FROM liked l WHERE l.user_id = ?1 AND l.recording_id = rec.id AND l.feeling = 'hate')
               ORDER BY rec.id, r.owned DESC, g.primary_type IS NOT 'album', r.date_year IS NULL, r.date_year, t.id"#,
            u,
            elsewhere
        )
        .fetch_all(self.reader())
        .await?;
        let credits = self.every_credit().await?;
        let mut songs: Vec<SongFacts> = Vec::new();
        for r in rows {
            let recording: RecordingId = Id::from_raw(r.id);
            let year = r.year.and_then(|y| i32::try_from(y).ok());
            if songs.last().is_none_or(|s| s.recording != recording) {
                let credit = credits.get(&r.credit);
                songs.push(SongFacts {
                    recording,
                    title: r.title,
                    credit: credit.map(|c| c.printed.clone()).unwrap_or_default(),
                    artists: credit.map(|c| c.names.clone()).unwrap_or_default(),
                    albums: Vec::new(),
                    place: (r.disc, r.number.unwrap_or(i64::MAX)),
                    genres: Vec::new(),
                    composers: Vec::new(),
                    year,
                    loved: false,
                    stars: 0,
                    plays: 0,
                    last_heard: None,
                    added: UnixMs(r.added),
                    duration_ms: r.duration_ms.map(u32_of),
                    owned: r.owned,
                    lossless: r.lossless,
                });
            }
            let Some(song) = songs.last_mut() else { continue };
            song.year = [song.year, year].into_iter().flatten().min();
            if !song.albums.contains(&r.album) {
                song.albums.push(r.album);
            }
            for name in credits.get(&r.album_credit).into_iter().flat_map(|c| &c.names) {
                if !song.artists.contains(name) {
                    song.artists.push(name.clone());
                }
            }
        }
        self.add_marks(user, &mut songs).await?;
        if asked.genres {
            self.add_genres(&mut songs).await?;
        }
        if asked.composers {
            self.add_composers(&mut songs).await?;
        }
        Ok(songs)
    }

    async fn every_credit(&self) -> Result<HashMap<i64, Credit>> {
        let rows = sqlx::query!(
            r#"SELECT p.credit_id AS "credit!: i64", p.credited_as, p.join_phrase, a.text AS "name?: String"
               FROM artist_credit_part p LEFT JOIN artist_alias a ON a.artist_id = p.artist_id AND a.is_primary = 1
               ORDER BY p.credit_id, p.position"#
        )
        .fetch_all(self.reader())
        .await?;
        let mut credits: HashMap<i64, Credit> = HashMap::new();
        for r in rows {
            let c = credits.entry(r.credit).or_default();
            c.printed.push_str(&r.credited_as);
            c.printed.push_str(&r.join_phrase);
            if let Some(name) = r.name.filter(|n| *n != r.credited_as) {
                c.names.push(name);
            }
            c.names.push(r.credited_as);
        }
        Ok(credits)
    }

    /// Loves, stars and plays.
    async fn add_marks(&self, user: UserId, songs: &mut [SongFacts]) -> Result<()> {
        let u = user.raw();
        let loved = sqlx::query_scalar!(
            r#"SELECT recording_id AS "id!: i64" FROM liked WHERE user_id = ? AND feeling = 'love' AND recording_id IS NOT NULL"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        let rated = sqlx::query!(
            r#"SELECT recording_id AS "id!: i64", stars FROM rating WHERE user_id = ? AND recording_id IS NOT NULL"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        // Counted per text first, from an index alone (as `heard.rs`).
        let heard = sqlx::query!(
            r#"WITH keyed AS MATERIALIZED (
                   SELECT messy_key, count(*) AS plays, max(listened_at) AS last FROM listen WHERE user_id = ?1 GROUP BY messy_key)
               SELECT k.recording_id AS "id!: i64", sum(l.plays) AS "plays!: i64", max(l.last) AS "last!: i64"
               FROM keyed l JOIN listen_link k ON k.user_id = ?1 AND k.messy_key = l.messy_key GROUP BY k.recording_id"#,
            u
        )
        .fetch_all(self.reader())
        .await?;
        mark(songs, loved.into_iter().map(|id| (id, ())), |s, ()| s.loved = true);
        mark(songs, rated.into_iter().map(|r| (r.id, r.stars)), |s, stars| s.stars = u8::try_from(stars).unwrap_or(0));
        mark(songs, heard.into_iter().map(|r| (r.id, r)), |s, r| {
            (s.plays, s.last_heard) = (u32_of(r.plays), Some(UnixMs(r.last)));
        });
        Ok(())
    }

    async fn add_genres(&self, songs: &mut [SongFacts]) -> Result<()> {
        // By what its tags say too: a rule written before a genre was renamed or made one with another goes on.
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "WITH called (genre_id, name) AS (
               SELECT id, name FROM genre
               UNION SELECT m.genre_id, w.name FROM tag_genre m JOIN tag w ON w.id = m.tag_id)
             SELECT DISTINCT t.recording_id, c.name FROM track_genre tg
               JOIN genre g ON g.id = tg.genre_id AND g.hidden = 0 JOIN called c ON c.genre_id = g.id
               JOIN track t ON t.id = tg.track_id",
        )
        .fetch_all(self.reader())
        .await?;
        mark(songs, rows.into_iter(), |s, name| s.genres.push(name));
        Ok(())
    }

    async fn add_composers(&self, songs: &mut [SongFacts]) -> Result<()> {
        let rows = sqlx::query!(
            r#"SELECT DISTINCT c.recording_id AS "id!: i64", a.text AS "name!: String" FROM credit_role c
               JOIN artist_alias a ON a.artist_id = c.artist_id
               WHERE c.role = 'composer' AND c.recording_id IS NOT NULL"#
        )
        .fetch_all(self.reader())
        .await?;
        mark(songs, rows.into_iter().map(|r| (r.id, r.name)), |s, name| s.composers.push(name));
        Ok(())
    }
}

/// Put what was read about each recording on its song, where it is one of them.
fn mark<T>(songs: &mut [SongFacts], read: impl Iterator<Item = (i64, T)>, put: impl Fn(&mut SongFacts, T)) {
    let places: HashMap<i64, usize> = songs.iter().enumerate().map(|(i, s)| (s.recording.raw(), i)).collect();
    for (recording, what) in read {
        if let Some(s) = places.get(&recording).and_then(|i| songs.get_mut(*i)) {
            put(s, what);
        }
    }
}

impl WriteTx {
    /// A new playlist its rules fill (empty until [`Self::fill_smart_playlist`]).
    pub async fn create_smart_playlist(
        &mut self,
        owner: UserId,
        folder: Option<PlaylistFolderId>,
        name: &str,
        rules: &SmartRules,
    ) -> Result<PlaylistId> {
        let rules = written(rules)?;
        let id = self.create_playlist(owner, folder, name).await?;
        let (p, kind) = (id.raw(), PlaylistKind::Smart.as_str());
        sqlx::query!("UPDATE playlist SET kind = ?, rules = ? WHERE id = ?", kind, rules, p)
            .execute(self.conn())
            .await?;
        Ok(id)
    }

    /// Other rules (owner only); its songs change with the next [`Self::fill_smart_playlist`].
    pub async fn set_smart_rules(&mut self, user: UserId, playlist: PlaylistId, rules: &SmartRules) -> Result<()> {
        self.require(user, playlist, Access::manages).await?;
        let (p, rules) = (playlist.raw(), written(rules)?);
        let done = sqlx::query!("UPDATE playlist SET rules = ? WHERE id = ? AND kind = 'smart'", rules, p)
            .execute(self.conn())
            .await?;
        if done.rows_affected() == 0 {
            return Err(StoreError::Refused("only a smart playlist has rules".into()));
        }
        self.touched(playlist, Op::Upsert).await
    }

    /// Make its entries these songs, in this order. One that stays keeps its entry (its id, when it was
    /// added). `false`: they already were, and nothing is written. `facts` of the new ones, for the
    /// files that mirror it.
    pub async fn fill_smart_playlist(
        &mut self,
        playlist: PlaylistId,
        songs: &[RecordingId],
        facts: &HashMap<RecordingId, EntryFacts>,
    ) -> Result<bool> {
        let p = playlist.raw();
        let owner = sqlx::query_scalar!("SELECT owner_id FROM playlist WHERE id = ? AND kind = 'smart'", p)
            .fetch_optional(self.conn())
            .await?
            .ok_or(StoreError::NotFound("smart playlist"))?;
        let now_in = sqlx::query!(
            r#"SELECT id AS "id!: i64", recording_id FROM playlist_entry WHERE playlist_id = ? ORDER BY sort_key, id"#,
            p
        )
        .fetch_all(self.conn())
        .await?;
        if now_in.iter().map(|e| e.recording_id).eq(songs.iter().map(|s| Some(s.raw()))) {
            return Ok(false);
        }
        let mut held: HashMap<i64, i64> = HashMap::new();
        let mut gone: Vec<i64> = Vec::new();
        let wanted: std::collections::HashSet<i64> = songs.iter().map(|s| s.raw()).collect();
        for e in now_in {
            match e.recording_id.filter(|r| wanted.contains(r)) {
                Some(r) if !held.contains_key(&r) => {
                    held.insert(r, e.id);
                }
                _ => gone.push(e.id),
            }
        }
        let gone = crate::browse::id_list(&gone)?;
        sqlx::query!("DELETE FROM playlist_entry WHERE id IN (SELECT value FROM json_each(?))", gone)
            .execute(self.conn())
            .await?;
        let keys = SortKey::run_between(None, None, songs.len()).ok_or_else(|| corrupt("sort_key", "no keys"))?;
        for (key, song) in keys.iter().zip(songs) {
            if let Some(id) = held.get(&song.raw()) {
                let key = key.as_str();
                sqlx::query!("UPDATE playlist_entry SET sort_key = ? WHERE id = ?", key, id)
                    .execute(self.conn())
                    .await?;
            } else {
                let hints = facts.get(song).map(EntryFacts::hints).unwrap_or_default();
                self.insert_entry(
                    playlist,
                    key,
                    &NewEntry { matched: EntryMatch::Resolved(*song), hints },
                    &crate::library::public_id(),
                    Id::from_raw(owner),
                )
                .await?;
            }
        }
        self.touched(playlist, Op::Upsert).await?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::smart::{Rule, SmartOrder, Text};
    use chorus_domain::user::UserName;

    use super::*;
    use crate::Place;
    use crate::testutil::{add_file, file, store};

    #[tokio::test]
    async fn rules_that_cannot_be_read_keep_only_their_own_playlist_from_filling() {
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
        let rules = SmartRules {
            rules: vec![Rule::Title { how: Text::Is, text: "archangel".into() }],
            ..SmartRules::default()
        };
        let odd = tx.create_smart_playlist(user, None, "Odd", &rules).await.unwrap();
        let good = tx.create_smart_playlist(user, None, "Good", &rules).await.unwrap();
        sqlx::query("UPDATE playlist SET rules = '{\"rules\":[{\"field\":\"from tomorrow\"}]}' WHERE id = ?")
            .bind(odd.raw())
            .execute(tx.conn())
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert!(store.smart_rules(odd).await.is_err());
        let all = store.smart_playlists().await.unwrap();
        assert_eq!(all.iter().map(|p| p.id).collect::<Vec<_>>(), [good]);
    }

    #[tokio::test]
    async fn its_rules_fill_it_and_a_song_that_stays_keeps_its_entry() {
        let (store, _dir) = store().await;
        let mut songs = Vec::new();
        for (path, title, n) in [("a.flac", "Archangel", 1), ("b.flac", "Near Dark", 2), ("c.flac", "Homeless", 3)] {
            let (_, track) = add_file(&store, &file(path, title, n, Codec::Flac)).await;
            songs.push(store.recording_of_track(track).await.unwrap().unwrap());
        }
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
        let rules = SmartRules {
            rules: vec![Rule::Title { how: Text::IsNot, text: "near dark".into() }],
            order: SmartOrder::Title,
            ..SmartRules::default()
        };
        assert!(matches!(
            tx.create_smart_playlist(user, None, "None", &SmartRules::default()).await,
            Err(StoreError::Refused(_))
        ));
        let id = tx.create_smart_playlist(user, None, "Not near", &rules).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.smart_rules(id).await.unwrap(), Some(rules.clone()));

        let facts = store.smart_songs(user, Asked { genres: true, composers: true }).await.unwrap();
        assert_eq!(facts.len(), 3);
        let one = &facts[0];
        assert!(one.owned && one.lossless && one.artists.contains(&"Burial".to_owned()), "{one:?}");
        let picked = rules.pick(&facts, UnixMs(0), 1);
        assert_eq!(picked, [songs[0], songs[2]]);
        let hints = store.entry_facts(&picked).await.unwrap();
        let mut tx = store.write().await.unwrap();
        assert!(tx.fill_smart_playlist(id, &picked, &hints).await.unwrap());
        assert!(!tx.fill_smart_playlist(id, &picked, &hints).await.unwrap(), "the same songs write nothing");
        tx.commit().await.unwrap();
        let before = store.playlist_entries(user, id).await.unwrap();
        assert_eq!(before[1].hints.title.as_deref(), Some("Homeless"));

        let mut tx = store.write().await.unwrap();
        tx.fill_smart_playlist(id, &[songs[2], songs[1]], &HashMap::new()).await.unwrap();
        let refused = tx.add_playlist_entries(user, id, Place::End, &[]).await;
        assert!(matches!(refused, Err(StoreError::Forbidden(_))), "{refused:?}");
        tx.commit().await.unwrap();
        let after = store.playlist_entries(user, id).await.unwrap();
        assert_eq!(after.iter().map(|e| e.matched.recording()).collect::<Vec<_>>(), [Some(songs[2]), Some(songs[1])]);
        assert_eq!(after[0].uid, before[1].uid);
    }

    #[tokio::test]
    async fn a_hated_song_is_in_none_and_only_smart_ones_have_rules() {
        let (store, _dir) = store().await;
        let (_, track) = add_file(&store, &file("a.flac", "Archangel", 1, Codec::Flac)).await;
        let song = store.recording_of_track(track).await.unwrap().unwrap();
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
        let other = tx.create_user(&UserName::parse("other").unwrap(), true).await.unwrap();
        let plain = tx.create_playlist(user, None, "Plain").await.unwrap();
        let rules = SmartRules { rules: vec![Rule::Owned { yes: true }], ..SmartRules::default() };
        assert!(matches!(tx.set_smart_rules(user, plain, &rules).await, Err(StoreError::Refused(_))));
        sqlx::query(
            "INSERT INTO liked (user_id, recording_id, feeling, created_at, updated_at) VALUES (?, ?, 'hate', 0, 0)",
        )
        .bind(user.raw())
        .bind(song.raw())
        .execute(tx.conn())
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(store.smart_songs(user, Asked::default()).await.unwrap(), []);
        assert_eq!(store.smart_songs(other, Asked::default()).await.unwrap().len(), 1);
    }
}
