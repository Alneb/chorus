//! Albums' whole track lists, kept after one look-up (`album_list`), and the numbers read from them.
//!
//! * A song without a number gets the list's when it is surely that song: the same title and version,
//!   and lengths that agree. The list must be of the same edition: every numbered song here that it
//!   has must stand in the same place. A place somebody has is never given again, and a number that is
//!   there is never changed.
//! * A stream with the title of a numbered song beside it is another recording of it, not another
//!   song of the album: it gets its own single.
//! * Streams of another album of the same artist and name that stand on ours (a song of theirs at a place
//!   a file of another title holds) leave for a release of their own, when the list lacks them. A new
//!   stream of such an album never comes onto ours ([`WriteTx::release_of_stream`]).
//! * All are one undoable event for each album. Files' tags aren't touched.

use std::collections::{BTreeSet, HashSet};

use chorus_domain::change::{Change, Op};
use chorus_domain::entity::{Recording, Release};
use chorus_domain::id::Id;
use chorus_domain::release::PrimaryType;
use chorus_domain::time::UnixMs;
use chorus_metadata::model::Facts;
use chorus_metadata::normal::{Length, Title};
use chorus_metadata::rules::release::{TrackFit, align};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::library::{AlbumFrom, EditionFacts, TagArtist, TagFacts};
use crate::merge::{Actor, Decision, Step};
use crate::{Result, Store, WriteTx};

/// One release may be cut a little differently at a provider.
const SAME_SONG_MS: u64 = 3000;
/// After the key of an album of ours: the streamed album with its artist and name, but other songs.
const NAMESAKE: &str = "\u{1f}other";
const DAY_MS: i64 = 24 * 3_600_000;

/// A song of an album's list.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ListedSong {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<u32>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub isrcs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mbid: Option<String>,
    /// `provider:key` of its stream, when a provider listed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
}

impl ListedSong {
    fn facts(&self) -> Facts {
        Facts {
            title: Some(self.title.clone()),
            artists: self.artists.clone(),
            length: self.ms.map(Length::millis),
            isrcs: self.isrcs.clone(),
            mbid: self.mbid.clone(),
            disc: self.disc,
            track_position: self.number,
            ..Facts::default()
        }
    }
}

/// What is kept of an album's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumList {
    /// `musicbrainz`, `catalogue`, `ytmusic`… and the album's id there; `None`: nobody knew it.
    pub from: Option<(String, String)>,
    pub songs: Vec<ListedSong>,
    /// The songs here changed since, or a miss is due again.
    pub stale: bool,
}

/// What [`WriteTx::number_from_list`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Numbered {
    pub numbered: u32,
    /// Streams that left the album for a single of their own.
    pub moved: u32,
    /// Songs still without a number.
    pub unknown: u32,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    recording: i64,
    medium: i64,
    disc: i64,
    position: Option<i64>,
    number: Option<String>,
    title: String,
    ms: Option<i64>,
    mbid: Option<String>,
    isrc: Option<String>,
    credit: i64,
    artist: Option<i64>,
    /// No file, and nobody corrected it by hand.
    loose: bool,
    filed: bool,
}

impl Row {
    fn is_numbered(&self) -> bool {
        self.position.is_some() || self.number.is_some()
    }

    fn millis(&self) -> Option<u64> {
        self.ms.and_then(|ms| u64::try_from(ms).ok()).filter(|ms| *ms > 0)
    }

    fn facts(&self) -> Facts {
        Facts {
            title: Some(self.title.clone()),
            length: self.millis().map(Length::millis),
            mbid: self.mbid.clone(),
            isrcs: self.isrc.iter().cloned().collect(),
            disc: self.position.and_then(|_| u32::try_from(self.disc).ok()),
            track_position: self.position.and_then(|p| u32::try_from(p).ok()),
            ..Facts::default()
        }
    }
}

fn same_title(a: &str, b: &str) -> bool {
    let (a, b) = (Title::parse(a), Title::parse(b));
    a.core_key() == b.core_key() && a.version() == b.version()
}

fn one(key: &str, value: impl Into<Value>) -> Map<String, Value> {
    [(key.to_owned(), value.into())].into_iter().collect()
}

