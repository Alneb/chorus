//! The sources explorer (METADATA.md §11): what every source says about one entity, the links to
//! the sources' records, and a person's corrections (link by hand, "this match is wrong").
//! Reads of the store only; asking a source is [`super::Metadata`]'s.

use chorus_metadata::consensus::{FieldPolicy, policy};
use chorus_metadata::model::{Claim, FieldId, LinkMethod, Source};
use chorus_store::{Actor, ClaimCount, Decision, Linked, SourceCounts, SourceLink, StoredSourceLink};

pub use chorus_metadata::model::{EntityKind, RecordKind, RecordRef};

use crate::error::Result;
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
}

fn disagree(policy: FieldPolicy, claims: &[Claim]) -> bool {
    if policy == FieldPolicy::Union {
        return false;
    }
    let mut current = claims.iter().filter(|c| c.is_current()).map(|c| c.value.as_str());
    current.next().is_some_and(|first| current.any(|v| v != first))
}
