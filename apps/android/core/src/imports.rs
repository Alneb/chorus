//! A listening history brought in from another service's export files. The server reads them, and goes on after
//! a restart: the phone may be put away meanwhile.

use std::path::Path;
use std::sync::Arc;

use chorus_client_core::imports::{PLAYLIST_SOURCES, export_steps, files_at, format_label, import_detail, import_line};
use chorus_domain::listen::ImportFormat;
use chorus_wire::imports::{ExportFound, ExportedPlaylist, ImportState, ImportStatus};

use crate::app::Chorus;
use crate::lists::changed;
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

    /// Write the user's own data as a ZIP to `file`: their listens, playlists and what they love.
    pub async fn own_data(self: Arc<Self>, file: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let zip = live.session.client.api().own_data().await.map_err(|e| Trouble::asking(&e))?;
            tokio::task::spawn_blocking(move || std::fs::write(file, zip))
                .await
                .map_err(Trouble::of)?
                .map_err(Trouble::of)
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

/// A place playlists can be brought in from.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlaylistSource {
    pub name: String,
    pub steps: ExportSteps,
    /// One that others may open can be brought in by its address alone.
    pub linked: bool,
}

#[uniffi::export]
pub fn playlist_sources() -> Vec<PlaylistSource> {
    let steps = |page: Option<&str>, all: &[&str]| ExportSteps {
        page: page.map(Into::into),
        steps: all.iter().map(|s| (*s).to_owned()).collect(),
    };
    PLAYLIST_SOURCES
        .iter()
        .map(|(name, page, all)| PlaylistSource {
            name: (*name).to_owned(),
            steps: steps(*page, all),
            linked: name.starts_with("YouTube"),
        })
        .collect()
}

/// What an export holds, to choose from.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Exported {
    pub id: String,
    pub playlists: Vec<ExportedList>,
    /// The files hold a listening history too: what `import_listens` takes for it.
    pub history: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ExportedList {
    pub name: String,
    pub songs: u32,
    /// They have a playlist of this name.
    pub there: bool,
}

fn exported(found: ExportFound) -> Exported {
    let list = |p: ExportedPlaylist| ExportedList { name: p.name, songs: p.songs, there: p.there };
    let history = found.history.and_then(|f| ImportFormat::ALL.iter().position(|x| *x == f));
    Exported {
        id: found.id,
        playlists: found.playlists.into_iter().map(list).collect(),
        history: history.and_then(|i| u32::try_from(i).ok()),
    }
}

/// A playlist that was brought in.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Brought {
    pub id: String,
    pub name: String,
    /// Songs the library lacks: the server looks for them, and they stream.
    pub missing: u32,
}

#[uniffi::export]
impl Chorus {
    /// The playlists in the files of `folder`.
    pub async fn look_at_export(self: Arc<Self>, folder: String) -> Result<Exported, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let files = tokio::task::spawn_blocking(move || files_at(Path::new(&folder)));
            let files = files.await.map_err(Trouble::of)?.map_err(Trouble::of)?;
            live.session.client.api().look_at_export(files).await.map(exported).map_err(Trouble::of)
        })
        .await
    }

    /// The same for the playlist at an address of YouTube's.
    pub async fn look_at_playlist_link(self: Arc<Self>, link: String) -> Result<Exported, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            live.session.client.api().look_at_playlist_link(&link).await.map(exported).map_err(|e| Trouble::asking(&e))
        })
        .await
    }

    /// Make the playlist at this place of an export theirs.
    pub async fn bring_playlist(self: Arc<Self>, export: String, playlist: u32) -> Result<Brought, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let made = live.session.client.api().bring_playlist(&export, playlist).await.map_err(Trouble::of)?;
            changed(&live, Some(made.id)).await;
            Ok(Brought { id: made.id.to_string(), name: made.name, missing: made.unresolved })
        })
        .await
    }
}
