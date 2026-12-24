//! How two artists belong together, stated by a person [G-018]: one journal event, taken back like any edit. What
//! `MusicBrainz` says of the two is another matter (`relations.rs`): each reading writes that anew.
//!
//! A child of `merge`: it shares the undo log ([`Step`]) and its replay.

use chorus_domain::catalog::ArtistRelationKind;
use chorus_domain::change::{Change, Op};
use chorus_domain::entity::Artist;
use chorus_domain::id::Id;
use serde_json::json;

use super::Step;
use super::edit::obj;
use crate::{Result, StoreError, WriteTx};

/// "`from` is `kind` `to`" ("Thom Yorke `member_of` Radiohead").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Relation {
    pub from: Id<Artist>,
    pub kind: ArtistRelationKind,
    pub to: Id<Artist>,
}

impl WriteTx {
    /// State it (`holds`), or take back what a person stated.
    pub(super) async fn relate(&mut self, r: Relation, holds: bool, steps: &mut Vec<Step>) -> Result<()> {
        let (from, to, kind) = (r.from.raw(), r.to.raw(), r.kind.as_str());
        if from == to {
            return Err(StoreError::Refused("an artist isn't related to itself".into()));
        }
        for id in [from, to] {
            let here: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM artist WHERE id = ?)")
                .bind(id)
                .fetch_one(self.conn())
                .await?;
            if !here {
                return Err(StoreError::NotFound("artist"));
            }
        }
        let said: Option<(i64, String)> = sqlx::query_as(
            "SELECT id, source FROM artist_relation WHERE from_artist = ? AND to_artist = ? AND kind = ?",
        )
        .bind(from)
        .bind(to)
        .bind(kind)
        .fetch_optional(self.conn())
        .await?;
        match (holds, said) {
            (true, Some(_)) => return Err(StoreError::Refused("the library says that already".into())),
            (false, None) => return Err(StoreError::Refused("the library doesn't say that".into())),
            (false, Some((_, source))) if source != "user" => {
                return Err(StoreError::Refused(format!("{source} says that: it would come back")));
            }
            (true, None) => {
                let id: i64 = sqlx::query_scalar(
                    "INSERT INTO artist_relation (from_artist, to_artist, kind, source) VALUES (?, ?, ?, 'user')
                     RETURNING id",
                )
                .bind(from)
                .bind(to)
                .bind(kind)
                .fetch_one(self.conn())
                .await?;
                steps.push(Step::Inserted { table: "artist_relation".into(), keys: vec![obj(&[("id", json!(id))])] });
            }
            (false, Some((id, _))) => {
                let shape = self.shape("artist_relation").await?;
                let sql = format!("DELETE FROM artist_relation WHERE id = ? RETURNING {}", shape.row_json());
                for row in self.fetch_objects(&sql, &[json!(id)]).await? {
                    steps.push(Step::Deleted { table: "artist_relation".into(), row });
                }
            }
        }
        // Each one's page names the other.
        for id in [r.from, r.to] {
            self.record(Change::Artist { id, op: Op::Upsert });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::catalog::HiddenRows;

    use super::*;
    use crate::testutil::{add_file, artist, file, store};
    use crate::{Actor, Edit, Store};

    async fn done(store: &Store, edit: &Edit) -> Result<i64> {
        let mut tx = store.write().await?;
        let event = tx.edit(edit, &Actor::Auto).await?;
        tx.commit().await?;
        Ok(event)
    }

    async fn undone(store: &Store, event: i64) {
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
    }

    #[tokio::test]
    async fn a_person_says_who_belongs_with_whom_and_takes_it_back() {
        let (store, _dir) = store().await;
        for (path, name) in [("A/1.opus", "Radiohead"), ("B/1.opus", "Thom Yorke")] {
            let mut f = file(path, "A Song", 1, Codec::Opus);
            f.tags.artists = vec![artist(name)];
            f.tags.album_artists = vec![artist(name)];
            f.tags.album = name.into();
            add_file(&store, &f).await;
        }
        let id = async |name: &str| -> Id<Artist> {
            let id: i64 = sqlx::query_scalar("SELECT artist_id FROM artist_alias WHERE text = ?")
                .bind(name)
                .fetch_one(store.reader())
                .await
                .unwrap();
            Id::from_raw(id)
        };
        let (band, singer) = (id("Radiohead").await, id("Thom Yorke").await);
        let of = async |who: Id<Artist>| -> Vec<(bool, String)> {
            let page = store.artist_profile(who, HiddenRows::Exclude).await.unwrap().unwrap();
            page.relations.into_iter().map(|r| (r.outgoing, r.other_name)).collect()
        };
        let member = Relation { from: singer, kind: ArtistRelationKind::MemberOf, to: band };
        let says = Edit::Relate { about: band, relation: member, holds: true };
        let takes_back = Edit::Relate { about: band, relation: member, holds: false };

        assert!(matches!(done(&store, &takes_back).await, Err(StoreError::Refused(_))), "nobody said it");
        let said = done(&store, &says).await.unwrap();
        assert_eq!(of(band).await, [(false, "Thom Yorke".to_owned())]);
        assert_eq!(of(singer).await, [(true, "Radiohead".to_owned())]);
        assert!(matches!(done(&store, &says).await, Err(StoreError::Refused(_))), "once is enough");

        let gone = done(&store, &takes_back).await.unwrap();
        assert_eq!(of(band).await, []);
        undone(&store, gone).await;
        assert_eq!(of(singer).await.len(), 1);
        undone(&store, said).await;
        assert_eq!(of(singer).await, []);

        let itself = Relation { to: singer, ..member };
        let odd = Edit::Relate { about: singer, relation: itself, holds: true };
        assert!(matches!(done(&store, &odd).await, Err(StoreError::Refused(_))));

        // What a source says comes back with its next reading: it isn't for taking out.
        done(&store, &says).await.unwrap();
        sqlx::query("UPDATE artist_relation SET source = 'musicbrainz'").execute(&store.writer).await.unwrap();
        assert!(matches!(done(&store, &takes_back).await, Err(StoreError::Refused(_))));
    }
}
