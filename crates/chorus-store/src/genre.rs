//! Genres (docs/design/GENRES.md): every source's genre claims kept apart as tags
//! (`tag`/`entity_tag`), each tag mapped onto the curated list (`genre`/`tag_genre`), and the
//! songs and albums of a genre through the `track_genre` view.
//!
//! `entity_tag` is derived: [`WriteTx::settle_tags`] rebuilds one entity's rows from its current
//! claims whenever they change. A person's own tags (`user`) are not claims and are left alone.

use std::collections::{BTreeMap, HashMap};

use chorus_domain::entity::{Genre, Recording, ReleaseGroup};
use chorus_domain::genre::{GenreKey, TagSource, genre_weight, split_genres, takes_any_word};
use chorus_domain::id::{Id, ReleaseUid, TrackUid, Uid};
use chorus_domain::time::UnixMs;
use chorus_metadata::model::{EntityKind, FieldId, RecordKind, RecordRef, Share, Source};
use sqlx::Row;

use crate::browse::u32_of;
use crate::browse::{AlbumRow, TrackRow, uid_of};
use crate::claim::{NewClaim, Origin, read_claims, target};
use crate::{Result, Store, StoreError, WriteTx};

/// A genre as listed, with how much of the library has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenreRow {
    pub id: Id<Genre>,
    pub uid: Uid<Genre>,
    pub name: String,
    pub songs: u32,
    pub albums: u32,
}

/// How many genres a song or an album shows.
const SHOWN: usize = 5;

/// The names of each id, at most [`SHOWN`]: `rows` come one id after another, the strongest first.
fn by_id(rows: impl IntoIterator<Item = (i64, String)>) -> HashMap<i64, Vec<String>> {
    let mut out: HashMap<i64, Vec<String>> = HashMap::new();
    for (id, name) in rows {
        let names = out.entry(id).or_default();
        if names.len() < SHOWN {
            names.push(name);
        }
    }
    out
}

/// How the question for one entity's genres is remembered (`lookup_cache.query_key`), and its answer named.
pub fn genre_key(mbid: &str) -> String {
    format!("genres:{mbid}")
}

impl Store {
    /// The MusicBrainz ids of the library's artists, albums or songs whose genres `source` was never asked for, or
    /// not since `stale`. Nothing for another kind.
    pub async fn mbids_to_ask_genres(
        &self,
        source: Source,
        kind: RecordKind,
        now: UnixMs,
        stale: UnixMs,
        limit: u32,
    ) -> Result<Vec<String>> {
        let from = match kind {
            RecordKind::Artist => "artist e WHERE e.hidden = 0 AND e.owned = 1",
            RecordKind::ReleaseGroup => {
                "release_group e WHERE EXISTS (SELECT 1 FROM release r WHERE r.release_group_id = e.id)"
            }
            RecordKind::Recording => "recording e WHERE e.hidden = 0",
            _ => return Ok(Vec::new()),
        };
        let sql = format!(
            "SELECT e.mbid FROM {from} AND e.mbid IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM lookup_cache c WHERE c.source = ?1 AND c.query_key = 'genres:' || e.mbid
                               AND c.looked_up_at >= ?2 AND coalesce(c.check_again_at, ?3 + 1) > ?3)
             ORDER BY e.id LIMIT ?4"
        );
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(source.as_str())
            .bind(stale.0)
            .bind(now.0)
            .bind(i64::from(limit))
            .fetch_all(self.reader())
            .await?)
    }
}

impl WriteTx {
    /// Make an entity's tags what its current genre claims say: one row per genre and source, with
    /// the strongest share any of the source's claims gives it, by what the source's word counts. Rows still true keep their id.
    pub(crate) async fn settle_tags(&mut self, field: FieldId, id: i64) -> Result<()> {
        self.settle_tags_of(field, id).await?;
        if field.entity() == EntityKind::Artist {
            // Their genres may have been set or given back by hand.
            for (field, id) in self.given_by_free_words(id).await? {
                self.settle_tags_of(field, id).await?;
            }
        }
        Ok(())
    }

