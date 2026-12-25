//! What the library knows about a release, as a question for the sources (METADATA.md §6.4), and
//! which releases are still to be asked about.

use std::collections::{BTreeSet, HashMap};

use chorus_domain::entity::{Release, Track};
use chorus_domain::id::{ArtistUid, Id};
use chorus_domain::key::NameKey;
use chorus_domain::release::PartialDate;
use chorus_domain::time::UnixMs;
use chorus_metadata::lookup::Query;
use chorus_metadata::model::{Facts, RecordKind, Source};
use chorus_metadata::normal::Length;

use crate::reach::Reached;
use crate::{Result, Store, StoreError, WriteTx};

/// One of our releases as a [`Query`], with the rows its parts come from.
#[derive(Debug, Clone, PartialEq)]
pub struct ReleaseFacts {
    pub release: i64,
    pub group: i64,
    pub query: Query,
    /// The recording of each of `query.tracks`.
    pub recordings: Vec<i64>,
    /// The artists of the release's credit: row id and the name printed.
    pub artists: Vec<(i64, String)>,
}

/// A release found by its artist's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedRelease {
    pub id: Id<Release>,
    pub title: String,
    /// A person hid it, or every song of it.
    pub hidden: bool,
}

/// A release a source should be asked about, and the key its answer is kept under (it changes
/// when the release gains or loses tracks).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseToAsk {
    pub release: i64,
    pub key: String,
}

/// A recording a source should be asked about (as [`ReleaseToAsk`]; the key follows its ISRC).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingToAsk {
    pub recording: i64,
    pub key: String,
}

fn corrupt(column: &'static str, value: String) -> StoreError {
    StoreError::Corrupt { table: "release", column, value }
}

impl WriteTx {
    /// The release a track is on, and its title.
    pub async fn release_of_track(&mut self, track: Id<Track>) -> Result<(Id<Release>, String)> {
        let track = track.raw();
        let r = sqlx::query!(
            r#"SELECT t.release_id AS "release!: i64", a.text AS "title!: String" FROM track t
               JOIN release_alias a ON a.release_id = t.release_id AND a.is_primary = 1 WHERE t.id = ?"#,
            track
        )
        .fetch_one(self.conn())
        .await?;
        Ok((Id::from_raw(r.release), r.title))
    }
}

impl Store {
    /// Releases `source` was never asked about, or whose miss is due again: those whose tags
    /// carry an MBID first (sure answers, one request each). A MusicBrainz question still open from
    /// an older rule set is asked again before anything else: better rules may decide it. So is a release whose edition
    /// a person has told since: its album and its songs follow from that record. One missed while its artist wasn't
    /// known there is due once the artist is.
    pub async fn releases_to_ask(&self, source: Source, now: UnixMs, limit: u32) -> Result<Vec<ReleaseToAsk>> {
        self.releases_due(source, now, limit, None).await
    }

    /// One release, if it is due.
    pub async fn release_to_ask(
        &self,
        source: Source,
        now: UnixMs,
        release: Id<Release>,
    ) -> Result<Option<ReleaseToAsk>> {
        Ok(self.releases_due(source, now, 1, Some(release.raw())).await?.pop())
    }

