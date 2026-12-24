//! Claims: every field value as each source states it, and the shown value made from them
//! (docs/design/METADATA.md §5; the policies are `chorus_metadata::consensus`).
//!
//! * [`WriteTx::put_claims`] takes everything one **origin** (a library file, a source's record)
//!   says now. What it said before and no longer says is superseded, never overwritten; what it
//!   still says keeps its row.
//! * Every changed field is **touched**, and [`WriteTx::commit`] recomputes the touched fields
//!   ([`WriteTx::settle_claims`]): the winning value goes into the entity's column, its source into
//!   the entity's `sources`, and the entity is recorded as changed. A caller can't forget it.
//! * An override (`user_override`) holds its column: the recomputation only notes `user` as the
//!   source.
//!
//! Only fields with a column of their own are written ([`shown_in`]); the others (printed titles
//! and credits, names, identities) have their own tables and rules, and their claims are read by
//! the sources view.

use std::collections::{HashMap, HashSet};

use chorus_domain::change::{Change, Op};
use chorus_domain::id::Id;
use chorus_domain::release::PartialDate;
use chorus_domain::time::UnixMs;
use chorus_domain::why::Confidence;
use chorus_metadata::consensus::{Consensus, consensus};
use chorus_metadata::model::{
    ArtistField, Claim, EntityKind, FieldId, RecordKind, RecordRef, RecordingField, ReleaseField, ReleaseGroupField,
    Share, Source, TrackField,
};
use serde_json::{Value, json};
use sqlx::{Row, SqliteConnection};

use crate::browse::u64_of;
use crate::library::{AlbumFrom, NewLocalFile};
use crate::{Result, Store, StoreError, WriteTx};

/// Where a set of claims was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    /// A library file (`file.id`).
    File(i64),
    /// A source's record (`source_record.id`).
    Record(i64),
}

/// One statement about one of our entities.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NewClaim {
    pub field: FieldId,
    /// The entity's row id (of `field.entity()`).
    pub entity: i64,
    pub value: String,
    pub source: Source,
    /// How strongly (`claim.confidence`): a genre's share of the votes, else all of it.
    pub share: Share,
}

/// Where a scanned file's facts belong.
pub(crate) struct Placed {
    /// The release the tags name; `None` when the track was moved off it by hand (then the tags
    /// talk about another edition).
    pub release: Option<i64>,
    pub recording: i64,
    pub track: i64,
}

/// The claim table's column for an entity.
pub(crate) const fn target(kind: EntityKind) -> &'static str {
    match kind {
        EntityKind::Artist => "artist_id",
        EntityKind::ReleaseGroup => "release_group_id",
        EntityKind::Release => "release_id",
        EntityKind::Recording => "recording_id",
        EntityKind::Track => "track_id",
    }
}

/// Where a field's shown value is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Column(&'static str),
    /// `date_year`, `date_month`, `date_day`.
    Date,
    /// Every value, as a JSON array.
    Array(&'static str),
    /// Every value, as tags with each source apart (`entity_tag`, genre.rs).
    Tags,
    /// Every value, as an edition's labels (`release_label`, labels.rs).
    Labels,
    /// Every value, as an album's series (`release_group_series`, series.rs).
    Series,
    /// Nowhere here: printed or named elsewhere (alias tables, credits, tracks), an identity
    /// (linking decides it, `source_link`), or a fact only the sources view shows.
    Elsewhere,
}

/// Every field, so a new one can't be forgotten.
const fn shown_in(field: FieldId) -> Shown {
    match field {
        FieldId::Release(f) => release_shown_in(f),
        FieldId::ReleaseGroup(f) => group_shown_in(f),
        FieldId::Artist(f) => match f {
            ArtistField::SortName => Shown::Column("sort_name"),
            ArtistField::Kind => Shown::Column("kind"),
            ArtistField::Disambiguation => Shown::Column("disambiguation"),
            ArtistField::Genre => Shown::Tags,
            ArtistField::Name | ArtistField::Mbid | ArtistField::Alias | ArtistField::Biography | ArtistField::Link => {
                Shown::Elsewhere
            }
        },
        // A recording's version is read from its title, its length measured: see `library.rs`.
        FieldId::Recording(RecordingField::Genre) => Shown::Tags,
        FieldId::Recording(_) | FieldId::Track(_) => Shown::Elsewhere,
    }
}

