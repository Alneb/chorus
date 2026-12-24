//! Answering the questions of Tidy up. A yes to "is this file that song?" writes the tags the question showed, through
//! the same plan, log and undo as any other write into files (`super::ops`).

use std::collections::HashMap;
use std::path::Path;

use chorus_domain::curation::{ReviewState, Verdict};
use chorus_domain::entity::{Recording, Review};
use chorus_domain::id::{Id, Uid, UserId};
use chorus_domain::tags::{TagField, TagSet};
use chorus_metadata::rules::untagged::is_blank;
use chorus_store::{FileScope, OpRow, ReviewOutcome, Store, StoreError};

use super::covers::Shelf;
use super::ops::{Fill, OpError, plan};
use super::table::held;
use crate::art::ArtCache;
use crate::error::ServiceError;
use crate::library_writes::permit;
use crate::scans::Scans;
use crate::services::Services;

/// Songs whose files are read together: far fewer files than [`held`] takes.
const SONGS_AT_ONCE: usize = 50;

impl Scans {
    /// Decide review items as `user`, all of them or none, and write the tags of the files that a yes named: one
    /// change to the files, which goes back as a whole or file by file.
    ///
    /// # Errors
    /// An item decided already; a file that can't be written, or whose tags somebody filled in since; a read-only
    /// library.
    pub async fn decide_reviews(
        &self,
        art: &ArtCache,
        items: &[(Id<Review>, Verdict)],
        user: UserId,
    ) -> Result<Vec<ReviewOutcome>, OpError> {
        let (store, _) = self.parts();
        let plan = accepted(Shelf { store, art }, items, user).await?;
        let decided = Services::new(store).curation().decide_reviews(items, user).await.map_err(undecided)?;
        if let Some(plan) = plan {
            self.write_tags(art, &plan.uuid, &plan.plan_hash).await?;
        }
        Ok(decided)
    }
}

fn undecided(e: ServiceError) -> OpError {
    OpError::Store(match e {
        ServiceError::NotFound(what) => StoreError::NotFound(what),
        ServiceError::Forbidden(why) => StoreError::Forbidden(why),
        ServiceError::Refused(why) => StoreError::Refused(why),
        ServiceError::Conflict(why) => StoreError::Conflict(why),
        ServiceError::Store(e) => e,
    })
}

/// The change that writes what the accepted items propose; `None` when they propose nothing.
pub(super) async fn accepted(
    shelf: Shelf<'_>,
    items: &[(Id<Review>, Verdict)],
    user: UserId,
) -> Result<Option<OpRow>, OpError> {
    let store = shelf.store;
    let (mut scopes, mut writes) = (Vec::new(), HashMap::new());
    for (item, _) in items.iter().filter(|(_, v)| *v == Verdict::Accept) {
        let Some(row) = store.review(*item).await?.filter(|r| r.state == ReviewState::Open) else { continue };
        let (Some(wanted), Some(subject)) = (row.writes, row.subjects.first()) else { continue };
        // A song that is gone is what deciding it says.
        let Some(song) = song_of(store, subject).await? else { continue };
        scopes.push(FileScope::Recording(song));
        writes.insert(wanted.file, wanted.tags);
    }
    if writes.is_empty() {
        return Ok(None);
    }
    if permit(store).await?.is_none() {
        return Err(OpError::ReadOnly);
    }
    still_blank(store, &scopes, &writes).await?;
    Ok(Some(plan(shelf, user, &scopes, &Fill::Each(writes)).await?))
}

async fn song_of(store: &Store, said: &str) -> Result<Option<Id<Recording>>, OpError> {
    let Ok(uid) = Uid::<Recording>::parse(said) else { return Ok(None) };
    Ok(store.resolve_uid(uid).await?.id())
}

/// Refuse when a file can't be written, or holds something by now in a field it was empty in.
async fn still_blank(store: &Store, scopes: &[FileScope], writes: &HashMap<i64, Vec<TagSet>>) -> Result<(), OpError> {
    let mut fields: Vec<TagField> = Vec::new();
    for t in writes.values().flatten() {
        if !fields.contains(&t.field) {
            fields.push(t.field);
        }
    }
    let mut rows = Vec::new();
    for some in scopes.chunks(SONGS_AT_ONCE) {
        rows.extend(held(store, some, &fields).await?);
    }
    for row in rows {
        let Some(wanted) = writes.get(&row.file) else { continue };
        let no = |why: &str, path: &Path| OpError::Refused(format!("{}: {why}", path.display()));
        if let Some(why) = &row.note {
            return Err(no(why, row.path.as_path()));
        }
        let taken = |t: &TagSet| wanted.iter().any(|w| w.field == t.field) && !is_blank(t.field, &t.values);
        if row.tags.iter().any(taken) {
            return Err(no("it has tags by now", row.path.as_path()));
        }
    }
    Ok(())
}
