//! The MusicBrainz ids the library knows of songs, albums and artists, many at once: what the
//! ListenBrainz API answers beside the names (docs/design/SCROBBLES.md).

use std::collections::HashMap;

use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::{ArtistId, Id, Mbid, RecordingId, ReleaseGroupId, ReleaseId, UserId};
use chorus_domain::key::NameKey;
use chorus_domain::time::{DurationMs, UnixMs};

use crate::browse::id_list;
use crate::{Result, Store, StoreError};

/// A release MusicBrainz has, by the name the library gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownRelease {
    pub name: String,
    pub year: Option<i64>,
    pub mbid: Mbid<Release>,
    pub group: Option<Mbid<ReleaseGroup>>,
}

/// One artist of a credit, as it is printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credited {
    pub name: String,
    /// What stands between this name and the next.
    pub join: String,
    pub mbid: Option<Mbid<Artist>>,
}

/// What the library knows of one song.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SongIds {
    pub title: Option<String>,
    pub length: Option<DurationMs>,
    pub recording: Option<Mbid<Recording>>,
    /// Those of its credit that have an id.
    pub artists: Vec<Mbid<Artist>>,
    pub credit: Vec<Credited>,
    /// The releases it is on: those with a file here first, then albums, then the oldest.
    pub releases: Vec<KnownRelease>,
}

impl SongIds {
    /// The release named `album`, else the first.
    pub fn release(&self, album: Option<&str>) -> Option<&KnownRelease> {
        let wanted = album.map(NameKey::text);
        let named = wanted.and_then(|w| self.releases.iter().find(|r| NameKey::text(&r.name) == w));
        named.or_else(|| self.releases.first())
    }
}

/// What the library knows of one album.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlbumIds {
    /// Its album, whatever the edition; `None` only of an album that isn't there.
    pub album: Option<ReleaseGroupId>,
    pub name: String,
    pub release: Option<Mbid<Release>>,
    pub group: Option<Mbid<ReleaseGroup>>,
    pub artists: Vec<Mbid<Artist>>,
    pub credit: Vec<Credited>,
}

#[derive(sqlx::FromRow)]
struct SongLine {
    id: i64,
    title: Option<String>,
    duration_ms: Option<i64>,
    year: Option<i64>,
    recording: Option<String>,
    credit: String,
    release: Option<String>,
    name: Option<String>,
    release_group: Option<String>,
}

#[derive(sqlx::FromRow)]
struct AlbumLine {
    id: i64,
    album: i64,
    name: String,
    release: Option<String>,
    release_group: Option<String>,
    credit: String,
}

fn known<T>(table: &'static str, v: Option<String>) -> Result<Option<Mbid<T>>> {
    v.map(|s| Mbid::parse(&s).map_err(|_| StoreError::Corrupt { table, column: "mbid", value: s })).transpose()
}

/// A credit, as the queries here gather it: `[[name, join, mbid], …]`.
fn credit_of(list: &str) -> Result<Vec<Credited>> {
    let corrupt = |value: String| StoreError::Corrupt { table: "artist", column: "mbid", value };
    let parts: Vec<(String, String, Option<String>)> =
        serde_json::from_str(list).map_err(|_| corrupt(list.to_owned()))?;
    parts.into_iter().map(|(name, join, mbid)| Ok(Credited { name, join, mbid: known("artist", mbid)? })).collect()
}

fn with_ids(credit: &[Credited]) -> Vec<Mbid<Artist>> {
    credit.iter().filter_map(|c| c.mbid).collect()
}

impl Store {
    /// The MusicBrainz ids of these songs.
    pub async fn song_ids(&self, songs: &[RecordingId]) -> Result<HashMap<RecordingId, SongIds>> {
        let list = id_list(&songs.iter().map(|s| s.raw()).collect::<Vec<_>>())?;
        let rows: Vec<SongLine> = sqlx::query_as(
            "SELECT c.id, c.duration_ms, r.date_year AS year,
                    (SELECT n.text FROM recording_alias n WHERE n.recording_id = c.id AND n.is_primary = 1) AS title,
                    c.mbid AS recording, r.mbid AS release, ra.text AS name, g.mbid AS release_group,
                    (SELECT json_group_array(json_array(p.credited_as, p.join_phrase, a.mbid) ORDER BY p.position) FROM artist_credit_part p
                     JOIN artist a ON a.id = p.artist_id WHERE p.credit_id = c.credit_id) AS credit
             FROM (SELECT DISTINCT value AS id FROM json_each(?1)) j JOIN recording c ON c.id = j.id
             LEFT JOIN track t ON t.recording_id = c.id
             LEFT JOIN release r ON r.id = t.release_id AND r.mbid IS NOT NULL AND r.hidden = 0
             LEFT JOIN release_group g ON g.id = r.release_group_id
             LEFT JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
             ORDER BY c.id, r.id IS NULL, r.owned DESC, g.primary_type IS NOT 'album', r.date_year IS NULL, r.date_year, r.id",
        )
        .bind(list)
        .fetch_all(self.reader())
        .await?;
        let mut out: HashMap<RecordingId, SongIds> = HashMap::new();
        for row in rows {
            let of = out.entry(Id::from_raw(row.id)).or_default();
            of.title = row.title;
            of.length = row.duration_ms.and_then(|ms| u64::try_from(ms).ok()).map(DurationMs);
            of.recording = known("recording", row.recording)?;
            of.credit = credit_of(&row.credit)?;
            of.artists = with_ids(&of.credit);
            if let Some((mbid, name)) = known("release", row.release)?.zip(row.name) {
                of.releases.push(KnownRelease {
                    name,
                    year: row.year,
                    mbid,
                    group: known("release_group", row.release_group)?,
                });
            }
        }
        Ok(out)
    }