const fn group_shown_in(field: ReleaseGroupField) -> Shown {
    match field {
        ReleaseGroupField::PrimaryType => Shown::Column("primary_type"),
        ReleaseGroupField::FirstDate => Shown::Column("first_date"),
        ReleaseGroupField::SecondaryType => Shown::Array("secondary_types"),
        ReleaseGroupField::Genre => Shown::Tags,
        ReleaseGroupField::Series => Shown::Series,
        ReleaseGroupField::Title
        | ReleaseGroupField::Mbid
        | ReleaseGroupField::Description
        | ReleaseGroupField::Link => Shown::Elsewhere,
    }
}

const fn release_shown_in(field: ReleaseField) -> Shown {
    match field {
        ReleaseField::Date => Shown::Date,
        ReleaseField::Country => Shown::Column("country"),
        ReleaseField::Status => Shown::Column("status"),
        ReleaseField::Barcode => Shown::Column("barcode"),
        ReleaseField::Label => Shown::Labels,
        ReleaseField::Title
        | ReleaseField::Credit
        | ReleaseField::CatalogueNumber
        | ReleaseField::MediumFormat
        | ReleaseField::Mbid => Shown::Elsewhere,
    }
}

/// What a scanned file states, as claims (METADATA.md §5.3). The track holds the printed title and
/// credit once; the recording's own view reads them from its tracks.
pub(crate) fn file_claims(f: &NewLocalFile, at: &Placed, group: Option<i64>) -> Vec<NewClaim> {
    let t = &f.tags;
    let e = &t.edition;
    let mut out = Vec::with_capacity(12);
    let mut say = |field: FieldId, entity: i64, value: Option<String>, source: Source| {
        if let Some(value) = value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()) {
            out.push(NewClaim { field, entity, value, source, share: Share::FULL });
        }
    };
    let tag = Source::FileTag;
    let mut track = |field, value| say(FieldId::Track(field), at.track, value, tag);
    track(TrackField::Title, Some(t.title.clone()));
    track(TrackField::Credit, Some(crate::library::credit_display(&t.artists)));
    track(TrackField::Position, t.track.map(|n| n.to_string()));
    track(TrackField::Disc, t.disc.map(|n| n.to_string()));

    let mut recording = |field, value, source| say(FieldId::Recording(field), at.recording, value, source);
    recording(RecordingField::Duration, f.duration.map(|d| d.0.to_string()), Source::Audio);
    recording(RecordingField::Mbid, t.recording_mbid.map(|m| m.to_string()), tag);
    for isrc in &t.isrcs {
        recording(RecordingField::Isrc, Some(isrc.as_str().to_owned()), tag);
    }
    for genre in &t.genres {
        recording(RecordingField::Genre, Some(genre.clone()), tag);
    }

    if let Some(release) = at.release {
        let titled = match e.album_from {
            AlbumFrom::Tags => tag,
            AlbumFrom::Path => Source::FilePath,
            // Unreached: a stream is placed by `remote.rs`, which states no file claims; were one
            // derived, a provider row's album is no tag of ours, so it counts as a guess.
            AlbumFrom::Provider => Source::Inferred,
        };
        say(FieldId::Release(ReleaseField::Title), release, Some(t.album.clone()), titled);
        let mut edition = |field, value| say(FieldId::Release(field), release, value, tag);
        edition(ReleaseField::Credit, Some(crate::library::credit_display(&t.album_artists)));
        edition(ReleaseField::Date, e.date.map(|d| d.to_string()));
        edition(ReleaseField::Country, crate::library::country_code(e).map(str::to_owned));
        edition(ReleaseField::Barcode, e.barcode.clone());
        edition(ReleaseField::MediumFormat, e.media.map(|m| m.as_str().to_owned()));
        edition(ReleaseField::Mbid, t.release_mbid.map(|m| m.to_string()));
    }
    if let Some(group) = group {
        let mut album = |field, value| say(FieldId::ReleaseGroup(field), group, value, tag);
        album(ReleaseGroupField::Mbid, e.group_mbid.map(|m| m.to_string()));
        album(ReleaseGroupField::PrimaryType, e.primary_type.map(|p| p.as_str().to_owned()));
        for s in &e.secondary_types {
            album(ReleaseGroupField::SecondaryType, Some(s.as_str().to_owned()));
        }
    }
    out
}

