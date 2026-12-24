//! The edits of what is on an album: whose it is, and a track moved to another edition or disc.

use chorus_domain::change::{Change, Op};
use chorus_domain::credit::AliasSource;
use chorus_domain::entity::{Release, ReleaseGroup, Track};
use chorus_domain::id::Id;
use chorus_domain::split::NamePart;
use serde_json::{Value, json};

use super::{Place, TrackAt, obj, printed};
use crate::library::TagArtist;
use crate::merge::Step;
use crate::{Result, StoreError, WriteTx};

impl WriteTx {
    /// The album's artists and its editions'; the credits before and after, for the sync changes.
    /// An artist or credit made for it stays after an undo (another album may name it by then); without
    /// an album it is in no list.
    pub(in crate::merge) async fn set_group_artists(
        &mut self,
        group: Id<ReleaseGroup>,
        parts: &[NamePart],
        event: i64,
        steps: &mut Vec<Step>,
    ) -> Result<Vec<i64>> {
        let g = group.raw();
        let names: Vec<TagArtist> = parts
            .iter()
            .map(|p| TagArtist { name: p.name.trim().to_owned(), join: p.join.clone(), mbid: None })
            .collect();
        if names.is_empty() || names.iter().any(|n| n.name.is_empty()) {
            return Err(StoreError::Refused("an album needs an artist (\"Various Artists\" when it has many)".into()));
        }
        let before = sqlx::query_scalar!(
            r#"SELECT credit_id AS "c!: i64" FROM release_group WHERE id = ?1
               UNION SELECT credit_id FROM release WHERE release_group_id = ?1"#,
            g
        )
        .fetch_all(self.conn())
        .await?;
        if before.is_empty() {
            return Err(StoreError::NotFound("release_group"));
        }
        let artists = self.resolve_artists(&names, AliasSource::User).await?;
        let credit = self.credit_for(&names, &artists).await?;
        if before == [credit] {
            return Err(StoreError::Refused("that is its artist already".into()));
        }
        let lock = json!(printed(parts));
        let rows = std::iter::once(("release_group", g))
            .chain(self.group_releases(g).await?.into_iter().map(|r| ("release", r)));
        for (table, id) in rows.collect::<Vec<_>>() {
            let columns = vec![("credit_id", json!(credit))];
            let place = Place { table, id, entity: table, field: "credit", columns, lock: Some(lock.clone()) };
            self.set_field(&place, event, steps).await?;
        }
        let touched: Vec<i64> = before.into_iter().chain([credit]).collect();
        for c in &touched {
            self.record_credit_users(*c).await?;
        }
        Ok(touched)
    }

    /// Where the track is now; refused when the edition already has its recording.
    pub(in crate::merge) async fn check_move(&mut self, track: Id<Track>, release: Id<Release>) -> Result<TrackAt> {
        let t = track.raw();
        let at = sqlx::query!(
            r#"SELECT release_id AS "release!: i64", medium_id AS "medium!: i64", recording_id AS "recording!: i64"
               FROM track WHERE id = ?"#,
            t
        )
        .fetch_optional(self.conn())
        .await?
        .ok_or(StoreError::NotFound("track"))?;
        let r = release.raw();
        let has = sqlx::query!(
            r#"SELECT (SELECT COUNT(*) FROM release WHERE id = ?1) AS "exists!: i64",
                      (SELECT COUNT(*) FROM track WHERE release_id = ?1 AND recording_id = ?2 AND id <> ?3) AS "twin!: i64""#,
            r,
            at.recording,
            t
        )
        .fetch_one(self.conn())
        .await?;
        if has.exists == 0 {
            return Err(StoreError::NotFound("release"));
        }
        if has.twin > 0 {
            return Err(StoreError::Refused("that edition already has this song: merge the two tracks instead".into()));
        }
        Ok(TrackAt { release: at.release, medium: at.medium, recording: at.recording })
    }

