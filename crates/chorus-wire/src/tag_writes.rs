//! Writing what the library says into its files' tags, as a person asks it
//! (docs/design/TAGS-AND-RENAMER.md).

use chorus_domain::library_op::{ItemState, OpState};
use chorus_domain::tags::{TagChange, TagField, TagSet};
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Serialize};

use chorus_domain::id::{ArtistUid, RecordingUid, ReleaseGroupUid, ReleaseUid};

/// Files of the library: `{"kind": "recording", "id": "…"}`, `{"kind": "folder", "id": "Rips/Burial"}`,
/// `{"kind": "everything"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum FilesOf {
    /// All files of a song.
    Recording(RecordingUid),
    /// An edition.
    Release(ReleaseUid),
    /// An album, in all its editions.
    ReleaseGroup(ReleaseGroupUid),
    /// The songs and albums an artist is credited on.
    Artist(ArtistUid),
    /// Everything below this folder.
    Folder(String),
    Everything,
}

/// A folder with songs of the library in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SongFolderDto {
    pub name: String,
    /// The songs' files at any depth below it.
    pub files: u32,
}

/// `POST /api/tag-writes`: what to look at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TagWriteIn {
    /// Whose files.
    pub of: FilesOf,
    /// Which tags; without it the usual ones (title, artist, album, its artist, numbers, date).
    #[serde(default)]
    pub fields: Option<Vec<TagField>>,
    /// With `cover` among `fields`: the album's cover also takes the place of the one a file has, which is kept, so
    /// that it can be taken back. Without this only files that have no picture get it.
    #[serde(default)]
    pub replace_cover: bool,
    /// More of them, written in the same go.
    #[serde(default)]
    pub also: Vec<FilesOf>,
    /// Values typed by the person, the same for every file, instead of what the library says.
    #[serde(default)]
    pub set: Option<Vec<TagSet>>,
    /// Values typed for each file, as `POST /api/file-tags` lists them; a file not named here is left out.
    #[serde(default)]
    pub each: Option<Vec<TagWriteEach>>,
}

/// What is typed for one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TagWriteEach {
    /// [`FileTagsDto::file`].
    pub file: i64,
    /// Only the fields that change.
    pub set: Vec<TagSet>,
}

/// `POST /api/file-tags`: whose files to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FileTagsIn {
    /// Whose files.
    pub of: FilesOf,
    /// More of them.
    #[serde(default)]
    pub also: Vec<FilesOf>,
    pub fields: Vec<TagField>,
}

/// What one file's own tags say now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FileTagsDto {
    /// The file's number on this server.
    pub file: i64,
    /// In its library directory.
    pub path: String,
    /// The fields asked for that it holds.
    pub tags: Vec<TagSet>,
    /// Why its tags can't be read or written.
    pub note: Option<String>,
}

/// `POST /api/tag-writes/{id}/apply`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TagWriteApply {
    /// The preview's, so nothing but what was seen is written.
    pub plan_hash: String,
}

/// `POST /api/tag-writes/{id}/undo-files`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TagWriteUndoFiles {
    /// The files to take back, by their `seq`.
    pub files: Vec<u32>,
}

/// One write: a preview (`planned`), under way, or done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TagWriteDto {
    pub id: String,
    pub state: OpState,
    pub plan_hash: String,
    pub created_at: UnixMs,
    pub finished_at: Option<UnixMs>,
    /// The write this one takes back.
    pub undoes: Option<String>,
    /// The write that took this one back.
    pub undone_by: Option<String>,
    /// Its first file's path, which tells the album in a list.
    pub first: Option<String>,
    /// Files still to write.
    pub planned: u32,
    /// Files that say it already.
    pub unchanged: u32,
    /// Files that can't be written; each says why.
    pub refused: u32,
    pub done: u32,
    /// Files that were to be written and weren't: they are as they were.
    pub failed: u32,
}

/// One file of a write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TagWriteFileDto {
    /// Its number in the write.
    pub seq: u32,
    /// In its library directory.
    pub path: String,
    pub state: ItemState,
    /// Why it was refused, or failed.
    pub note: Option<String>,
    /// What was written into it was taken back since.
    pub taken_back: bool,
    pub changes: Vec<TagChange>,
}

/// A write and some of its files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TagWritePage {
    pub write: TagWriteDto,
    pub files: Vec<TagWriteFileDto>,
    /// `after` for the next page.
    pub next: Option<u32>,
}