/// SQL built here from the constants above (never from data).
fn audited(sql: String) -> sqlx::AssertSqlSafe<String> {
    sqlx::AssertSqlSafe(sql)
}

fn corrupt(column: &'static str, value: impl Into<String>) -> StoreError {
    StoreError::Corrupt { table: "claim", column, value: value.into() }
}

/// The claim columns [`claim_row`] reads (`c` = `claim`, `s` = its `source_record`).
const CLAIM_COLUMNS: &str = "c.field, c.value, c.source, c.confidence, c.observed_at, c.superseded_at, c.file_id, \
     s.source AS record_source, s.kind AS record_kind, s.external_id";

fn claim_row(row: &sqlx::sqlite::SqliteRow, entity: EntityKind, entity_id: i64) -> Result<Claim> {
    let (field, source): (String, String) = (row.try_get("field")?, row.try_get("source")?);
    let record = match row.try_get::<Option<String>, _>("external_id")? {
        Some(id) => {
            let (source, kind): (String, String) = (row.try_get("record_source")?, row.try_get("record_kind")?);
            Some(record_ref(&source, &kind, id)?)
        }
        None => None,
    };
    let confidence: f64 = row.try_get("confidence")?;
    Ok(Claim {
        entity,
        entity_id,
        field: FieldId::parse(entity, &field).ok_or_else(|| corrupt("field", field))?,
        value: row.try_get("value")?,
        source: Source::parse(&source).ok_or_else(|| corrupt("source", source))?,
        record,
        confidence: Confidence::new(confidence).map_err(|_| corrupt("confidence", confidence.to_string()))?,
        observed_at: UnixMs(row.try_get("observed_at")?),
        superseded_at: row.try_get::<Option<i64>, _>("superseded_at")?.map(UnixMs),
    })
}

pub(crate) fn record_ref(source: &str, kind: &str, id: String) -> Result<RecordRef> {
    let source = Source::parse(source).ok_or_else(|| corrupt("source", source))?;
    let kind = RecordKind::parse(kind).ok_or_else(|| corrupt("kind", kind))?;
    RecordRef::new(source, kind, id).map_err(|_| corrupt("external_id", ""))
}

/// One entity's claims, oldest first; `current_of` narrows to one field's current ones.
pub(crate) async fn read_claims(
    conn: &mut SqliteConnection,
    entity: EntityKind,
    id: i64,
    current_of: Option<FieldId>,
) -> Result<Vec<Claim>> {
    let only = if current_of.is_some() { "AND c.field = ?2 AND c.superseded_at IS NULL" } else { "" };
    let sql = format!(
        "SELECT {CLAIM_COLUMNS} FROM claim c LEFT JOIN source_record s ON s.id = c.record_id
         WHERE c.{} = ?1 {only} ORDER BY c.id",
        target(entity)
    );
    let q = sqlx::query(audited(sql)).bind(id).bind(current_of.map(FieldId::name));
    q.fetch_all(conn).await?.iter().map(|r| claim_row(r, entity, id)).collect()
}

