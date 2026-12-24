//! Manual edits (docs/design/MANUAL-EDITS.md): one typed [`Edit`] per field, each one journal
//! event whose undo log restores the old values. A scalar edit is written into the entity's
//! column and recorded in `user_override`, the lock that recomputations respect; a rename makes
//! a `user` alias primary and keeps the old name as an alias.
//!
//! A child of `merge`: it shares the undo log ([`Step`]) and its replay.

use std::borrow::Cow;

use chorus_domain::asset::{OriginBy, Provenance, Service};
use chorus_domain::catalog::ArtistKind;
use chorus_domain::change::{Change, Op};
use chorus_domain::credit::{AliasKind, AliasSource};
use chorus_domain::entity::{Artist, Copy, Genre, Recording, Release, ReleaseGroup, Track};
use chorus_domain::id::Id;
use chorus_domain::identity::Evidence;
use chorus_domain::key::{KeyKind, NameKey, sort_key};
use chorus_domain::release::{PartialDate, PrimaryType, ReleaseStatus};
use chorus_domain::split::NamePart;
use chorus_domain::title::RecordingVersion;
use chorus_metadata::model::{EntityKind, FieldId};
use serde_json::{Map, Value, json};

use super::{Actor, Decision, Relation, Step, audited, corrupt};
use crate::library::TagArtist;
use crate::{Result, StoreError, WriteTx};

/// The tables an edit's undo log may name (beside the merge ones).
pub(super) const TABLES: &[&str] =
    &["artist", "copy", "user_override", "artist_alias", "release_alias", "recording_alias", "credit_rule"];

pub(super) fn is_edit(kind: &str) -> bool {
    matches!(kind, "rename" | "set_override" | "credit_rule")
}

/// One manual edit of one field. Each variant names its entity by row id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    RenameArtist(Id<Artist>, String),
    RenameRelease(Id<Release>, String),
    RenameRecording(Id<Recording>, String),
    ReleaseDate(Id<Release>, Option<PartialDate>),
    ReleaseStatus(Id<Release>, Option<ReleaseStatus>),
    /// ISO 3166-1 alpha-2, upper case.
    ReleaseCountry(Id<Release>, Option<String>),
    ReleaseBarcode(Id<Release>, Option<String>),
    GroupPrimaryType(Id<ReleaseGroup>, Option<PrimaryType>),
    /// Who the album is by, on it and on each of its editions: an old tag naming somebody who made
    /// none of it (owner, 2026-12-16). Its songs keep their artists, and the files their tags.
    GroupArtists(Id<ReleaseGroup>, Vec<NamePart>),
    /// Pin the album's default edition (one of its own), or (`None`) let the rule pick again.
    PinDefaultEdition(Id<ReleaseGroup>, Option<Id<Release>>),
    RecordingVersion(Id<Recording>, Option<RecordingVersion>),
    ArtistKind(Id<Artist>, Option<ArtistKind>),
    ArtistSortName(Id<Artist>, Option<String>),
    ArtistDisambiguation(Id<Artist>, Option<String>),
    /// How two artists belong together (`relate.rs`); `about`: whose page it is said on.
    Relate {
        about: Id<Artist>,
        relation: Relation,
        /// `false` takes back what a person stated.
        holds: bool,
    },
    /// What the artist plays, the main genre first, in the place of what the sources say; `None`: as they say.
    ArtistGenres(Id<Artist>, Option<Vec<String>>),
    /// `true` hides the recording; `false` shows it again.
    HideRecording(Id<Recording>, bool),
    /// What a genre is called, whatever a source calls it. The name of another genre is refused while something
    /// is of that one.
    RenameGenre(Id<Genre>, String),
    /// `true`: in no list, and no song shows it; `false`: shown again.
    HideGenre(Id<Genre>, bool),
    CopyProvenance(Id<Copy>, Provenance),
    /// The service a download or a purchase came from (`None`: none, or not known). Like
    /// [`Self::CopyProvenance`], it makes the copy's whole origin the owner's: no scan or
    /// download record replaces it ([`OriginBy::Owner`]).
    CopyService(Id<Copy>, Option<Service>),
    /// Move a track (with its copies) to a disc of another edition, or within its own; at the
    /// end of the disc when `position` is `None`. Locked: a rescan keeps it there.
    MoveTrack {
        track: Id<Track>,
        release: Id<Release>,
        disc: u32,
        position: Option<u32>,
    },
    /// Read the printed `text` as `parts` wherever a credit prints it (`credit_rule.rs`).
    CreditRule {
        text: String,
        parts: Vec<NamePart>,
    },
}