    async fn settle_tags_of(&mut self, field: FieldId, id: i64) -> Result<()> {
        let column = target(field.entity());
        let mut wanted: BTreeMap<(i64, TagSource), f64> = BTreeMap::new();
        let mut claims = read_claims(self.conn(), field.entity(), id, Some(field)).await?;
        if claims.iter().any(|c| takes_any_word(c.source)) && self.genres_by_hand(field.entity(), id).await? {
            claims.retain(|c| !takes_any_word(c.source));
        }
        for claim in claims {
            let Some(key) = GenreKey::new(&claim.value) else { continue };
            let source = TagSource::of(claim.source);
            let tag = self.tag_of(&key, &claim.value, source).await?;
            let weight = wanted.entry((tag, source)).or_default();
            *weight = weight.max(claim.confidence.get() * genre_weight(claim.source));
        }
        let have = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT id, tag_id, source, weight FROM entity_tag WHERE {column} = ? AND source <> 'user'"
        )))
        .bind(id)
        .fetch_all(self.conn())
        .await?;
        for row in have {
            let (at, tag, stored): (i64, i64, String) = (row.try_get(0)?, row.try_get(1)?, row.try_get(2)?);
            let source = TagSource::parse(&stored).ok_or(StoreError::Corrupt {
                table: "entity_tag",
                column: "source",
                value: stored,
            })?;
            match wanted.remove(&(tag, source)) {
                Some(weight) => {
                    sqlx::query!("UPDATE entity_tag SET weight = ?1 WHERE id = ?2 AND weight <> ?1", weight, at)
                        .execute(self.conn())
                        .await?;
                }
                None => {
                    sqlx::query!("DELETE FROM entity_tag WHERE id = ?", at).execute(self.conn()).await?;
                }
            }
        }
        let sql = format!("INSERT INTO entity_tag (tag_id, source, weight, {column}) VALUES (?, ?, ?, ?)");
        for ((tag, source), weight) in wanted {
            sqlx::query(sqlx::AssertSqlSafe(sql.clone()))
                .bind(tag)
                .bind(source.as_str())
                .bind(weight)
                .bind(id)
                .execute(self.conn())
                .await?;
        }
        Ok(())
    }

    /// Keep what `reference.source` says are the genres of the entity with this MusicBrainz id, in place of what it
    /// said before. `reference` names the answer, `field` the genre of an artist, an album or a song.
    pub async fn put_genres(
        &mut self,
        reference: &RecordRef,
        field: FieldId,
        mbid: &str,
        genres: &[(String, Share)],
    ) -> Result<()> {
        let table = match field.entity() {
            EntityKind::Artist => "artist",
            EntityKind::ReleaseGroup => "release_group",
            EntityKind::Recording => "recording",
            other => return Err(StoreError::Refused(format!("genres aren't kept for a {}", other.as_str()))),
        };
        let sql = format!("SELECT id FROM {table} WHERE mbid = ?");
        let id: Option<i64> =
            sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(mbid).fetch_optional(self.conn()).await?;
        let said: Vec<(&str, f64)> = genres.iter().map(|(name, share)| (name.as_str(), share.get())).collect();
        let row = self.put_payload(reference, &serde_json::json!(said).to_string()).await?;
        let claims: Vec<NewClaim> = genres
            .iter()
            .filter_map(|(value, share)| {
                Some(NewClaim { field, entity: id?, value: value.clone(), source: reference.source, share: *share })
            })
            .collect();
        self.put_claims(Origin::Record(row), &claims).await
    }

    /// These genres as the library spells them, each once; new ones are made.
    pub(crate) async fn genres_named(&mut self, names: &[String]) -> Result<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for name in names.iter().flat_map(|n| split_genres(n)) {
            let Some(key) = GenreKey::new(name) else { continue };
            let tag = self.tag_of(&key, name, TagSource::User).await?;
            let shown: Option<String> = sqlx::query_scalar(
                "SELECT g.name FROM tag_genre m JOIN genre g ON g.id = m.genre_id WHERE m.tag_id = ? ORDER BY g.id LIMIT 1",
            )
            .bind(tag)
            .fetch_optional(self.conn())
            .await?;
            let shown = shown.unwrap_or_else(|| name.to_owned());
            if !out.contains(&shown) {
                out.push(shown);
            }
        }
        if out.is_empty() {
            return Err(StoreError::Refused("genres need a name (send null for what the sources say)".into()));
        }
        Ok(out)
    }

    /// The tag with this key, made (with its genre) the first time anyone says it. MusicBrainz's
    /// spelling names it once known; until then, the first one heard.
    pub(crate) async fn tag_of(&mut self, key: &GenreKey, name: &str, source: TagSource) -> Result<i64> {
        let (key, name) = (key.as_str(), name.trim());
        let known = sqlx::query!(r#"SELECT id AS "id!: i64", name AS "name!: String" FROM tag WHERE key = ?"#, key)
            .fetch_optional(self.conn())
            .await?;
        if let Some(tag) = known {
            if source == TagSource::MusicBrainz && tag.name != name {
                // A name somebody gave it stays.
                let spelled = sqlx::query(
                    "UPDATE genre SET name = ?1 WHERE name = ?2 AND NOT EXISTS
                       (SELECT 1 FROM user_override o WHERE o.entity = 'genre' AND o.id = genre.id AND o.field = 'name')",
                )
                .bind(name)
                .bind(&tag.name)
                .execute(self.conn())
                .await?;
                if spelled.rows_affected() > 0 {
                    self.respell_by_hand(&tag.name, name).await?;
                }
                sqlx::query!("UPDATE tag SET name = ? WHERE id = ?", name, tag.id).execute(self.conn()).await?;
            }
            return Ok(tag.id);
        }
        let tag =
            sqlx::query_scalar!(r#"INSERT INTO tag (name, key) VALUES (?, ?) RETURNING id AS "id!: i64""#, name, key)
                .fetch_one(self.conn())
                .await?;
        let uuid = crate::library::public_id();
        let genre = sqlx::query_scalar!(
            r#"INSERT INTO genre (uuid, name) VALUES (?, ?) RETURNING id AS "id!: i64""#,
            uuid,
            name
        )
        .fetch_one(self.conn())
        .await?;
        let genre = self.own_id("genre", genre).await?;
        sqlx::query!("INSERT INTO tag_genre (tag_id, genre_id) VALUES (?, ?)", tag, genre).execute(self.conn()).await?;
        Ok(tag)
    }
}

impl Store {
    /// The genres of the tracks in `list` (a JSON array of ids), the strongest first.
    ///
    /// Asked for a page at once, never as a subquery per row: SQLite can't push a row's id into the
    /// `track_genre` view and would work out the whole library's genres to show fifty songs.
    pub(crate) async fn genres_of_tracks(&self, list: &str) -> Result<HashMap<i64, Vec<String>>> {
        let rows = sqlx::query!(
            r#"SELECT tg.track_id AS "track!: i64", g.name AS "name!: String"
               FROM track_genre tg JOIN genre g ON g.id = tg.genre_id AND g.hidden = 0
               WHERE tg.track_id IN (SELECT value FROM json_each(?1))
               GROUP BY tg.track_id, g.id ORDER BY tg.track_id, MAX(tg.weight) DESC, g.name"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        Ok(by_id(rows.into_iter().map(|r| (r.track, r.name))))
    }

    /// The genres of the albums in `list`: those most of their songs have, the strongest first.
    pub(crate) async fn genres_of_albums(&self, list: &str) -> Result<HashMap<i64, Vec<String>>> {
        let rows = sqlx::query!(
            r#"SELECT t.release_id AS "album!: i64", g.name AS "name!: String"
               FROM track_genre tg JOIN track t ON t.id = tg.track_id
               JOIN genre g ON g.id = tg.genre_id AND g.hidden = 0
               WHERE tg.track_id IN (SELECT x.id FROM track x WHERE x.release_id IN (SELECT value FROM json_each(?1)))
               GROUP BY t.release_id, g.id ORDER BY t.release_id, SUM(tg.weight) DESC, g.name"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        Ok(by_id(rows.into_iter().map(|r| (r.album, r.name))))
    }

    /// The genres of a song, and whether a person set them.
    pub async fn genres_of_song(&self, song: Id<Recording>) -> Result<(Vec<String>, bool)> {
        self.genres_or_by_hand("recording", song.raw(), "SELECT id FROM track WHERE recording_id = ?").await
    }

    /// The genres of an album, whatever the edition, and whether a person set them.
    pub async fn genres_of_album(&self, album: Id<ReleaseGroup>) -> Result<(Vec<String>, bool)> {
        let songs = "SELECT t.id FROM track t JOIN release r ON r.id = t.release_id WHERE r.release_group_id = ?";
        self.genres_or_by_hand("release_group", album.raw(), songs).await
    }

    /// `songs`: the query for the tracks that say it when no person does.
    async fn genres_or_by_hand(&self, entity: &str, id: i64, songs: &'static str) -> Result<(Vec<String>, bool)> {
        let own: Option<String> =
            sqlx::query_scalar("SELECT value FROM user_override WHERE entity = ? AND id = ? AND field = 'genre'")
                .bind(entity)
                .bind(id)
                .fetch_optional(self.reader())
                .await?;
        if let Some(value) = own {
            let names = serde_json::from_str(&value).map_err(|_| StoreError::Corrupt {
                table: "user_override",
                column: "value",
                value,
            })?;
            return Ok((names, true));
        }
        let sql = format!(
            "SELECT g.name FROM track_genre tg JOIN genre g ON g.id = tg.genre_id AND g.hidden = 0
              WHERE tg.track_id IN ({songs}) GROUP BY g.id ORDER BY SUM(tg.weight) DESC, g.name LIMIT ?"
        );
        let shown = i64::try_from(SHOWN).unwrap_or(i64::MAX);
        let names = sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(id).bind(shown).fetch_all(self.reader()).await?;
        Ok((names, false))
    }

    /// Every genre some song here has, by name. Hidden genres and hidden songs are left out.
    pub async fn genres(&self) -> Result<Vec<GenreRow>> {
        self.genres_that(false).await
    }

    /// The genres somebody hid, that some song here has.
    pub async fn hidden_genres(&self) -> Result<Vec<GenreRow>> {
        self.genres_that(true).await
    }

    async fn genres_that(&self, hidden: bool) -> Result<Vec<GenreRow>> {
        let rows: Vec<(i64, String, String, i64, i64)> = sqlx::query_as(
            "SELECT g.id, g.uuid, g.name, COUNT(DISTINCT t.recording_id || ' ' || r.release_group_id), COUNT(DISTINCT t.release_id)
               FROM genre g
               JOIN track_genre tg ON tg.genre_id = g.id
               JOIN track t ON t.id = tg.track_id
               JOIN recording rec ON rec.id = t.recording_id AND rec.hidden = 0 AND rec.owned = 1
               JOIN release r ON r.id = t.release_id AND r.hidden = 0 AND r.owned = 1
               WHERE g.hidden = ?
                 AND EXISTS (SELECT 1 FROM track_copy p WHERE p.track_id = t.id AND p.playable = 1)
               GROUP BY g.id ORDER BY g.name COLLATE NOCASE, g.id",
        )
        .bind(hidden)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|(id, uid, name, songs, albums)| {
                let (id, uid) = (Id::from_raw(id), uid_of("genre", uid)?);
                Ok(GenreRow { id, uid, name, songs: u32_of(songs), albums: u32_of(albums) })
            })
            .collect()
    }

    /// Every genre's playable songs, in the order of [`Self::genre_tracks`].
    pub async fn songs_by_genre(&self) -> Result<Vec<(Id<Genre>, TrackUid)>> {
        let rows = sqlx::query!(
            r#"SELECT tg.genre_id AS "genre!: i64", t.uuid AS "uid!: String"
               FROM track_genre tg
               JOIN genre g ON g.id = tg.genre_id AND g.hidden = 0
               JOIN track t ON t.id = tg.track_id
               JOIN medium m ON m.id = t.medium_id
               JOIN recording rec ON rec.id = t.recording_id AND rec.hidden = 0 AND rec.owned = 1
               JOIN release r ON r.id = t.release_id AND r.hidden = 0 AND r.owned = 1
               WHERE EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND c.playable = 1)
               GROUP BY tg.genre_id, t.id
               ORDER BY tg.genre_id, t.release_id, m.position, t.position IS NULL, t.position, t.id"#
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|r| Ok((Id::from_raw(r.genre), uid_of("track", r.uid)?))).collect()
    }

    /// Every genre's albums, in the order of [`Self::genre_albums`].
    pub async fn albums_by_genre(&self) -> Result<Vec<(Id<Genre>, ReleaseUid)>> {
        let rows = sqlx::query!(
            r#"SELECT tg.genre_id AS "genre!: i64", r.uuid AS "uid!: String"
               FROM track_genre tg
               JOIN genre g ON g.id = tg.genre_id AND g.hidden = 0
               JOIN track t ON t.id = tg.track_id
               JOIN release r ON r.id = t.release_id AND r.hidden = 0 AND r.owned = 1
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               GROUP BY tg.genre_id, r.id
               ORDER BY tg.genre_id, ifnull(ra.sorts_as, ra.text) COLLATE NOCASE, r.id"#
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter().map(|r| Ok((Id::from_raw(r.genre), uid_of("release", r.uid)?))).collect()
    }

    /// The genre a person means by `name`, in any spelling of it.
    pub async fn genre_named(&self, name: &str) -> Result<Option<Id<Genre>>> {
        let Some(key) = GenreKey::new(name) else { return Ok(None) };
        let key = key.as_str();
        let id = sqlx::query_scalar!(
            r#"SELECT tg.genre_id AS "id!: i64" FROM tag t JOIN tag_genre tg ON tg.tag_id = t.id
               JOIN genre g ON g.id = tg.genre_id AND g.hidden = 0
               WHERE t.key = ? ORDER BY tg.genre_id LIMIT 1"#,
            key
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(id.map(Id::from_raw))
    }

    /// One page of a genre's playable songs, album by album in track order.
    pub async fn genre_tracks(&self, genre: Id<Genre>, limit: u32, offset: u32) -> Result<Vec<TrackRow>> {
        let genre = genre.raw();
        let songs = sqlx::query_scalar!(r#"SELECT track_id AS "id!: i64" FROM track_genre WHERE genre_id = ?"#, genre)
            .fetch_all(self.reader())
            .await?;
        self.owned_in_order(&songs, limit, offset).await
    }

    /// One page of those of `tracks` that are owned, shown and play, album by album in track order. A song of several
    /// editions of an album stands there once, on the one with a file of its own.
    pub(crate) async fn owned_in_order(&self, tracks: &[i64], limit: u32, offset: u32) -> Result<Vec<TrackRow>> {
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM (
               SELECT t.id, t.release_id, m.position AS disc, t.position,
                      row_number() OVER (PARTITION BY t.recording_id, r.release_group_id ORDER BY
                        EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.kind = 'local') DESC, t.id) AS place
               FROM track t
               JOIN medium m ON m.id = t.medium_id
               JOIN recording rec ON rec.id = t.recording_id AND rec.hidden = 0 AND rec.owned = 1
               JOIN release r ON r.id = t.release_id AND r.hidden = 0 AND r.owned = 1
               WHERE t.id IN (SELECT value FROM json_each(?1))
                 AND EXISTS (SELECT 1 FROM track_copy c WHERE c.track_id = t.id AND c.playable = 1))
             WHERE place = 1
             ORDER BY release_id, disc, position IS NULL, position, id LIMIT ?2 OFFSET ?3",
        )
        .bind(crate::browse::id_list(tracks)?)
        .bind(i64::from(limit))
        .bind(i64::from(offset))
        .fetch_all(self.reader())
        .await?;
        self.track_rows(&ids).await
    }

    /// One page of the albums with a song of a genre, by title.
    pub async fn genre_albums(&self, genre: Id<Genre>, limit: u32, offset: u32) -> Result<Vec<AlbumRow>> {
        let (genre, limit, offset) = (genre.raw(), i64::from(limit), i64::from(offset));
        let ids = sqlx::query_scalar!(
            r#"SELECT r.id AS "id!: i64" FROM release r
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               WHERE r.hidden = 0 AND r.owned = 1
                 AND r.id IN (SELECT t.release_id FROM track_genre tg JOIN track t ON t.id = tg.track_id
                              WHERE tg.genre_id = ?1)
               ORDER BY ifnull(ra.sorts_as, ra.text) COLLATE NOCASE, r.id LIMIT ?2 OFFSET ?3"#,
            genre,
            limit,
            offset
        )
        .fetch_all(self.reader())
        .await?;
        self.album_rows(&ids).await
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::entity::{Recording, Track};
    use chorus_domain::source::Source;
    use chorus_metadata::model::{EntityKind, RecordKind, RecordRef, RecordingField, ReleaseGroupField, Share};

    use super::*;
    use crate::claim::{NewClaim, Origin};
    use crate::testutil::{add_file, file, store};

    async fn song(store: &Store, n: u32, genres: &[&str]) -> (Id<Recording>, Id<Track>) {
        let mut f = file(&format!("Sync/U/{n}.opus"), &format!("Song {n}"), n, Codec::Opus);
        f.tags.genres = genres.iter().map(|g| (*g).to_owned()).collect();
        add_file(store, &f).await
    }

    async fn listed(store: &Store) -> Vec<(String, u32, u32)> {
        store.genres().await.unwrap().into_iter().map(|g| (g.name, g.songs, g.albums)).collect()
    }

    /// What MusicBrainz says of one entity, as a kept record's claims.
    async fn musicbrainz_says(store: &Store, field: FieldId, id: i64, genres: &[(&str, u32)]) {
        let mut tx = store.write().await.unwrap();
        let record = RecordRef::new(Source::MusicBrainz, RecordKind::Release, "x").unwrap();
        let row = tx.put_payload(&record, "{}").await.unwrap();
        let claims: Vec<NewClaim> = genres
            .iter()
            .map(|(name, votes)| NewClaim {
                field,
                entity: id,
                value: (*name).to_owned(),
                source: Source::MusicBrainz,
                share: Share::of(*votes, 4),
            })
            .collect();
        tx.put_claims(Origin::Record(row), &claims).await.unwrap();
        tx.commit().await.unwrap();
    }

    /// Each song of a page has its own genres; an album has its songs', the most shared first; a genre
    /// the owner hid is in neither.
    #[tokio::test]
    async fn a_page_of_rows_has_each_ones_genres() {
        let (store, _dir) = store().await;
        let (_, one) = song(&store, 1, &["Ambient", "Dubstep"]).await;
        let (_, two) = song(&store, 2, &["Dubstep", "Noise"]).await;
        let (_, three) = song(&store, 3, &[]).await;
        sqlx::query("UPDATE genre SET hidden = 1 WHERE name = 'Noise'").execute(&store.writer).await.unwrap();

        let rows = store.track_rows(&[two.raw(), three.raw(), one.raw()]).await.unwrap();
        let genres: Vec<_> = rows.iter().map(|r| r.genres.clone()).collect();
        assert_eq!(genres, [vec!["Dubstep".to_owned()], vec![], vec!["Ambient".to_owned(), "Dubstep".to_owned()]]);

        let album = store.album(rows[0].album_id).await.unwrap().unwrap();
        assert_eq!(album.genres, ["Dubstep", "Ambient"]);
    }

    #[tokio::test]
    async fn file_genres_become_one_list_whatever_their_spelling() {
        let (store, _dir) = store().await;
        song(&store, 1, &["Dubstep", "Hip-Hop"]).await;
        song(&store, 2, &["hip hop"]).await;
        assert_eq!(listed(&store).await, [("Dubstep".into(), 1, 1), ("Hip-Hop".into(), 2, 1)]);
        let genre = store.genre_named("HIPHOP").await.unwrap().unwrap();
        let titles: Vec<String> =
            store.genre_tracks(genre, 10, 0).await.unwrap().into_iter().map(|t| t.title).collect();
        assert_eq!(titles, ["Song 1", "Song 2"]);
        assert_eq!(store.genre_albums(genre, 10, 0).await.unwrap().len(), 1);
        assert_eq!(store.genre_named("Polka").await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_retagged_file_takes_its_genre_back() {
        let (store, _dir) = store().await;
        song(&store, 1, &["Dubstep"]).await;
        song(&store, 1, &["Garage"]).await;
        assert_eq!(listed(&store).await, [("Garage".into(), 1, 1)]);
    }

    #[tokio::test]
    async fn each_source_is_kept_apart_and_musicbrainz_names_the_genre() {
        let (store, _dir) = store().await;
        let (rec, track) = song(&store, 1, &["Hip Hop"]).await;
        let field = FieldId::Recording(RecordingField::Genre);
        musicbrainz_says(&store, field, rec.raw(), &[("hip-hop", 1), ("dubstep", 4)]).await;
        let rows: Vec<(String, String, f64)> = sqlx::query_as(
            "SELECT t.name, e.source, e.weight FROM entity_tag e JOIN tag t ON t.id = e.tag_id ORDER BY t.name, e.source",
        )
        .fetch_all(store.reader())
        .await
        .unwrap();
        assert_eq!(
            rows,
            [
                ("dubstep".into(), "musicbrainz".into(), 1.0),
                ("hip-hop".into(), "file_tag".into(), 1.0),
                ("hip-hop".into(), "musicbrainz".into(), 0.25),
            ]
        );
        let shown = store.track(track).await.unwrap().unwrap();
        assert_eq!(shown.genres, ["dubstep", "hip-hop"]);
    }

    /// An album's genres stand in only for songs nobody said anything about.
    #[tokio::test]
    async fn a_silent_song_has_its_albums_genres() {
        let (store, _dir) = store().await;
        let (_, tagged) = song(&store, 1, &["Garage"]).await;
        let (_, silent) = song(&store, 2, &[]).await;
        let group: i64 = sqlx::query_scalar("SELECT id FROM release_group").fetch_one(store.reader()).await.unwrap();
        musicbrainz_says(&store, FieldId::ReleaseGroup(ReleaseGroupField::Genre), group, &[("dubstep", 2)]).await;
        let of = async |t| store.track(t).await.unwrap().unwrap().genres;
        assert_eq!(of(tagged).await, ["Garage"]);
        assert_eq!(of(silent).await, ["dubstep"]);
        assert_eq!(store.claims(EntityKind::ReleaseGroup, group).await.unwrap().len(), 1);
    }

    /// The schema's source list holds every value the program writes.
    #[tokio::test]
    async fn the_schema_knows_every_tag_source() {
        let (store, _dir) = store().await;
        let (rec, _) = song(&store, 1, &["Dubstep"]).await;
        let mut tx = store.write().await.unwrap();
        for s in TagSource::ALL.iter().filter(|s| !matches!(s, TagSource::User | TagSource::FileTag)) {
            sqlx::query("INSERT INTO entity_tag (tag_id, source, recording_id) VALUES (1, ?, ?)")
                .bind(s.as_str())
                .bind(rec.raw())
                .execute(tx.conn())
                .await
                .unwrap();
        }
    }
}
