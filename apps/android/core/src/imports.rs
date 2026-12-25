//! A listening history brought in from another service's export files. The server reads them, and goes on after
//! a restart: the phone may be put away meanwhile.

use std::path::Path;
use std::sync::Arc;

use chorus_client_core::imports::{export_steps, files_at, format_label, import_detail, import_line};
use chorus_domain::listen::ImportFormat;
use chorus_wire::imports::{ImportState, ImportStatus};

use crate::app::Chorus;
use crate::views::Trouble;

/// An import, running or over.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Import {
    pub id: String,
    /// "Last.fm export".
    pub name: String,
    /// "lastfm · done · 1 file · 210 stored".
    pub note: String,
    /// A line for each file, and what went wrong.
    pub files: Vec<String>,
    pub at_ms: i64,
    pub running: bool,
}

/// What can be brought in, in the order [`Chorus::import_listens`] counts them.
#[uniffi::export]
pub fn import_formats() -> Vec<String> {
    ImportFormat::ALL.iter().map(|f| format_label(*f).to_owned()).collect()
}

/// How the files come out of the other service.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ExportSteps {
    /// Where it begins.
    pub page: Option<String>,
    pub steps: Vec<String>,
}

/// For the kind at this place of [`import_formats`].
#[uniffi::export]
pub fn import_steps(format: u32) -> Option<ExportSteps> {
    let (page, steps) = export_steps(*ImportFormat::ALL.get(format as usize)?);
    Some(ExportSteps { page: page.map(Into::into), steps: steps.iter().map(|s| (*s).to_owned()).collect() })
}

#[uniffi::export]
impl Chorus {
    /// The newest first.
    pub async fn imports(self: Arc<Self>) -> Result<Vec<Import>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let all = live.session.client.api().imports().await.map_err(Trouble::of)?;
            Ok(all.iter().map(shown).collect())
        })
        .await
    }

    /// Send every file of `folder` as one import. It is with the server once this returns.
    pub async fn import_listens(self: Arc<Self>, format: u32, folder: String) -> Result<Import, Trouble> {
        let live = self.signed_in()?;
        let format = *ImportFormat::ALL.get(format as usize).ok_or_else(|| Trouble::of("no such kind of export"))?;
        self.on_core(async move {
            let files = tokio::task::spawn_blocking(move || files_at(Path::new(&folder)));
            let files = files.await.map_err(Trouble::of)?.map_err(Trouble::of)?;
            live.session.client.api().start_import(format, files).await.map(|i| shown(&i)).map_err(Trouble::of)
        })
        .await
    }
}

fn shown(i: &ImportStatus) -> Import {
    Import {
        id: i.id.to_string(),
        name: format_label(i.format).to_owned(),
        note: import_line(i),
        files: import_detail(i),
        at_ms: i.started_at.0,
        running: i.state == ImportState::Running,
    }
}
