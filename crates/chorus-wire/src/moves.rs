//! Putting the library's files where the person's rules say they belong
//! (docs/design/TAGS-AND-RENAMER.md §Moves).

use chorus_domain::library_op::{Beside, ItemState, OpState};
use chorus_domain::path_rules::PathRuleSet;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

use crate::curation::LibraryRef;

/// `POST /api/moves`: what to look at.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MoveIn {
    /// Songs, editions or albums; none: the whole library.
    #[serde(default)]
    pub of: Vec<LibraryRef>,
    /// Rules to try; without them the saved ones.
    #[serde(default)]
    pub rules: Option<String>,
    /// Put them into this library, under the names they have; for administrators.
    #[serde(default)]
    pub library: Option<chorus_domain::id::LibraryUid>,
}

/// `POST /api/moves/{id}/apply`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MoveApply {
    /// The preview's, so nothing but what was seen is moved.
    pub plan_hash: String,
}

/// The rules in force.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MoveRules {
    pub rules: String,
    /// The ones chorus comes with.
    pub default: String,
    /// The ones kept under a name, to try or to take up again.
    #[serde(default)]
    pub sets: Vec<PathRuleSet>,
}

/// `POST /api/moves/rules/check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MoveRulesIn {
    pub rules: String,
}

/// What is wrong with some rules; nothing: they can be used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MoveRulesChecked {
    /// The line, from 1.
    pub line: Option<u32>,
    pub problem: Option<String>,
}

/// One move of files: a preview (`planned`), under way, or done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MoveDto {
    pub id: String,
    /// The library it takes songs into, where they come from another; only administrators see such moves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<String>,
    pub state: OpState,
    pub plan_hash: String,
    pub created_at: UnixMs,
    pub finished_at: Option<UnixMs>,
    /// The move this one takes back.
    pub undoes: Option<String>,
    /// The move that took this one back.
    pub undone_by: Option<String>,
    /// Where its first file was.
    pub first: Option<String>,
    /// Files still to move.
    pub planned: u32,
    /// Files that are where they belong.
    pub unchanged: u32,
    /// Files that can't be moved; each says why.
    pub refused: u32,
    pub done: u32,
    /// Files that were to be moved and weren't.
    pub failed: u32,
}

/// One file of a move. Paths are in its library directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MoveFileDto {
    pub from: String,
    /// The same as `from` when it stays.
    pub to: String,
    pub state: ItemState,
    /// Why it was refused, or failed.
    pub note: Option<String>,
    /// Lyrics, and with an album's last song its pictures.
    pub beside: Vec<Beside>,
}

/// A move and some of its files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MovePage {
    #[serde(rename = "move")]
    pub it: MoveDto,
    pub files: Vec<MoveFileDto>,
    /// `after` for the next page.
    pub next: Option<u32>,
}
