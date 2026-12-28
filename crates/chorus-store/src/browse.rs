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

use chorus_domain::asset::{Provenance, StreamProvider};
use chorus_domain::audio::{AudioClass, Codec};
use chorus_domain::copy_rule::{Candidate, Held, Network, Prefer, Rule, RuleLevel, resolve};
use chorus_domain::entity::{Artist, Recording, Release, Track};
use chorus_domain::id::{Id, Uid, UserId};
use chorus_domain::loudness::Loudness;
use chorus_domain::path::FileLoc;
use chorus_domain::stream::{ProviderId, StreamRef};
use chorus_domain::time::DurationMs;

use crate::{Result, Store, StoreError};

/// One row of [`Store::artist_rows`].
#[derive(sqlx::FromRow)]
struct ArtistLine {
    id: i64,
    uid: String,
    name: String,
    sorts_as: Option<String>,
    albums: i64,
    pictured: Option<String>,
}

/// An artist with how many releases credit them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistRow {
    pub id: Id<Artist>,
    pub uid: Uid<Artist>,
    pub name: String,
    /// Of a name in another script: the key of what it is sorted by (`sorts_as.rs`). Lists sort by it, and show the
    /// name under its letter.
    pub sorts_as: Option<String>,
    pub album_count: u32,
    /// A fetched portrait is kept for them.
    pub has_image: bool,
    /// Another one whenever the pictures kept of them change: part of the picture's address, so a client
    /// that keeps the old one asks again.
    pub image_mark: Option<String>,
    /// Without a portrait: the edition whose cover stands for them.
    pub cover: Option<Uid<Release>>,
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
    /// Everybody credited, by their main name; empty when there is one.
    pub artists: Vec<(Uid<Artist>, String)>,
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
    /// What plays is marked as explicit [G-307].
    pub explicit: bool,
    pub loudness: Option<Loudness>,
    pub source: RowSource,
    /// The strongest first (at most five).
    pub genres: Vec<String>,
}

impl TrackRow {
    /// The codec and kbit/s its original is sent in: its file's, but a part of a longer file is cut out as FLAC.
    pub fn sent_as(&self) -> (Codec, Option<u32>) {
        /// What a CD takes unpacked, which a FLAC made of a lossy file stays under.
        const CD_KBPS: u32 = 1_411;
        match &self.source {
            RowSource::File { part: true, .. } if self.codec.class() == AudioClass::Lossy => {
                (Codec::Flac, Some(CD_KBPS))
            }
            RowSource::File { part: true, .. } => (Codec::Flac, self.bitrate_kbps),
            RowSource::File { .. } | RowSource::Stream(_) | RowSource::Disc => (self.codec, self.bitrate_kbps),
        }
    }
}

/// What a listed track's best copy is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowSource {
    /// `also`: the provider that has the song too. `part`: the file holds more songs [G-060], so its size and format
    /// aren't what a client gets.
    File {
        path: String,
        size: u64,
        part: bool,
        also: Option<ProviderId>,
    },
    Stream(ProviderId),
    /// Only on a CD that was in a computer's drive: that computer plays it, the server can't.
    Disc,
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
    /// What is sent when nothing is converted. A part of a file is cut out of it, losslessly.
    pub const fn codec(&self) -> Codec {
        match self {
            Self::File(PlayableFile { part: Some(_), .. }) => Codec::Flac,
            Self::File(f) => f.codec,
            Self::Stream(s) => s.codec,
        }
    }

    pub const fn bitrate_kbps(&self) -> Option<u32> {
        match self {
            Self::File(PlayableFile { part: Some(_), .. }) => None,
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
    /// The song is only this part of the file [G-060].
    pub part: Option<PlayedPart>,
}

/// Where a song is in a longer file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlayedPart {
    pub start: DurationMs,
    /// `None`: to the file's end.
    pub end: Option<DurationMs>,
}

