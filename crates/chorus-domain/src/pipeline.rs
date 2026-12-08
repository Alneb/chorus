//! The curation pipeline as a typestate: `Arrival → Identified → Approved → Placed`.
//!
//! coldstore's rule is that nothing reaches the curated library without the owner's review. Here
//! each stage is its own type and each transition consumes the previous one: `place` (in
//! chorus-services) accepts only an [`Approved`], and the only way to make an `Approved` is
//! [`Identified::approve`], which records who approved and why. Skipping review is therefore a
//! compile error, not a convention.
//!
//! A batch-approval rule (for example "auto-approve exact MBID matches from a ListenBrainz
//! playlist") still has to go through `approve`, with `Approver::Rule` naming the rule, so the
//! history always shows what let a file in.

use serde::Serialize;

use crate::entity::Release;
use crate::id::Mbid;
use crate::path::LibPath;
use crate::why::Match;

/// A file that has landed in the inbox.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Arrival {
    pub path: LibPath,
}

/// An arrival with its best identification candidate.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Identified {
    pub arrival: Arrival,
    pub release: Match<Mbid<Release>>,
}

/// Who approved an identification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Approver {
    /// A person, in the triage UI.
    User { name: String },
    /// An automatic rule the owner enabled, named so the decision can be traced.
    Rule { rule: String },
}

/// An identification someone (or a named rule) approved. The only input `place` accepts.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Approved {
    identified: Identified,
    approver: Approver,
}

/// Where an approved arrival ended up.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Placed {
    pub original: LibPath,
    /// The lossy copy in `Sync/` (an Opus encode for lossless sources, a verbatim copy for lossy).
    pub sync_copy: LibPath,
    pub approver: Approver,
}

impl Arrival {
    pub fn identify(self, release: Match<Mbid<Release>>) -> Identified {
        Identified { arrival: self, release }
    }
}

impl Identified {
    pub fn approve(self, approver: Approver) -> Approved {
        Approved { identified: self, approver }
    }
}

impl Approved {
    pub fn identified(&self) -> &Identified {
        &self.identified
    }

    pub fn approver(&self) -> &Approver {
        &self.approver
    }

    /// Record the outcome of placement. Called by the place job after the files are written.
    pub fn placed(self, original: LibPath, sync_copy: LibPath) -> Placed {
        Placed { original, sync_copy, approver: self.approver }
    }
}