/// Where a track is before a move.
pub(super) struct TrackAt {
    pub(super) release: i64,
    pub(super) medium: i64,
    pub(super) recording: i64,
}

/// Where a scalar edit lands: the row, the columns and their new values, and the override row.
pub(super) struct Place {
    pub(super) table: &'static str,
    pub(super) id: i64,
    /// `user_override.entity` / `.field`.
    pub(super) entity: &'static str,
    pub(super) field: &'static str,
    pub(super) columns: Vec<(&'static str, Value)>,
    /// The override's value; `None`: the edit removes the lock instead.
    pub(super) lock: Option<Value>,
}

/// A credit as one text.
fn printed(parts: &[NamePart]) -> String {
    parts.iter().flat_map(|p| [p.name.trim(), p.join.as_str()]).collect()
}

fn text(v: Option<&str>) -> Value {
    v.map_or(Value::Null, |s| Value::String(s.to_owned()))
}

fn country(v: Option<&String>) -> Result<Option<String>> {
    let c = clean(v, "country")?;
    if c.as_ref().is_some_and(|c| c.len() != 2 || !c.bytes().all(|b| b.is_ascii_uppercase())) {
        return Err(StoreError::Refused("a country is two upper-case letters (ISO 3166-1)".into()));
    }
    Ok(c)
}

/// A trimmed, non-empty text, or a refusal naming the field.
fn clean(v: Option<&String>, field: &str) -> Result<Option<String>> {
    match v.map(|s| s.trim()) {
        Some("") => Err(StoreError::Refused(format!("{field} can't be empty (send null to clear it)"))),
        // SQLite counts a text up to its first NUL.
        Some(text) if text.contains('\0') => Err(StoreError::Refused(format!("{field} holds a character no name has"))),
        other => Ok(other.map(str::to_owned)),
    }
}

impl Edit {
    /// The journal's entity and row for this edit (a copy's edits are journalled on its
    /// recording, the entity the journal can name).
    fn label(&self) -> (&'static str, &'static str) {
        match self {
            Self::RenameArtist(..) => ("artist", "name"),
            Self::RenameRelease(..) => ("release", "title"),
            Self::RenameRecording(..) => ("recording", "title"),
            Self::ReleaseDate(..) => ("release", "date"),
            Self::ReleaseStatus(..) => ("release", "status"),
            Self::ReleaseCountry(..) => ("release", "country"),
            Self::ReleaseBarcode(..) => ("release", "barcode"),
            Self::GroupPrimaryType(..) => ("release_group", "primary_type"),
            Self::GroupArtists(..) => ("release_group", "credit"),
            Self::PinDefaultEdition(..) => ("release_group", "default_edition"),
            Self::RecordingVersion(..) => ("recording", "version"),
            Self::ArtistKind(..) => ("artist", "kind"),
            Self::ArtistSortName(..) => ("artist", "sort_name"),
            Self::ArtistDisambiguation(..) => ("artist", "disambiguation"),
            Self::Relate { .. } => ("artist", "relation"),
            Self::ArtistGenres(..) => ("artist", "genre"),
            Self::HideRecording(..) => ("recording", "hidden"),
            Self::RenameGenre(..) => ("genre", "name"),
            Self::HideGenre(..) => ("genre", "hidden"),
            Self::CopyProvenance(..) => ("copy", "provenance"),
            Self::CopyService(..) => ("copy", "service"),
            Self::MoveTrack { .. } => ("track", "release"),
            Self::CreditRule { .. } => ("artist", "credit"),
        }
    }