impl WriteTx {
    /// What a scanned file says, replacing what it said before.
    pub(crate) async fn put_file_claims(&mut self, f: &NewLocalFile, file: i64, at: &Placed) -> Result<()> {
        let claims = self.claims_of(f, at).await?;
        self.put_claims(Origin::File(file), &claims).await
    }

    /// What a scanned file, or a part of one, says of the song it is `at`.
    pub(crate) async fn claims_of(&mut self, f: &NewLocalFile, at: &Placed) -> Result<Vec<NewClaim>> {
        let e = &f.tags.edition;
        let typed = e.group_mbid.is_some() || e.primary_type.is_some() || !e.secondary_types.is_empty();
        let group = match at.release.filter(|_| typed) {
            Some(r) => {
                sqlx::query_scalar!(r#"SELECT release_group_id AS "g!: i64" FROM release WHERE id = ?"#, r)
                    .fetch_optional(self.conn())
                    .await?
            }
            None => None,
        };
        Ok(file_claims(f, at, group))
    }

    /// Everything `origin` says now (module docs). Claims it no longer makes are superseded.
    pub(crate) async fn put_claims(&mut self, origin: Origin, claims: &[NewClaim]) -> Result<()> {
        let mut new: Vec<&NewClaim> = Vec::with_capacity(claims.len());
        let mut wanted = HashSet::new();
        new.extend(claims.iter().filter(|c| wanted.insert(*c)));
        let mut gone = Vec::new();
        for (id, old) in self.current_claims(origin).await? {
            if wanted.remove(&old) {
                new.retain(|c| **c != old);
            } else {
                gone.push(id);
                self.touch_field(old.field, old.entity);
            }
        }
        let now = self.now().0;
        if !gone.is_empty() {
            let list = crate::browse::id_list(&gone)?;
            sqlx::query!("UPDATE claim SET superseded_at = ? WHERE id IN (SELECT value FROM json_each(?))", now, list)
                .execute(self.conn())
                .await?;
        }
        if new.is_empty() {
            return Ok(());
        }
        let rows: Vec<Value> = new
            .iter()
            .map(|c| {
                json!([c.field.entity().as_str(), c.entity, c.field.name(), c.value, c.source.as_str(), c.share.get()])
            })
            .collect();
        let rows = Value::Array(rows).to_string();
        let (file, record) = match origin {
            Origin::File(f) => (Some(f), None),
            Origin::Record(r) => (None, Some(r)),
        };
        // One statement for all of an origin's claims: a scan writes about ten per file.
        sqlx::query!(
            "INSERT INTO claim (artist_id, release_group_id, release_id, recording_id, track_id, field, value, source,
                                file_id, record_id, confidence, observed_at)
             SELECT CASE WHEN value ->> 0 = 'artist' THEN value ->> 1 END,
                    CASE WHEN value ->> 0 = 'release_group' THEN value ->> 1 END,
                    CASE WHEN value ->> 0 = 'release' THEN value ->> 1 END,
                    CASE WHEN value ->> 0 = 'recording' THEN value ->> 1 END,
                    CASE WHEN value ->> 0 = 'track' THEN value ->> 1 END,
                    value ->> 2, value ->> 3, value ->> 4, ?, ?, value ->> 5, ? FROM json_each(?)",
            file,
            record,
            now,
            rows
        )
        .execute(self.conn())
        .await?;
        for c in new {
            self.touch_field(c.field, c.entity);
        }
        Ok(())
    }

