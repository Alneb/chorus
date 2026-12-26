//! Genres corrected by hand (docs/design/GENRES.md): one renamed, or made one with another.
//!
//! A source only ever says a tag, and which genre a tag means is kept apart from what the genre is called. So a
//! rename or a merge holds whatever a scan or a source says next. One rule keeps the two in step: the tag spelled
//! like a genre's name always means that genre.
//!
//! A child of `merge`: it shares the undo log and the merge itself.

use chorus_domain::entity::{Artist, Genre, Recording, ReleaseGroup};
use chorus_domain::genre::{GenreKey, TagSource};
use chorus_domain::id::Id;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::edit::{Place, obj};
use super::{Edit, LATER, MergeKind, Step, corrupt};
use crate::{Result, StoreError, WriteTx};

/// Whose genres an edit sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenresFor {
    Artist(Id<Artist>),
    /// Its songs have them, whatever their files say, except a song with genres by hand of its own.
    Album(Id<ReleaseGroup>),
    Song(Id<Recording>),
}

impl GenresFor {
    /// `user_override.entity` and `.id`.
    pub(super) const fn row(self) -> (&'static str, i64) {
        match self {
            Self::Artist(id) => ("artist", id.raw()),
            Self::Album(id) => ("release_group", id.raw()),
            Self::Song(id) => ("recording", id.raw()),
        }
    }
}

/// The genres somebody set for an artist, an album or a song, spelled anew.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Respelled {
    /// `user_override.entity`. Before songs and albums could have their own, only artists did.
    #[serde(default = "artist")]
    entity: String,
    #[serde(alias = "artist")]
    id: i64,
    before: String,
    after: String,
}

fn artist() -> String {
    "artist".into()
}

