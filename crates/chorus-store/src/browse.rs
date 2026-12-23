//! Read models for browsing: what every adapter (OpenSubsonic first, the native API next) shows.
//!
//! These are *views*, not domain entities: flat rows with the display strings already derived
//! (credits are concatenated in SQL from their ordered parts, never stored). They are built for
//! the read pool and never take the writer.
//!
//! A "song" in Subsonic terms is a [`TrackRow`]: a recording as it appears on a release. Which
//! file plays is decided by [`Store::best_source`] (several files can back one track: the Spotify
//! and YT copies of one album).

use std::collections::{HashMap, HashSet};

use chorus_domain::asset::Provenance;
use chorus_domain::audio::Codec;
use chorus_domain::copy_rule::{Candidate, Held, Network, Prefer, Rule, RuleLevel, resolve};
use chorus_domain::entity::{Artist, Recording, Release, Track};
use chorus_domain::id::{Id, Uid, UserId};
use chorus_domain::loudness::Loudness;
use chorus_domain::path::FileLoc;
use chorus_domain::stream::{ProviderId, StreamRef};

use crate::{Editions, Result, Store, StoreError};

/// An artist with how many releases credit them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistRow {
    pub id: Id<Artist>,
    pub uid: Uid<Artist>,
    pub name: String,
    pub album_count: u32,
    /// A fetched portrait is kept for them.
    pub has_image: bool,
    /// Another one whenever the pictures kept of them change: part of the picture's address, so a client
    /// that keeps the old one asks again.
    pub image_mark: Option<String>,
}

/// A release as listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumRow {
    pub id: Id<Release>,
    pub uid: Uid<Release>,
    pub name: String,
    /// The derived credit display ("Daft Punk feat. Pharrell Williams").
    pub artist: String,
    /// The first credited artist (Subsonic has a single `artistId`).
    pub artist_id: Option<Id<Artist>>,
    pub artist_uid: Option<Uid<Artist>>,
    pub year: Option<i32>,
    pub song_count: u32,
    pub duration_ms: u64,
    pub created_ms: i64,
    /// What most of its tracks are, first (at most five).
    pub genres: Vec<String>,
}

/// A track ("song") as listed, with its best file's technical facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackRow {
    pub id: Id<Track>,
    pub uid: Uid<Track>,
    /// The recording this track is an appearance of (likes and listens name recordings).
    pub recording: Id<Recording>,
    pub recording_uid: Uid<Recording>,
    pub title: String,
    pub artist: String,
    pub artist_id: Option<Id<Artist>>,
    pub artist_uid: Option<Uid<Artist>>,
    pub album: String,
    pub album_id: Id<Release>,
    pub album_uid: Uid<Release>,
    pub disc: Option<u32>,
    pub number: Option<u32>,
    pub year: Option<i32>,
    pub duration_ms: Option<u64>,
    pub codec: Codec,
    /// The codec was read from the stream (`false`: the provider's usual codec, until it plays).
    pub codec_known: bool,
    pub bitrate_kbps: Option<u32>,
    pub loudness: Option<Loudness>,
    pub source: RowSource,
    /// The strongest first (at most five).
    pub genres: Vec<String>,
}

/// What a listed track's best copy is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowSource {
    File { path: String, size: u64 },
    Stream(ProviderId),
}

/// One keyset page: the rows, and the `after` for the next page (`None`: this was the last).
///
/// `next` comes from the ids selected, not the rows returned: a row that can't be hydrated (a
/// track whose file vanished between the two queries) must not end the walk early.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keyset<T> {
    pub items: Vec<T>,
    pub next: Option<i64>,
}

impl<T> Keyset<T> {
    pub(crate) fn next_of(ids: &[i64], limit: i64) -> Option<i64> {
        if i64::try_from(ids.len()).is_ok_and(|n| n >= limit) { ids.last().copied() } else { None }
    }
}

/// The copy chosen to play a track: a file here, or a provider's stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaySource {
    File(PlayableFile),
    Stream(PlayableStream),
}

impl PlaySource {
    pub const fn codec(&self) -> Codec {
        match self {
            Self::File(f) => f.codec,
            Self::Stream(s) => s.codec,
        }
    }

    pub const fn bitrate_kbps(&self) -> Option<u32> {
        match self {
            Self::File(f) => f.bitrate_kbps,
            Self::Stream(s) => s.bitrate_kbps,
        }
    }
}

/// A remote copy to play. Its codec is what the provider usually serves; the answer's own
/// content type says what it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayableStream {
    pub stream: StreamRef,
    pub codec: Codec,
    pub bitrate_kbps: Option<u32>,
}

/// The file chosen to play a track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayableFile {
    pub at: FileLoc,
    pub codec: Codec,
    pub size: u64,
    /// With path and size, identifies this exact version of the file (transcode cache key).
    pub mtime_ms: i64,
    pub bitrate_kbps: Option<u32>,
}

/// A release's file as a cover art source ([`Store::release_art_files`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtFile {
    pub at: FileLoc,
    /// The `pictures` array of the file's latest raw tags (`[{"kind","mime","hash","size"}]`,
    /// JSON); `None` when its tags were never read.
    pub pictures: Option<String>,
}

pub(crate) fn u32_of(v: i64) -> u32 {
    u32::try_from(v).unwrap_or(0)
}
fn u64_of(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}
fn year_of(v: Option<i64>) -> Option<i32> {
    v.and_then(|y| i32::try_from(y).ok())
}

/// Ids as a JSON array, for `IN (SELECT value FROM json_each(?))`: one bound parameter however
/// many ids, so the hydrating queries stay static (and compile-time checked).
pub(crate) fn id_list(ids: &[i64]) -> Result<String> {
    json_list(ids)
}

/// [`id_list`] for rows of several columns: `value ->> 0`, `value ->> 1`.
pub(crate) fn json_list<T: serde::Serialize>(rows: &[T]) -> Result<String> {
    serde_json::to_string(rows).map_err(|e| StoreError::Db(sqlx::Error::Encode(Box::new(e))))
}