    /// Where a scalar edit lands; `None` for renames.
    fn place(&self) -> Result<Option<Place>> {
        let (entity, field) = self.label();
        let p = |table, id: i64, columns: Vec<(&'static str, Value)>, lock: Option<Value>| {
            Some(Place { table, id, entity, field, columns, lock })
        };
        Ok(match self {
            // Renames add aliases; a move needs the database to find its disc ([`WriteTx::move_track`]);
            // a credit rule re-reads credits (`credit_rule.rs`); an album's artists are looked up or made; a relation
            // is a row of its own.
            Self::RenameArtist(..)
            | Self::RenameRelease(..)
            | Self::RenameRecording(..)
            | Self::MoveTrack { .. }
            | Self::GroupArtists(..)
            | Self::Relate { .. }
            | Self::CreditRule { .. } => None,
            Self::ReleaseDate(id, d) => {
                let parts = [
                    ("date_year", d.map_or(Value::Null, |d| json!(d.year()))),
                    ("date_month", d.and_then(PartialDate::month).map_or(Value::Null, |m| json!(m))),
                    ("date_day", d.and_then(PartialDate::day).map_or(Value::Null, |x| json!(x))),
                ];
                let lock = d.map_or(Value::Null, |d| Value::String(d.to_string()));
                p("release", id.raw(), parts.to_vec(), Some(lock))
            }
            Self::ReleaseStatus(id, s) => {
                let v = text(s.map(ReleaseStatus::as_str));
                p("release", id.raw(), vec![("status", v.clone())], Some(v))
            }
            Self::ReleaseCountry(id, c) => {
                let v = text(country(c.as_ref())?.as_deref());
                p("release", id.raw(), vec![("country", v.clone())], Some(v))
            }
            Self::ReleaseBarcode(id, b) => {
                let v = text(clean(b.as_ref(), "barcode")?.as_deref());
                p("release", id.raw(), vec![("barcode", v.clone())], Some(v))
            }
            Self::GroupPrimaryType(id, t) => {
                let v = text(t.map(PrimaryType::as_str));
                p("release_group", id.raw(), vec![("primary_type", v.clone())], Some(v))
            }
            // The pin is its own lock (`default_pinned`); no override row.
            Self::PinDefaultEdition(id, pick) => {
                let columns = vec![
                    ("default_pinned", json!(i64::from(pick.is_some()))),
                    ("default_release_id", pick.map_or(Value::Null, |r| json!(r.raw()))),
                ];
                p("release_group", id.raw(), columns, None)
            }
            Self::RecordingVersion(id, x) => {
                let v = text(x.map(RecordingVersion::as_str));
                p("recording", id.raw(), vec![("version", v.clone())], Some(v))
            }
            Self::ArtistKind(id, k) => {
                let v = text(k.map(ArtistKind::as_str));
                p("artist", id.raw(), vec![("kind", v.clone())], Some(v))
            }
            Self::ArtistSortName(id, s) | Self::ArtistDisambiguation(id, s) => {
                let v = text(clean(s.as_ref(), field)?.as_deref());
                p("artist", id.raw(), vec![(field, v.clone())], Some(v))
            }
            Self::HideRecording(_, hide) | Self::HideGenre(_, hide) => {
                p(entity, self.subject(), vec![(field, json!(i64::from(*hide)))], hide.then_some(Value::Bool(true)))
            }
            // No column of its own: `track_genre` reads the lock.
            Self::ArtistGenres(id, genres) => p("artist", id.raw(), Vec::new(), genres.as_ref().map(|g| json!(g))),
            Self::RenameGenre(id, name) => {
                let v = text(clean(Some(name), "the name")?.as_deref());
                p("genre", id.raw(), vec![("name", v.clone())], Some(v))
            }
            Self::CopyProvenance(id, prov) => {
                let v = Value::String(prov.as_str().to_owned());
                p("copy", id.raw(), vec![("provenance", v.clone()), owner_origin()], Some(v))
            }
            Self::CopyService(id, service) => {
                let v = text(service.map(Service::as_str));
                p("copy", id.raw(), vec![("service", v.clone()), owner_origin()], Some(v))
            }
        })
    }

    /// The row id the edit is about, as the journal names it (a copy: its recording).
    fn subject(&self) -> i64 {
        match self {
            Self::RenameArtist(id, _)
            | Self::ArtistKind(id, _)
            | Self::ArtistSortName(id, _)
            | Self::ArtistDisambiguation(id, _)
            | Self::ArtistGenres(id, _)
            | Self::Relate { about: id, .. } => id.raw(),
            Self::RenameRelease(id, _)
            | Self::ReleaseDate(id, _)
            | Self::ReleaseStatus(id, _)
            | Self::ReleaseCountry(id, _)
            | Self::ReleaseBarcode(id, _) => id.raw(),
            Self::RenameRecording(id, _) | Self::RecordingVersion(id, _) | Self::HideRecording(id, _) => id.raw(),
            Self::GroupPrimaryType(id, _) | Self::PinDefaultEdition(id, _) | Self::GroupArtists(id, _) => id.raw(),
            Self::CopyProvenance(id, _) | Self::CopyService(id, _) => id.raw(),
            Self::RenameGenre(id, _) | Self::HideGenre(id, _) => id.raw(),
            Self::MoveTrack { track, .. } => track.raw(),
            Self::CreditRule { .. } => 0,
        }
    }

