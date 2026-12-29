//! Albums' whole track lists, kept after one look-up (`album_list`), and the numbers read from them.
//!
//! * A song without a number gets the list's when it is surely that song: the same title and version,
//!   and lengths that agree. The list must be of the same edition: every numbered song here that it
//!   has must stand in the same place. A place somebody has is never given again, and a number that is
//!   there is never changed.
//! * A stream with the title of a numbered song beside it is another recording of it, not another
//!   song of the album: it gets its own single.
//! * Both are one undoable event for each album. Files' tags aren't touched.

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

use crate::library::{AlbumFrom, EditionFacts, TagArtist, TagFacts, release_key};
use crate::merge::{Actor, Decision, Step};
use crate::{Result, Store, WriteTx};

/// One release may be cut a little differently at a provider.
pub(crate) const SAME_SONG_MS: u64 = 3000;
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub explicit: bool,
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
pub(crate) struct Row {
    pub(crate) id: i64,
    pub(crate) recording: i64,
    pub(crate) medium: i64,
    pub(crate) disc: i64,
    pub(crate) position: Option<i64>,
    pub(crate) number: Option<String>,
    pub(crate) title: String,
    pub(crate) ms: Option<i64>,
    pub(crate) mbid: Option<String>,
    pub(crate) isrc: Option<String>,
    pub(crate) credit: i64,
    pub(crate) artist: Option<i64>,
    /// No file, and nobody corrected it by hand.
    pub(crate) loose: bool,
    pub(crate) filed: bool,
}

impl Row {
    pub(crate) fn is_numbered(&self) -> bool {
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

pub(crate) fn same_title(a: &str, b: &str) -> bool {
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
               AND EXISTS (SELECT 1 FROM track t WHERE t.release_id = r.id AND t.position IS NULL AND t.number IS NULL
                             AND NOT EXISTS (SELECT 1 FROM recording_relation x WHERE x.from_recording = t.recording_id AND x.kind = 'medley_of'))
               AND (SELECT COUNT(*) FROM track t WHERE t.release_id = r.id) > 1
               AND (l.release_id IS NULL OR l.check_again_at <= ? OR l.numbered_with IS NOT {SONGS_KEY} r.id))
             ORDER BY r.owned DESC, l.release_id IS NOT NULL, r.id LIMIT ?"
        );
        let ids: Vec<i64> =
            sqlx::query_scalar(audited(sql)).bind(now.0).bind(i64::from(limit)).fetch_all(self.reader()).await?;
        Ok(ids.into_iter().map(Id::from_raw).collect())
    }
}

impl Store {
    /// The page of an album at a stream service, when a song of it told.
    pub async fn album_page(&self, release: Id<Release>, service: &str) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT value FROM external_id WHERE release_id = ? AND namespace = ? ORDER BY id LIMIT 1",
        )
        .bind(release.raw())
        .bind(service)
        .fetch_optional(self.reader())
        .await?)
    }

    /// Albums in sight that a stream of `service` stands on and whose list nobody has given, `service` not asked since
    /// `before`: those whose page is known first, then the last that came. A song that is its own single is left out.
    pub async fn releases_to_list(&self, service: &str, before: UnixMs, limit: u32) -> Result<Vec<Id<Release>>> {
        let limit = i64::from(limit);
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT r.id FROM release r
               LEFT JOIN album_list l ON l.release_id = r.id
               LEFT JOIN external_id x ON x.release_id = r.id AND x.namespace = ?1
             WHERE r.hidden = 0 AND l.songs IS NULL AND ifnull(l.provider_asked_at, 0) < ?2
               AND EXISTS (SELECT 1 FROM track t JOIN copy c ON c.track_id = t.id WHERE t.release_id = r.id AND c.provider = ?1)
               AND (x.id IS NOT NULL OR EXISTS (
                     SELECT 1 FROM track t JOIN release_alias a ON a.release_id = t.release_id AND a.is_primary = 1
                      WHERE t.release_id = r.id AND t.title <> a.text))
             GROUP BY r.id ORDER BY max(x.id IS NOT NULL) DESC, l.provider_asked_at IS NOT NULL, r.id DESC LIMIT ?3",
        )
        .bind(service)
        .bind(before.0)
        .bind(limit)
        .fetch_all(self.reader())
        .await?;
        Ok(ids.into_iter().map(Id::from_raw).collect())
    }
}

