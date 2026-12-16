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
    Tags { changes: Vec<TagChange> },
}