    /// The journal's event kind.
    const fn kind(&self) -> &'static str {
        match self {
            Self::RenameArtist(..) | Self::RenameRelease(..) | Self::RenameRecording(..) | Self::RenameGenre(..) => {
                "rename"
            }
            Self::CreditRule { .. } => "credit_rule",
            _ => "set_override",
        }
    }
}

/// A copy's origin edited by hand is the owner's from then on (undo puts back who had set it).
fn owner_origin() -> (&'static str, Value) {
    ("origin_by", Value::String(OriginBy::Owner.as_str().to_owned()))
}

/// The sync change telling clients to refetch what an edit touched.
fn change_of(entity: &str, id: i64) -> Option<Change> {
    match entity {
        "artist" => Some(Change::Artist { id: Id::from_raw(id), op: Op::Upsert }),
        "release" => Some(Change::Release { id: Id::from_raw(id), op: Op::Upsert }),
        "recording" => Some(Change::Recording { id: Id::from_raw(id), op: Op::Upsert }),
        _ => None,
    }
}

/// What the journal keeps of an edit, added to `about` (which entity, and which of its fields).
fn payload_of(edit: &Edit, moving: Option<&TrackAt>, about: Value) -> Result<Value> {
    let mut payload = about;
    payload["value"] = match edit {
        Edit::RenameArtist(_, t) | Edit::RenameRelease(_, t) | Edit::RenameRecording(_, t) => json!(t.trim()),
        Edit::PinDefaultEdition(_, pick) => pick.map_or(Value::Null, |r| json!(r.raw())),
        Edit::MoveTrack { release, .. } => json!(release.raw()),
        Edit::CreditRule { text, .. } => json!(text),
        Edit::GroupArtists(_, parts) => json!(printed(parts)),
        Edit::Relate { relation, holds, .. } => json!(holds.then_some(relation.kind.as_str())),
        _ => edit.place()?.and_then(|p| p.lock).unwrap_or(Value::Null),
    };
    match (edit, moving) {
        (Edit::CopyProvenance(id, _) | Edit::CopyService(id, _), _) => payload["copy"] = json!(id.raw()),
        (Edit::CreditRule { parts, .. }, _) => {
            payload["parts"] = parts.iter().map(|p| json!({"name": p.name, "join": p.join})).collect();
        }
        (Edit::Relate { relation: r, .. }, _) => payload["related"] = json!([r.from.raw(), r.to.raw()]),
        (Edit::MoveTrack { track, release, .. }, Some(at)) => {
            payload["track"] = json!(track.raw());
            payload["releases"] = json!([at.release, release.raw()]);
        }
        _ => {}
    }
    Ok(payload)
}

impl WriteTx {
    /// Apply one manual edit as one journal event (its id is returned). The entity must exist;
    /// a value the schema refuses is a `Refused`, not a database error.
    pub async fn edit(&mut self, edit: &Edit, actor: &Actor) -> Result<i64> {
        self.edit_because(edit, actor, vec![Evidence::User]).await
    }

