//! The sources explorer (METADATA.md §11): what every source says about one entity, the links to
//! the sources' records, and a person's corrections (link by hand, "this match is wrong").
//! Reads of the store only; asking a source is [`super::Metadata`]'s.

use chorus_domain::catalog::ArtistKind;
use chorus_domain::entity::{Artist, Recording, Release, ReleaseGroup};
use chorus_domain::id::Id;
use chorus_domain::identity::Evidence;
use chorus_domain::release::{PartialDate, PrimaryType, ReleaseStatus};
use chorus_domain::title::RecordingVersion;
use chorus_metadata::consensus::{FieldPolicy, policy};
use chorus_metadata::model::{ArtistField, RecordingField, ReleaseField, ReleaseGroupField};
use chorus_metadata::model::{Claim, FieldId, LinkMethod, Source};
use chorus_store::{Actor, ClaimCount, Decision, Edit, Linked, SourceCounts, SourceLink, StoredSourceLink};

pub use chorus_metadata::model::{EntityKind, RecordKind, RecordRef};

use crate::error::{Result, ServiceError};
use crate::services::write;

crate::services::area!(
    /// The sources explorer's reads and hand corrections.
    Explore,
    sources
);

/// One entity as the sources see it.
#[derive(Debug, Clone, PartialEq)]
pub struct Explored {
    /// Fields some source spoke about or a value is shown for, in the brain's field order.
    pub fields: Vec<ExploredField>,
    pub links: Vec<StoredSourceLink>,
}

/// One field: its policy, the shown value's source, every claim.
#[derive(Debug, Clone, PartialEq)]
pub struct ExploredField {
    pub field: FieldId,
    pub policy: FieldPolicy,
    pub shown_from: Option<Source>,
    /// The current claims name more than one value (never for a `union` field, which keeps them all).
    pub disagreement: bool,
    /// Current first, then superseded; oldest first within each.
    pub claims: Vec<Claim>,
}

/// What every source has said, per source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub claims: Vec<ClaimCount>,
    pub links: Vec<SourceCounts>,
}

impl Explore<'_> {
    /// Every field's claims and the shown value's source, and the entity's links.
    pub async fn of(&self, entity: EntityKind, id: i64) -> Result<Explored> {
        let claims = self.store.claims(entity, id).await?;
        let shown = self.store.shown_sources(entity, id).await?;
        let links = self.store.source_links(entity, id).await?;
        let fields = FieldId::all()
            .filter(|f| f.entity() == entity)
            .filter_map(|field| {
                let shown_from = shown.get(field.name()).copied();
                let mut of: Vec<Claim> = claims.iter().filter(|c| c.field == field).cloned().collect();
                (shown_from.is_some() || !of.is_empty()).then(|| {
                    // Stable: oldest first stays within each half.
                    of.sort_by_key(|c| !c.is_current());
                    let policy = policy(field);
                    ExploredField { field, policy, shown_from, disagreement: disagree(policy, &of), claims: of }
                })
            })
            .collect();
        Ok(Explored { fields, links })
    }

    /// Claims and links per source.
    pub async fn status(&self) -> Result<Status> {
        Ok(Status { claims: self.store.claim_counts().await?, links: self.store.source_counts().await? })
    }

    /// Link the entity to a source's record by hand: one journaled, undoable decision. A pair a
    /// person refused before is linked again (a person may).
    pub async fn link(&self, entity: EntityKind, id: i64, record: RecordRef, actor: &Actor) -> Result<Linked> {
        let link = SourceLink { entity, id, record, method: LinkMethod::User, confidence: 1.0 };
        write(self.store, async |tx| tx.link_source((entity, id), &[link], &Decision::by_hand(actor)).await).await
    }

    /// "This match is wrong": lift the entity's links to `source` and keep them from coming back
    /// (or, with no link, refuse the candidates waiting in the inbox). The events it made.
    pub async fn unlink(&self, entity: EntityKind, id: i64, source: Source, actor: &Actor) -> Result<Vec<i64>> {
        write(self.store, async |tx| tx.unlink_source(entity, id, source, actor).await).await
    }

    /// "Use this value": the field takes what `source` says now, as a manual edit (an override
    /// a rescan respects, one journal event naming the claim, undone like any edit). Refused when
    /// no current claim of `source` says `value`, or the field has no manual edit. The event.
    pub async fn use_claim(
        &self,
        at: (EntityKind, i64),
        field: FieldId,
        source: Source,
        value: &str,
        actor: &Actor,
    ) -> Result<i64> {
        let (entity, id) = at;
        let claims = self.store.claims(entity, id).await?;
        if !claims.iter().any(|c| c.is_current() && c.field == field && c.source == source && c.value == value) {
            return Err(ServiceError::NotFound("a current claim of that source with that value"));
        }
        let edit = edit_for(field, id, value).map_err(|why| ServiceError::Refused(why.to_owned()))?;
        let because = vec![Evidence::Claim { source, value: value.to_owned() }];
        write(self.store, async |tx| tx.edit_because(&edit, actor, because).await).await
    }
}

