//! Music sent from somebody's own computer or phone into their library.

use serde::{Deserialize, Serialize};

/// The most bytes in one piece of an upload.
pub const PIECE: usize = 1024 * 1024;

/// `POST /api/uploads`: a file to send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewUpload {
    /// What it is called. Its ending says what it is, and without tags it names the song.
    pub name: String,
    /// Bytes.
    pub size: u64,
    /// For a cover, lyrics, a CUE sheet or a rip's log: the finished upload of the song it belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beside: Option<i64>,
}

/// How far an upload is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UploadDto {
    pub id: i64,
    /// Bytes that are here: the next piece begins there.
    pub at: u64,
    pub state: UploadState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum UploadState {
    Sending,
    /// It is in the library, once the scan that follows has read it.
    Added,
    /// The library has this very file already.
    Here,
}