    /// [`Self::edit`], journaled with this evidence (a source's claim the person took).
    pub async fn edit_because(&mut self, edit: &Edit, actor: &Actor, evidence: Vec<Evidence>) -> Result<i64> {
        let why = Decision { actor: actor.clone(), evidence, confidence: None, scorer: None, features: None };
        let edit = &*self.as_spelled(edit).await?;
        let (_, field) = edit.label();
        let mut steps = Vec::new();
        let moving = match edit {
            Edit::MoveTrack { track, release, .. } => Some(self.check_move(*track, *release).await?),
            _ => None,
        };
        let (journal_entity, journal_id) = self.journaled_as(edit, moving.as_ref()).await?;
        if let Edit::PinDefaultEdition(group, Some(release)) = edit {
            self.require_edition_of(*group, *release).await?;
        }
        let mut payload =
            payload_of(edit, moving.as_ref(), json!({"entity": journal_entity, "id": journal_id, "field": field}))?;
        let event = self.write_event(&crate::library::public_id(), edit.kind(), actor, &payload, &why, None).await?;
        match (edit, &moving, edit.place()?) {
            (Edit::MoveTrack { track, release, disc, position }, Some(at), _) => {
                self.move_track(*track, at, *release, *disc, *position, event, &mut steps).await?;
            }
            (Edit::CreditRule { text, parts }, ..) => {
                let credits = self.write_credit_rule(text, parts, event, &mut steps).await?;
                // For the undo's sync changes: the credits re-read and the artists made.
                payload["credits"] = json!(credits);
                payload["created"] = created_artists(&steps);
                let text = payload.to_string();
                sqlx::query!("UPDATE event SET payload = ? WHERE id = ?", text, event).execute(self.conn()).await?;
            }
            (Edit::GroupArtists(group, parts), ..) => {
                payload["credits"] = json!(self.set_group_artists(*group, parts, event, &mut steps).await?);
                let text = payload.to_string();
                sqlx::query!("UPDATE event SET payload = ? WHERE id = ?", text, event).execute(self.conn()).await?;
            }
            (Edit::Relate { relation, holds, .. }, ..) => self.relate(*relation, *holds, &mut steps).await?,
            (_, _, Some(place)) => self.set_edited(edit, &place, event, &mut steps).await?,
            _ => self.rename(edit, &mut steps).await?,
        }
        self.save_steps(event, &steps).await?;
        if matches!(
            edit,
            Edit::HideRecording(..)
                | Edit::PinDefaultEdition(..)
                | Edit::MoveTrack { .. }
                | Edit::CreditRule { .. }
                | Edit::GroupArtists(..)
        ) {
            self.settle_library().await?;
        }
        if let Edit::HideRecording(id, _) = edit {
            self.record_albums_of(id.raw()).await?;
        }
        self.record_edit(edit, journal_entity, journal_id).await?;
        self.record_releases(&payload);
        Ok(event)
    }

    /// The entity the journal names for an edit, and its row.
    async fn journaled_as(&mut self, edit: &Edit, moving: Option<&TrackAt>) -> Result<(&'static str, Option<i64>)> {
        Ok(match (edit, moving) {
            (Edit::CopyProvenance(id, _) | Edit::CopyService(id, _), _) => {
                ("recording", Some(self.copy_recording(id.raw()).await?))
            }
            (_, Some(at)) => ("recording", Some(at.recording)),
            // The artist the rule stops naming, if a credit prints the text yet.
            (Edit::CreditRule { text, parts }, _) => {
                ("artist", self.credit_rule_subjects(text, parts).await?.first().copied())
            }
            _ => (edit.label().0, Some(edit.subject())),
        })
    }