/// The manual edit that gives `field` of entity `id` this stated value; why not, when it can't.
/// Fields without one (credits, MBIDs, union fields) and values that don't read as the field's
/// type are refused rather than guessed.
pub fn edit_for(field: FieldId, id: i64, value: &str) -> Result<Edit, &'static str> {
    match field {
        FieldId::Artist(f) => artist_edit(f, Id::from_raw(id), value),
        FieldId::ReleaseGroup(ReleaseGroupField::PrimaryType) => {
            Ok(Edit::GroupPrimaryType(Id::<ReleaseGroup>::from_raw(id), Some(typed(PrimaryType::parse(value))?)))
        }
        FieldId::Release(f) => release_edit(f, Id::from_raw(id), value),
        FieldId::Recording(f) => recording_edit(f, Id::from_raw(id), value),
        FieldId::ReleaseGroup(_) | FieldId::Track(_) => Err(NO_EDIT),
    }
}

fn artist_edit(f: ArtistField, a: Id<Artist>, value: &str) -> Result<Edit, &'static str> {
    Ok(match f {
        ArtistField::Name => Edit::RenameArtist(a, value.to_owned()),
        ArtistField::SortName => Edit::ArtistSortName(a, Some(value.to_owned())),
        ArtistField::Disambiguation => Edit::ArtistDisambiguation(a, Some(value.to_owned())),
        ArtistField::Kind => Edit::ArtistKind(a, Some(typed(ArtistKind::parse(value))?)),
        ArtistField::Mbid | ArtistField::Alias | ArtistField::Genre | ArtistField::Biography | ArtistField::Link => {
            return Err(NO_EDIT);
        }
    })
}

fn release_edit(f: ReleaseField, r: Id<Release>, value: &str) -> Result<Edit, &'static str> {
    Ok(match f {
        ReleaseField::Title => Edit::RenameRelease(r, value.to_owned()),
        ReleaseField::Date => Edit::ReleaseDate(r, Some(typed(PartialDate::parse(value))?)),
        ReleaseField::Status => Edit::ReleaseStatus(r, Some(typed(ReleaseStatus::parse(value))?)),
        ReleaseField::Country => Edit::ReleaseCountry(r, Some(value.to_uppercase())),
        ReleaseField::Barcode => Edit::ReleaseBarcode(r, Some(value.to_owned())),
        ReleaseField::Credit
        | ReleaseField::Label
        | ReleaseField::CatalogueNumber
        | ReleaseField::MediumFormat
        | ReleaseField::Mbid => return Err(NO_EDIT),
    })
}

fn recording_edit(f: RecordingField, r: Id<Recording>, value: &str) -> Result<Edit, &'static str> {
    Ok(match f {
        RecordingField::Title => Edit::RenameRecording(r, value.to_owned()),
        RecordingField::Version => Edit::RecordingVersion(r, Some(typed(RecordingVersion::parse(value))?)),
        RecordingField::Credit
        | RecordingField::Length
        | RecordingField::Duration
        | RecordingField::Mbid
        | RecordingField::Isrc
        | RecordingField::ExternalId
        | RecordingField::Genre => return Err(NO_EDIT),
    })
}

const NO_EDIT: &str = "this field has no manual edit yet";

fn typed<T>(v: Option<T>) -> Result<T, &'static str> {
    v.ok_or("the value does not read as this field's type")
}

/// A field of `entity` by its stored name.
pub fn field_of(entity: EntityKind, name: &str) -> Option<FieldId> {
    Some(match entity {
        EntityKind::Artist => FieldId::Artist(ArtistField::parse(name)?),
        EntityKind::ReleaseGroup => FieldId::ReleaseGroup(ReleaseGroupField::parse(name)?),
        EntityKind::Release => FieldId::Release(ReleaseField::parse(name)?),
        EntityKind::Recording => FieldId::Recording(RecordingField::parse(name)?),
        EntityKind::Track => FieldId::Track(chorus_metadata::model::TrackField::parse(name)?),
    })
}

fn disagree(policy: FieldPolicy, claims: &[Claim]) -> bool {
    if policy == FieldPolicy::Union {
        return false;
    }
    let mut current = claims.iter().filter(|c| c.is_current()).map(|c| c.value.as_str());
    current.next().is_some_and(|first| current.any(|v| v != first))
}
