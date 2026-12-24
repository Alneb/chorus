//! Genres corrected by hand (docs/design/GENRES.md): one renamed, or made one with another.
//!
//! A source only ever says a tag, and which genre a tag means is kept apart from what the genre is called. So a
//! rename or a merge holds whatever a scan or a source says next. One rule keeps the two in step: the tag spelled
//! like a genre's name always means that genre.
//!
//! A child of `merge`: it shares the undo log and the merge itself.

use chorus_domain::entity::Genre;
use chorus_domain::genre::{GenreKey, TagSource};
use chorus_domain::id::Id;
use serde_json::{Value, json};

use super::edit::Place;
use super::{Edit, LATER, MergeKind, Step, corrupt};
use crate::{Result, StoreError, WriteTx};

impl WriteTx {
    /// Write what an edit sets, and its lock. A genre's new name takes more than its own row.
    pub(super) async fn set_edited(
        &mut self,
        edit: &Edit,
        place: &Place,
        event: i64,
        steps: &mut Vec<Step>,
    ) -> Result<()> {
        match edit {
            Edit::RenameGenre(genre, name) => self.rename_genre(*genre, name.trim(), place, event, steps).await,
            _ => self.set_field(place, event, steps).await,
        }
    }

    async fn rename_genre(
        &mut self,
        genre: Id<Genre>,
        name: &str,
        place: &Place,
        event: i64,
        steps: &mut Vec<Step>,
    ) -> Result<()> {
        let was = self.genre_name(genre.raw()).await?.ok_or(StoreError::NotFound("genre"))?;
        if was == name {
            return Err(StoreError::Refused("it already has that name".into()));
        }
        self.free_genre_name(genre.raw(), name, event, steps).await?;
        self.set_field(place, event, steps).await?;
        self.respell_by_hand(&was, name).await?;
        Ok(())
    }