impl PlayedPart {
    /// A copy's `segment_start_ms` and `segment_end_ms`; `None`: the whole file.
    pub(crate) fn read(start: Option<i64>, end: Option<i64>) -> Option<Self> {
        let ms = |v: i64| DurationMs(u64::try_from(v).unwrap_or(0));
        start.map(|s| Self { start: ms(s), end: end.map(ms) })
    }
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
pub(crate) fn u64_of(v: i64) -> u64 {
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

    /// Of these tracks, each song once for each album, where it stood first: on the edition with a file of its own
    /// (owner, 2026-12-26: a song of two editions stood in the lists twice).
    pub async fn one_place_each(&self, ids: &[i64]) -> Result<Vec<i64>> {
        let rows: Vec<(i64, i64, i64, bool)> = sqlx::query_as(
            "SELECT t.id, t.recording_id, r.release_group_id,
                    EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.kind = 'local')
             FROM track t JOIN release r ON r.id = t.release_id WHERE t.id IN (SELECT value FROM json_each(?))",
        )
        .bind(id_list(ids)?)
        .fetch_all(self.reader())
        .await?;
        let mut own = HashMap::new();
        for (track, song, album, _) in rows.iter().filter(|r| r.3) {
            own.entry((*song, *album)).or_insert(*track);
        }
        let place: HashMap<i64, (i64, i64)> = rows.iter().map(|r| (r.0, (r.1, r.2))).collect();
        let mut seen = HashSet::new();
        let first = ids.iter().filter_map(|id| Some((*id, *place.get(id)?))).filter(|(_, p)| seen.insert(*p));
        Ok(first.map(|(id, p)| own.get(&p).copied().unwrap_or(id)).collect())
    }

    /// Every artist credited on a release, alphabetically by primary name's sort key (case,
    /// accents and a leading "The" ignored); a name in another script by its reading.
    pub async fn artists(&self) -> Result<Vec<ArtistRow>> {
        self.artists_page(u32::MAX, 0).await
    }