fn audited(sql: String) -> sqlx::AssertSqlSafe<String> {
    sqlx::AssertSqlSafe(sql)
}

/// The songs of a release, as a text that changes with them.
const SONGS_KEY: &str = "(SELECT COUNT(*) || ':' || ifnull(MAX(k.id), 0) FROM track k WHERE k.release_id = ";

impl Store {
    pub async fn album_list(&self, release: Id<Release>, now: UnixMs) -> Result<Option<AlbumList>> {
        type Row = (Option<String>, Option<String>, Option<String>, bool);
        let sql = format!(
            "SELECT source, album, songs, asked_with <> {SONGS_KEY} album_list.release_id) AND songs IS NULL
                 OR ifnull(check_again_at <= ?, 0) FROM album_list WHERE release_id = ?"
        );
        let row: Option<Row> =
            sqlx::query_as(audited(sql)).bind(now.0).bind(release.raw()).fetch_optional(self.reader()).await?;
        Ok(row.map(|(source, album, songs, stale)| AlbumList {
            from: source.zip(album),
            songs: songs.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default(),
            stale,
        }))
    }

    /// Albums in sight with songs whose number isn't known, their list never asked for (or due again),
    /// or never read for the songs they have now: those of the library first.
    pub async fn releases_to_number(&self, now: UnixMs, limit: u32) -> Result<Vec<Id<Release>>> {
        let sql = format!(
            "SELECT r.id FROM release r LEFT JOIN album_list l ON l.release_id = r.id
             WHERE r.hidden = 0
               AND (EXISTS (SELECT 1 FROM track t WHERE t.release_id = r.id AND t.position IS NULL AND t.number IS NULL)
                 OR r.owned = 1 AND EXISTS (SELECT 1 FROM track t JOIN track o ON o.medium_id = t.medium_id AND o.position = t.position AND o.title <> t.title
                      WHERE t.release_id = r.id AND EXISTS (SELECT 1 FROM copy c WHERE c.track_id = o.id AND c.kind <> 'remote')
                        AND NOT EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.kind <> 'remote')))
               AND (SELECT COUNT(*) FROM track t WHERE t.release_id = r.id) > 1
               AND (l.release_id IS NULL OR l.check_again_at <= ? OR l.numbered_with IS NOT {SONGS_KEY} r.id))
             ORDER BY r.owned DESC, l.release_id IS NOT NULL, r.id LIMIT ?"
        );
        let ids: Vec<i64> =
            sqlx::query_scalar(audited(sql)).bind(now.0).bind(i64::from(limit)).fetch_all(self.reader()).await?;
        Ok(ids.into_iter().map(Id::from_raw).collect())
    }
}