impl Respelled {
    /// Put back what was there, unless it was set again since.
    pub(super) async fn undo(&self, tx: &mut WriteTx) -> Result<()> {
        tx.put_genres_by_hand(&self.entity, self.id, &self.after, &self.before).await
    }
}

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
                            WHERE o.field = 'genre'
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

    /// The genres somebody set for an artist, an album or a song are kept by name: those that say `was` say `now`
    /// instead, each once. What each was set for, with what its row held and holds.
    pub(crate) async fn respell_by_hand(&mut self, was: &str, now: &str) -> Result<Vec<Respelled>> {
        let rows: Vec<(String, i64, String)> = sqlx::query_as(
            "SELECT o.entity, o.id, o.value FROM user_override o WHERE o.field = 'genre'
               AND EXISTS (SELECT 1 FROM json_each(o.value) j WHERE j.value = ?)",
        )
        .bind(was)
        .fetch_all(self.conn())
        .await?;
        let mut changed = Vec::with_capacity(rows.len());
        for (entity, id, before) in rows {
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
            self.put_genres_by_hand(&entity, id, &before, &after).await?;
            changed.push(Respelled { entity, id, before, after });
        }
        Ok(changed)
    }

    /// The genres set by hand for one artist, album or song, when they are still `held`.
    pub(super) async fn put_genres_by_hand(&mut self, entity: &str, id: i64, held: &str, new: &str) -> Result<()> {
        sqlx::query("UPDATE user_override SET value = ? WHERE entity = ? AND field = 'genre' AND id = ? AND value = ?")
            .bind(new)
            .bind(entity)
            .bind(id)
            .bind(held)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// Before `from` goes into `into`: what was set to the one is of the other.
    pub(super) async fn move_genre_by_hand(&mut self, from: i64, into: i64, steps: &mut Vec<Step>) -> Result<()> {
        let (Some(was), Some(now)) = (self.genre_name(from).await?, self.genre_name(into).await?) else {
            return Err(StoreError::NotFound("genre"));
        };
        steps.extend(self.respell_by_hand(&was, &now).await?.into_iter().map(Step::Respelled));
        Ok(())
    }

    /// The genres somebody set for what goes into another are the other's too, unless it has some set by hand.
    /// `from`'s row stays for the undo, as every lock's does.
    pub(super) async fn keep_genres_by_hand(
        &mut self,
        kind: MergeKind,
        from: i64,
        into: i64,
        steps: &mut Vec<Step>,
    ) -> Result<()> {
        let entity = kind.as_str();
        let kept: Option<Option<i64>> = sqlx::query_scalar(
            "INSERT INTO user_override (entity, id, field, value, event_id)
             SELECT entity, ?3, field, value, event_id FROM user_override
             WHERE entity = ?1 AND id = ?2 AND field = 'genre'
             ON CONFLICT (entity, id, field) DO NOTHING RETURNING event_id",
        )
        .bind(entity)
        .bind(from)
        .bind(into)
        .fetch_optional(self.conn())
        .await?;
        if let Some(event) = kept {
            // With its event: what somebody sets after the merge isn't the merge's to undo.
            let key = obj(&[
                ("entity", json!(entity)),
                ("id", json!(into)),
                ("field", json!("genre")),
                ("event_id", json!(event)),
            ]);
            steps.push(Step::Inserted { table: "user_override".into(), keys: vec![key] });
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
        stamped(store, async {
            let mut f = file(&format!("Sync/G/{n}.opus"), &format!("Song {n}"), n, Codec::Opus);
            f.tags.genres = genres.iter().map(|g| (*g).to_owned()).collect();
            add_file(store, &f).await.1
        })
        .await
    }

    async fn listed(store: &Store) -> Vec<(String, u32)> {
        store.genres().await.unwrap().into_iter().map(|g| (g.name, g.songs)).collect()
    }

    /// `work`, after which the genres' stamp is another one if the genres are: whoever keeps the list goes by it.
    async fn stamped<T>(store: &Store, work: impl Future<Output = T>) -> T {
        let (stamp, had) = (store.genre_stamp().await.unwrap(), listed(store).await);
        let done = work.await;
        let same = store.genre_stamp().await.unwrap() == stamp;
        assert!(!same || listed(store).await == had, "the genres changed and their stamp didn't");
        done
    }

    async fn named(store: &Store, name: &str) -> Id<Genre> {
        store.genres().await.unwrap().into_iter().find(|g| g.name == name).unwrap().id
    }

    async fn edit(store: &Store, edit: &Edit) -> Result<i64> {
        stamped(store, async {
            let mut tx = store.write().await.unwrap();
            let event = tx.edit(edit, &Actor::Auto).await?;
            tx.commit().await.unwrap();
            Ok(event)
        })
        .await
    }

    async fn rename(store: &Store, was: &str, now: &str) -> Result<i64> {
        edit(store, &Edit::RenameGenre(named(store, was).await, now.into())).await
    }

    async fn join(store: &Store, from: &str, into: &str) -> i64 {
        stamped(store, async {
            let (from, into) = (named(store, from).await, named(store, into).await);
            let mut tx = store.write().await.unwrap();
            let why = Decision::by_hand(&Actor::Auto);
            let event = tx.merge(MergeKind::Genre, from.raw(), into.raw(), &why).await.unwrap();
            tx.commit().await.unwrap();
            event
        })
        .await
    }

    async fn undo(store: &Store, event: i64) -> Result<i64> {
        stamped(store, async {
            let mut tx = store.write().await.unwrap();
            let split = tx.undo_event(event, &Actor::Auto).await?;
            tx.commit().await.unwrap();
            Ok(split)
        })
        .await
    }

    /// What MusicBrainz says song 1 is.
    async fn musicbrainz_says(store: &Store, genre: &str) {
        stamped(store, async {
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
        })
        .await;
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

    /// An artist's genres by hand: known spellings, in the place of the sources', and undone.
    #[tokio::test]
    async fn an_artists_genres_can_be_set_by_hand_and_taken_back() {
        let (store, _dir) = store().await;
        let (_, track) = add_file(&store, &file("B/1.opus", "Archangel", 1, Codec::Opus)).await;
        let who = store.track(track).await.unwrap().unwrap().artist_id.unwrap();
        let genres = async || store.track(track).await.unwrap().unwrap().genres;
        let set = async |genres: &[&str]| {
            let mut tx = store.write().await.unwrap();
            let edit = Edit::Genres(GenresFor::Artist(who), Some(genres.iter().map(|g| (*g).to_owned()).collect()));
            let event = tx.edit(&edit, &Actor::Auto).await;
            tx.commit().await.unwrap();
            event
        };
        set(&["Hip Hop"]).await.unwrap();
        let event = set(&["Dubstep", "hip-hop", "dubstep "]).await.unwrap();
        assert_eq!(genres().await, ["Dubstep", "Hip Hop"], "in their order, each once, as it was first spelled");
        assert_eq!(store.genres_shown(&[who]).await.unwrap()[&who], ["Dubstep", "Hip Hop"]);
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(genres().await, ["Hip Hop"]);
        assert!(matches!(set(&[" "]).await, Err(StoreError::Refused(_))));

        let mut tx = store.write().await.unwrap();
        tx.edit(&Edit::Genres(GenresFor::Artist(who), None), &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(genres().await, [""; 0], "as the sources say: nothing");
    }

    /// What a person says of a song comes first, then of its album, then what its file says.
    #[tokio::test]
    async fn a_songs_and_an_albums_genres_can_be_set_by_hand() {
        let (store, _dir) = store().await;
        let mut tracks = Vec::new();
        for (n, title) in [(1, "Archangel"), (2, "Near Dark")] {
            let mut f = file(&format!("B/{n}.opus"), title, n, Codec::Opus);
            f.tags.genres = vec!["Dubstep".into()];
            tracks.push(add_file(&store, &f).await);
        }
        let [(song, one), (_, other)] = tracks[..] else { unreachable!("two songs") };
        let album = Id::from_raw(
            sqlx::query_scalar("SELECT r.release_group_id FROM track t JOIN release r ON r.id = t.release_id LIMIT 1")
                .fetch_one(store.reader())
                .await
                .unwrap(),
        );
        let both = async || {
            let of = async |t| store.track(t).await.unwrap().unwrap().genres;
            (of(one).await, of(other).await)
        };
        let edit = async |edit: Edit| {
            let mut tx = store.write().await.unwrap();
            let event = tx.edit(&edit, &Actor::Auto).await.unwrap();
            tx.commit().await.unwrap();
            event
        };
        let named = |names: &[&str]| -> Vec<String> { names.iter().map(|n| (*n).to_owned()).collect() };
        assert_eq!(store.genres_of_album(album).await.unwrap(), (named(&["Dubstep"]), false));

        let set = edit(Edit::Genres(GenresFor::Album(album), Some(named(&["Garage", "dubstep"])))).await;
        assert_eq!(both().await, (named(&["Garage", "Dubstep"]), named(&["Garage", "Dubstep"])));
        assert_eq!(store.genres_of_album(album).await.unwrap(), (named(&["Garage", "Dubstep"]), true));
        edit(Edit::Genres(GenresFor::Song(song), Some(named(&["Ambient"])))).await;
        assert_eq!(both().await, (named(&["Ambient"]), named(&["Garage", "Dubstep"])));
        assert_eq!(store.genres_of_song(song).await.unwrap(), (named(&["Ambient"]), true));

        let mut tx = store.write().await.unwrap();
        tx.undo_event(set, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(both().await, (named(&["Ambient"]), named(&["Dubstep"])));
        edit(Edit::Genres(GenresFor::Song(song), None)).await;
        assert_eq!(both().await, (named(&["Dubstep"]), named(&["Dubstep"])), "as the file says");
        assert_eq!(store.genres_of_song(song).await.unwrap(), (named(&["Dubstep"]), false));
    }

    #[tokio::test]
    async fn genres_set_by_hand_stay_when_their_song_goes_into_another() {
        let (store, _dir) = store().await;
        let mut songs = Vec::new();
        for (n, title) in [(1, "Archangel"), (2, "Near Dark")] {
            let mut f = file(&format!("B/{n}.opus"), title, n, Codec::Opus);
            f.tags.genres = vec!["Dubstep".into()];
            songs.push(add_file(&store, &f).await.0);
        }
        let (from, into) = (songs[0], songs[1]);
        let set = async |song, genre: &str| {
            let mut tx = store.write().await.unwrap();
            let genres = Some(vec![genre.to_owned()]);
            tx.edit(&Edit::Genres(GenresFor::Song(song), genres), &Actor::Auto).await.unwrap();
            tx.commit().await.unwrap();
        };
        let merge = async || {
            let mut tx = store.write().await.unwrap();
            let why = Decision::by_hand(&Actor::Auto);
            let event = tx.merge(MergeKind::Recording, from.raw(), into.raw(), &why).await.unwrap();
            tx.commit().await.unwrap();
            event
        };
        let of = async |song| store.genres_of_song(song).await.unwrap();
        let by_hand = |genre: &str| (vec![genre.to_owned()], true);

        set(from, "Ambient").await;
        let merged = merge().await;
        assert_eq!(of(into).await, by_hand("Ambient"));
        undo(&store, merged).await.unwrap();
        assert_eq!((of(from).await, of(into).await), (by_hand("Ambient"), (vec!["Dubstep".into()], false)));

        let again = merge().await;
        set(into, "Garage").await;
        undo(&store, again).await.unwrap();
        assert_eq!(of(into).await, by_hand("Garage"), "set after the merge");
        merge().await;
        assert_eq!(of(into).await, by_hand("Garage"), "its own stay");
    }

    /// The history of a server from before songs and albums could have genres of their own.
    #[test]
    fn a_respelling_from_before_is_read_as_an_artists() {
        let old = r#"{"artist":7,"before":"[]","after":"[]"}"#;
        let read: Respelled = serde_json::from_str(old).unwrap();
        assert_eq!((read.entity.as_str(), read.id), ("artist", 7));
    }

    /// `track_genre` and the radio read what somebody set for an artist by the genres' names; an album's and a song's
    /// too.
    #[tokio::test]
    async fn genres_set_by_hand_follow_a_rename_and_a_merge() {
        let (store, _dir) = store().await;
        for (n, genre) in [(1, "Dub"), (2, "Ska"), (3, "Reggae")] {
            song(&store, n, &[genre]).await;
        }
        for entity in ["artist", "recording", "release_group"] {
            sqlx::query("INSERT INTO user_override (entity, id, field, value) VALUES (?, 1, 'genre', ?)")
                .bind(entity)
                .bind(r#"["Ska","Dub"]"#)
                .execute(&store.writer)
                .await
                .unwrap();
        }
        let held = async || -> String {
            let all: Vec<String> = sqlx::query_scalar("SELECT value FROM user_override WHERE field = 'genre'")
                .fetch_all(store.reader())
                .await
                .unwrap();
            assert!(all.len() == 3 && all.iter().all(|v| *v == all[0]), "the same for each: {all:?}");
            all[0].clone()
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