    /// The claims `origin` makes today, by row id.
    pub(crate) async fn current_claims(&mut self, origin: Origin) -> Result<Vec<(i64, NewClaim)>> {
        let (column, id) = match origin {
            Origin::File(f) => ("file_id", f),
            Origin::Record(r) => ("record_id", r),
        };
        let sql = format!(
            "SELECT id, artist_id, release_group_id, release_id, recording_id, track_id, field, value, source, confidence
             FROM claim WHERE {column} = ? AND superseded_at IS NULL"
        );
        let rows = sqlx::query(audited(sql)).bind(id).fetch_all(self.conn()).await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let mut of = None;
            for kind in EntityKind::ALL {
                if let Some(id) = row.try_get::<Option<i64>, _>(target(*kind))? {
                    of = Some((*kind, id));
                }
            }
            let (kind, entity) = of.ok_or_else(|| corrupt("entity", "none"))?;
            let (field, source): (String, String) = (row.try_get("field")?, row.try_get("source")?);
            out.push((
                row.try_get("id")?,
                NewClaim {
                    field: FieldId::parse(kind, &field).ok_or_else(|| corrupt("field", field))?,
                    entity,
                    value: row.try_get("value")?,
                    source: Source::parse(&source).ok_or_else(|| corrupt("source", source))?,
                    share: Share::from_stored(row.try_get("confidence")?),
                },
            ));
        }
        Ok(out)
    }

    /// Recompute every field anyone makes claims about (a merge or its undo moved the claims).
    pub(crate) async fn touch_claimed(&mut self, kind: EntityKind, id: i64) -> Result<()> {
        let sql = format!("SELECT DISTINCT field FROM claim WHERE {} = ?", target(kind));
        let fields: Vec<String> = sqlx::query_scalar(audited(sql)).bind(id).fetch_all(self.conn()).await?;
        for name in fields {
            let field = FieldId::parse(kind, &name).ok_or_else(|| corrupt("field", name))?;
            self.touch_field(field, id);
        }
        Ok(())
    }

    /// Recompute every touched field (called by [`WriteTx::commit`]).
    pub(crate) async fn settle_claims(&mut self) -> Result<()> {
        let mut touched: Vec<(FieldId, i64)> = self.take_touched().into_iter().collect();
        // A fixed order, so the change log doesn't depend on hashing.
        touched.sort_unstable_by_key(|(f, id)| (f.entity(), *id, f.name()));
        let mut changed_groups = Vec::new();
        for (field, id) in touched {
            if !self.settle_field(field, id).await? {
                continue;
            }
            match field.entity() {
                EntityKind::Artist => self.record(Change::Artist { id: Id::from_raw(id), op: Op::Upsert }),
                EntityKind::Release => self.record(Change::Release { id: Id::from_raw(id), op: Op::Upsert }),
                EntityKind::ReleaseGroup => changed_groups.push(id),
                EntityKind::Recording | EntityKind::Track => {}
            }
        }
        changed_groups.dedup();
        for group in changed_groups {
            // Clients see an album through its editions' changes.
            let releases =
                sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM release WHERE release_group_id = ?"#, group)
                    .fetch_all(self.conn())
                    .await?;
            for r in releases {
                self.record(Change::Release { id: Id::from_raw(r), op: Op::Upsert });
            }
        }
        Ok(())
    }

    /// Write one field's consensus into its column, unless an override holds it. Returns whether
    /// the entity changed.
    async fn settle_field(&mut self, field: FieldId, id: i64) -> Result<bool> {
        let shown = shown_in(field);
        match shown {
            Shown::Elsewhere => return Ok(false),
            // No document a client mirrors holds genres: nothing it knows changed.
            Shown::Tags => return self.settle_tags(field, id).await.map(|()| false),
            Shown::Labels => return crate::labels::settle(self.conn(), id).await,
            // Nor its series: a page asks for them.
            Shown::Series => return crate::series::settle(self.conn(), id).await.map(|()| false),
            Shown::Column(_) | Shown::Date | Shown::Array(_) => {}
        }
        let (entity, name) = (field.entity().as_str(), field.name());
        let held = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "n!: i64" FROM user_override WHERE entity = ? AND id = ? AND field = ?"#,
            entity,
            id,
            name
        )
        .fetch_one(self.conn())
        .await?
            > 0;
        if held {
            return self.note_source(field, id, Some(Source::User)).await;
        }
        let claims = read_claims(self.conn(), field.entity(), id, Some(field)).await?;
        let won = consensus(field, &claims);
        let valued = self.write_shown(field, id, shown, &won).await?;
        let sourced = self.note_source(field, id, won.shown.first().map(|c| c.source)).await?;
        Ok(valued || sourced)
    }

    async fn write_shown(&mut self, field: FieldId, id: i64, shown: Shown, won: &Consensus<'_>) -> Result<bool> {
        let table = field.entity().as_str();
        let value = won.shown.first().map(|c| c.value.as_str());
        let done = match shown {
            Shown::Elsewhere | Shown::Tags | Shown::Labels | Shown::Series => return Ok(false),
            Shown::Date => {
                let d = value.and_then(PartialDate::parse);
                let (y, m, day) = (
                    d.map(|d| i64::from(d.year())),
                    d.and_then(PartialDate::month).map(i64::from),
                    d.and_then(PartialDate::day).map(i64::from),
                );
                sqlx::query!(
                    "UPDATE release SET date_year = ?1, date_month = ?2, date_day = ?3
                     WHERE id = ?4 AND (date_year IS NOT ?1 OR date_month IS NOT ?2 OR date_day IS NOT ?3)",
                    y,
                    m,
                    day,
                    id
                )
                .execute(self.conn())
                .await?
            }
            Shown::Column(column) => {
                let sql = format!("UPDATE {table} SET {column} = ?1 WHERE id = ?2 AND {column} IS NOT ?1");
                sqlx::query(audited(sql)).bind(value).bind(id).execute(self.conn()).await?
            }
            Shown::Array(column) => {
                let mut all: Vec<&str> = won.shown.iter().map(|c| c.value.as_str()).collect();
                all.sort_unstable();
                let sql = format!("UPDATE {table} SET {column} = ?1 WHERE id = ?2 AND {column} IS NOT ?1");
                sqlx::query(audited(sql)).bind(json!(all).to_string()).bind(id).execute(self.conn()).await?
            }
        };
        Ok(done.rows_affected() > 0)
    }

    /// `sources` names where the shown value came from (no value: the key goes).
    async fn note_source(&mut self, field: FieldId, id: i64, source: Option<Source>) -> Result<bool> {
        let table = field.entity().as_str();
        let path = format!("$.{}", field.name());
        let sql = match source {
            Some(_) => format!(
                "UPDATE {table} SET sources = json_set(sources, ?1, ?2) WHERE id = ?3 AND json_extract(sources, ?1) IS NOT ?2"
            ),
            None => format!(
                "UPDATE {table} SET sources = json_remove(sources, ?1) WHERE id = ?3 AND json_extract(sources, ?1) IS NOT ?2"
            ),
        };
        let done =
            sqlx::query(audited(sql)).bind(path).bind(source.map(Source::as_str)).bind(id).execute(self.conn()).await?;
        Ok(done.rows_affected() > 0)
    }
}