impl WriteTx {
    /// Keep an album's list; `None`: nobody knew it, asked again after a week, then two, up to eight.
    pub async fn put_album_list(
        &mut self,
        release: Id<Release>,
        list: Option<(&str, &str, &[ListedSong])>,
    ) -> Result<()> {
        let songs = list.map(|l| serde_json::to_string(l.2)).transpose();
        let songs = songs.map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
        let sql = format!(
            "INSERT INTO album_list (release_id, source, album, songs, asked_with, misses, looked_up_at, check_again_at)
             VALUES (?1, ?2, ?3, ?4, {SONGS_KEY} ?1), ?5, ?6, CASE WHEN ?5 = 0 THEN NULL ELSE ?6 + ?7 END)
             ON CONFLICT (release_id) DO UPDATE SET source = excluded.source, album = excluded.album, songs = excluded.songs,
               asked_with = excluded.asked_with, numbered_with = NULL, looked_up_at = excluded.looked_up_at,
               misses = CASE WHEN ?5 = 0 THEN 0 ELSE album_list.misses + 1 END,
               check_again_at = CASE WHEN ?5 = 0 THEN NULL ELSE ?6 + (?7 << min(album_list.misses, 3)) END"
        );
        sqlx::query(audited(sql))
            .bind(release.raw())
            .bind(list.map(|l| l.0))
            .bind(list.map(|l| l.1))
            .bind(songs)
            .bind(i64::from(list.is_none()))
            .bind(self.now().0)
            .bind(7 * DAY_MS)
            .execute(self.conn())
            .await?;
        Ok(())
    }

    /// Give the songs of `release` that have no number the one its kept list says, and send away the
    /// streams that stand on it a second time (module docs).
    pub async fn number_from_list(&mut self, release: Id<Release>) -> Result<Numbered> {
        let raw = release.raw();
        let rows = self.rows_to_number(raw).await?;
        let mut done = Numbered::default();
        if rows.iter().all(Row::is_numbered) && !rows.iter().any(|r| r.loose && held(&rows, r).is_some()) {
            return Ok(done);
        }
        let kept: Option<(Option<String>, Option<String>)> =
            sqlx::query_as("SELECT source, songs FROM album_list WHERE release_id = ?")
                .bind(raw)
                .fetch_optional(self.conn())
                .await?;
        let mut steps = Vec::new();
        let discs: BTreeSet<i64> = rows.iter().map(|r| r.medium).collect();
        let list: Vec<ListedSong> =
            kept.as_ref().and_then(|k| k.1.as_deref()).and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
        let mut gone = self.doubles_off(&rows, &mut steps).await?;
        let strangers = self.strangers_off(release, &rows, &list, &mut steps).await?;
        let another = strangers.len();
        gone.extend(strangers);
        done.moved = u32::try_from(gone.len()).unwrap_or(u32::MAX);
        let rows: Vec<Row> = rows.into_iter().filter(|r| !gone.contains(&r.id)).collect();
        for (row, disc, position) in places(&rows, &list) {
            let medium =
                if i64::from(disc) == row.disc { row.medium } else { self.disc_of(raw, disc, &mut steps).await? };
            let mut before = one("position", Value::Null);
            before.insert("number".into(), Value::Null);
            before.insert("medium_id".into(), json!(row.medium));
            steps.push(Step::Updated { table: "track".into(), key: one("id", row.id), before });
            sqlx::query("UPDATE track SET position = ?, number = ?, medium_id = ? WHERE id = ?")
                .bind(i64::from(position))
                .bind(position.to_string())
                .bind(medium)
                .bind(row.id)
                .execute(self.conn())
                .await?;
            done.numbered += 1;
        }
        for disc in discs {
            self.drop_empty_disc(disc, &mut steps).await?;
        }
        let bare = rows.iter().filter(|r| !r.is_numbered()).count();
        done.unknown = u32::try_from(bare).unwrap_or(u32::MAX).saturating_sub(done.numbered);
        if !steps.is_empty() {
            let why =
                Decision { actor: Actor::Auto, evidence: Vec::new(), confidence: None, scorer: None, features: None };
            let payload = json!({"entity": "release", "id": raw, "field": "numbers", "numbered": done.numbered,
                "moved": done.moved, "strangers": another, "unknown": done.unknown, "from": kept.and_then(|k| k.0)});
            let undo = serde_json::to_string(&steps).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
            self.write_event(&crate::library::public_id(), "set_override", &why.actor, &payload, &why, Some(&undo))
                .await?;
            self.record(Change::Release { id: release, op: Op::Upsert });
        }
        // Undone by hand, it isn't done again until the album's songs change.
        let sql =
            format!("UPDATE album_list SET numbered_with = {SONGS_KEY} album_list.release_id) WHERE release_id = ?");
        sqlx::query(audited(sql)).bind(raw).execute(self.conn()).await?;
        Ok(done)
    }

    async fn rows_to_number(&mut self, release: i64) -> Result<Vec<Row>> {
        Ok(sqlx::query_as(
            "SELECT t.id, t.recording_id AS recording, t.medium_id AS medium, m.position AS disc, t.position, t.number, t.title,
                    ifnull(t.duration_ms, rec.duration_ms) AS ms, rec.mbid, rec.isrc, t.credit_id AS credit,
                    (SELECT p.artist_id FROM artist_credit_part p WHERE p.credit_id = t.credit_id AND p.position = 0) AS artist,
                    NOT EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.kind <> 'remote')
                      AND NOT EXISTS (SELECT 1 FROM user_override o WHERE o.entity = 'track' AND o.id = t.id) AS loose,
                    EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.kind <> 'remote') AS filed
             FROM track t JOIN medium m ON m.id = t.medium_id JOIN recording rec ON rec.id = t.recording_id
             WHERE t.release_id = ?
               AND NOT EXISTS (SELECT 1 FROM recording_relation x WHERE x.from_recording = t.recording_id AND x.kind = 'medley_of')
             ORDER BY t.position IS NULL, m.position, t.position, t.id",
        )
        .bind(release)
        .fetch_all(self.conn())
        .await?)
    }

    /// Whether `release` has a song of this title already, with a number and by the same artist, that is
    /// another recording than `but`.
    pub(crate) async fn has_song_titled(
        &mut self,
        release: Id<Release>,
        title: &str,
        artist: i64,
        but: Id<Recording>,
    ) -> Result<Option<Id<Recording>>> {
        let rows = self.rows_to_number(release.raw()).await?;
        let taken = rows.iter().find(|r| {
            r.is_numbered() && r.recording != but.raw() && r.artist == Some(artist) && same_title(&r.title, title)
        });
        Ok(taken.map(|r| Id::from_raw(r.recording)))
    }

    /// `other` is the same song as `of`, recorded or cut another way.
    pub(crate) async fn relate_other(&mut self, other: Id<Recording>, of: Id<Recording>) -> Result<bool> {
        let done = sqlx::query(
            "INSERT OR IGNORE INTO recording_relation (from_recording, to_recording, kind, source, confidence)
             SELECT ?1, ?2, 'version_of', 'provider', 0.7 WHERE ?1 <> ?2",
        )
        .bind(other.raw())
        .bind(of.raw())
        .execute(self.conn())
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// The streams without a number that a numbered song of the same title stands beside: each gets a
    /// single of its own. Returns their tracks.
    async fn doubles_off(&mut self, rows: &[Row], steps: &mut Vec<Step>) -> Result<HashSet<i64>> {
        let mut gone = HashSet::new();
        for r in rows.iter().filter(|r| !r.is_numbered() && r.loose) {
            let Some(song) =
                rows.iter().find(|o| o.is_numbered() && o.artist == r.artist && same_title(&o.title, &r.title))
            else {
                continue;
            };
            let parts: Vec<(String, String)> = sqlx::query_as(
                "SELECT credited_as, join_phrase FROM artist_credit_part WHERE credit_id = ? ORDER BY position",
            )
            .bind(r.credit)
            .fetch_all(self.conn())
            .await?;
            let artists = parts.into_iter().map(|(name, join)| TagArtist { name, join, mbid: None }).collect();
            let single = self.resolve_release(&single(&r.title, artists), None).await?;
            if !self.stands_on(r, single, 1, steps).await? {
                continue;
            }
            let (other, of) = (Id::from_raw(r.recording), Id::from_raw(song.recording));
            if self.relate_other(other, of).await? {
                let mut key = one("from_recording", r.recording);
                key.insert("to_recording".into(), json!(song.recording));
                key.insert("kind".into(), json!("version_of"));
                steps.push(Step::Inserted { table: "recording_relation".into(), keys: vec![key] });
            }
            self.record(Change::Release { id: single, op: Op::Upsert });
            self.record(Change::Assets { recording: other });
            gone.insert(r.id);
        }
        Ok(gone)
    }

    /// The track `r` goes to `release`. `false`: that has its song already.
    async fn stands_on(&mut self, r: &Row, release: Id<Release>, disc: u32, steps: &mut Vec<Step>) -> Result<bool> {
        let medium = self.disc_of(release.raw(), disc, steps).await?;
        let moved = sqlx::query(
            "UPDATE OR IGNORE track SET release_id = ?1, medium_id = ?2 WHERE id = ?3 AND release_id <> ?1",
        )
        .bind(release.raw())
        .bind(medium)
        .bind(r.id)
        .execute(self.conn())
        .await?;
        if moved.rows_affected() == 0 {
            return Ok(false);
        }
        let was: i64 = sqlx::query_scalar("SELECT release_id FROM medium WHERE id = ?")
            .bind(r.medium)
            .fetch_one(self.conn())
            .await?;
        let mut before = one("release_id", was);
        before.insert("medium_id".into(), json!(r.medium));
        steps.push(Step::Updated { table: "track".into(), key: one("id", r.id), before });
        Ok(true)
    }

    /// The release a stream of an album belongs on: the one of its name, unless that is another album of
    /// ours. It is when a file of another title holds the stream's place and the two share no song, as
    /// far as known: by `songs`, the titles of the stream's album, by the list kept of ours, or by a
    /// stream of that provider on a file's song. Once there is such a second release, the album's other
    /// songs go to it as well.
    pub(crate) async fn release_of_stream(
        &mut self,
        s: &crate::NewStream,
        facts: &TagFacts,
        songs: &[&str],
    ) -> Result<Id<Release>> {
        let release = self.resolve_release(facts, None).await?;
        if s.album.is_none() {
            return Ok(release);
        }
        let rows = self.rows_to_number(release.raw()).await?;
        let files: Vec<&Row> = rows.iter().filter(|r| r.filed).collect();
        let ours = |title: &str| files.iter().any(|r| same_title(&r.title, title));
        if files.is_empty() || ours(&s.title) || songs.iter().any(|t| ours(t)) {
            return Ok(release);
        }
        let kept: Option<String> = sqlx::query_scalar("SELECT songs FROM album_list WHERE release_id = ?")
            .bind(release.raw())
            .fetch_optional(self.conn())
            .await?
            .flatten();
        let kept: Vec<ListedSong> = kept.and_then(|k| serde_json::from_str(&k).ok()).unwrap_or_default();
        if kept.iter().any(|k| ours(&k.title)) && kept.iter().any(|k| same_title(&k.title, &s.title)) {
            return Ok(release);
        }
        if let Some(other) = self.namesake(release).await? {
            return Ok(other);
        }
        let at = |r: &&Row| {
            Some(r.disc) == s.place.disc.or(Some(1)).map(i64::from) && r.position == s.place.number.map(i64::from)
        };
        let held = s.place.number.is_some() && files.iter().any(at);
        if !held || self.streams_songs_of(release, s.stream.provider().as_str()).await? {
            return Ok(release);
        }
        self.make_namesake(release, facts).await
    }

    /// Whether a file's song on `release` has a stream of `provider` too: that has the album as well.
    async fn streams_songs_of(&mut self, release: Id<Release>, provider: &str) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM track t JOIN copy f ON f.track_id = t.id AND f.kind <> 'remote'
                              JOIN copy c ON c.track_id = t.id AND c.kind = 'remote' AND c.provider = ?2 WHERE t.release_id = ?1)",
        )
        .bind(release.raw())
        .bind(provider)
        .fetch_one(self.conn())
        .await?)
    }

    /// The other album of the same artist and name as `release`, which is only streamed.
    async fn namesake(&mut self, release: Id<Release>) -> Result<Option<Id<Release>>> {
        let id: Option<i64> = sqlx::query_scalar(
            "SELECT o.id FROM release r JOIN release o ON o.tag_key = r.tag_key || ?2 WHERE r.id = ?1",
        )
        .bind(release.raw())
        .bind(NAMESAKE)
        .fetch_optional(self.conn())
        .await?;
        Ok(id.map(Id::from_raw))
    }

    /// Make it, and never take the two for editions of one album.
    async fn make_namesake(&mut self, release: Id<Release>, facts: &TagFacts) -> Result<Id<Release>> {
        let key: Option<String> = sqlx::query_scalar("SELECT tag_key FROM release WHERE id = ?")
            .bind(release.raw())
            .fetch_one(self.conn())
            .await?;
        let Some(key) = key else { return Ok(release) };
        let other = self.resolve_release_as(facts, None, format!("{key}{NAMESAKE}")).await?;
        let groups: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT g.uuid FROM release_group g JOIN release r ON r.release_group_id = g.id WHERE r.id IN (?, ?)",
        )
        .bind(release.raw())
        .bind(other.raw())
        .fetch_all(self.conn())
        .await?;
        if let [a, b] = groups.as_slice() {
            sqlx::query(
                "INSERT INTO match_label (kind, subjects, features, label, source, created_at) VALUES ('merge_release_group', ?, '[]', 0, 'holdout', ?)",
            )
            .bind(crate::identify::subjects(a, b))
            .bind(self.now().0)
            .execute(self.conn())
            .await?;
        }
        Ok(other)
    }

    /// The streams of another album of this name that stand on `release` go to a release of their own.
    /// Returns their tracks.
    async fn strangers_off(
        &mut self,
        release: Id<Release>,
        rows: &[Row],
        list: &[ListedSong],
        steps: &mut Vec<Step>,
    ) -> Result<HashSet<i64>> {
        let mut gone = HashSet::new();
        let listed = |r: &Row| list.iter().any(|s| same_title(&s.title, &r.title));
        let files = rows.iter().filter(|r| r.filed);
        let (all, known) = files.fold((0, 0), |(all, known), r| (all + 1, known + usize::from(listed(r))));
        // Somebody took it back.
        let refused: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM event WHERE kind = 'set_override' AND undone_by IS NOT NULL
               AND json_extract(payload, '$.entity') = 'release' AND json_extract(payload, '$.id') = ? AND json_extract(payload, '$.strangers') > 0)",
        )
        .bind(release.raw())
        .fetch_one(self.conn())
        .await?;
        if refused {
            return Ok(gone);
        }
        // The list must be this album's.
        if known == 0 || known * 2 < all {
            return Ok(gone);
        }
        let away: Vec<&Row> = rows.iter().filter(|r| r.loose && r.is_numbered() && !listed(r)).collect();
        let Some(first) = away.iter().find(|r| held(rows, r).is_some()) else { return Ok(gone) };
        let provider: Option<String> =
            sqlx::query_scalar("SELECT provider FROM copy WHERE track_id = ? AND kind = 'remote' LIMIT 1")
                .bind(first.id)
                .fetch_optional(self.conn())
                .await?
                .flatten();
        // It has this album's songs too: these are a fuller edition's.
        if let Some(p) = &provider
            && self.streams_songs_of(release, p).await?
        {
            return Ok(gone);
        }
        let other = if let Some(other) = self.namesake(release).await? {
            other
        } else {
            let title: String =
                sqlx::query_scalar("SELECT text FROM release_alias WHERE release_id = ? AND is_primary = 1")
                    .bind(release.raw())
                    .fetch_one(self.conn())
                    .await?;
            let parts: Vec<(String, String)> = sqlx::query_as(
                "SELECT p.credited_as, p.join_phrase FROM artist_credit_part p JOIN release r ON r.credit_id = p.credit_id
                 WHERE r.id = ? ORDER BY p.position",
            )
            .bind(release.raw())
            .fetch_all(self.conn())
            .await?;
            let artists: Vec<TagArtist> =
                parts.into_iter().map(|(name, join)| TagArtist { name, join, mbid: None }).collect();
            let mut facts = single(&title, artists.clone());
            facts.album_artists = artists;
            facts.edition.primary_type = None;
            self.make_namesake(release, &facts).await?
        };
        if other == release {
            return Ok(gone);
        }
        for r in away {
            if self.stands_on(r, other, u32::try_from(r.disc).unwrap_or(1), steps).await? {
                self.record(Change::Assets { recording: Id::from_raw(r.recording) });
                gone.insert(r.id);
            }
        }
        self.record(Change::Release { id: other, op: Op::Upsert });
        Ok(gone)
    }

    async fn disc_of(&mut self, release: i64, disc: u32, steps: &mut Vec<Step>) -> Result<i64> {
        let found: Option<i64> = sqlx::query_scalar("SELECT id FROM medium WHERE release_id = ? AND position = ?")
            .bind(release)
            .bind(i64::from(disc))
            .fetch_optional(self.conn())
            .await?;
        if let Some(id) = found {
            return Ok(id);
        }
        let id: i64 = sqlx::query_scalar("INSERT INTO medium (release_id, position) VALUES (?, ?) RETURNING id")
            .bind(release)
            .bind(i64::from(disc))
            .fetch_one(self.conn())
            .await?;
        steps.push(Step::Inserted { table: "medium".into(), keys: vec![one("id", id)] });
        Ok(id)
    }
}