    async fn releases_due(
        &self,
        source: Source,
        now: UnixMs,
        limit: u32,
        only: Option<i64>,
    ) -> Result<Vec<ReleaseToAsk>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT q.id, q.key FROM (
                 SELECT r.id, r.mbid, r.credit_id,
                   ?1 = 'musicbrainz' AND EXISTS (SELECT 1 FROM review_item i WHERE i.kind = 'match_mb' AND i.state = 'open'
                     AND i.scorer IS NOT ?5 AND i.subjects = json_array(r.uuid)) AS stale,
                   'release:' || r.uuid || ':' || COUNT(t.id) || ':' || MAX(t.id) AS key
                 FROM release r JOIN track t ON t.release_id = r.id
                 WHERE r.hidden = 0 AND (?4 IS NULL OR r.id = ?4) GROUP BY r.id) q
               LEFT JOIN lookup_cache c ON c.source = ?1 AND c.query_key = q.key
               WHERE c.query_key IS NULL OR c.check_again_at <= ?2 OR q.stale OR {}
                  OR EXISTS (SELECT 1 FROM source_link l WHERE l.release_id = q.id AND l.source = ?1 AND l.state = 'linked'
                               AND l.method = 'user' AND l.decided_at >= c.looked_up_at)
               ORDER BY q.stale DESC, q.mbid IS NULL, q.id LIMIT ?3",
            crate::learnt_ids::artist_known_since()
        )))
        .bind(source.as_str())
        .bind(now.0)
        .bind(i64::from(limit))
        .bind(only)
        .bind(chorus_metadata::rules::RULE_SET)
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|(release, key)| ReleaseToAsk { release, key }).collect())
    }

    /// The releases an artist of this name is credited on: those in sight first, then owned ones. Only those whoever
    /// asks may be told of ([`crate::reach`]).
    pub async fn releases_of_name(&self, artist: &NameKey) -> Result<Vec<NamedRelease>> {
        let artist = artist.as_str();
        let rows = sqlx::query!(
            r#"SELECT r.id AS "id!: i64", t.text AS "title!: String", r.hidden AS "hidden!: bool"
               FROM release r JOIN release_alias t ON t.release_id = r.id AND t.is_primary = 1
               WHERE r.credit_id IN (
                 SELECT p.credit_id FROM artist_alias a JOIN artist_credit_part p ON p.artist_id = a.artist_id WHERE a.key = ?)
               ORDER BY r.hidden, r.owned DESC, r.id"#,
            artist
        )
        .fetch_all(self.reader())
        .await?;
        let told = self.told_of(Reached::Release, rows.iter().map(|r| r.id).collect()).await?;
        Ok(rows
            .into_iter()
            .filter(|r| told.contains(&r.id))
            .map(|r| NamedRelease { id: Id::from_raw(r.id), title: r.title, hidden: r.hidden })
            .collect())
    }

    /// The romanised name a source or a person gave the artist of this name.
    pub async fn romanised_artist(&self, name: &NameKey) -> Result<Option<String>> {
        let name = name.as_str();
        Ok(sqlx::query_scalar!(
            "SELECT text FROM artist_alias WHERE kind = 'romanised'
               AND artist_id IN (SELECT artist_id FROM artist_alias WHERE key = ?) ORDER BY is_primary DESC, text LIMIT 1",
            name
        )
        .fetch_optional(self.reader())
        .await?)
    }

    /// The artist of this name, the one with most here when several share it. Only one whoever asks may be told of.
    pub async fn artist_of_name(&self, name: &NameKey) -> Result<Option<ArtistUid>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT ar.id, ar.uuid FROM artist ar
             WHERE ar.id IN (SELECT artist_id FROM artist_alias WHERE key = ?)
             ORDER BY (SELECT COUNT(*) FROM artist_credit_part p JOIN release r ON r.credit_id = p.credit_id
                       WHERE p.artist_id = ar.id AND r.owned = 1) DESC, ar.id",
        )
        .bind(name.as_str())
        .fetch_all(self.reader())
        .await?;
        let told = self.told_of(Reached::Artist, rows.iter().map(|(id, _)| *id).collect()).await?;
        let uuid = rows.into_iter().find(|(id, _)| told.contains(id)).map(|(_, uuid)| uuid);
        uuid.map(|u| {
            ArtistUid::parse(&u).map_err(|_| StoreError::Corrupt { table: "artist", column: "uuid", value: u })
        })
        .transpose()
    }

    /// How many songs of each of these releases are here as files; one with none is absent.
    pub async fn files_held(&self, releases: &[Id<Release>]) -> Result<HashMap<Id<Release>, u32>> {
        let ids: Vec<i64> = releases.iter().map(|r| r.raw()).collect();
        let list = crate::browse::id_list(&ids)?;
        let rows = sqlx::query!(
            r#"SELECT t.release_id AS "release!: i64", COUNT(DISTINCT t.id) AS "n!: i64"
               FROM track t JOIN recording r ON r.id = t.recording_id AND r.hidden = 0
               JOIN copy c ON c.track_id = t.id AND c.kind = 'local' AND c.status = 'present'
               WHERE t.release_id IN (SELECT value FROM json_each(?)) GROUP BY t.release_id"#,
            list
        )
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|r| (Id::from_raw(r.release), crate::browse::u32_of(r.n))).collect())
    }

    /// One release as a question.
    pub async fn release_facts(&self, release: i64) -> Result<Option<ReleaseFacts>> {
        let Some(r) = sqlx::query!(
            r#"SELECT r.release_group_id AS "grp!: i64", r.mbid, r.barcode, r.date_year, r.date_month, r.date_day,
                      a.text AS "title!: String",
                      NOT EXISTS (SELECT 1 FROM track t JOIN copy c ON c.recording_id = t.recording_id
                                  WHERE t.release_id = r.id AND c.kind <> 'remote') AS "streamed!: bool",
                      (SELECT json_group_array(json_array(p.artist_id, p.credited_as, p.join_phrase) ORDER BY p.position)
                         FROM artist_credit_part p WHERE p.credit_id = r.credit_id) AS "credit!: String"
               FROM release r JOIN release_alias a ON a.release_id = r.id AND a.is_primary = 1 WHERE r.id = ?"#,
            release
        )
        .fetch_optional(self.reader())
        .await?
        else {
            return Ok(None);
        };
        let credit = Credit::read(&r.credit)?;
        let date = match (r.date_year, r.date_month, r.date_day) {
            (Some(y), Some(m), Some(d)) => PartialDate::parse(&format!("{y:04}-{m:02}-{d:02}")),
            (Some(y), Some(m), None) => PartialDate::parse(&format!("{y:04}-{m:02}")),
            (Some(y), ..) => PartialDate::parse(&format!("{y:04}")),
            (None, ..) => None,
        };
        let (tracks, recordings) = self.release_track_facts(release).await?;
        let facts = Facts {
            title: Some(r.title),
            credit: Some(credit.printed),
            artists: credit.artists.iter().map(|(_, name)| name.clone()).collect(),
            artist_mbids: self.artist_mbids(credit.artists.iter().map(|(id, _)| *id)).await?,
            mbid: r.mbid,
            barcode: r.barcode,
            date,
            // Streamed songs are the ones somebody came across, not the album.
            track_count: u32::try_from(tracks.len()).ok().filter(|_| !r.streamed),
            ..Facts::default()
        };
        let query = Query { kind: RecordKind::Release, facts, tracks, partial: r.streamed };
        Ok(Some(ReleaseFacts { release, group: r.grp, query, recordings, artists: credit.artists }))
    }

    /// The catalogue's tracks that songs of this release are, those found by their own ISRC first: a few tell enough.
    /// None that rests on an id a match told.
    pub async fn catalogue_tracks_on(&self, release: i64) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT l.external_id FROM track t JOIN source_link l ON l.recording_id = t.recording_id
              WHERE t.release_id = ? AND +l.source = 'catalogue' AND l.kind = 'track' AND l.state = 'linked'
                AND l.features ->> '$.told' IS NULL
              ORDER BY l.method = 'isrc' DESC, l.id LIMIT 5",
        )
        .bind(release)
        .fetch_all(self.reader())
        .await?)
    }

    /// Songs `source` was never asked about, whose miss is due again, or of which a match tells a new id since
    /// (`learnt_ids::told_since`).
    pub async fn recordings_to_ask(&self, source: Source, now: UnixMs, limit: u32) -> Result<Vec<RecordingToAsk>> {
        self.songs_due(source, now, limit, "", "q.id").await
    }

    /// Songs no MusicBrainz recording was found for that are due like [`Self::recordings_to_ask`]; those with a file
    /// here first. Their albums' lists come before this ([`Self::releases_to_ask`]).
    pub async fn songs_to_match(&self, source: Source, now: UnixMs, limit: u32) -> Result<Vec<RecordingToAsk>> {
        const UNMATCHED: &str = "AND r.mbid IS NULL
            AND NOT EXISTS (SELECT 1 FROM source_link l WHERE l.recording_id = r.id AND l.source = ?1
                              AND l.kind = 'recording' AND l.state = 'linked')";
        self.songs_due(source, now, limit, UNMATCHED, "q.owned DESC, q.id").await
    }

    async fn songs_due(
        &self,
        source: Source,
        now: UnixMs,
        limit: u32,
        only: &str,
        order: &str,
    ) -> Result<Vec<RecordingToAsk>> {
        let rows: Vec<(i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT q.id, q.key
               FROM (SELECT id, owned, credit_id, 'recording:' || uuid || ':' || ifnull(isrc, '') AS key FROM recording r
                     WHERE r.hidden = 0 {only}) q
               LEFT JOIN lookup_cache c ON c.source = ?1 AND c.query_key = q.key
              WHERE c.query_key IS NULL OR c.check_again_at <= ?2 OR {} OR {}
              ORDER BY {order} LIMIT ?3",
            crate::learnt_ids::told_since(),
            crate::learnt_ids::artist_known_since()
        )))
        .bind(source.as_str())
        .bind(now.0)
        .bind(i64::from(limit))
        .fetch_all(self.reader())
        .await?;
        Ok(rows.into_iter().map(|(recording, key)| RecordingToAsk { recording, key }).collect())
    }

    /// Whom a song is credited to: each artist's row and the name printed.
    pub async fn credited_on(&self, recording: i64) -> Result<Vec<(i64, String)>> {
        Ok(sqlx::query_as(
            "SELECT p.artist_id, p.credited_as FROM recording r JOIN artist_credit_part p ON p.credit_id = r.credit_id
             WHERE r.id = ? ORDER BY p.position",
        )
        .bind(recording)
        .fetch_all(self.reader())
        .await?)
    }

    /// The ISRCs of the catalogue's record of this song, while it is linked. Not of one that an ISRC a match told
    /// found: that is no surer than the match ([`Self::ids_told`]).
    pub async fn catalogue_isrcs(&self, recording: i64) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT c.value FROM claim c
             WHERE c.recording_id = ?1 AND c.field = 'isrc' AND c.source = 'catalogue' AND c.superseded_at IS NULL
               AND EXISTS (SELECT 1 FROM source_link l WHERE l.recording_id = ?1 AND l.source = 'catalogue'
                             AND l.state = 'linked' AND l.features ->> '$.told' IS NULL)
             ORDER BY c.value",
        )
        .bind(recording)
        .fetch_all(self.reader())
        .await?)
    }

    /// One song as a question. `release_title` is the album that says "remastered", if one does:
    /// the merge rule reads that word from any of them.
    pub async fn recording_facts_of(&self, recording: i64) -> Result<Option<Facts>> {
        let Some(release) = sqlx::query_scalar!(
            r#"SELECT t.release_id AS "r!: i64" FROM track t JOIN release_alias a ON a.release_id = t.release_id AND a.is_primary = 1
               WHERE t.recording_id = ? ORDER BY a.text LIKE '%remaster%' DESC, t.id LIMIT 1"#,
            recording
        )
        .fetch_optional(self.reader())
        .await?
        else {
            return Ok(None);
        };
        let (tracks, recordings) = self.release_track_facts(release).await?;
        let at = recordings.iter().position(|r| *r == recording);
        let Some(mut facts) = at.and_then(|i| tracks.into_iter().nth(i)) else { return Ok(None) };
        facts.release_title =
            sqlx::query_scalar!("SELECT text FROM release_alias WHERE release_id = ? AND is_primary = 1", release)
                .fetch_optional(self.reader())
                .await?;
        facts.artist_mbids =
            self.artist_mbids(self.credited_on(recording).await?.into_iter().map(|(id, _)| id)).await?;
        Ok(Some(facts))
    }

    /// The MusicBrainz ids known of these artists, by their files' tags or by a match.
    async fn artist_mbids(&self, artists: impl Iterator<Item = i64>) -> Result<Vec<String>> {
        let ids = crate::browse::id_list(&artists.collect::<Vec<_>>())?;
        Ok(sqlx::query_scalar(
            "SELECT mbid FROM artist WHERE id IN (SELECT value FROM json_each(?1)) AND mbid IS NOT NULL
             UNION
             SELECT external_id FROM source_link WHERE artist_id IN (SELECT value FROM json_each(?1))
                AND source = 'musicbrainz' AND kind = 'artist' AND state = 'linked'",
        )
        .bind(ids)
        .fetch_all(self.reader())
        .await?)
    }

    async fn release_track_facts(&self, release: i64) -> Result<(Vec<Facts>, Vec<i64>)> {
        let rows = sqlx::query!(
            r#"SELECT t.title, t.recording_id AS "recording!: i64", m.position AS "disc!: i64", t.position,
                      rec.mbid, rec.isrc, rec.duration_ms,
                      (SELECT json_group_array(value) FROM external_id x
                         WHERE x.recording_id = rec.id AND x.namespace = 'isrc') AS "isrcs!: String",
                      (SELECT json_group_array(json_array(p.artist_id, p.credited_as, p.join_phrase) ORDER BY p.position)
                         FROM artist_credit_part p WHERE p.credit_id = t.credit_id) AS "credit!: String"
               FROM track t JOIN medium m ON m.id = t.medium_id JOIN recording rec ON rec.id = t.recording_id
               WHERE t.release_id = ? ORDER BY m.position, t.position IS NULL, t.position, t.id"#,
            release
        )
        .fetch_all(self.reader())
        .await?;
        let mut facts = Vec::with_capacity(rows.len());
        let mut recordings = Vec::with_capacity(rows.len());
        for r in rows {
            let credit = Credit::read(&r.credit)?;
            let more: Vec<String> = serde_json::from_str(&r.isrcs).map_err(|_| corrupt("isrc", r.isrcs))?;
            let isrcs: BTreeSet<String> = r.isrc.into_iter().chain(more).collect();
            recordings.push(r.recording);
            facts.push(Facts {
                title: Some(r.title),
                credit: Some(credit.printed),
                artists: credit.artists.into_iter().map(|(_, name)| name).collect(),
                mbid: r.mbid,
                isrcs: isrcs.into_iter().collect(),
                length: r.duration_ms.and_then(|d| u64::try_from(d).ok()).map(Length::millis),
                disc: u32::try_from(r.disc).ok(),
                track_position: r.position.and_then(|p| u32::try_from(p).ok()),
                ..Facts::default()
            });
        }
        Ok((facts, recordings))
    }
}

/// A credit read from `[[artist id, credited as, join phrase], …]`.
struct Credit {
    printed: String,
    artists: Vec<(i64, String)>,
}

impl Credit {
    fn read(json: &str) -> Result<Self> {
        let parts: Vec<(i64, String, String)> =
            serde_json::from_str(json).map_err(|_| corrupt("credit_id", json.to_owned()))?;
        let printed = parts.iter().flat_map(|(_, name, join)| [name.as_str(), join.as_str()]).collect();
        Ok(Self { printed, artists: parts.into_iter().map(|(id, name, _)| (id, name)).collect() })
    }
}