    /// Make the tag spelled `name` mean this genre. Another genre that has it joins this one when nothing is of
    /// it any more; one that something is of is the person's to decide about.
    async fn free_genre_name(&mut self, genre: i64, name: &str, event: i64, steps: &mut Vec<Step>) -> Result<()> {
        let Some(key) = GenreKey::new(name) else {
            return Err(StoreError::Refused("a genre's name needs a letter".into()));
        };
        let tag = self.tag_of(&key, name, TagSource::User).await?;
        let holder: Option<i64> =
            sqlx::query_scalar("SELECT genre_id FROM tag_genre WHERE tag_id = ? ORDER BY genre_id LIMIT 1")
                .bind(tag)
                .fetch_optional(self.conn())
                .await?;
        let Some(holder) = holder.filter(|h| *h != genre) else { return Ok(()) };
        let used: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM tag_genre m JOIN entity_tag e ON e.tag_id = m.tag_id WHERE m.genre_id = ?1)
                 OR EXISTS (SELECT 1 FROM user_override o, json_each(o.value) j
                            WHERE o.entity = 'artist' AND o.field = 'genre'
                              AND j.value = (SELECT name FROM genre WHERE id = ?1))",
        )
        .bind(holder)
        .fetch_one(self.conn())
        .await?;
        if used {
            return Err(StoreError::Refused("another genre has that name: make the two one instead".into()));
        }
        self.merge_rows(MergeKind::Genre, holder, genre, event, steps).await
    }

    pub(super) async fn genre_name(&mut self, genre: i64) -> Result<Option<String>> {
        Ok(sqlx::query_scalar("SELECT name FROM genre WHERE id = ?").bind(genre).fetch_optional(self.conn()).await?)
    }

    /// The genres somebody set for an artist are kept by name: those that say `was` say `now` instead, each once.
    /// The artists, with what their row held and holds.
    pub(crate) async fn respell_by_hand(&mut self, was: &str, now: &str) -> Result<Vec<(i64, String, String)>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT o.id, o.value FROM user_override o WHERE o.entity = 'artist' AND o.field = 'genre'
               AND EXISTS (SELECT 1 FROM json_each(o.value) j WHERE j.value = ?)",
        )
        .bind(was)
        .fetch_all(self.conn())
        .await?;
        let mut changed = Vec::with_capacity(rows.len());
        for (artist, before) in rows {
            let names: Vec<String> = serde_json::from_str(&before).map_err(|_| StoreError::Corrupt {
                table: "user_override",
                column: "value",
                value: before.clone(),
            })?;
            let mut kept: Vec<&str> = Vec::with_capacity(names.len());
            for name in names.iter().map(|n| if n == was { now } else { n.as_str() }) {
                if !kept.contains(&name) {
                    kept.push(name);
                }
            }
            let after = json!(kept).to_string();
            self.put_artist_genres(artist, &before, &after).await?;
            changed.push((artist, before, after));
        }
        Ok(changed)
    }

    /// An artist's genres set by hand, when they are still `held`.
    pub(super) async fn put_artist_genres(&mut self, artist: i64, held: &str, new: &str) -> Result<()> {
        sqlx::query(
            "UPDATE user_override SET value = ? WHERE entity = 'artist' AND field = 'genre' AND id = ? AND value = ?",
        )
        .bind(new)
        .bind(artist)
        .bind(held)
        .execute(self.conn())
        .await?;
        Ok(())
    }

    /// Before `from` goes into `into`: artists set to the one are of the other.
    pub(super) async fn move_genre_by_hand(&mut self, from: i64, into: i64, steps: &mut Vec<Step>) -> Result<()> {
        let (Some(was), Some(now)) = (self.genre_name(from).await?, self.genre_name(into).await?) else {
            return Err(StoreError::NotFound("genre"));
        };
        for (artist, before, after) in self.respell_by_hand(&was, &now).await? {
            steps.push(Step::Respelled { artist, before, after });
        }
        Ok(())
    }

    /// An edit of a genre comes back only while the genre is there and has the name the edit gave it.
    pub(super) async fn refuse_if_genre_changed(&mut self, payload: &Value) -> Result<()> {
        if payload["entity"] != "genre" {
            return Ok(());
        }
        let id = payload["id"].as_i64().ok_or_else(|| corrupt("event", payload))?;
        match self.genre_name(id).await? {
            None => Err(StoreError::Refused("the genre is part of another one now: undo that first".into())),
            Some(name) if payload["field"] == "name" && payload["value"] != json!(name) => {
                Err(StoreError::Refused(LATER.into()))
            }
            Some(_) => Ok(()),
        }
    }

    /// After a rename was undone. A name nobody locked is the one its tag has: MusicBrainz may have spelled it
    /// better since.
    pub(super) async fn after_genre_rename_undo(&mut self, genre: i64, payload: &Value) -> Result<()> {
        let Some(mut name) = self.genre_name(genre).await? else { return Ok(()) };
        if let Some(key) = GenreKey::new(&name) {
            let spelled: Option<String> = sqlx::query_scalar(
                "SELECT t.name FROM tag t JOIN tag_genre m ON m.tag_id = t.id
                 WHERE t.key = ?1 AND m.genre_id = ?2 AND t.name <> ?3
                   AND NOT EXISTS (SELECT 1 FROM user_override WHERE entity = 'genre' AND id = ?2 AND field = 'name')",
            )
            .bind(key.as_str())
            .bind(genre)
            .bind(&name)
            .fetch_optional(self.conn())
            .await?;
            if let Some(spelled) = spelled {
                sqlx::query("UPDATE genre SET name = ? WHERE id = ?")
                    .bind(&spelled)
                    .bind(genre)
                    .execute(self.conn())
                    .await?;
                name = spelled;
            }
        }
        self.respell_by_hand(payload["value"].as_str().unwrap_or_default(), &name).await?;
        Ok(())
    }

    /// After two genres came apart: a name one of them had may be the other's by now, in another spelling.
    pub(super) async fn refuse_if_genre_name_taken(&mut self, payload: &Value) -> Result<()> {
        for genre in ["from", "into"].into_iter().filter_map(|side| payload[side].as_i64()) {
            let Some(key) = self.genre_name(genre).await?.and_then(|n| GenreKey::new(&n)) else { continue };
            let own: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM tag t JOIN tag_genre m ON m.tag_id = t.id WHERE t.key = ? AND m.genre_id = ?)",
            )
            .bind(key.as_str())
            .bind(genre)
            .fetch_one(self.conn())
            .await?;
            if !own {
                return Err(StoreError::Refused(LATER.into()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::curation::{EventKind, LibraryEntity};
    use chorus_domain::entity::Track;
    use chorus_domain::smart::{Rule, SmartRules, Text};
    use chorus_domain::time::UnixMs;
    use chorus_domain::user::UserName;
    use chorus_metadata::model::{FieldId, RecordKind, RecordRef, RecordingField, Share, Source};

    use super::super::{Actor, Decision};
    use super::*;
    use crate::testutil::{add_file, file, store};
    use crate::{Asked, EventFilter, Store};

    async fn song(store: &Store, n: u32, genres: &[&str]) -> Id<Track> {
        let mut f = file(&format!("Sync/G/{n}.opus"), &format!("Song {n}"), n, Codec::Opus);
        f.tags.genres = genres.iter().map(|g| (*g).to_owned()).collect();
        add_file(store, &f).await.1
    }

    async fn listed(store: &Store) -> Vec<(String, u32)> {
        store.genres().await.unwrap().into_iter().map(|g| (g.name, g.songs)).collect()
    }

    async fn named(store: &Store, name: &str) -> Id<Genre> {
        store.genres().await.unwrap().into_iter().find(|g| g.name == name).unwrap().id
    }

    async fn edit(store: &Store, edit: &Edit) -> Result<i64> {
        let mut tx = store.write().await.unwrap();
        let event = tx.edit(edit, &Actor::Auto).await?;
        tx.commit().await.unwrap();
        Ok(event)
    }

    async fn rename(store: &Store, was: &str, now: &str) -> Result<i64> {
        edit(store, &Edit::RenameGenre(named(store, was).await, now.into())).await
    }

    async fn join(store: &Store, from: &str, into: &str) -> i64 {
        let (from, into) = (named(store, from).await, named(store, into).await);
        let mut tx = store.write().await.unwrap();
        let why = Decision::by_hand(&Actor::Auto);
        let event = tx.merge(MergeKind::Genre, from.raw(), into.raw(), &why).await.unwrap();
        tx.commit().await.unwrap();
        event
    }

    async fn undo(store: &Store, event: i64) -> Result<i64> {
        let mut tx = store.write().await.unwrap();
        let split = tx.undo_event(event, &Actor::Auto).await?;
        tx.commit().await.unwrap();
        Ok(split)
    }

    /// What MusicBrainz says song 1 is.
    async fn musicbrainz_says(store: &Store, genre: &str) {
        let mbid = "6f0d7d8f-1111-4222-8333-944455566677";
        sqlx::query("UPDATE recording SET mbid = ? WHERE id = (SELECT min(id) FROM recording)")
            .bind(mbid)
            .execute(&store.writer)
            .await
            .unwrap();
        let mut tx = store.write().await.unwrap();
        let from = RecordRef::new(Source::MusicBrainz, RecordKind::Recording, mbid).unwrap();
        let said = [(genre.to_owned(), Share::of(1, 1))];
        tx.put_genres(&from, FieldId::Recording(RecordingField::Genre), mbid, &said).await.unwrap();
        tx.commit().await.unwrap();
    }

    fn list(all: &[(&str, u32)]) -> Vec<(String, u32)> {
        all.iter().map(|(name, songs)| ((*name).to_owned(), *songs)).collect()
    }

    #[tokio::test]
    async fn a_new_name_holds_whatever_files_and_sources_say_next() {
        let (store, _dir) = store().await;
        let track = song(&store, 1, &["Bleep Pop"]).await;
        let event = rename(&store, "Bleep Pop", "Chiptune").await.unwrap();
        song(&store, 1, &["Bleep Pop"]).await;
        song(&store, 2, &["bleep-pop"]).await;
        song(&store, 3, &["chip tune"]).await;
        musicbrainz_says(&store, "bleep pop").await;
        assert_eq!(listed(&store).await, list(&[("Chiptune", 3)]), "both names lead to it");
        assert_eq!(store.track(track).await.unwrap().unwrap().genres, ["Chiptune"]);
        assert!(store.genre_named("BleepPop").await.unwrap().is_some(), "the old name still finds it");

        undo(&store, event).await.unwrap();
        assert_eq!(
            listed(&store).await,
            list(&[("bleep pop", 2), ("Chiptune", 1)]),
            "spelled as MusicBrainz does, and what was tagged with the other name is that again"
        );
        assert!(matches!(undo(&store, event).await, Err(StoreError::Refused(_))));
    }

    #[tokio::test]
    async fn a_name_is_taken_only_while_something_has_that_genre() {
        let (store, _dir) = store().await;
        song(&store, 1, &["Ambient"]).await;
        song(&store, 2, &["Drone"]).await;
        for refused in ["drone", "Ambient", " ", "…"] {
            let said = rename(&store, "Ambient", refused).await;
            assert!(matches!(said, Err(StoreError::Refused(_))), "{refused}: {said:?}");
        }
        assert_eq!(listed(&store).await, list(&[("Ambient", 1), ("Drone", 1)]), "a refusal changes nothing");
        song(&store, 2, &["Noise"]).await;
        let event = rename(&store, "Ambient", "drone").await.unwrap();
        assert_eq!(listed(&store).await, list(&[("drone", 1), ("Noise", 1)]));
        undo(&store, event).await.unwrap();
        rename(&store, "Ambient", "Drone").await.unwrap();
        assert_eq!(listed(&store).await, list(&[("Drone", 1), ("Noise", 1)]), "and again after an undo");
    }

    #[tokio::test]
    async fn the_spelling_somebody_chose_beats_musicbrainzs() {
        let (store, _dir) = store().await;
        song(&store, 1, &["synth pop"]).await;
        rename(&store, "synth pop", "Synth-Pop").await.unwrap();
        musicbrainz_says(&store, "synthpop").await;
        assert_eq!(listed(&store).await, list(&[("Synth-Pop", 1)]));
    }

    #[tokio::test]
    async fn genres_made_one_stay_one_and_come_apart_again() {
        let (store, _dir) = store().await;
        song(&store, 1, &["Lo-Fi"]).await;
        song(&store, 2, &["Bedroom Pop", "Lo-Fi"]).await;
        let gone = store.uid_of(named(&store, "Bedroom Pop").await).await.unwrap().unwrap();
        let kept = named(&store, "Lo-Fi").await;
        let event = join(&store, "Bedroom Pop", "Lo-Fi").await;
        song(&store, 3, &["bedroom pop"]).await;
        assert_eq!(listed(&store).await, list(&[("Lo-Fi", 3)]), "a song of both counts once");
        assert_eq!(store.resolve_uid(gone).await.unwrap().id(), Some(kept), "a link to it leads on");

        // The highest id is free again: a new genre doesn't get it.
        song(&store, 4, &["Skiffle"]).await;
        undo(&store, event).await.unwrap();
        assert_eq!(listed(&store).await, list(&[("Bedroom Pop", 2), ("Lo-Fi", 2), ("Skiffle", 1)]));
        assert_eq!(store.uid_of(named(&store, "Bedroom Pop").await).await.unwrap(), Some(gone));

        let filter = EventFilter { limit: 10, ..EventFilter::default() };
        let told = store.entity_events(LibraryEntity::Genre, &gone.to_string(), &filter).await.unwrap();
        assert_eq!(told.iter().map(|e| e.kind).collect::<Vec<_>>(), [EventKind::Split, EventKind::Merge]);
        assert_eq!(told[1].from, Some(gone.to_string()));
    }

    #[tokio::test]
    async fn an_undo_in_the_wrong_order_is_refused() {
        let (store, _dir) = store().await;
        song(&store, 1, &["Polka"]).await;
        song(&store, 2, &["Waltz"]).await;
        let first = rename(&store, "Polka", "Dances").await.unwrap();
        let second = rename(&store, "Dances", "Old Dances").await.unwrap();
        assert!(matches!(undo(&store, first).await, Err(StoreError::Refused(_))), "renamed again since");
        let joined = join(&store, "Old Dances", "Waltz").await;
        assert!(matches!(undo(&store, second).await, Err(StoreError::Refused(_))), "part of another since");
        let taken = rename(&store, "Waltz", "old-dances").await.unwrap();
        assert!(matches!(undo(&store, joined).await, Err(StoreError::Refused(_))), "the other has its name");
        for event in [taken, joined, second, first] {
            undo(&store, event).await.unwrap();
        }
        assert_eq!(listed(&store).await, list(&[("Polka", 1), ("Waltz", 1)]));
    }

    #[tokio::test]
    async fn a_hidden_genre_is_in_no_list_until_it_is_shown_again() {
        let (store, _dir) = store().await;
        let track = song(&store, 1, &["Podcast", "Jazz"]).await;
        let podcast = named(&store, "Podcast").await;
        edit(&store, &Edit::HideGenre(podcast, true)).await.unwrap();
        song(&store, 1, &["Podcast", "Jazz"]).await;
        assert_eq!(listed(&store).await, list(&[("Jazz", 1)]));
        assert_eq!(store.track(track).await.unwrap().unwrap().genres, ["Jazz"]);
        let hidden: Vec<String> = store.hidden_genres().await.unwrap().into_iter().map(|g| g.name).collect();
        assert_eq!(hidden, ["Podcast"]);
        edit(&store, &Edit::HideGenre(podcast, false)).await.unwrap();
        assert_eq!(listed(&store).await, list(&[("Jazz", 1), ("Podcast", 1)]));
    }

    /// `track_genre` and the radio read what somebody set for an artist by the genres' names.
    #[tokio::test]
    async fn an_artists_own_genres_follow_a_rename_and_a_merge() {
        let (store, _dir) = store().await;
        for (n, genre) in [(1, "Dub"), (2, "Ska"), (3, "Reggae")] {
            song(&store, n, &[genre]).await;
        }
        sqlx::query("INSERT INTO user_override (entity, id, field, value) VALUES ('artist', 1, 'genre', ?)")
            .bind(r#"["Ska","Dub"]"#)
            .execute(&store.writer)
            .await
            .unwrap();
        let held = async || -> String {
            sqlx::query_scalar("SELECT value FROM user_override WHERE entity = 'artist' AND field = 'genre'")
                .fetch_one(store.reader())
                .await
                .unwrap()
        };
        let renamed = rename(&store, "Dub", "Dub Music").await.unwrap();
        assert_eq!(held().await, r#"["Ska","Dub Music"]"#);
        let joined = join(&store, "Ska", "Dub Music").await;
        assert_eq!(held().await, r#"["Dub Music"]"#, "each once");
        undo(&store, joined).await.unwrap();
        assert_eq!(held().await, r#"["Ska","Dub Music"]"#);
        undo(&store, renamed).await.unwrap();
        assert_eq!(held().await, r#"["Ska","Dub"]"#);
    }

    #[tokio::test]
    async fn a_smart_playlist_goes_on_with_the_name_it_was_made_with() {
        let (store, _dir) = store().await;
        song(&store, 1, &["Trip Hop"]).await;
        song(&store, 2, &["Grime"]).await;
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        rename(&store, "Trip Hop", "Downtempo").await.unwrap();
        let songs = store.smart_songs(user, Asked { genres: true, composers: false }).await.unwrap();
        for text in ["trip hop", "downtempo"] {
            let rules =
                SmartRules { rules: vec![Rule::Genre { how: Text::Is, text: text.into() }], ..SmartRules::default() };
            assert_eq!(rules.pick(&songs, UnixMs(0), 1).len(), 1, "{text}");
        }
    }
}
