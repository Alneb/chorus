//! The folders a person keeps their playlists in.

use std::sync::Arc;

use chorus_domain::id::PlaylistFolderUid;
use chorus_domain::playlist::FolderContents;
use chorus_wire::playlists::{FolderPatch, PlaylistPatch, Within};

use crate::app::Chorus;
use crate::lists::changed;
use crate::views::Trouble;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Folder {
    pub id: String,
    pub name: String,
    /// The folder it is in; `None`: at the top.
    pub within: Option<String>,
}

#[uniffi::export]
impl Chorus {
    /// By name, from this phone's copy; nothing before the library was read.
    pub fn folders(&self) -> Vec<Folder> {
        let Some(live) = self.signed_in().ok() else { return Vec::new() };
        let shelf = live.shelf();
        let folder = |f: &chorus_wire::playlists::FolderDto| Folder {
            id: f.id.to_string(),
            name: f.name.clone(),
            within: f.parent.map(|p| p.to_string()),
        };
        shelf.library.folders.iter().map(folder).collect()
    }

    /// A new folder; its id.
    pub async fn make_folder(self: Arc<Self>, name: String, within: Option<String>) -> Result<String, Trouble> {
        let live = self.signed_in()?;
        let within = within.map(|f| f.parse()).transpose().map_err(Trouble::of)?;
        self.on_core(async move {
            let made = live.session.client.api().create_folder(name.trim(), within).await.map_err(Trouble::of)?;
            changed(&live, None).await;
            Ok(made.id.to_string())
        })
        .await
    }

    pub async fn rename_folder(self: Arc<Self>, folder: String, name: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id = folder.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let patch = FolderPatch { name: Some(name.trim().to_owned()), parent: None };
            live.session.client.api().patch_folder(id, &patch).await.map_err(Trouble::of)?;
            changed(&live, None).await;
            Ok(())
        })
        .await
    }

    /// What is in it moves up; no playlist is lost.
    pub async fn delete_folder(self: Arc<Self>, folder: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id = folder.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            live.session.client.api().delete_folder(id, FolderContents::Keep).await.map_err(Trouble::of)?;
            changed(&live, None).await;
            Ok(())
        })
        .await
    }

    /// Put a playlist into a folder; `None`: back to the top.
    pub async fn put_in_folder(self: Arc<Self>, playlist: String, folder: Option<String>) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id = playlist.parse().map_err(Trouble::of)?;
        let folder: Option<PlaylistFolderUid> = folder.map(|f| f.parse()).transpose().map_err(Trouble::of)?;
        self.on_core(async move {
            let patch =
                PlaylistPatch { name: None, folder: Some(folder.map_or(Within::Top, Within::Folder)), rules: None };
            live.session.client.api().patch_playlist(id, &patch).await.map_err(Trouble::of)?;
            changed(&live, Some(id)).await;
            Ok(())
        })
        .await
    }
}