    /// The MusicBrainz ids of these albums.
    pub async fn album_ids(&self, albums: &[ReleaseId]) -> Result<HashMap<ReleaseId, AlbumIds>> {
        let list = id_list(&albums.iter().map(|a| a.raw()).collect::<Vec<_>>())?;
        let rows: Vec<AlbumLine> = sqlx::query_as(
            "SELECT r.id, g.id AS album, ra.text AS name, r.mbid AS release, g.mbid AS release_group,
                    (SELECT json_group_array(json_array(p.credited_as, p.join_phrase, a.mbid) ORDER BY p.position) FROM artist_credit_part p
                     JOIN artist a ON a.id = p.artist_id WHERE p.credit_id = r.credit_id) AS credit
             FROM release r JOIN release_group g ON g.id = r.release_group_id
             JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
             WHERE r.id IN (SELECT value FROM json_each(?1))",
        )
        .bind(list)
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let credit = credit_of(&r.credit)?;
                let ids = AlbumIds {
                    album: Some(Id::from_raw(r.album)),
                    name: r.name,
                    release: known("release", r.release)?,
                    group: known("release_group", r.release_group)?,
                    artists: with_ids(&credit),
                    credit,
                };
                Ok((Id::from_raw(r.id), ids))
            })
            .collect()
    }

    /// The MusicBrainz id of each of these artists that has one.
    pub async fn artist_ids(&self, artists: &[ArtistId]) -> Result<HashMap<ArtistId, Mbid<Artist>>> {
        let list = id_list(&artists.iter().map(|a| a.raw()).collect::<Vec<_>>())?;
        let rows: Vec<(i64, Option<String>)> = sqlx::query_as(
            "SELECT id, mbid FROM artist WHERE mbid IS NOT NULL AND id IN (SELECT value FROM json_each(?1))",
        )
        .bind(list)
        .fetch_all(self.reader())
        .await?;
        let mut out = HashMap::new();
        for (id, mbid) in rows {
            if let Some(mbid) = known("artist", mbid)? {
                out.insert(Id::from_raw(id), mbid);
            }
        }
        Ok(out)
    }

    /// When the user's first and last listens were; `None` without any.
    pub async fn listen_span(&self, user: UserId) -> Result<Option<(UnixMs, UnixMs)>> {
        // Two reads of one end of the index, not one of all of it.
        let (first, last): (Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT (SELECT min(listened_at) FROM listen WHERE user_id = ?1),
                    (SELECT max(listened_at) FROM listen WHERE user_id = ?1)",
        )
        .bind(user.raw())
        .fetch_one(self.reader())
        .await?;
        Ok(first.zip(last).map(|(first, last)| (UnixMs(first), UnixMs(last))))
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::testutil::{add_file, file, scrobbler, store};

    const SONG: &str = "11111111-1111-4111-8111-111111111111";
    const ALBUM: &str = "22222222-2222-4222-8222-222222222222";
    const BAND: &str = "33333333-3333-4333-8333-333333333333";

    #[test]
    fn the_release_of_the_listens_album_goes_first() {
        let release = |name: &str, mbid: &str| KnownRelease {
            name: name.into(),
            year: None,
            mbid: Mbid::parse(mbid).unwrap(),
            group: None,
        };
        let ids = SongIds { releases: vec![release("Tide", ALBUM), release("Moss", BAND)], ..SongIds::default() };
        let named = |album| ids.release(album).map(|r| r.name.as_str());
        assert_eq!((named(Some("moss")), named(Some("Fern")), named(None)), (Some("Moss"), Some("Tide"), Some("Tide")));
        assert_eq!(SongIds::default().release(Some("Moss")), None);
    }

    #[tokio::test]
    async fn ids_are_told_where_known() {
        let (store, _dir) = store().await;
        let (_, track) = add_file(&store, &file("Sync/a.opus", "Pebble", 1, Codec::Opus)).await;
        let song = store.recording_of_track(track).await.unwrap().unwrap();
        let bare = store.song_ids(&[song]).await.unwrap().remove(&song).unwrap();
        let burial = Credited { name: "Burial".into(), join: String::new(), mbid: None };
        assert_eq!((bare.title.as_deref(), bare.credit), (Some("Pebble"), vec![burial]));
        assert_eq!((bare.recording, bare.releases.len()), (None, 0));

        let mut tx = store.write().await.unwrap();
        let (user, _) = scrobbler(&mut tx).await;
        for (sql, mbid) in [
            ("UPDATE recording SET mbid = ?", SONG),
            ("UPDATE release SET mbid = ?", ALBUM),
            ("UPDATE artist SET mbid = ? WHERE id = (SELECT min(artist_id) FROM artist_credit_part)", BAND),
        ] {
            sqlx::query(sql).bind(mbid).execute(tx.conn()).await.unwrap();
        }
        tx.commit().await.unwrap();
        let ids = store.song_ids(&[song, song]).await.unwrap().remove(&song).unwrap();
        assert_eq!(ids.recording.unwrap().to_string(), SONG);
        assert_eq!((ids.artists.len(), ids.artists[0].to_string()), (1, BAND.to_owned()));
        assert_eq!((ids.releases.len(), ids.releases[0].mbid.to_string()), (1, ALBUM.to_owned()));
        assert_eq!(store.song_ids(&[]).await.unwrap(), HashMap::new());
        assert_eq!(store.listen_span(user).await.unwrap(), None);
    }
}
