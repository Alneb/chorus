//! Changes to the library's files: what is planned, shown, applied and taken back
//! (docs/design/TAGS-AND-RENAMER.md §The journal and undo).

use serde::{Deserialize, Serialize};

use crate::tags::TagChange;

crate::wire_enum! {
    pub enum OpKind {
        TagWrite = "tag_write",
        FileMove = "file_move",
    }
}

crate::wire_enum! {
    pub enum OpState {
        /// A preview: nothing was touched.
        Planned = "planned",
        Running = "running",
        Done = "done",
        /// The server stopped while it ran; what it had done is done, and can be undone.
        Stopped = "stopped",
    }
}

crate::wire_enum! {
    pub enum ItemState {
        /// Will be (or still is to be) changed.
        Planned = "planned",
        /// Already as asked.
        Unchanged = "unchanged",
        /// Can't be changed; the note says why.
        Refused = "refused",
        Done = "done",
        /// Was to be changed, and wasn't; the file is as it was.
        Failed = "failed",
    }
}

/// What happens to one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ItemChange {
    Tags {
        changes: Vec<TagChange>,
    },
    /// To another place in the same library directory, or in the one `into` names.
    Move {
        to: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        into: Option<i64>,
        /// What goes with it: its lyrics, and the folder's pictures and logs with the last song of
        /// the folder.
        #[serde(default)]
        beside: Vec<Beside>,
    },
}

/// A file that goes with a song. Each path is in the library directory of the song's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Beside {
    pub from: String,
    pub to: String,
}