/// The file of another title that holds the place of `r`.
fn held<'a>(rows: &'a [Row], r: &Row) -> Option<&'a Row> {
    r.position?;
    rows.iter().find(|o| o.filed && o.medium == r.medium && o.position == r.position && !same_title(&o.title, &r.title))
}

/// A stream's own single.
fn single(title: &str, artists: Vec<TagArtist>) -> TagFacts {
    TagFacts {
        title: title.to_owned(),
        album: title.to_owned(),
        album_artists: artists.iter().take(1).map(|a| TagArtist { join: String::new(), ..a.clone() }).collect(),
        artists,
        disc: None,
        track: None,
        edition: EditionFacts {
            primary_type: Some(PrimaryType::Single),
            album_from: AlbumFrom::Provider,
            ..EditionFacts::default()
        },
        recording_mbid: None,
        release_mbid: None,
        isrcs: Vec::new(),
        composers: Vec::new(),
        genres: Vec::new(),
    }
}

/// The songs without a number that the list surely has, each with its free place: (song, disc, number).
fn places<'a>(rows: &'a [Row], list: &[ListedSong]) -> Vec<(&'a Row, u32, u32)> {
    let ours: Vec<Facts> = rows.iter().map(Row::facts).collect();
    let theirs: Vec<Facts> = list.iter().map(ListedSong::facts).collect();
    let place = |s: &ListedSong| Some((s.disc.unwrap_or(1), s.number?));
    let had = |r: &Row| Some((u32::try_from(r.disc).ok()?, u32::try_from(r.position?).ok()?));
    let mut pairs: Vec<(usize, usize)> = align(&ours, &theirs)
        .pairs
        .into_iter()
        .filter(|p| p.fit != TrackFit::Unmeasured)
        .map(|p| (p.ours, p.theirs))
        .collect();
    // The only two songs of a title, cut a little differently.
    for (i, r) in rows.iter().enumerate() {
        if pairs.iter().any(|p| p.0 == i) || rows.iter().filter(|o| same_title(&o.title, &r.title)).count() > 1 {
            continue;
        }
        let mut alike = list.iter().enumerate().filter(|(_, s)| same_title(&s.title, &r.title));
        if let (Some((j, s)), None) = (alike.next(), alike.next())
            && r.millis().zip(s.ms).is_some_and(|(a, b)| a.abs_diff(b) <= SAME_SONG_MS)
        {
            pairs.push((i, j));
        }
    }
    // Another edition numbers its songs otherwise.
    let agrees = |(i, j): &(usize, usize)| had(&rows[*i]).is_none_or(|p| place(&list[*j]) == Some(p));
    if !pairs.iter().all(agrees) {
        return Vec::new();
    }
    let mut taken: HashSet<(u32, u32)> = rows.iter().filter_map(had).collect();
    let mut out = Vec::new();
    for (i, j) in pairs {
        let row = &rows[i];
        if let Some(at) = place(&list[j]).filter(|_| !row.is_numbered())
            && taken.insert(at)
        {
            out.push((row, at.0, at.1));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identify::tests::{count, kate};
    use crate::testutil::{add_file, store};

    /// Two songs of a bonus disc, heard before anybody knew where they stand: their numbers can be taken
    /// back after the first disc, empty by then, was cleared away.
    #[tokio::test]
    async fn numbers_on_another_disc_can_be_taken_back() {
        let (store, _dir) = store().await;
        let songs = [("Cloudbusting", 309_000), ("The Big Sky", 280_000)];
        for (title, ms) in songs {
            let mut f = kate(&format!("L/{title}.opus"), "Hounds of Love", title, ms);
            f.tags.track = None;
            add_file(&store, &f).await;
        }
        let release = Id::from_raw(count(&store, "SELECT id FROM release").await);
        let list: Vec<ListedSong> = (1..)
            .zip(songs)
            .map(|(n, (title, ms))| ListedSong {
                disc: Some(2),
                number: Some(n),
                title: title.into(),
                artists: vec!["Kate Bush".into()],
                ms: Some(ms),
                ..ListedSong::default()
            })
            .collect();
        let mut tx = store.write().await.unwrap();
        tx.put_album_list(release, Some(("musicbrainz", "x", &list))).await.unwrap();
        assert_eq!(tx.number_from_list(release).await.unwrap().numbered, 2);
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        let placed = "SELECT COUNT(*) FROM track t JOIN medium m ON m.id = t.medium_id WHERE m.position = 2 AND t.position IS NOT NULL";
        assert_eq!(count(&store, placed).await, 2);
        let event = count(&store, "SELECT MAX(id) FROM event WHERE kind = 'set_override'").await;
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(count(&store, "SELECT COUNT(*) FROM track WHERE position IS NULL").await, 2);
        assert_eq!(count(&store, "SELECT COUNT(*) FROM medium").await, 1);
    }

    /// The streams of another album of the same name leave ours once its list is known, and an undo has
    /// them back. Without a list nothing changes.
    #[tokio::test]
    async fn streams_of_another_album_of_the_name_leave_ours() {
        use chorus_domain::stream::{ProviderId, StreamRef};
        let (store, _dir) = store().await;
        let ours = ["Cloudbusting", "The Big Sky", "Mother Stands for Comfort"];
        for (n, title) in (1..).zip(ours) {
            let mut f = kate(&format!("L/{n}.opus"), "Hounds of Love", title, 200_000 + u64::from(n));
            f.tags.track = Some(n);
            add_file(&store, &f).await;
        }
        let release = Id::from_raw(count(&store, "SELECT id FROM release").await);
        let mut tx = store.write().await.unwrap();
        for (n, title) in [(4, "Babooshka"), (5, "Wuthering Heights")] {
            tx.materialise_stream(&crate::NewStream {
                stream: StreamRef::parse(ProviderId::YtMusic, &format!("aaaaaaaaaa{n}")).unwrap(),
                title: title.into(),
                artists: vec![crate::testutil::artist("Kate Bush")],
                album: Some("Hounds of Love".into()),
                year: None,
                duration: None,
                place: crate::TrackPlace { disc: None, number: Some(n) },
            })
            .await
            .unwrap();
        }
        // As they stood before new ones were kept off.
        sqlx::query("UPDATE track SET position = position - 3, number = position - 3 WHERE position > 3")
            .execute(tx.conn())
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let on_ours = "SELECT COUNT(*) FROM track WHERE release_id = (SELECT MIN(id) FROM release)";
        assert_eq!(count(&store, on_ours).await, 5);
        assert_eq!(store.releases_to_number(UnixMs(0), 9).await.unwrap(), [release]);
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.number_from_list(release).await.unwrap(), Numbered::default(), "no list, no change");
        let song =
            |(n, title): (u32, &str)| ListedSong { number: Some(n), title: title.into(), ..ListedSong::default() };
        let list: Vec<ListedSong> = (1..).zip(ours).map(song).collect();
        tx.put_album_list(release, Some(("musicbrainz", "x", &list))).await.unwrap();
        assert_eq!(tx.number_from_list(release).await.unwrap().moved, 2);
        tx.settle_library().await.unwrap();
        tx.commit().await.unwrap();
        crate::identify::tests::identify(&store).await;
        assert_eq!(count(&store, on_ours).await, 3);
        assert_eq!(count(&store, "SELECT COUNT(DISTINCT release_group_id) FROM release").await, 2);
        let placed = "SELECT COUNT(*) FROM track t JOIN medium m ON m.id = t.medium_id AND m.release_id = t.release_id WHERE t.position IN (1, 2)";
        assert_eq!(count(&store, placed).await, 4, "with their numbers");
        let event = count(&store, "SELECT MAX(id) FROM event WHERE kind = 'set_override'").await;
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Auto).await.unwrap();
        assert_eq!(tx.number_from_list(release).await.unwrap().moved, 0, "not done again");
        tx.commit().await.unwrap();
        assert_eq!((count(&store, on_ours).await, count(&store, "SELECT COUNT(*) FROM release").await), (5, 1));
        assert_eq!(store.releases_to_number(UnixMs(0), 9).await.unwrap(), []);
    }
}