    /// The move: the disc (created if the edition lacks it), the track's place, its lock; an
    /// old disc left empty goes. Each step is logged.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::merge) async fn move_track(
        &mut self,
        track: Id<Track>,
        at: &TrackAt,
        release: Id<Release>,
        disc: u32,
        position: Option<u32>,
        event: i64,
        steps: &mut Vec<Step>,
    ) -> Result<()> {
        let (t, r, d) = (track.raw(), release.raw(), i64::from(disc));
        let found =
            sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM medium WHERE release_id = ? AND position = ?"#, r, d)
                .fetch_optional(self.conn())
                .await?;
        let medium = if let Some(m) = found {
            m
        } else {
            let m = sqlx::query_scalar!(
                r#"INSERT INTO medium (release_id, position) VALUES (?, ?) RETURNING id AS "id!: i64""#,
                r,
                d
            )
            .fetch_one(self.conn())
            .await?;
            steps.push(Step::Inserted { table: "medium".into(), keys: vec![obj(&[("id", json!(m))])] });
            m
        };
        let pos =
            match position {
                Some(p) => i64::from(p),
                None => sqlx::query_scalar!(
                    r#"SELECT COALESCE(MAX(position), 0) + 1 AS "p!: i64" FROM track WHERE medium_id = ? AND id <> ?"#,
                    medium,
                    t
                )
                .fetch_one(self.conn())
                .await?,
            };
        let place = Place {
            table: "track",
            id: t,
            entity: "track",
            field: "release",
            columns: vec![
                ("release_id", json!(r)),
                ("medium_id", json!(medium)),
                ("position", json!(pos)),
                ("number", json!(pos.to_string())),
            ],
            lock: Some(json!(r)),
        };
        self.set_field(&place, event, steps).await?;
        if at.medium != medium {
            self.drop_empty_disc(at.medium, steps).await?;
        }
        Ok(())
    }

    /// A disc its last track left goes, as a step: `settle_library` would take it unsaid, and an undo would
    /// have no disc to put the track back on.
    pub(crate) async fn drop_empty_disc(&mut self, medium: i64, steps: &mut Vec<Step>) -> Result<()> {
        let sql = "DELETE FROM medium WHERE id = ? AND NOT EXISTS (SELECT 1 FROM track WHERE medium_id = medium.id) RETURNING ";
        let shape = self.shape("medium").await?;
        for row in self.fetch_objects(&format!("{sql}{}", shape.row_json()), &[json!(medium)]).await? {
            steps.push(Step::Deleted { table: "medium".into(), row });
        }
        Ok(())
    }

    /// Both editions of a track move (also on its undo).
    pub(in crate::merge) fn record_releases(&mut self, payload: &Value) {
        for r in payload["releases"].as_array().into_iter().flatten().filter_map(Value::as_i64) {
            self.record(Change::Release { id: Id::from_raw(r), op: Op::Upsert });
        }
    }

    /// A song hidden or shown again changes the page of every album it is on.
    pub(super) async fn record_albums_of(&mut self, recording: i64) -> Result<()> {
        for r in self.releases_of(&[recording]).await? {
            self.record(Change::Release { id: Id::from_raw(r), op: Op::Upsert });
        }
        Ok(())
    }

    /// A pin must name one of the album's own editions.
    pub(super) async fn require_edition_of(&mut self, group: Id<ReleaseGroup>, release: Id<Release>) -> Result<()> {
        let (g, r) = (group.raw(), release.raw());
        let of: Option<i64> =
            sqlx::query_scalar!(r#"SELECT release_group_id AS "g!: i64" FROM release WHERE id = ?"#, r)
                .fetch_optional(self.conn())
                .await?;
        match of {
            Some(x) if x == g => Ok(()),
            Some(_) => Err(StoreError::Refused("that edition belongs to another album".into())),
            None => Err(StoreError::NotFound("release")),
        }
    }

    pub(in crate::merge) async fn group_releases(&mut self, group: i64) -> Result<Vec<i64>> {
        Ok(sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM release WHERE release_group_id = ?"#, group)
            .fetch_all(self.conn())
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use crate::AlbumOrder;
    use crate::merge::{Actor, Edit};
    use crate::testutil::{add_file, artist, file, store};

    /// The last track moved out of an album: the emptied edition was deleted, and the undo failed on it.
    #[tokio::test]
    async fn the_last_track_moved_out_of_an_album_can_come_back() {
        let (store, _dir) = store().await;
        let mut lone = file("A/1.opus", "Shell of Light", 1, Codec::Opus);
        lone.tags.album = "Lone".into();
        lone.tags.album_artists = vec![artist("Various Artists")];
        let (_, track) = add_file(&store, &lone).await;
        add_file(&store, &file("B/1.opus", "Archangel", 1, Codec::Opus)).await;
        let from = store.track(track).await.unwrap().unwrap().album_id;
        let albums = async || -> Vec<(String, u32)> {
            let rows = store.albums(AlbumOrder::AlphabeticalByName, crate::Editions::Every, 0, 10).await.unwrap();
            rows.into_iter().map(|a| (a.name, a.song_count)).collect()
        };
        let before = albums().await;
        assert_eq!(before, [("Lone".to_owned(), 1), ("Untrue".to_owned(), 1)]);
        let rows = store.albums(AlbumOrder::AlphabeticalByName, crate::Editions::Every, 0, 10).await.unwrap();
        let into = rows.iter().find(|a| a.id != from).unwrap().id;

        let mut tx = store.write().await.unwrap();
        let edit = Edit::MoveTrack { track, release: into, disc: 1, position: None };
        let event = tx.edit(&edit, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(albums().await, [("Untrue".to_owned(), 2)], "the emptied album is in no list");

        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(albums().await, before);
        assert_eq!(store.track(track).await.unwrap().unwrap().album_id, from);
    }
}
