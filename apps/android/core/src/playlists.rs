//! Playlists made and changed. Adding and taking out work without the server (they are sent later); making,
//! renaming, deleting and putting in another order need it.

use std::sync::Arc;

use chorus_client_core::writes::Op;
use chorus_domain::id::PlaylistUid;
use chorus_wire::playlists::PlaylistPatch;

use crate::app::{Chorus, recording};
use crate::live::Live;
use crate::views::{Place, Trouble};

#[uniffi::export]
impl Chorus {
    /// A new playlist, with the songs of `with` in it; its id.
    pub async fn make_playlist(self: Arc<Self>, name: String, with: Option<Place>) -> Result<String, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let client = &live.session.client;
            let made = client.api().create_playlist(name.trim(), None).await.map_err(Trouble::of)?;
            pulled(&live).await;
            if let Some(place) = with {
                add(&live, made.id, &place).await?;
            }
            live.playlists_changed().await;
            Ok(made.id.to_string())
        })
        .await
    }

    /// The songs of `place`, at the end of `playlist`.
    pub async fn add_to_playlist(self: Arc<Self>, playlist: String, place: Place) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let playlist = playlist.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            add(&live, playlist, &place).await?;
            live.playlists_changed().await;
            Ok(())
        })
        .await
    }

    /// Take one entry ([`crate::views::Page::entries`]) out.
    pub async fn take_out(self: Arc<Self>, playlist: String, entry: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let op = Op::RemoveEntries {
            playlist: playlist.parse().map_err(Trouble::of)?,
            entries: vec![entry.parse().map_err(Trouble::of)?],
        };
        self.on_core(async move {
            live.session.client.write(op).await.map_err(Trouble::of)?;
            live.playlists_changed().await;
            Ok(())
        })
        .await
    }

    /// Move one entry just before `before` (`None`: to the end).
    pub async fn move_in_playlist(
        self: Arc<Self>,
        playlist: String,
        entry: String,
        before: Option<String>,
    ) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id: PlaylistUid = playlist.parse().map_err(Trouble::of)?;
        let entry = entry.parse().map_err(Trouble::of)?;
        let before = before.map(|b| b.parse()).transpose().map_err(Trouble::of)?;
        self.on_core(async move {
            live.session.client.api().move_entry(id, entry, before).await.map_err(Trouble::of)?;
            pulled(&live).await;
            live.playlists_changed().await;
            Ok(())
        })
        .await
    }

    pub async fn rename_playlist(self: Arc<Self>, playlist: String, name: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id: PlaylistUid = playlist.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let patch = PlaylistPatch { name: Some(name.trim().to_owned()), folder: None, rules: None };
            live.session.client.api().patch_playlist(id, &patch).await.map_err(Trouble::of)?;
            pulled(&live).await;
            live.playlists_changed().await;
            Ok(())
        })
        .await
    }

    pub async fn delete_playlist(self: Arc<Self>, playlist: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id: PlaylistUid = playlist.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            live.session.client.api().delete_playlist(id).await.map_err(Trouble::of)?;
            pulled(&live).await;
            live.playlists_changed().await;
            Ok(())
        })
        .await
    }
}

async fn add(live: &Live, playlist: PlaylistUid, place: &Place) -> Result<(), Trouble> {
    let tracks = live.shelf().playing(place).map(|p| p.tracks).unwrap_or_default();
    let recordings: Vec<_> = tracks.into_iter().filter_map(|t| recording(live, t)).collect();
    if recordings.is_empty() {
        return Err(Trouble::of("There is no song here to add."));
    }
    live.session.client.write(Op::add_entries(playlist, recordings)).await.map_err(Trouble::of)?;
    Ok(())
}

/// The server did it; the copy here catches up now, or with the next sync.
pub async fn pulled(live: &Live) {
    if let Err(e) = live.session.client.sync().await {
        tracing::warn!(error = %e, "the playlists are read again later");
    }
}