impl WriteTx {
    /// A stream service was asked for an album's list, as of `at`; whether it gave one is [`Self::put_album_list`]'s.
    /// The other sources stay due.
    pub async fn note_provider_asked(&mut self, release: Id<Release>, at: UnixMs) -> Result<()> {
        let sql = format!(
            "INSERT INTO album_list (release_id, asked_with, misses, looked_up_at, check_again_at, provider_asked_at)
             VALUES (?1, {SONGS_KEY} ?1), 0, ?2, ?2, ?3)
             ON CONFLICT (release_id) DO UPDATE SET provider_asked_at = excluded.provider_asked_at"
        );
        let now = self.now().0;
        sqlx::query(audited(sql)).bind(release.raw()).bind(now).bind(at.0).execute(self.conn()).await?;
        Ok(())
    }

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
               asked_with = excluded.asked_with, numbered_with = CASE WHEN excluded.songs IS NULL THEN album_list.numbered_with END, looked_up_at = excluded.looked_up_at,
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
        if rows.iter().all(Row::is_numbered) {
            // Said also when there was nothing to do: else [`Store::releases_to_number`] names it for ever.
            self.note_numbered(release).await?;
            return Ok(done);
        }
        let sql = format!(
            "SELECT source, songs, numbered_with IS {SONGS_KEY} album_list.release_id) FROM album_list WHERE release_id = ?"
        );
        let kept: Option<(Option<String>, Option<String>, bool)> =
            sqlx::query_as(audited(sql)).bind(raw).fetch_optional(self.conn()).await?;
        if kept.as_ref().is_some_and(|k| k.2) {
            return Ok(done);
        }
        let mut steps = Vec::new();
        let discs: BTreeSet<i64> = rows.iter().map(|r| r.medium).collect();
        let list: Vec<ListedSong> =
            kept.as_ref().and_then(|k| k.1.as_deref()).and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
        let gone = self.doubles_off(&rows, &mut steps).await?;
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
                "moved": done.moved, "unknown": done.unknown, "from": kept.as_ref().and_then(|k| k.0.as_deref())});
            let undo = serde_json::to_string(&steps).map_err(|e| sqlx::Error::Encode(Box::new(e)))?;
            self.write_event(&crate::library::public_id(), "set_override", &why.actor, &payload, &why, Some(&undo))
                .await?;
            self.record(Change::Release { id: release, op: Op::Upsert });
        }
        if kept.is_some() {
            self.note_numbered(release).await?;
        }
        Ok(done)
    }

    /// The album's songs are as they should be for its list: nothing is done again, not even what somebody
    /// undid, until they change or another list is known.
    pub(crate) async fn note_numbered(&mut self, release: Id<Release>) -> Result<()> {
        let raw = release.raw();
        let sql = format!(
            "INSERT OR IGNORE INTO album_list (release_id, asked_with, misses, looked_up_at, check_again_at)
             SELECT id, {SONGS_KEY} release.id), 0, ?2, ?2 FROM release WHERE id = ?1"
        );
        sqlx::query(audited(sql)).bind(raw).bind(self.now().0).execute(self.conn()).await?;
        let sql =
            format!("UPDATE album_list SET numbered_with = {SONGS_KEY} album_list.release_id) WHERE release_id = ?");
        sqlx::query(audited(sql)).bind(raw).execute(self.conn()).await?;
        Ok(())
    }

    pub(crate) async fn rows_to_number(&mut self, release: i64) -> Result<Vec<Row>> {
        Ok(sqlx::query_as(
            "SELECT t.id, t.recording_id AS recording, t.medium_id AS medium, m.position AS disc, t.position, t.number, t.title,
                    ifnull(t.duration_ms, rec.duration_ms) AS ms, rec.mbid, rec.isrc, t.credit_id AS credit,
                    (SELECT p.artist_id FROM artist_credit_part p WHERE p.credit_id = t.credit_id AND p.position = 0) AS artist,
                    t.listed = 0 AND NOT EXISTS (SELECT 1 FROM copy c WHERE c.track_id = t.id AND c.kind <> 'remote')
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
            let single = single(&r.title, artists);
            let single = self.resolve_release(&single, None, release_key(&single)).await?;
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
    pub(crate) async fn stands_on(
        &mut self,
        r: &Row,
        release: Id<Release>,
        disc: u32,
        steps: &mut Vec<Step>,
    ) -> Result<bool> {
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

/// A stream's own single.
pub(crate) fn single(title: &str, artists: Vec<TagArtist>) -> TagFacts {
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
        people: Vec::new(),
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

    /// A medley has no place of its own to look for: an album lacking only its number has nothing to ask, and
    /// one looked at is not named again.
    #[tokio::test]
    async fn an_album_is_named_for_its_numbers_once() {
        let (store, _dir) = store().await;
        for (n, title) in [(Some(1), "Cloudbusting"), (Some(2), "The Big Sky"), (None, "Cloudbusting/The Big Sky")] {
            let mut f = kate(&format!("L/{}.opus", title.replace('/', "-")), "Hounds of Love", title, 300_000);
            f.tags.track = n;
            add_file(&store, &f).await;
        }
        let release = Id::from_raw(count(&store, "SELECT id FROM release").await);
        let named = async || store.releases_to_number(UnixMs(0), 9).await.unwrap();
        assert_eq!(named().await, [release]);
        let medley = "INSERT OR IGNORE INTO recording_relation (from_recording, to_recording, kind, source)
                      SELECT a.recording_id, b.recording_id, 'medley_of', 'auto' FROM track a JOIN track b ON b.position = 1
                      WHERE a.position IS NULL";
        sqlx::query(medley).execute(&store.writer).await.unwrap();
        assert_eq!(named().await, []);
        sqlx::query("DELETE FROM recording_relation").execute(&store.writer).await.unwrap();
        assert_eq!(named().await, [release]);
        let mut tx = store.write().await.unwrap();
        tx.put_album_list(release, None).await.unwrap();
        tx.number_from_list(release).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(named().await, []);
    }

    /// A stream sent off its album comes back when somebody undoes it, and stays.
    #[tokio::test]
    async fn a_double_somebody_took_back_stays() {
        use chorus_domain::stream::{ProviderId, StreamRef};
        let (store, _dir) = store().await;
        let mut tx = store.write().await.unwrap();
        tx.materialise_stream(&crate::NewStream {
            stream: StreamRef::parse(ProviderId::YtMusic, "4IJI6soiQhI").unwrap(),
            title: "Cloudbusting".into(),
            artists: vec![crate::testutil::artist("Kate Bush")],
            album: Some("Hounds of Love".into()),
            year: None,
            duration: Some(chorus_domain::time::DurationMs(420_000)),
            place: crate::TrackPlace::default(),
            explicit: false,
        })
        .await
        .unwrap();
        tx.commit().await.unwrap();
        add_file(&store, &kate("L/3.opus", "Hounds of Love", "Cloudbusting", 309_000)).await;
        let on_it = "SELECT COUNT(*) FROM track WHERE release_id = (SELECT MIN(id) FROM release)";
        assert_eq!(count(&store, on_it).await, 2);
        let release = Id::from_raw(count(&store, "SELECT MIN(id) FROM release").await);
        let mut tx = store.write().await.unwrap();
        assert_eq!(tx.number_from_list(release).await.unwrap().moved, 1);
        tx.commit().await.unwrap();
        let event = count(&store, "SELECT MAX(id) FROM event WHERE kind = 'set_override'").await;
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Auto).await.unwrap();
        assert_eq!(tx.number_from_list(release).await.unwrap().moved, 0);
        tx.put_album_list(release, None).await.unwrap();
        assert_eq!(tx.number_from_list(release).await.unwrap().moved, 0, "nobody knows its list");
        tx.commit().await.unwrap();
        assert_eq!(count(&store, on_it).await, 2);
    }
}