    /// The edit with its genres as they are spelled here; another one as it is.
    async fn as_spelled<'e>(&mut self, edit: &'e Edit) -> Result<Cow<'e, Edit>> {
        Ok(match edit {
            Edit::ArtistGenres(id, Some(genres)) => {
                Cow::Owned(Edit::ArtistGenres(*id, Some(self.genres_named(genres).await?)))
            }
            _ => Cow::Borrowed(edit),
        })
    }

    /// Tell every device what an edit changed.
    async fn record_edit(&mut self, edit: &Edit, entity: &str, id: Option<i64>) -> Result<()> {
        match edit {
            Edit::HideRecording(id, true) => self.record(Change::Recording { id: *id, op: Op::Delete }),
            Edit::CopyProvenance(..) | Edit::CopyService(..) => {
                self.record(Change::Assets { recording: Id::from_raw(id.unwrap_or_default()) });
            }
            _ => {
                if let Some(c) = id.and_then(|id| change_of(entity, id)) {
                    self.record(c);
                }
            }
        }
        if let Edit::GroupPrimaryType(id, _) | Edit::PinDefaultEdition(id, _) | Edit::GroupArtists(id, _) = edit {
            // Clients see an album through its editions' changes.
            for r in self.group_releases(id.raw()).await? {
                self.record(Change::Release { id: Id::from_raw(r), op: Op::Upsert });
            }
        }
        Ok(())
    }

    /// The album's artists and its editions'; the credits before and after, for the sync changes.
    /// An artist or credit made for it stays after an undo (another album may name it by then); without
    /// an album it is in no list.
    pub(super) async fn set_group_artists(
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
    pub(super) async fn check_move(&mut self, track: Id<Track>, release: Id<Release>) -> Result<TrackAt> {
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
    pub(super) async fn move_track(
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
    pub(super) fn record_releases(&mut self, payload: &Value) {
        for r in payload["releases"].as_array().into_iter().flatten().filter_map(Value::as_i64) {
            self.record(Change::Release { id: Id::from_raw(r), op: Op::Upsert });
        }
    }

    /// A song hidden or shown again changes the page of every album it is on.
    async fn record_albums_of(&mut self, recording: i64) -> Result<()> {
        for r in self.releases_of(&[recording]).await? {
            self.record(Change::Release { id: Id::from_raw(r), op: Op::Upsert });
        }
        Ok(())
    }

    /// A pin must name one of the album's own editions.
    async fn require_edition_of(&mut self, group: Id<ReleaseGroup>, release: Id<Release>) -> Result<()> {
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

    async fn copy_recording(&mut self, copy: i64) -> Result<i64> {
        sqlx::query_scalar!(r#"SELECT recording_id AS "r!: i64" FROM copy WHERE id = ?"#, copy)
            .fetch_optional(self.conn())
            .await?
            .ok_or(StoreError::NotFound("copy"))
    }

    pub(super) async fn group_releases(&mut self, group: i64) -> Result<Vec<i64>> {
        Ok(sqlx::query_scalar!(r#"SELECT id AS "id!: i64" FROM release WHERE release_group_id = ?"#, group)
            .fetch_all(self.conn())
            .await?)
    }

    /// An edited field's shown source is recomputed with the claims (`claim.rs`); edits of what no
    /// source states (a hidden song, a pinned edition) have none.
    fn touch_named(&mut self, entity: &str, field: &str, id: i64) {
        if let Some(f) = EntityKind::parse(entity).and_then(|e| FieldId::parse(e, field)) {
            self.touch_field(f, id);
        }
    }

    /// One row as a JSON object over `columns` (`None`: no such row).
    async fn row_values(
        &mut self,
        table: &'static str,
        id: i64,
        columns: &[&str],
    ) -> Result<Option<Map<String, Value>>> {
        let parts: Vec<String> = columns.iter().map(|c| format!("'{c}', \"{c}\"")).collect();
        let sql = format!("SELECT json_object({}) FROM \"{table}\" WHERE id = ?", parts.join(", "));
        let text: Option<String> = sqlx::query_scalar(audited(sql)).bind(id).fetch_optional(self.conn()).await?;
        text.map(|t| match serde_json::from_str::<Value>(&t) {
            Ok(Value::Object(m)) => Ok(m),
            _ => Err(corrupt("event", &t)),
        })
        .transpose()
    }

    /// A scalar edit: the column(s), then the lock (any old lock is replaced, and logged).
    pub(super) async fn set_field(&mut self, place: &Place, event: i64, steps: &mut Vec<Step>) -> Result<()> {
        self.touch_named(place.entity, place.field, place.id);
        let names: Vec<&str> = place.columns.iter().map(|(c, _)| *c).collect();
        let before = self.row_values(place.table, place.id, &names).await?.ok_or(StoreError::NotFound(place.table))?;
        if !names.is_empty() {
            steps.push(Step::Updated { table: place.table.into(), key: obj(&[("id", json!(place.id))]), before });
            let set = names.iter().map(|c| format!("\"{c}\" = ?")).collect::<Vec<_>>().join(", ");
            let sql = format!("UPDATE \"{}\" SET {set} WHERE id = ?", place.table);
            let mut q = sqlx::query(audited(sql));
            for (_, v) in &place.columns {
                q = super::bind_value(q, v, false);
            }
            q.bind(place.id).execute(self.conn()).await.map_err(refused_by_check)?;
        }

        let old = sqlx::query!(
            r#"SELECT value AS "value!: String", event_id FROM user_override WHERE entity = ? AND id = ? AND field = ?"#,
            place.entity,
            place.id,
            place.field
        )
        .fetch_optional(self.conn())
        .await?;
        if let Some(o) = old {
            steps.push(Step::Deleted {
                table: "user_override".into(),
                row: obj(&[
                    ("entity", json!(place.entity)),
                    ("id", json!(place.id)),
                    ("field", json!(place.field)),
                    ("value", json!(o.value)),
                    ("event_id", json!(o.event_id)),
                ]),
            });
            sqlx::query!(
                "DELETE FROM user_override WHERE entity = ? AND id = ? AND field = ?",
                place.entity,
                place.id,
                place.field
            )
            .execute(self.conn())
            .await?;
        }
        if let Some(lock) = &place.lock {
            let v = lock.to_string();
            sqlx::query!(
                "INSERT INTO user_override (entity, id, field, value, event_id) VALUES (?, ?, ?, ?, ?)",
                place.entity,
                place.id,
                place.field,
                v,
                event
            )
            .execute(self.conn())
            .await?;
            steps.push(Step::Inserted {
                table: "user_override".into(),
                keys: vec![obj(&[
                    ("entity", json!(place.entity)),
                    ("id", json!(place.id)),
                    ("field", json!(place.field)),
                ])],
            });
        }
        Ok(())
    }

    /// A rename: the new name becomes the primary alias with source `user`; the old one stays.
    pub(super) async fn rename(&mut self, edit: &Edit, steps: &mut Vec<Step>) -> Result<()> {
        let (table, owner, id, name) = match edit {
            Edit::RenameArtist(id, n) => ("artist_alias", "artist_id", id.raw(), n),
            Edit::RenameRelease(id, n) => ("release_alias", "release_id", id.raw(), n),
            Edit::RenameRecording(id, n) => ("recording_alias", "recording_id", id.raw(), n),
            _ => return Err(corrupt("event", &"rename of a field")),
        };
        let name = clean(Some(name), "the name")?.unwrap_or_default();
        let owner_table = table.trim_end_matches("_alias");
        if self.row_values(owner_table_static(owner_table), id, &["id"]).await?.is_none() {
            return Err(StoreError::NotFound(owner_table_static(owner_table)));
        }
        let user = AliasSource::User.as_str();
        // The current primary, if any, steps down.
        let sql = format!("SELECT text, source FROM \"{table}\" WHERE \"{owner}\" = ? AND is_primary = 1");
        let current: Option<(String, String)> =
            sqlx::query_as(audited(sql)).bind(id).fetch_optional(self.conn()).await?;
        if let Some((text, source)) = &current {
            if *text == name && source == user {
                return Err(StoreError::Refused("it already has that name".into()));
            }
            steps.push(Step::Updated {
                table: table.into(),
                key: obj(&[(owner, json!(id)), ("text", json!(text))]),
                before: obj(&[("is_primary", json!(1))]),
            });
            let sql = format!("UPDATE \"{table}\" SET is_primary = 0 WHERE \"{owner}\" = ? AND is_primary = 1");
            sqlx::query(audited(sql)).bind(id).execute(self.conn()).await?;
        }
        // The new name: promote an existing alias of that text, or add one.
        let sql = format!("SELECT source, is_primary FROM \"{table}\" WHERE \"{owner}\" = ? AND text = ?");
        let existing: Option<(String, i64)> =
            sqlx::query_as(audited(sql)).bind(id).bind(&name).fetch_optional(self.conn()).await?;
        if let Some((source, primary)) = existing {
            steps.push(Step::Updated {
                table: table.into(),
                key: obj(&[(owner, json!(id)), ("text", json!(name))]),
                before: obj(&[("source", json!(source)), ("is_primary", json!(primary))]),
            });
            let sql = format!("UPDATE \"{table}\" SET source = ?, is_primary = 1 WHERE \"{owner}\" = ? AND text = ?");
            sqlx::query(audited(sql)).bind(user).bind(id).bind(&name).execute(self.conn()).await?;
        } else {
            if table == "artist_alias" {
                let key = NameKey::artist(&name);
                let (key, sort, kind) = (key.as_str(), sort_key(&name, KeyKind::Artist), AliasKind::Name.as_str());
                sqlx::query!(
                    "INSERT INTO artist_alias (artist_id, text, key, sort_key, kind, source, is_primary) VALUES (?, ?, ?, ?, ?, ?, 1)",
                    id,
                    name,
                    key,
                    sort,
                    kind,
                    user
                )
                .execute(self.conn())
                .await?;
            } else {
                let sql =
                    format!("INSERT INTO \"{table}\" (\"{owner}\", text, source, is_primary) VALUES (?, ?, ?, 1)");
                sqlx::query(audited(sql)).bind(id).bind(&name).bind(user).execute(self.conn()).await?;
            }
            steps.push(Step::Inserted {
                table: table.into(),
                keys: vec![obj(&[(owner, json!(id)), ("text", json!(name))])],
            });
        }
        Ok(())
    }

    /// After an edit's undo: the scan's rules run again (a lifted hide), and clients refetch.
    pub(super) async fn after_edit_undo(&mut self, payload: &Value) -> Result<()> {
        self.settle_library().await?;
        for c in payload["credits"].as_array().into_iter().flatten().filter_map(Value::as_i64) {
            self.record_credit_users(c).await?;
        }
        for a in payload["created"].as_array().into_iter().flatten().filter_map(Value::as_i64) {
            self.record(Change::Artist { id: Id::from_raw(a), op: Op::Delete });
        }
        for a in payload["related"].as_array().into_iter().flatten().filter_map(Value::as_i64) {
            self.record(Change::Artist { id: Id::from_raw(a), op: Op::Upsert });
        }
        let entity = payload["entity"].as_str().unwrap_or_default();
        let Some(id) = payload["id"].as_i64() else {
            // Only a credit rule that no credit printed yet names no entity.
            return if payload.get("parts").is_some() { Ok(()) } else { Err(corrupt("event", payload)) };
        };
        if entity == "recording" {
            self.record_albums_of(id).await?;
        }
        if let Some(c) = change_of(entity, id) {
            self.record(c);
        }
        if entity == "genre" && payload["field"] == "name" {
            self.after_genre_rename_undo(id, payload).await?;
        }
        self.touch_named(entity, payload["field"].as_str().unwrap_or_default(), id);
        self.record_releases(payload);
        if entity == "release" && payload["field"] == "numbers" {
            self.note_numbered(Id::from_raw(id)).await?;
        }
        if payload.get("copy").is_some() {
            self.record(Change::Assets { recording: Id::from_raw(id) });
        }
        if entity == "release_group" {
            for r in self.group_releases(id).await? {
                self.record(Change::Release { id: Id::from_raw(r), op: Op::Upsert });
            }
        }
        Ok(())
    }
}

/// The artists an undo log made (a credit rule naming someone new).
fn created_artists(steps: &[Step]) -> Value {
    steps
        .iter()
        .filter_map(|s| match s {
            Step::Inserted { table, keys } if table == "artist" => {
                Some(keys.iter().filter_map(|k| k.get("id").cloned()))
            }
            _ => None,
        })
        .flatten()
        .collect()
}

/// The owner tables of the alias tables, as `'static` names (never from data).
fn owner_table_static(t: &str) -> &'static str {
    match t {
        "artist" => "artist",
        "release" => "release",
        _ => "recording",
    }
}

pub(super) fn obj(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect()
}

/// A CHECK constraint refusing a value is the caller's mistake.
fn refused_by_check(e: sqlx::Error) -> StoreError {
    match &e {
        sqlx::Error::Database(d) if d.message().contains("CHECK") => {
            StoreError::Refused(format!("the value is not allowed: {}", d.message()))
        }
        _ => StoreError::Db(e),
    }
}

impl crate::Store {
    /// The recording a copy belongs to (row id).
    pub async fn copy_recording(&self, copy: Id<Copy>) -> Result<i64> {
        let raw = copy.raw();
        sqlx::query_scalar!(r#"SELECT recording_id AS "r!: i64" FROM copy WHERE id = ?"#, raw)
            .fetch_optional(self.reader())
            .await?
            .ok_or(StoreError::NotFound("copy"))
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;

    use super::*;
    use crate::AlbumOrder;
    use crate::testutil::{add_file, artist, file, store};

    /// An artist's genres by hand: known spellings, in the place of the sources', and undone.
    #[tokio::test]
    async fn an_artists_genres_can_be_set_by_hand_and_taken_back() {
        let (store, _dir) = store().await;
        let (_, track) = add_file(&store, &file("B/1.opus", "Archangel", 1, Codec::Opus)).await;
        let who = store.track(track).await.unwrap().unwrap().artist_id.unwrap();
        let genres = async || store.track(track).await.unwrap().unwrap().genres;
        let set = async |genres: &[&str]| {
            let mut tx = store.write().await.unwrap();
            let edit = Edit::ArtistGenres(who, Some(genres.iter().map(|g| (*g).to_owned()).collect()));
            let event = tx.edit(&edit, &Actor::Auto).await;
            tx.commit().await.unwrap();
            event
        };
        set(&["Hip Hop"]).await.unwrap();
        let event = set(&["Dubstep", "hip-hop", "dubstep "]).await.unwrap();
        assert_eq!(genres().await, ["Dubstep", "Hip Hop"], "in their order, each once, as it was first spelled");
        assert_eq!(store.genres_shown(&[who]).await.unwrap()[&who], ["Dubstep", "Hip Hop"]);
        let mut tx = store.write().await.unwrap();
        tx.undo_event(event, &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(genres().await, ["Hip Hop"]);
        assert!(matches!(set(&[" "]).await, Err(StoreError::Refused(_))));

        let mut tx = store.write().await.unwrap();
        tx.edit(&Edit::ArtistGenres(who, None), &Actor::Auto).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!(genres().await, [""; 0], "as the sources say: nothing");
    }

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