    /// One page of the artists credited on a release, alphabetically by primary name.
    pub async fn artists_page(&self, limit: u32, offset: u32) -> Result<Vec<ArtistRow>> {
        let (limit, offset) = (i64::from(limit), i64::from(offset));
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT a.id FROM artist a JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
               WHERE EXISTS (SELECT 1 FROM artist_credit_part c JOIN release r ON r.credit_id = c.credit_id WHERE c.artist_id = a.id AND r.hidden = 0 AND r.owned = 1)
               ORDER BY ifnull(al.sorts_as, al.sort_key), a.id
               LIMIT ?1 OFFSET ?2",
        )
        .bind(limit)
        .bind(offset)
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
        let rows: Vec<ArtistLine> = sqlx::query_as(
            "SELECT al.artist_id AS id, a.uuid AS uid, al.text AS name, al.sorts_as,
                      (SELECT COUNT(DISTINCT r.release_group_id) FROM artist_credit_part c JOIN release r ON r.credit_id = c.credit_id WHERE c.artist_id = al.artist_id AND r.hidden = 0 AND r.owned = 1) AS albums,
                      (SELECT group_concat(substr(lower(hex(i.image_hash)), 1, 8) || substr(i.source, 1, 2), '') FROM artist_image i WHERE i.artist_id = al.artist_id) AS pictured
               FROM artist_alias al JOIN artist a ON a.id = al.artist_id AND a.hidden = 0
               WHERE al.is_primary = 1 AND al.artist_id IN (SELECT value FROM json_each(?1))",
        )
        .bind(list)
        .fetch_all(self.reader())
        .await?;
        let bare: Vec<i64> = rows.iter().filter(|r| r.pictured.is_none()).map(|r| r.id).collect();
        let mut covers = self.covers_of_artists(&bare).await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let uid = uid_of("artist", r.uid)?;
            out.push((
                r.id,
                ArtistRow {
                    id: Id::from_raw(r.id),
                    uid,
                    name: r.name,
                    sorts_as: r.sorts_as,
                    album_count: u32_of(r.albums),
                    has_image: r.pictured.is_some(),
                    image_mark: r.pictured,
                    cover: covers.remove(&r.id),
                },
            ));
        }
        Ok(in_order(ids, out))
    }

    pub async fn artist(&self, id: Id<Artist>) -> Result<Option<ArtistRow>> {
        Ok(self.artist_rows(&[id.raw()]).await?.into_iter().next())
    }

    pub async fn album(&self, id: Id<Release>) -> Result<Option<AlbumRow>> {
        Ok(self.album_rows(&[id.raw()]).await?.into_iter().next())
    }

    /// Each of `found` with its album's row, by the release `id` says; one whose album is hidden is left out.
    pub(crate) async fn with_albums<T>(&self, found: Vec<T>, id: impl Fn(&T) -> i64) -> Result<Vec<(T, AlbumRow)>> {
        let ids: Vec<i64> = found.iter().map(&id).collect();
        let mut rows: HashMap<i64, AlbumRow> =
            self.album_rows(&ids).await?.into_iter().map(|a| (a.id.raw(), a)).collect();
        Ok(found.into_iter().filter_map(|f| rows.remove(&id(&f)).map(|album| (f, album))).collect())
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
            r#"SELECT r.id AS "id!: i64", r.uuid AS "uid!: String", ra.text AS "name!: String", (SELECT y.year FROM release_year y WHERE y.release_id = r.id) AS "year?: i64", r.created_at AS "created!: i64",
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM artist_credit_part c WHERE c.credit_id = r.credit_id) AS "artist?: String",
                      (SELECT c.artist_id FROM artist_credit_part c WHERE c.credit_id = r.credit_id ORDER BY c.position LIMIT 1) AS "artist_id?: i64",
                      (SELECT a.uuid FROM artist_credit_part c JOIN artist a ON a.id = c.artist_id WHERE c.credit_id = r.credit_id ORDER BY c.position LIMIT 1) AS "artist_uid?: String",
                      (SELECT COUNT(*) FROM track t JOIN recording rec ON rec.id = t.recording_id WHERE t.release_id = r.id AND rec.hidden = 0 AND EXISTS (SELECT 1 FROM track_copy p WHERE p.track_id = t.id AND p.playable = 1)) AS "songs!: i64",
                      (SELECT COALESCE(SUM(rec.duration_ms), 0) FROM track t JOIN recording rec ON rec.id = t.recording_id WHERE t.release_id = r.id AND rec.hidden = 0 AND EXISTS (SELECT 1 FROM track_copy p WHERE p.track_id = t.id AND p.playable = 1)) AS "duration!: i64"
               FROM release r JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               WHERE r.hidden = 0 AND r.id IN (SELECT value FROM json_each(?1))"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        let kept = self.kept_on_albums(&list).await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let (more, longer) = kept.get(&r.id).copied().unwrap_or_default();
            let row = AlbumRow {
                id: Id::from_raw(r.id),
                uid: uid_of("release", r.uid)?,
                name: r.name,
                artist: r.artist.unwrap_or_default(),
                artist_id: r.artist_id.map(Id::from_raw),
                artist_uid: r.artist_uid.map(|u| uid_of("artist", u)).transpose()?,
                year: year_of(r.year),
                song_count: u32_of(r.songs) + more,
                duration_ms: u64_of(r.duration) + longer,
                created_ms: r.created,
                genres: genres.remove(&r.id).unwrap_or_default(),
            };
            out.push((r.id, row));
        }
        Ok(in_order(ids, out))
    }

    /// How many songs whoever asks keeps on each of these albums that only another library has, and how long they are.
    async fn kept_on_albums(&self, albums: &str) -> Result<HashMap<i64, (u32, u64)>> {
        let mut kept: HashMap<i64, (u32, u64)> = HashMap::new();
        if crate::current_library().is_none() {
            return Ok(kept);
        }
        let silent: Vec<i64> = sqlx::query_scalar(
            "SELECT t.id FROM track t JOIN recording rec ON rec.id = t.recording_id AND rec.hidden = 0
             WHERE t.release_id IN (SELECT value FROM json_each(?))
               AND NOT EXISTS (SELECT 1 FROM track_copy p WHERE p.track_id = t.id AND p.playable = 1)",
        )
        .bind(albums)
        .fetch_all(self.reader())
        .await?;
        for t in self.kept_elsewhere(&silent).await? {
            let (songs, long) = kept.entry(t.album_id.raw()).or_default();
            *songs += 1;
            *long += t.duration_ms.unwrap_or(0);
        }
        Ok(kept)
    }

    /// The full rows of these tracks, in the order given (unknown ids are skipped). The one place
    /// the track columns are computed; callers pick ids with a query that can use its index.
    pub async fn track_rows(&self, ids: &[i64]) -> Result<Vec<TrackRow>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let list = id_list(ids)?;
        let mut genres = self.genres_of_tracks(&list).await?;
        let parts = self.parts_of_tracks(&list).await?;
        let mut several = self.artists_of_joint_songs(&list).await?;
        let rows = sqlx::query!(
            r#"SELECT t.id AS "id!: i64", t.uuid AS "uid!: String", t.recording_id AS "recording!: i64", rec.uuid AS "recording_uid!: String", m.position AS "disc!: i64", t.position AS number, ra.text AS "album!: String", r.id AS "album_id!: i64", r.uuid AS "album_uid!: String", (SELECT y.year FROM release_year y WHERE y.release_id = r.id) AS "year?: i64",
                      t.title AS "title!: String", rec.duration_ms,
                      (SELECT group_concat(c.credited_as || c.join_phrase, '' ORDER BY c.position) FROM artist_credit_part c WHERE c.credit_id = t.credit_id) AS "artist?: String",
                      (SELECT c.artist_id FROM artist_credit_part c WHERE c.credit_id = t.credit_id ORDER BY c.position LIMIT 1) AS "artist_id?: i64",
                      (SELECT a.uuid FROM artist_credit_part c JOIN artist a ON a.id = c.artist_id WHERE c.credit_id = t.credit_id ORDER BY c.position LIMIT 1) AS "artist_uid?: String",
                      c.codec AS "codec!: String", c.codec_known AS "codec_known!: i64", c.explicit AS "explicit!: bool", c.bitrate_kbps, c.loudness, c.provider AS "provider?: String", f.size AS "size?: i64", f.path AS "path?: String",
                      (SELECT o.provider FROM copy o WHERE o.recording_id = t.recording_id AND o.kind = 'remote' AND o.playable = 1
                       ORDER BY o.pick_rank DESC, o.id LIMIT 1) AS "streams?: String"
               FROM track t
               JOIN medium m ON m.id = t.medium_id
               JOIN release r ON r.id = t.release_id
               JOIN release_alias ra ON ra.release_id = r.id AND ra.is_primary = 1
               JOIN recording rec ON rec.id = t.recording_id
               JOIN copy c ON c.id = (SELECT c2.id FROM track_copy c2 WHERE c2.track_id = t.id AND (c2.playable = 1 OR c2.kind = 'cd')
                                      ORDER BY c2.kind = 'local' DESC, c2.playable DESC, c2.own DESC, c2.pick_rank DESC, c2.id LIMIT 1)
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
                artists: several.remove(&r.id).unwrap_or_default(),
                album: r.album,
                album_id: Id::from_raw(r.album_id),
                album_uid: uid_of("release", r.album_uid)?,
                disc: Some(u32_of(r.disc)),
                number: r.number.map(u32_of),
                year: year_of(r.year),
                duration_ms: r.duration_ms.map(u64_of),
                codec: codec_of(r.codec)?,
                codec_known: r.codec_known != 0,
                explicit: r.explicit,
                bitrate_kbps: r.bitrate_kbps.map(u32_of),
                loudness: crate::loudness::loudness_of(r.loudness)?,
                source: match (r.path, r.provider) {
                    (Some(path), _) => {
                        let also = r.streams.and_then(|p| ProviderId::parse(&p));
                        let part = parts.get(&r.id).is_some_and(|files| files.contains(&path));
                        RowSource::File { path, size: u64_of(r.size.unwrap_or(0)), part, also }
                    }
                    (None, Some(p)) if p == StreamProvider::Cd.as_str() => RowSource::Disc,
                    (None, provider) => RowSource::Stream(provider_of(provider)?),
                },
                genres: genres.remove(&r.id).unwrap_or_default(),
            };
            out.push((r.id, row));
        }
        Ok(in_order(ids, out))
    }

    /// Everybody credited on those of these tracks that name more than one, in the credit's order.
    async fn artists_of_joint_songs(&self, list: &str) -> Result<HashMap<i64, Vec<(Uid<Artist>, String)>>> {
        let rows: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT t.id, a.uuid, al.text FROM track t
             JOIN artist_credit_part p ON p.credit_id = t.credit_id
             JOIN artist a ON a.id = p.artist_id
             JOIN artist_alias al ON al.artist_id = a.id AND al.is_primary = 1
             WHERE t.id IN (SELECT value FROM json_each(?))
               AND EXISTS (SELECT 1 FROM artist_credit_part o WHERE o.credit_id = t.credit_id AND o.artist_id <> p.artist_id)
             ORDER BY t.id, p.position",
        )
        .bind(list)
        .fetch_all(self.reader())
        .await?;
        let mut out: HashMap<i64, Vec<(Uid<Artist>, String)>> = HashMap::new();
        for (track, artist, name) in rows {
            let artist = uid_of("artist", artist)?;
            let all = out.entry(track).or_default();
            if all.iter().all(|(a, _)| *a != artist) {
                all.push((artist, name));
            }
        }
        Ok(out)
    }

    /// The files holding several songs [G-060] that these tracks' copies are parts of: rare, so asked apart.
    async fn parts_of_tracks(&self, list: &str) -> Result<HashMap<i64, Vec<String>>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT t.id, f.path FROM track t
             JOIN copy c ON c.recording_id = t.recording_id AND c.segment_start_ms IS NOT NULL
             JOIN file f ON f.id = c.file_id
             WHERE t.id IN (SELECT value FROM json_each(?))",
        )
        .bind(list)
        .fetch_all(self.reader())
        .await?;
        let mut out: HashMap<i64, Vec<String>> = HashMap::new();
        for (track, file) in rows {
            out.entry(track).or_default().push(file);
        }
        Ok(out)
    }

    /// A release's tracks in disc/track order, but for those only a computer with its CD can play.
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
        let mut rows = self.rows_to_play(&ids).await?;
        rows.retain(|t| t.source != RowSource::Disc);
        Ok(rows)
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
            r#"SELECT (SELECT t.id FROM track t JOIN track_copy c ON c.track_id = t.id
                       WHERE t.recording_id = r.value AND c.playable = 1
                       ORDER BY c.kind = 'remote',
                                EXISTS (SELECT 1 FROM release_alias n WHERE n.release_id = t.release_id AND n.is_primary = 1
                                        AND lower(n.text) = lower(t.title)),
                                c.own DESC, c.pick_rank DESC, c.id LIMIT 1) AS "track?: i64"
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

    /// One page of every track, by id (what Subsonic clients sync with an empty `search3`). A song's place on an
    /// album that only another library has isn't one of them [G-041]: here it has no copy.
    pub async fn tracks_page(&self, limit: u32, offset: u32) -> Result<Vec<TrackRow>> {
        let (limit, offset) = (i64::from(limit), i64::from(offset));
        let ids = sqlx::query_scalar!(
            r#"SELECT t.id AS "id!: i64" FROM track t JOIN recording rec ON rec.id = t.recording_id
               WHERE rec.hidden = 0 AND rec.owned = 1 AND (t.listed = 1 OR EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id))
               ORDER BY t.id LIMIT ?1 OFFSET ?2"#,
            limit,
            offset
        )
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
               WHERE t.id > ?1 AND rec.hidden = 0 AND rec.owned = 1 AND (t.listed = 1 OR EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id))
               ORDER BY t.id LIMIT ?2"#,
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
        // Given back before the next is taken: when every connection is held by somebody who waits for a second one,
        // the whole server stands still until they give up, 30 s later (2026-12-26).
        let copy = {
            let mut conn = self.reader().acquire().await?;
            served_copy(&mut conn, id, user, network).await?
        };
        let Some(copy) = copy else { return Ok(None) };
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
/// streams, plays (the copy heard) and copy lists. `None` user: the default pick. A file is only ever one
/// of the asker's own library, so a guest is served a stream (design/GUESTS.md).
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
    let pins = match u {
        None => HashMap::new(),
        Some(u) => pins_of(conn, &list, u).await?,
    };
    // A play is written over a connection that sees every library.
    let library = match (crate::own_library::here(), u) {
        (Some(asker), _) => Some(asker.library.raw()),
        (None, Some(u)) => crate::guest::library_kept_to(conn, u).await?,
        (None, None) => None,
    };
    // Each track's playable copies, and its pinned copy (it may be another track's copy of the
    // same recording) when that can play.
    let pairs: Vec<(i64, Option<i64>)> = tracks.iter().map(|t| (*t, pins.get(t).copied())).collect();
    let pairs = serde_json::to_string(&pairs).map_err(|e| StoreError::Db(sqlx::Error::Encode(Box::new(e))))?;
    let rows: Vec<CopyToServe> = sqlx::query_as(
        "SELECT json_extract(j.value, '$[0]') AS track, c.id, c.codec, c.bitrate_kbps, c.provenance, c.kind, c.pick_rank AS rank,
                (c.track_id = t.id OR c.id IS json_extract(j.value, '$[1]')) IS TRUE AS own
           FROM json_each(?1) j JOIN track t ON t.id = json_extract(j.value, '$[0]')
           JOIN copy c ON c.recording_id = t.recording_id
          WHERE c.playable = 1
            AND (?2 IS NULL OR c.kind IN ('cached', 'remote')
                 OR EXISTS (SELECT 1 FROM file f JOIN library_dir d ON d.id = f.dir_id WHERE f.id = c.file_id AND d.library_id = ?2))
          ORDER BY 1, c.id",
    )
    .bind(pairs)
    .bind(library)
    .fetch_all(&mut *conn)
    .await?;
    let by_itself = plays_its_own(rows.iter().map(|r| (r.track, r.own, r.kind == "local")));
    let mut candidates: HashMap<i64, Vec<Candidate>> = HashMap::new();
    for r in rows.iter().filter(|r| r.own || !by_itself.contains(&r.track)) {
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

/// A copy that may play, for one of the tracks asked about.
#[derive(sqlx::FromRow)]
struct CopyToServe {
    track: i64,
    id: i64,
    codec: String,
    bitrate_kbps: Option<i64>,
    provenance: String,
    kind: String,
    rank: i64,
    /// Found on the track, or pinned for it.
    own: bool,
}

/// The tracks that play only what was found on them, from every copy as (track, found on it, a file here): those with
/// a file of their own, or with a stream of their own when no file of the song is here. The rest play any copy of it.
fn plays_its_own(copies: impl Iterator<Item = (i64, bool, bool)>) -> HashSet<i64> {
    let (mut own, mut own_file, mut other_file) = (HashSet::new(), HashSet::new(), HashSet::new());
    for (track, found_on_it, file) in copies {
        if found_on_it {
            own.insert(track);
        }
        match (found_on_it, file) {
            (true, true) => own_file.insert(track),
            (false, true) => other_file.insert(track),
            (_, false) => false,
        };
    }
    own.retain(|t| own_file.contains(t) || !other_file.contains(t));
    own
}

/// The copy `user` pinned for each track (`tracks`: a JSON id list) that has one.
async fn pins_of(conn: &mut sqlx::SqliteConnection, tracks: &str, user: i64) -> Result<HashMap<i64, i64>> {
    let rows = sqlx::query!(
        r#"SELECT t.id AS "track!: i64", p.copy_id AS "c!: i64"
           FROM json_each(?1) j JOIN track t ON t.id = j.value
           JOIN copy_preference p ON p.user_id = ?2 AND p.recording_id = t.recording_id
                                 AND (p.release_id IS NULL OR p.release_id = t.release_id)
           ORDER BY t.id, p.release_id IS NULL"#,
        tracks,
        user
    )
    .fetch_all(&mut *conn)
    .await?;
    // The pin for a track's edition beats the every-edition pin: the first row per track wins.
    let mut pins = HashMap::new();
    for r in rows {
        pins.entry(r.track).or_insert(r.c);
    }
    Ok(pins)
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
mod tests;