/// Put hydrated rows back in the order their ids were selected in (SQL `IN` has no order).
/// Ids with no row are skipped; a repeated id gets its row each time.
pub(crate) fn in_order<T: Clone>(ids: &[i64], rows: impl IntoIterator<Item = (i64, T)>) -> Vec<T> {
    let by_id: std::collections::HashMap<i64, T> = rows.into_iter().collect();
    ids.iter().filter_map(|id| by_id.get(id).cloned()).collect()
}
/// A `uuid` column read back as a typed public id.
pub(crate) fn uid_of<T>(table: &'static str, s: String) -> Result<Uid<T>> {
    Uid::parse(&s).map_err(|_| StoreError::Corrupt { table, column: "uuid", value: s })
}
fn codec_of(s: String) -> Result<Codec> {
    Codec::parse(&s).ok_or(StoreError::Corrupt { table: "copy", column: "codec", value: s })
}

// The album column list is repeated in each query on purpose: sqlx checks every literal at
// compile time, and a string-built query would lose that.
impl Store {
    /// Of these releases, one for each album, where the first of its editions stood: the edition that
    /// stands for it in lists when it is among them, else that first one.
    pub async fn one_edition_each(&self, ids: &[i64]) -> Result<Vec<i64>> {
        let list = id_list(ids)?;
        let rows = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", r.release_group_id AS "album!: i64", f.release_id IS r.id AS "front!: bool"
               FROM release r JOIN album_front f ON f.release_group_id = r.release_group_id
               WHERE r.id IN (SELECT value FROM json_each(?1))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let fronts: HashMap<i64, i64> = rows.iter().filter(|r| r.front).map(|r| (r.album, r.id)).collect();
        let album: HashMap<i64, i64> = rows.iter().map(|r| (r.id, r.album)).collect();
        let mut seen = HashSet::new();
        let first = ids.iter().filter_map(|id| Some((*id, *album.get(id)?))).filter(|(_, a)| seen.insert(*a));
        Ok(first.map(|(id, a)| fronts.get(&a).copied().unwrap_or(id)).collect())
    }

    /// Every artist credited on a release, alphabetically by primary name's sort key (case,
    /// accents and a leading "The" ignored).
    pub async fn artists(&self) -> Result<Vec<ArtistRow>> {
        self.artists_page(u32::MAX, 0).await
    }

    /// One page of the artists credited on a release, alphabetically by primary name.
    pub async fn artists_page(&self, limit: u32, offset: u32) -> Result<Vec<ArtistRow>> {
        let (limit, offset) = (i64::from(limit), i64::from(offset));
        let ids = sqlx::query_scalar!(
            r#"SELECT a.id AS "id!: i64" FROM artist a JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
               WHERE EXISTS (SELECT 1 FROM artist_credit_part c JOIN release r ON r.credit_id = c.credit_id WHERE c.artist_id = a.id AND r.hidden = 0 AND r.owned = 1)
               ORDER BY al.sort_key, a.id
               LIMIT ?1 OFFSET ?2"#,
            limit,
            offset
        )
        .fetch_all(self.reader())
        .await?;
        self.artist_rows(&ids).await
    }