/// How many current and superseded claims each source makes (reports, the perf harness).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimCount {
    pub source: Source,
    pub current: u64,
    pub superseded: u64,
}

impl Store {
    /// Every claim about one entity, oldest first (superseded ones included: "said X until June").
    pub async fn claims(&self, entity: EntityKind, id: i64) -> Result<Vec<Claim>> {
        read_claims(&mut *self.reader().acquire().await?, entity, id, None).await
    }

    /// Which source each shown value came from (the `sources` column). Artists, albums and
    /// editions have one; a recording's shown values are its tracks', so it has none.
    pub async fn shown_sources(&self, entity: EntityKind, id: i64) -> Result<HashMap<String, Source>> {
        if !matches!(entity, EntityKind::Artist | EntityKind::ReleaseGroup | EntityKind::Release) {
            return Ok(HashMap::new());
        }
        let sql = format!("SELECT sources FROM {} WHERE id = ?", entity.as_str());
        let json: Option<String> = sqlx::query_scalar(audited(sql)).bind(id).fetch_optional(self.reader()).await?;
        json.map_or_else(|| Ok(HashMap::new()), |j| serde_json::from_str(&j).map_err(|_| corrupt("sources", j)))
    }

    /// Claims per source.
    pub async fn claim_counts(&self) -> Result<Vec<ClaimCount>> {
        let rows = sqlx::query!(
            r#"SELECT source, SUM(superseded_at IS NULL) AS "current!: i64", SUM(superseded_at IS NOT NULL) AS "old!: i64"
               FROM claim GROUP BY source ORDER BY source"#
        )
        .fetch_all(self.reader())
        .await?;
        rows.into_iter()
            .map(|r| {
                let source = Source::parse(&r.source).ok_or_else(|| corrupt("source", r.source))?;
                Ok(ClaimCount { source, current: u64_of(r.current), superseded: u64_of(r.old) })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::entity::Release;
    use chorus_domain::release::{PartialDate, PrimaryType, SecondaryType};

    use super::*;
    use crate::merge::{Actor, Edit};
    use crate::testutil::{add_file, file, store};

    async fn one<T>(store: &Store, sql: &'static str) -> T
    where
        T: Send + Unpin + sqlx::Type<sqlx::Sqlite> + for<'r> sqlx::Decode<'r, sqlx::Sqlite>,
    {
        sqlx::query_scalar(sql).fetch_one(store.reader()).await.unwrap()
    }

    fn dated(path: &str, title: &str, n: u32, date: &str) -> NewLocalFile {
        let mut f = file(path, title, n, Codec::Opus);
        f.tags.edition.date = PartialDate::parse(date);
        f
    }

    const YEAR: &str = "SELECT date_year FROM release";
    const CURRENT: &str = "SELECT COUNT(*) FROM claim WHERE superseded_at IS NULL";

    /// Three files vote; one retagged file supersedes its own claim and changes the album.
    #[tokio::test]
    async fn an_albums_files_vote_and_a_retag_supersedes() {
        let (store, _dir) = store().await;
        add_file(&store, &dated("Sync/U/1.opus", "Archangel", 1, "2006")).await;
        add_file(&store, &dated("Sync/U/2.opus", "Near Dark", 2, "2007-11-05")).await;
        add_file(&store, &dated("Sync/U/3.opus", "Ghost Hardware", 3, "2007-11-05")).await;
        assert_eq!(one::<i64>(&store, YEAR).await, 2007, "the first file doesn't decide alone");
        assert_eq!(one::<i64>(&store, "SELECT date_day FROM release").await, 5);
        assert_eq!(one::<String>(&store, "SELECT sources FROM release").await, r#"{"date":"file_tag"}"#);

        let before = one::<i64>(&store, CURRENT).await;
        add_file(&store, &dated("Sync/U/3.opus", "Ghost Hardware", 3, "2007-11-05")).await;
        assert_eq!(one::<i64>(&store, "SELECT COUNT(*) FROM claim").await, before, "a reread says nothing new");

        add_file(&store, &dated("Sync/U/2.opus", "Near Dark", 2, "2006")).await;
        assert_eq!(one::<i64>(&store, YEAR).await, 2006);
        assert_eq!(one::<i64>(&store, CURRENT).await, before);
        let old: String = one(&store, "SELECT value FROM claim WHERE superseded_at IS NOT NULL").await;
        assert_eq!(old, "2007-11-05", "what it said before is kept");
    }

    /// The owner's correction wins over any claim, and lifting it brings the consensus back.
    #[tokio::test]
    async fn an_override_holds_until_it_is_undone() {
        let (store, _dir) = store().await;
        add_file(&store, &dated("Sync/U/1.opus", "Archangel", 1, "2006")).await;
        let release: Id<Release> = Id::from_raw(one(&store, "SELECT id FROM release").await);
        let mut tx = store.write().await.unwrap();
        let edit = Edit::ReleaseDate(release, PartialDate::year_only(1999));
        let event = tx.edit(&edit, &Actor::Scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(one::<String>(&store, "SELECT sources FROM release").await, r#"{"date":"user"}"#);
        add_file(&store, &dated("Sync/U/1.opus", "Archangel", 1, "2007")).await;
        assert_eq!(one::<i64>(&store, YEAR).await, 1999, "a rescan doesn't undo the owner");

        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Scan).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(one::<i64>(&store, YEAR).await, 2007, "what the file says today, not when it was edited");
        assert_eq!(one::<String>(&store, "SELECT sources FROM release").await, r#"{"date":"file_tag"}"#);
    }

    /// What a file says about each thing it names, and a hand-named album title's source.
    #[tokio::test]
    async fn a_file_states_its_track_recording_release_and_album() {
        let (store, _dir) = store().await;
        let mut f = dated("Sync/U/1.opus", "Archangel", 1, "2007");
        f.tags.edition.primary_type = Some(PrimaryType::Album);
        f.tags.edition.secondary_types = vec![SecondaryType::Live, SecondaryType::Compilation];
        f.tags.edition.album_from = AlbumFrom::Path;
        let (rec, track) = add_file(&store, &f).await;
        let names = |claims: Vec<Claim>| -> Vec<(String, String, Source)> {
            claims.into_iter().map(|c| (c.field.name().to_owned(), c.value, c.source)).collect()
        };
        let on_track = names(store.claims(EntityKind::Track, track.raw()).await.unwrap());
        assert!(on_track.contains(&("title".into(), "Archangel".into(), Source::FileTag)), "{on_track:?}");
        let on_rec = names(store.claims(EntityKind::Recording, rec.raw()).await.unwrap());
        assert_eq!(on_rec, [("duration".into(), "200000".into(), Source::Audio)], "printed once, on the track");
        let release: i64 = one(&store, "SELECT id FROM release").await;
        let on_release = names(store.claims(EntityKind::Release, release).await.unwrap());
        assert!(on_release.contains(&("title".into(), "Untrue".into(), Source::FilePath)), "{on_release:?}");
        let types: String = one(&store, "SELECT secondary_types FROM release_group").await;
        assert_eq!(types, r#"["compilation","live"]"#);
    }

    /// The schema's lists hold every source, record kind, link state and method of the program.
    #[tokio::test]
    async fn the_schema_knows_every_source_and_field() {
        let (store, _dir) = store().await;
        let (rec, _) = add_file(&store, &file("Sync/U/1.opus", "Archangel", 1, Codec::Opus)).await;
        let mut tx = store.write().await.unwrap();
        for (i, s) in Source::ALL.iter().enumerate() {
            for k in RecordKind::ALL {
                sqlx::query("INSERT INTO source_record (source, kind, external_id, payload, fetched_at) VALUES (?, ?, ?, x'00', 0)")
                    .bind(s.as_str())
                    .bind(k.as_str())
                    .bind(i.to_string())
                    .execute(tx.conn())
                    .await
                    .unwrap();
            }
            sqlx::query(
                "INSERT INTO claim (recording_id, field, value, source, record_id, observed_at) VALUES (?, 'title', 'x', ?, 1, 0)",
            )
            .bind(rec.raw())
            .bind(s.as_str())
            .execute(tx.conn())
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO source_link (recording_id, source, kind, external_id, state, method, confidence, decided_at)
                 VALUES (?, ?, 'recording', 'x', 'linked', 'user', 1.0, 0)",
            )
            .bind(rec.raw())
            .bind(s.as_str())
            .execute(tx.conn())
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO lookup_cache (source, query_key, outcome, looked_up_at) VALUES (?, 'k', 'linked', 0)",
            )
            .bind(s.as_str())
            .execute(tx.conn())
            .await
            .unwrap();
        }
    }
}
