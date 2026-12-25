//! What the library has of these MusicBrainz ids, many at once: the ListenBrainz API's metadata questions
//! (docs/design/SCROBBLES.md). Hidden rows are left out, and what the asker may not be told of (`reach.rs`).

use std::collections::HashMap;

use chorus_domain::entity::{Artist, Recording, ReleaseGroup};
use chorus_domain::id::{ArtistId, Id, Mbid, RecordingId, ReleaseId};

use crate::browse::{id_list, json_list};
use crate::reach::Reached;
use crate::{Result, Store, StoreError};

/// An artist found by MusicBrainz's id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistOfMbid {
    pub id: ArtistId,
    pub name: String,
    /// MusicBrainz's word: `person`, `group`, …
    pub kind: Option<String>,
}

/// An album found by MusicBrainz's id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumOfMbid {
    /// The edition shown for it.
    pub release: ReleaseId,
    /// `album`, `single`, …
    pub kind: Option<String>,
    /// When it first came out: a year, a month or a day.
    pub date: Option<String>,
    pub genres: Vec<String>,
}

fn list<T>(ids: &[Mbid<T>]) -> Result<String> {
    json_list(&ids.iter().map(ToString::to_string).collect::<Vec<_>>())
}

fn mbid<T>(table: &'static str, value: String) -> Result<Mbid<T>> {
    Mbid::parse(&value).map_err(|_| StoreError::Corrupt { table, column: "mbid", value })
}

impl Store {
    /// The song each of these ids names, also an id that a merge kept.
    pub async fn recordings_by_mbid(&self, ids: &[Mbid<Recording>]) -> Result<HashMap<Mbid<Recording>, RecordingId>> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT e.value, min(e.recording_id) FROM external_id e JOIN recording c ON c.id = e.recording_id AND c.hidden = 0
             WHERE e.namespace = 'mb' AND e.value IN (SELECT value FROM json_each(?1)) GROUP BY e.value",
        )
        .bind(list(ids)?)
        .fetch_all(self.reader())
        .await?;
        let told = self.told_of(Reached::Recording, rows.iter().map(|r| r.1).collect()).await?;
        rows.into_iter()
            .filter(|r| told.contains(&r.1))
            .map(|(value, id)| Ok((mbid("external_id", value)?, Id::from_raw(id))))
            .collect()
    }

    /// The genres of each of these songs, the strongest first.
    pub async fn genres_of_songs(&self, songs: &[RecordingId]) -> Result<HashMap<RecordingId, Vec<String>>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT t.recording_id, g.name FROM track_genre tg JOIN track t ON t.id = tg.track_id
             JOIN genre g ON g.id = tg.genre_id AND g.hidden = 0
             WHERE tg.track_id IN (SELECT x.id FROM track x WHERE x.recording_id IN (SELECT value FROM json_each(?1)))
             GROUP BY t.recording_id, g.id ORDER BY t.recording_id, SUM(tg.weight) DESC, g.name",
        )
        .bind(id_list(&songs.iter().map(|s| s.raw()).collect::<Vec<_>>())?)
        .fetch_all(self.reader())
        .await?;
        let mut out: HashMap<RecordingId, Vec<String>> = HashMap::new();
        for (song, name) in rows {
            out.entry(Id::from_raw(song)).or_default().push(name);
        }
        Ok(out)
    }

    pub async fn artists_by_mbid(&self, ids: &[Mbid<Artist>]) -> Result<HashMap<Mbid<Artist>, ArtistOfMbid>> {
        let rows: Vec<(String, i64, String, Option<String>)> = sqlx::query_as(
            "SELECT a.mbid, a.id, al.text, a.kind FROM artist a
             JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
             WHERE a.hidden = 0 AND a.mbid IN (SELECT value FROM json_each(?1))",
        )
        .bind(list(ids)?)
        .fetch_all(self.reader())
        .await?;
        let told = self.told_of(Reached::Artist, rows.iter().map(|r| r.1).collect()).await?;
        rows.into_iter()
            .filter(|r| told.contains(&r.1))
            .map(|(id, row, name, kind)| Ok((mbid("artist", id)?, ArtistOfMbid { id: Id::from_raw(row), name, kind })))
            .collect()
    }

    pub async fn albums_by_mbid(&self, ids: &[Mbid<ReleaseGroup>]) -> Result<HashMap<Mbid<ReleaseGroup>, AlbumOfMbid>> {
        let rows: Vec<(String, i64, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT g.mbid, r.id, g.primary_type, COALESCE(g.first_date, CAST(r.date_year AS TEXT)) FROM release_group g
             JOIN release r ON r.id = COALESCE(
                 (SELECT x.id FROM release x WHERE x.id = g.default_release_id AND x.hidden = 0),
                 (SELECT min(x.id) FROM release x WHERE x.release_group_id = g.id AND x.hidden = 0))
             WHERE g.mbid IN (SELECT value FROM json_each(?1))",
        )
        .bind(list(ids)?)
        .fetch_all(self.reader())
        .await?;
        let releases = self.told_of(Reached::Release, rows.iter().map(|r| r.1).collect()).await?;
        let mut genres = self.genres_of_albums(&id_list(&releases)?).await?;
        rows.into_iter()
            .filter(|r| releases.contains(&r.1))
            .map(|(id, release, kind, date)| {
                let genres = genres.remove(&release).unwrap_or_default();
                Ok((mbid("release_group", id)?, AlbumOfMbid { release: Id::from_raw(release), kind, date, genres }))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, artist, file, store};

    const SONG: &str = "11111111-1111-4111-8111-111111111111";
    const BAND: &str = "33333333-3333-4333-8333-333333333333";
    const ALBUM: &str = "44444444-4444-4444-8444-444444444444";

    #[tokio::test]
    async fn rows_are_found_by_musicbrainz_ids() {
        let (store, _dir) = store().await;
        let mut f = file("Sync/a.opus", "Pebble", 1, Codec::Opus);
        f.tags.recording_mbid = Some(Mbid::parse(SONG).unwrap());
        let band = crate::TagArtist { mbid: Some(Mbid::parse(BAND).unwrap()), ..artist("The Ferns") };
        f.tags.artists = vec![band.clone()];
        f.tags.album_artists = vec![band];
        let (song, _) = add_file(&store, &f).await;
        let mut tx = store.write().await.unwrap();
        sqlx::query("UPDATE release_group SET mbid = ?").bind(ALBUM).execute(tx.conn()).await.unwrap();
        tx.commit().await.unwrap();

        let (known, other) = (Mbid::parse(SONG).unwrap(), Mbid::parse(BAND).unwrap());
        let songs = store.recordings_by_mbid(&[known, other]).await.unwrap();
        assert_eq!((songs.len(), songs.get(&known)), (1, Some(&song)));
        assert_eq!(store.genres_of_songs(&[song]).await.unwrap(), HashMap::new());
        let band = Mbid::parse(BAND).unwrap();
        assert_eq!(store.artists_by_mbid(&[band]).await.unwrap()[&band].name, "The Ferns");
        let album = Mbid::parse(ALBUM).unwrap();
        let albums = store.albums_by_mbid(&[album]).await.unwrap();
        assert_eq!(albums[&album].date.as_deref(), Some("2007"));
        assert_eq!(store.albums_by_mbid(&[]).await.unwrap(), HashMap::new());
    }
}