    /// The full rows of these artists, in the order given (unknown ids are skipped).
    pub async fn artist_rows(&self, ids: &[i64]) -> Result<Vec<ArtistRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let list = id_list(ids)?;
        let rows = sqlx::query!(
            r#"SELECT al.artist_id AS "id!: i64", a.uuid AS "uid!: String", al.text AS "name!: String",
                      (SELECT COUNT(DISTINCT r.release_group_id) FROM artist_credit_part c JOIN release r ON r.credit_id = c.credit_id WHERE c.artist_id = al.artist_id AND r.hidden = 0 AND r.owned = 1) AS "albums!: i64",
                      (SELECT group_concat(substr(lower(hex(i.image_hash)), 1, 8) || substr(i.source, 1, 2), '') FROM artist_image i WHERE i.artist_id = al.artist_id) AS "pictured: String"
               FROM artist_alias al JOIN artist a ON a.id = al.artist_id AND a.hidden = 0
               WHERE al.is_primary = 1 AND al.artist_id IN (SELECT value FROM json_each(?1))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let uid = uid_of("artist", r.uid)?;
            out.push((
                r.id,
                ArtistRow {
                    id: Id::from_raw(r.id),
                    uid,
                    name: r.name,
                    album_count: u32_of(r.albums),
                    has_image: r.pictured.is_some(),
                    image_mark: r.pictured,
                },
            ));
        }
        Ok(in_order(ids, out))
    }

    pub async fn artist(&self, id: Id<Artist>) -> Result<Option<ArtistRow>> {
        let raw = id.raw();
        let row = sqlx::query!(
            r#"SELECT al.text AS "name!: String", a.uuid AS "uid!: String",
                      (SELECT COUNT(DISTINCT r.release_group_id) FROM artist_credit_part c JOIN release r ON r.credit_id = c.credit_id WHERE c.artist_id = ?1 AND r.hidden = 0 AND r.owned = 1) AS "albums!: i64",
                      (SELECT group_concat(substr(lower(hex(i.image_hash)), 1, 8) || substr(i.source, 1, 2), '') FROM artist_image i WHERE i.artist_id = ?1) AS "pictured: String"
               FROM artist_alias al JOIN artist a ON a.id = al.artist_id AND a.hidden = 0
               WHERE al.artist_id = ?1 AND al.is_primary = 1"#,
            raw
        )
        .fetch_optional(self.reader())
        .await?;
        row.map(|r| {
            Ok(ArtistRow {
                id,
                uid: uid_of("artist", r.uid)?,
                name: r.name,
                album_count: u32_of(r.albums),
                has_image: r.pictured.is_some(),
                image_mark: r.pictured,
            })
        })
        .transpose()
    }

    /// The artist's albums here, oldest first; of an artist with none here, those somebody streamed. An album
    /// is theirs when one of its editions is, also if the one in front names others.
    pub async fn albums_by_artist(&self, id: Id<Artist>, editions: Editions) -> Result<Vec<AlbumRow>> {
        let (raw, every) = (id.raw(), editions == Editions::Every);
        let ids = sqlx::query_scalar!(
            r#"SELECT r.id AS "id!: i64" FROM release r
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               WHERE r.hidden = 0 AND (r.owned = 1 OR EXISTS (SELECT 1 FROM artist a WHERE a.id = ?1 AND a.owned = 0))
                 AND r.release_group_id IN (SELECT o.release_group_id FROM artist_credit_part c JOIN release o ON o.credit_id = c.credit_id
                                            WHERE c.artist_id = ?1 AND o.hidden = 0
                                              AND (o.owned = 1 OR EXISTS (SELECT 1 FROM artist a WHERE a.id = ?1 AND a.owned = 0)))
                 AND ((?2 AND r.credit_id IN (SELECT c.credit_id FROM artist_credit_part c WHERE c.artist_id = ?1))
                      OR (NOT ?2 AND r.id = (SELECT f.release_id FROM album_front f WHERE f.release_group_id = r.release_group_id)))
               ORDER BY r.date_year, ra.text COLLATE NOCASE, r.id"#,
            raw,
            every
        )
        .fetch_all(self.reader())
        .await?;
        self.album_rows(&ids).await
    }

    pub async fn album(&self, id: Id<Release>) -> Result<Option<AlbumRow>> {
        Ok(self.album_rows(&[id.raw()]).await?.into_iter().next())
    }

    /// The full rows of these releases, in the order given (unknown ids are skipped). The one
    /// place the album columns are computed, so every list pays for its page only.
    pub async fn album_rows(&self, ids: &[i64]) -> Result<Vec<AlbumRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let list = id_list(ids)?;
        let mut genres = self.genres_of_albums(&list).await?;
        let rows = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", r.uuid AS "uid!: String", ra.text AS "name!: String", ifnull(r.date_year, (SELECT CAST(substr(g.first_date, 1, 4) AS INTEGER) FROM release_group g WHERE g.id = r.release_group_id)) AS "year?: i64", r.created_at AS "created!: i64",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM artist_credit_part c WHERE c.credit_id = r.credit_id) AS "artist?: String",
                      (SELECT c.artist_id FROM artist_credit_part c WHERE c.credit_id = r.credit_id ORDER BY c.position LIMIT 1) AS "artist_id?: i64",
                      (SELECT a.uuid FROM artist_credit_part c JOIN artist a ON a.id = c.artist_id WHERE c.credit_id = r.credit_id ORDER BY c.position LIMIT 1) AS "artist_uid?: String",
                      (SELECT COUNT(*) FROM track t JOIN recording rec ON rec.id = t.recording_id WHERE t.release_id = r.id AND rec.hidden = 0 AND EXISTS (SELECT 1 FROM copy p WHERE p.track_id = t.id AND p.playable = 1)) AS "songs!: i64",
                      (SELECT COALESCE(SUM(rec.duration_ms), 0) FROM track t JOIN recording rec ON rec.id = t.recording_id WHERE t.release_id = r.id AND rec.hidden = 0 AND EXISTS (SELECT 1 FROM copy p WHERE p.track_id = t.id AND p.playable = 1)) AS "duration!: i64"
               FROM release r JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               WHERE r.hidden = 0 AND r.id IN (SELECT value FROM json_each(?1))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let row = AlbumRow {
                id: Id::from_raw(r.id),
                uid: uid_of("release", r.uid)?,
                name: r.name,
                artist: r.artist.unwrap_or_default(),
                artist_id: r.artist_id.map(Id::from_raw),
                artist_uid: r.artist_uid.map(|u| uid_of("artist", u)).transpose()?,
                year: year_of(r.year),
                song_count: u32_of(r.songs),
                duration_ms: u64_of(r.duration),
                created_ms: r.created,
                genres: genres.remove(&r.id).unwrap_or_default(),
            };
            out.push((r.id, row));
        }
        Ok(in_order(ids, out))
    }

    /// The full rows of these tracks, in the order given (unknown ids are skipped). The one place
    /// the track columns are computed; callers pick ids with a query that can use its index.
    pub async fn track_rows(&self, ids: &[i64]) -> Result<Vec<TrackRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let list = id_list(ids)?;
        let mut genres = self.genres_of_tracks(&list).await?;
        let rows = sqlx::query!(
            r#"SELECT t.id AS "id!: i64", t.uuid AS "uid!: String", t.recording_id AS "recording!: i64", rec.uuid AS "recording_uid!: String", m.position AS "disc!: i64", t.position AS number, ra.text AS "album!: String", r.id AS "album_id!: i64", r.uuid AS "album_uid!: String", ifnull(r.date_year, (SELECT CAST(substr(g.first_date, 1, 4) AS INTEGER) FROM release_group g WHERE g.id = r.release_group_id)) AS "year?: i64",
                      t.title AS "title!: String", rec.duration_ms,
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM artist_credit_part c WHERE c.credit_id = t.credit_id) AS "artist?: String",
                      (SELECT c.artist_id FROM artist_credit_part c WHERE c.credit_id = t.credit_id ORDER BY c.position LIMIT 1) AS "artist_id?: i64",
                      (SELECT a.uuid FROM artist_credit_part c JOIN artist a ON a.id = c.artist_id WHERE c.credit_id = t.credit_id ORDER BY c.position LIMIT 1) AS "artist_uid?: String",
                      c.codec AS "codec!: String", c.codec_known AS "codec_known!: i64", c.bitrate_kbps, c.loudness, c.provider AS "provider?: String", f.size AS "size?: i64", f.path AS "path?: String"
               FROM track t
               JOIN medium m ON m.id = t.medium_id
               JOIN release r ON r.id = t.release_id
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               JOIN recording rec ON rec.id = t.recording_id
               JOIN copy c ON c.id = (SELECT c2.id FROM copy c2 WHERE c2.track_id = t.id AND c2.playable = 1
                                      ORDER BY c2.pick_rank DESC, c2.id LIMIT 1)
               LEFT JOIN file f ON f.id = c.file_id
               WHERE t.id IN (SELECT value FROM json_each(?1))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let row = TrackRow {
                id: Id::from_raw(r.id),
                uid: uid_of("track", r.uid)?,
                recording: Id::from_raw(r.recording),
                recording_uid: uid_of("recording", r.recording_uid)?,
                title: r.title,
                artist: r.artist.unwrap_or_default(),
                artist_id: r.artist_id.map(Id::from_raw),
                artist_uid: r.artist_uid.map(|u| uid_of("artist", u)).transpose()?,
                album: r.album,
                album_id: Id::from_raw(r.album_id),
                album_uid: uid_of("release", r.album_uid)?,
                disc: Some(u32_of(r.disc)),
                number: r.number.map(u32_of),
                year: year_of(r.year),
                duration_ms: r.duration_ms.map(u64_of),
                codec: codec_of(r.codec)?,
                codec_known: r.codec_known != 0,
                bitrate_kbps: r.bitrate_kbps.map(u32_of),
                loudness: crate::loudness::loudness_of(r.loudness)?,
                source: match (r.path, r.provider) {
                    (Some(path), _) => RowSource::File { path, size: u64_of(r.size.unwrap_or(0)) },
                    (None, provider) => RowSource::Stream(provider_of(provider)?),
                },
                genres: genres.remove(&r.id).unwrap_or_default(),
            };
            out.push((r.id, row));
        }
        Ok(in_order(ids, out))
    }

    /// A release's tracks in disc/track order.
    pub async fn album_tracks(&self, id: Id<Release>) -> Result<Vec<TrackRow>> {
        let raw = id.raw();
        let ids = sqlx::query_scalar!(
            r#"SELECT t.id AS "id!: i64" FROM track t JOIN medium m ON m.id = t.medium_id
               JOIN recording rec ON rec.id = t.recording_id
               WHERE t.release_id = ? AND rec.hidden = 0
                 AND NOT EXISTS (SELECT 1 FROM recording_relation x JOIN track o ON o.recording_id = x.to_recording AND o.release_id = t.release_id
                                 WHERE x.from_recording = t.recording_id AND x.kind = 'medley_of')
               ORDER BY m.position, t.position IS NULL, t.position, rtrim(t.number, '0123456789'),
                        length(t.number), t.number, t.title, t.id"#,
            raw
        )
        .fetch_all(self.reader())
        .await?;
        self.track_rows(&ids).await
    }

    /// The track to play for each recording: the one with the best playable copy
    /// (`copy.pick_rank`: an owned file before a stream, then lossless first, the owner's default pick; delivery may transcode it).
    /// A recording with no playable copy is absent.
    /// Playlist entries and their mirror files name recordings; this turns them into tracks.
    pub async fn playable_tracks(&self, recordings: &[Id<Recording>]) -> Result<HashMap<Id<Recording>, TrackRow>> {
        if recordings.is_empty() {
            return Ok(HashMap::new());
        }
        let raw: Vec<i64> = recordings.iter().map(|r| r.raw()).collect();
        let list = id_list(&raw)?;
        let ids = sqlx::query_scalar!(
            r#"SELECT (SELECT t.id FROM track t JOIN copy c ON c.track_id = t.id
                       WHERE t.recording_id = r.value AND c.playable = 1
                       ORDER BY c.kind = 'remote',
                                EXISTS (SELECT 1 FROM release_alias n WHERE n.release_id = t.release_id AND n.is_primary = 1
                                        AND lower(n.text) = lower(t.title)),
                                c.pick_rank DESC, c.id LIMIT 1) AS "track?: i64"
               FROM json_each(?) r"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let ids: Vec<i64> = ids.into_iter().flatten().collect();
        Ok(self.track_rows(&ids).await?.into_iter().map(|t| (t.recording, t)).collect())
    }

    pub async fn track(&self, id: Id<Track>) -> Result<Option<TrackRow>> {
        Ok(self.track_rows(&[id.raw()]).await?.into_iter().next())
    }

    /// One page of every track, by id (what Subsonic clients sync with an empty `search3`).
    pub async fn tracks_page(&self, limit: u32, offset: u32) -> Result<Vec<TrackRow>> {
        let (limit, offset) = (i64::from(limit), i64::from(offset));
        let ids =
            sqlx::query_scalar!(r#"SELECT t.id AS "id!: i64" FROM track t JOIN recording rec ON rec.id = t.recording_id WHERE rec.hidden = 0 AND rec.owned = 1 ORDER BY t.id LIMIT ?1 OFFSET ?2"#, limit, offset)
                .fetch_all(self.reader())
                .await?;
        self.track_rows(&ids).await
    }

    /// The artists credited on a release with an id above `after`, by id: keyset paging for
    /// full copies (a row deleted mid-copy can't shift the next page, as it would with offsets).
    pub async fn artists_after(&self, after: i64, limit: u32) -> Result<Keyset<ArtistRow>> {
        let limit = i64::from(limit);
        let ids = sqlx::query_scalar!(
            r#"SELECT a.id AS "id!: i64" FROM artist a
               WHERE a.id > ?1 AND EXISTS (SELECT 1 FROM artist_credit_part c JOIN release r ON r.credit_id = c.credit_id WHERE c.artist_id = a.id AND r.hidden = 0 AND r.owned = 1)
               ORDER BY a.id LIMIT ?2"#,
            after,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        let next = Keyset::<()>::next_of(&ids, limit);
        Ok(Keyset { items: self.artist_rows(&ids).await?, next })
    }

    /// The releases with an id above `after`, by id (keyset paging, see [`Self::artists_after`]).
    pub async fn albums_after(&self, after: i64, limit: u32) -> Result<Keyset<AlbumRow>> {
        let limit = i64::from(limit);
        let ids = sqlx::query_scalar!(
            r#"SELECT id AS "id!: i64" FROM release WHERE id > ?1 AND hidden = 0 AND owned = 1 ORDER BY id LIMIT ?2"#,
            after,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        let next = Keyset::<()>::next_of(&ids, limit);
        Ok(Keyset { items: self.album_rows(&ids).await?, next })
    }

    /// The tracks with an id above `after`, by id (keyset paging, see [`Self::artists_after`]).
    pub async fn tracks_after(&self, after: i64, limit: u32) -> Result<Keyset<TrackRow>> {
        let limit = i64::from(limit);
        let ids = sqlx::query_scalar!(
            r#"SELECT t.id AS "id!: i64" FROM track t JOIN recording rec ON rec.id = t.recording_id
               WHERE t.id > ?1 AND rec.hidden = 0 AND rec.owned = 1 ORDER BY t.id LIMIT ?2"#,
            after,
            limit
        )
        .fetch_all(self.reader())
        .await?;
        let next = Keyset::<()>::next_of(&ids, limit);
        Ok(Keyset { items: self.track_rows(&ids).await?, next })
    }

    /// The file or stream to play for a track, for `user` on `network`: the copy [`served_copy`] picks.
    pub async fn best_source(
        &self,
        id: Id<Track>,
        user: Option<UserId>,
        network: Network,
    ) -> Result<Option<PlaySource>> {
        let mut conn = self.reader().acquire().await?;
        let Some(copy) = served_copy(&mut conn, id, user, network).await? else { return Ok(None) };
        self.copy_source(Id::from_raw(copy)).await
    }

    /// A release's present local audio files in track order, each with the pictures its latest
    /// raw tags list. Embedded cover art is chosen from these (design/COVER-ART.md); a file that
    /// backs several tracks (a CUE image) appears once per track.
    pub async fn release_art_files(&self, id: Id<Release>) -> Result<Vec<ArtFile>> {
        let raw = id.raw();
        let rows = sqlx::query!(
            r#"SELECT d.path AS "dir!: String", f.path AS "path!: String",
                      (SELECT json_extract(ft.tags, '$.pictures') FROM file_tags ft WHERE ft.file_id = f.id
                       ORDER BY ft.seen_at DESC LIMIT 1) AS "pictures: String"
               FROM track t
               JOIN medium m ON m.id = t.medium_id
               JOIN copy c ON c.track_id = t.id AND c.kind = 'local' AND c.status = 'present'
               JOIN file f ON f.id = c.file_id
               JOIN library_dir d ON d.id = f.dir_id
               WHERE t.release_id = ?
               ORDER BY m.position, t.position IS NULL, t.position, c.pick_rank DESC, f.id"#,
            raw
        )
        .fetch_all(self.reader())
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let Ok(at) = FileLoc::read(&r.dir, &r.path) else { continue };
            out.push(ArtFile { at, pictures: r.pictures });
        }
        Ok(out)
    }

    /// One file of a release (its folder is where cover art lives).
    pub async fn release_folder_file(&self, id: Id<Release>) -> Result<Option<FileLoc>> {
        let raw = id.raw();
        let found = sqlx::query!(
            r#"SELECT d.path AS "dir!: String", f.path AS "path!: String"
               FROM copy c JOIN file f ON f.id = c.file_id JOIN library_dir d ON d.id = f.dir_id JOIN track t ON t.id = c.track_id
               WHERE t.release_id = ? ORDER BY f.id LIMIT 1"#,
            raw
        )
        .fetch_optional(self.reader())
        .await?;
        Ok(found.and_then(|r| FileLoc::read(&r.dir, &r.path).ok()))
    }
}

/// The copy a track streams as for `user` on `network` (design/COPY-RULES.md): their song pin
/// (`copy_preference`) when that copy can play, else their copy rules (`copy_rule`, narrowest
/// level first), else the best copy by `copy.pick_rank`. Only playable copies (`copy.playable`) are considered.
/// The decision is [`chorus_domain::copy_rule::resolve`]; this gathers its inputs. Shared by the
/// streams, plays (the copy heard) and copy lists. `None` user: the default pick. A guest is only
/// ever served a stream, never a file of the library (design/GUESTS.md).
pub(crate) async fn served_copy(
    conn: &mut sqlx::SqliteConnection,
    track: Id<Track>,
    user: Option<UserId>,
    network: Network,
) -> Result<Option<i64>> {
    Ok(served_copies(conn, &[track.raw()], user, network).await?.remove(&track.raw()))
}

/// [`served_copy`] for many tracks in three queries (pins, candidate copies, rules), whatever
/// their number: the bulk snapshot's copy lists ask for a page of recordings at once. A track
/// with nothing to play is absent. [`served_copy`] is this with one track, so the two can't drift.
pub(crate) async fn served_copies(
    conn: &mut sqlx::SqliteConnection,
    tracks: &[i64],
    user: Option<UserId>,
    network: Network,
) -> Result<HashMap<i64, i64>> {
    if tracks.is_empty() {
        return Ok(HashMap::new());
    }
    let (list, u) = (id_list(tracks)?, user.map(Id::raw));
    // The pin for a track's edition beats the every-edition pin: the first row per track wins.
    let mut pins: HashMap<i64, i64> = HashMap::new();
    if let Some(u) = u {
        let rows = sqlx::query!(
            r#"SELECT t.id AS "track!: i64", p.copy_id AS "c!: i64"
               FROM json_each(?1) j JOIN track t ON t.id = j.value
               JOIN copy_preference p ON p.user_id = ?2 AND p.recording_id = t.recording_id
                                     AND (p.release_id IS NULL OR p.release_id = t.release_id)
               ORDER BY t.id, p.release_id IS NULL"#,
            list,
            u
        )
        .fetch_all(&mut *conn)
        .await?;
        for r in rows {
            pins.entry(r.track).or_insert(r.c);
        }
    }
    let guest = match u {
        None => false,
        Some(u) => sqlx::query_scalar!(r#"SELECT guest AS "guest!: bool" FROM user WHERE id = ?"#, u)
            .fetch_optional(&mut *conn)
            .await?
            .unwrap_or(false),
    };
    // Each track's playable copies, and its pinned copy (it may be another track's copy of the
    // same recording) when that can play.
    let pairs: Vec<(i64, Option<i64>)> = tracks.iter().map(|t| (*t, pins.get(t).copied())).collect();
    let pairs = serde_json::to_string(&pairs).map_err(|e| StoreError::Db(sqlx::Error::Encode(Box::new(e))))?;
    let rows = sqlx::query!(
        r#"SELECT json_extract(j.value, '$[0]') AS "track!: i64", c.id AS "id!: i64", c.codec AS "codec!: String",
                  c.bitrate_kbps, c.provenance AS "provenance!: String", c.kind AS "kind!: String", c.pick_rank AS "rank!: i64"
           FROM json_each(?1) j
           JOIN copy c ON (c.track_id = json_extract(j.value, '$[0]') OR c.id = json_extract(j.value, '$[1]'))
           WHERE c.playable = 1 AND (?2 = 0 OR c.kind IN ('cached', 'remote'))
           ORDER BY 1, c.id"#,
        pairs,
        guest
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut candidates: HashMap<i64, Vec<Candidate>> = HashMap::new();
    for r in rows {
        candidates.entry(r.track).or_default().push(Candidate {
            id: r.id,
            codec: Codec::parse(&r.codec).ok_or_else(|| corrupt("copy", "codec", &r.codec))?,
            bitrate_kbps: r.bitrate_kbps.and_then(|k| u32::try_from(k).ok()),
            provenance: Provenance::parse(&r.provenance).ok_or_else(|| corrupt("copy", "provenance", &r.provenance))?,
            held: if matches!(r.kind.as_str(), "cached" | "remote") { Held::Streamed } else { Held::Owned },
            rank: r.rank,
        });
    }
    let mut rules = match u {
        None => HashMap::new(),
        Some(u) => copy_rules_for(conn, &list, u).await?,
    };
    let mut out = HashMap::with_capacity(tracks.len());
    for t in tracks {
        let copies = candidates.remove(t).unwrap_or_default();
        let rules = rules.remove(t).unwrap_or_default();
        if let Some(c) = resolve(&copies, pins.get(t).copied(), &rules, network) {
            out.insert(*t, c);
        }
    }
    Ok(out)
}

/// A remote copy's provider, read back.
fn provider_of(provider: Option<String>) -> Result<ProviderId> {
    let text = provider.unwrap_or_default();
    ProviderId::parse(&text).ok_or_else(|| corrupt("copy", "provider", &text))
}

/// A remote copy's stream, read back.
pub(crate) fn stream_of(provider: Option<String>, key: Option<String>) -> Result<StreamRef> {
    let key = key.unwrap_or_default();
    StreamRef::parse(provider_of(provider)?, &key).map_err(|_| corrupt("copy", "provider_ref", &key))
}

fn corrupt(table: &'static str, column: &'static str, value: &str) -> StoreError {
    StoreError::Corrupt { table, column, value: value.to_owned() }
}

/// `user`'s copy rules that reach each track (`tracks`: a JSON id list): its edition, its album,
/// any artist credited on the track, its recording or its edition, and the user's rules for
/// everything. Keyed by track.
async fn copy_rules_for(conn: &mut sqlx::SqliteConnection, tracks: &str, user: i64) -> Result<HashMap<i64, Vec<Rule>>> {
    let rows = sqlx::query!(
        r#"SELECT t.id AS "track!: i64", q.level AS "level!: String", q.network AS "network!: String",
                  q.prefer AS "prefer!: String", q.codec, q.provenance
           FROM json_each(?1) j
           JOIN track t ON t.id = j.value JOIN release rl ON rl.id = t.release_id JOIN recording rc ON rc.id = t.recording_id
           JOIN copy_rule q ON q.user_id = ?2
             AND (q.level = 'all'
               OR (q.level = 'edition' AND q.release_id = t.release_id)
               OR (q.level = 'album' AND q.release_group_id = rl.release_group_id)
               OR (q.level = 'artist' AND q.artist_id IN
                     (SELECT artist_id FROM artist_credit_part WHERE credit_id IN (t.credit_id, rc.credit_id, rl.credit_id))))
           ORDER BY t.id, q.id"#,
        tracks,
        user
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut out: HashMap<i64, Vec<Rule>> = HashMap::new();
    for r in rows {
        let bad = |column: &'static str| corrupt("copy_rule", column, "?");
        let prefer = match r.prefer.as_str() {
            "codec" => Prefer::Codec(r.codec.as_deref().and_then(Codec::parse).ok_or_else(|| bad("codec"))?),
            "lossless" => Prefer::Lossless,
            "smallest" => Prefer::Smallest,
            "provenance" => Prefer::Provenance(
                r.provenance.as_deref().and_then(Provenance::parse).ok_or_else(|| bad("provenance"))?,
            ),
            "stream" => Prefer::Stream,
            other => return Err(corrupt("copy_rule", "prefer", other)),
        };
        out.entry(r.track).or_default().push(Rule {
            level: RuleLevel::parse(&r.level).ok_or_else(|| bad("level"))?,
            network: Network::parse(&r.network).ok_or_else(|| bad("network"))?,
            prefer,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::{DurationMs, UnixMs};

    #[test]
    fn hydrated_rows_come_back_in_selection_order() {
        let rows = vec![(3, "c"), (1, "a"), (2, "b")];
        assert_eq!(in_order(&[2, 9, 3, 1, 2], rows), vec!["b", "c", "a", "b"]);
    }

    /// Each order is its own query now (ids first, then hydration): every one must list every
    /// album exactly once, and in its own order.
    #[tokio::test]
    async fn every_album_order_lists_every_album_once() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        for (artist, album) in [("zola", "Alpha"), ("Abba", "zeta"), ("Mika", "Mid")] {
            let mut f = file(&format!("Sync/{artist}/{album}/01.opus"), "Song", 1, 128);
            f.tags.album = album.into();
            f.tags.artists = vec![TagArtist { name: artist.into(), join: String::new(), mbid: None }];
            f.tags.album_artists = f.tags.artists.clone();
            tx.upsert_local_file(&f, scan).await.unwrap();
        }
        tx.commit().await.unwrap();
        let names = |rows: Vec<AlbumRow>| rows.into_iter().map(|r| r.name).collect::<Vec<_>>();
        let by_name = names(store.albums(AlbumOrder::AlphabeticalByName, Editions::Every, 0, 10).await.unwrap());
        assert_eq!(by_name, ["Alpha", "Mid", "zeta"], "case-insensitive");
        let by_artist = names(store.albums(AlbumOrder::AlphabeticalByArtist, Editions::Every, 0, 10).await.unwrap());
        assert_eq!(by_artist, ["zeta", "Mid", "Alpha"], "Abba, Mika, zola");
        let newest = names(store.albums(AlbumOrder::Newest, Editions::Every, 0, 10).await.unwrap());
        assert_eq!(newest.len(), 3);
        let mut random = names(store.albums(AlbumOrder::Random, Editions::Every, 0, 10).await.unwrap());
        random.sort();
        assert_eq!(random, ["Alpha", "Mid", "zeta"]);
        assert_eq!(
            names(store.albums(AlbumOrder::AlphabeticalByName, Editions::Every, 1, 1).await.unwrap()),
            ["Mid"],
            "paging"
        );
    }

    /// Keyset pages walk every row once in id order even when rows before the cursor are
    /// deleted between pages, where an offset walk skips one (the reason the native API's full
    /// copies page by `after`, CLIENT-CORE.md §Snapshot).
    #[tokio::test]
    async fn keyset_pages_survive_deletes_between_pages() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let mut files = Vec::new();
        for n in 1..=5 {
            let mut f = file(&format!("Sync/{n}.opus"), &format!("Song {n}"), n, 128);
            f.tags.album = format!("Album {n}");
            tx.upsert_local_file(&f, scan).await.unwrap();
            files.push(f);
        }
        tx.commit().await.unwrap();
        let ids = |rows: &[TrackRow]| rows.iter().map(|t| t.id.raw()).collect::<Vec<_>>();
        let all = ids(&store.tracks_after(0, 10).await.unwrap().items);
        assert_eq!(all.len(), 5);
        let first = store.tracks_after(0, 2).await.unwrap();
        assert_eq!((ids(&first.items), first.next), (all[..2].to_vec(), Some(all[1])));
        let offset_first = store.tracks_page(2, 0).await.unwrap();
        assert_eq!(ids(&offset_first), all[..2]);
        // The first file disappears between pages (a rescan without it).
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        for f in &files[1..] {
            tx.upsert_local_file(f, scan).await.unwrap();
        }
        tx.mark_missing(scan).await.unwrap();
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        let offset_second = store.tracks_page(2, 2).await.unwrap();
        assert_eq!(ids(&offset_second), all[3..5], "an offset walk skips the third track");
        let mut walked = ids(&first.items);
        let mut after = first.next;
        while let Some(a) = after {
            let page = store.tracks_after(a, 2).await.unwrap();
            walked.extend(ids(&page.items));
            after = page.next;
        }
        assert_eq!(walked, all, "the keyset walk saw every track (the deleted one before it went)");
        // Albums and artists page the same way; the last page says so.
        let albums = store.albums_after(0, 3).await.unwrap();
        assert_eq!((albums.items.len(), albums.next.is_some()), (3, true));
        let rest = store.albums_after(albums.next.unwrap(), 3).await.unwrap();
        assert_eq!((rest.items.len(), rest.next), (1, None));
        let artists = store.artists_after(0, 500).await.unwrap();
        assert_eq!((artists.items.len(), artists.next), (2, None));
    }

    /// The search index over what the store holds (the store supplies the documents, chorus-search
    /// ranks them), and the number of hits for a query (`None`: no words, so not a search).
    async fn index(store: &Store) -> chorus_search::SearchIndex {
        chorus_search::SearchIndex::build(&store.search_library().await.unwrap(), chorus_search::Weights::default())
    }
    fn hits(idx: &chorus_search::Index, q: &str) -> Option<usize> {
        idx.search(q, 0, 10).map(|p| p.total)
    }

    #[tokio::test]
    async fn accents_are_ignored_both_ways() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let mut f = file("Sync/x.opus", "Lágrima", 1, 128);
        f.tags.artists = vec![TagArtist { name: "Ángel Stanich".into(), join: String::new(), mbid: None }];
        f.tags.album_artists = f.tags.artists.clone();
        tx.upsert_local_file(&f, scan).await.unwrap();
        tx.commit().await.unwrap();
        let idx = index(&store).await;
        assert_eq!(hits(&idx.tracks, "lagrima angel"), Some(1));
        assert_eq!(hits(&idx.artists, "ángel"), Some(1));
        assert_eq!(hits(&idx.artists, "angel"), Some(1));
    }

    use super::*;
    use crate::AlbumOrder;
    use crate::library::{EditionFacts, NewLocalFile, TagArtist, TagFacts};
    use crate::testutil::store;
    use chorus_domain::path::LibPath;

    fn file(path: &str, title: &str, track: u32, bitrate: u32) -> NewLocalFile {
        let a = vec![
            TagArtist { name: "Metric".into(), join: " feat. ".into(), mbid: None },
            TagArtist { name: "Brie Larson".into(), join: String::new(), mbid: None },
        ];
        NewLocalFile {
            path: LibPath::existing(path).unwrap(),
            codec: Codec::Opus,
            size: 10,
            mtime: UnixMs(1),
            duration: Some(DurationMs(180_000)),
            bitrate_kbps: Some(bitrate),
            sample_rate: None,
            channels: None,
            has_lrc: false,
            raw_tags: None,
            tags: TagFacts {
                title: title.into(),
                artists: a.clone(),
                album: "Scott Pilgrim".into(),
                album_artists: a,
                disc: None,
                track: Some(track),
                edition: EditionFacts::dated(2010),
                recording_mbid: None,
                release_mbid: None,
                isrcs: Vec::new(),
                composers: Vec::new(),
                genres: Vec::new(),
            },
        }
    }

    /// Two albums joined into one, by different artists: it stays an album of both.
    #[tokio::test]
    async fn an_album_with_an_edition_of_the_artist_is_theirs() {
        use crate::merge::{Actor, Decision, MergeKind};
        use crate::testutil::{add_file, artist, file};
        let (store, _dir) = store().await;
        for name in ["Ana", "Berta"] {
            let mut song = file(&format!("Sync/{name}/1.opus"), "One", 1, Codec::Opus);
            song.tags.album = format!("By {name}");
            (song.tags.artists, song.tags.album_artists) = (vec![artist(name)], vec![artist(name)]);
            add_file(&store, &song).await;
        }
        let groups: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM release_group ORDER BY id").fetch_all(store.reader()).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let why = Decision::by_hand(&Actor::Scan);
        tx.merge(MergeKind::ReleaseGroup, groups[1], groups[0], &why).await.unwrap();
        tx.commit().await.unwrap();
        for who in store.artists().await.unwrap() {
            let shown = store.albums_by_artist(who.id, Editions::Front).await.unwrap();
            assert_eq!((shown.len(), who.album_count), (1, 1), "{}", who.name);
            let own = store.albums_by_artist(who.id, Editions::Every).await.unwrap();
            assert_eq!(own.iter().map(|a| a.name.clone()).collect::<Vec<_>>(), [format!("By {}", who.name)]);
        }
    }

    #[tokio::test]
    async fn browse_album_tracks_search_and_best_source() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        tx.upsert_local_file(&file("Sync/b.opus", "Black Sheep", 2, 128), scan).await.unwrap();
        tx.upsert_local_file(&file("Sync/a.opus", "Intro", 1, 128), scan).await.unwrap();
        tx.upsert_local_file(&file("Sync/b-hq.opus", "Black Sheep", 2, 256), scan).await.unwrap();
        tx.commit().await.unwrap();

        let albums = store.albums(AlbumOrder::AlphabeticalByName, Editions::Every, 0, 10).await.unwrap();
        assert_eq!(albums.len(), 1);
        let album = &albums[0];
        assert_eq!(album.artist, "Metric feat. Brie Larson"); // derived from ordered parts
        assert_eq!((album.song_count, album.duration_ms), (2, 360_000));

        let tracks = store.album_tracks(album.id).await.unwrap();
        let titles: Vec<_> = tracks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["Intro", "Black Sheep"]); // track order, not insertion order
        assert_eq!(tracks[1].source, RowSource::File { path: "Sync/b-hq.opus".into(), size: 10 }); // the better copy is the one listed

        let best = store.best_source(tracks[1].id, None, Network::Any).await.unwrap().unwrap();
        let PlaySource::File(best) = best else { panic!("a file") };
        assert_eq!(best.at.path().as_path(), std::path::Path::new("Sync/b-hq.opus"));

        let idx = index(&store).await;
        assert_eq!(hits(&idx.tracks, "sheep"), Some(1));
        assert_eq!(hits(&idx.tracks, "brie"), Some(2));
        assert_eq!(hits(&idx.tracks, "100%"), Some(0));
        // Words may come from different fields (artist + title), as prefixes, in any order.
        assert_eq!(hits(&idx.tracks, "sheep metr"), Some(1));
        // Query syntax is plain text: "and"/"not" are words that must match.
        assert_eq!(hits(&idx.tracks, "\"black\" AND NOT* ("), Some(0));
        assert_eq!(hits(&idx.tracks, "!!!"), None); // nothing searchable: callers list instead
        assert_eq!(hits(&idx.albums, "scott"), Some(1));
        assert_eq!(hits(&idx.albums, "larson"), Some(1)); // via the credited artist
        assert_eq!(hits(&idx.artists, "BRI"), Some(1));
        let page = idx.tracks.search("sheep", 0, 10).unwrap();
        assert_eq!(store.track_rows(&page.ids).await.unwrap()[0].title, "Black Sheep");
        assert_eq!(store.tracks_page(10, 0).await.unwrap().len(), 2);
        assert_eq!(store.artists_page(1, 1).await.unwrap()[0].name, "Metric", "paging by name");
        let artists = store.artists().await.unwrap();
        assert_eq!(artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Brie Larson", "Metric"]);
    }

    /// Vinyl numbers have no position: a side's tracks still come in its order, and are shown as
    /// printed, also when only a later read of the file has the number.
    #[tokio::test]
    async fn vinyl_tracks_come_in_the_order_of_their_sides() {
        let (store, _dir) = store().await;
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        for (title, number) in [("Zebra", None), ("Yak", Some("A2")), ("Ant", Some("B1")), ("Bee", Some("A10"))] {
            let mut f = file(&format!("Sync/{title}.opus"), title, 1, 128);
            f.tags.track = None;
            f.tags.edition.number = number.map(str::to_owned);
            tx.upsert_local_file(&f, scan).await.unwrap();
        }
        let mut again = file("Sync/Zebra.opus", "Zebra", 1, 128);
        again.tags.track = None;
        again.tags.edition.number = Some("A1".into());
        tx.upsert_local_file(&again, scan).await.unwrap();
        tx.commit().await.unwrap();
        let album = store.albums(AlbumOrder::AlphabeticalByName, Editions::Every, 0, 10).await.unwrap()[0].id;
        let titles: Vec<_> = store.album_tracks(album).await.unwrap().into_iter().map(|t| t.title).collect();
        assert_eq!(titles, ["Zebra", "Yak", "Bee", "Ant"]);
        let discs = store.edition_media(album, chorus_domain::catalog::HiddenRows::Exclude).await.unwrap();
        let numbers: Vec<_> = discs.iter().flat_map(|m| &m.tracks).map(|t| t.number.as_deref()).collect();
        assert_eq!(numbers, [Some("A1"), Some("A2"), Some("A10"), Some("B1")]);
    }
}
