//! Music of this phone sent into the library, a piece at a time: Kotlin holds the files, and asks again when the server
//! was away.

use std::sync::Arc;

use chorus_client_core::api::{Admission, Failure};
use chorus_wire::uploads::{NewUpload, UploadDto, UploadState};

use crate::app::Chorus;
use crate::views::Trouble;

/// What the server says of a file on its way.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Uploaded {
    /// The next piece begins at `at`.
    Going { id: i64, at: u64 },
    /// It is in the library; `before`: it was there already.
    Done { id: i64, before: bool },
    /// The server started again: it is sent from its beginning.
    Gone,
    /// It can't be taken, now or later.
    No { why: String },
}

/// Bytes sent at once.
#[uniffi::export]
fn upload_piece() -> u32 {
    u32::try_from(chorus_wire::uploads::PIECE).unwrap_or(u32::MAX)
}

/// The server's answer; what may pass by itself is an error, to be asked again.
fn said(answer: Result<UploadDto, Failure>) -> Result<Uploaded, Trouble> {
    match answer {
        Ok(UploadDto { id, at, state: UploadState::Sending }) => Ok(Uploaded::Going { id, at }),
        Ok(UploadDto { id, state, .. }) => Ok(Uploaded::Done { id, before: state == UploadState::Here }),
        Err(Failure::Status { status, .. }) if status.as_u16() == 404 => Ok(Uploaded::Gone),
        Err(e) if e.admission() == Admission::Retry => Err(Trouble::of(e)),
        Err(e) => Ok(Uploaded::No { why: e.to_string() }),
    }
}

#[uniffi::export]
impl Chorus {
    /// Begin to send a file. `beside`: the song's number, for lyrics that belong to it.
    pub async fn begin_upload(
        self: Arc<Self>,
        name: String,
        size: u64,
        beside: Option<i64>,
    ) -> Result<Uploaded, Trouble> {
        let live = self.signed_in()?;
        let new = NewUpload { name, size, beside };
        self.on_core(async move { said(live.session.client.api().begin_upload(&new).await) }).await
    }

    /// Its next piece.
    pub async fn send_upload(self: Arc<Self>, id: i64, from: u64, bytes: Vec<u8>) -> Result<Uploaded, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { said(live.session.client.api().send_upload(id, from, bytes).await) }).await
    }

    /// Stop sending it. A server that is away forgets it by itself.
    pub async fn give_up_upload(self: Arc<Self>, id: i64) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move { live.session.client.api().give_up_upload(id).await.map_err(Trouble::of) }).await
    }
}
