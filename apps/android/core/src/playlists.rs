//! Playlists made and changed. All but deleting works without the server (it is sent later).

use std::sync::Arc;

use chorus_client_core::writes::{Op, playlist_name};
use chorus_domain::id::{PlaylistEntryUid, PlaylistUid};

use crate::app::{Chorus, recording};
use crate::live::Live;
use crate::views::{Place, Trouble};

#[uniffi::export]
impl Chorus {
    /// A new playlist, with the songs of `with` in it; its id.
    pub async fn make_playlist(self: Arc<Self>, name: String, with: Option<Place>) -> Result<String, Trouble> {
        let live = self.signed_in()?;
        let (made, op) = Op::create_playlist(playlist_name(&name).map_err(Trouble::of)?);
        self.on_core(async move {
            change(&live, op).await?;
            if let Some(place) = with {
                add(&live, made, &place).await?;
            }
            live.playlists_changed().await;
            Ok(made.to_string())
        })
        .await
    }

    /// The songs of `place`, at the end of `playlist`; their entries there, to take them out again.
    pub async fn add_to_playlist(self: Arc<Self>, playlist: String, place: Place) -> Result<Vec<String>, Trouble> {
        let live = self.signed_in()?;
        let playlist = playlist.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let added = add(&live, playlist, &place).await?;
            live.playlists_changed().await;
            Ok(added.iter().map(ToString::to_string).collect())
        })
        .await
    }

    /// Take entries ([`crate::views::Page::entries`]) out.
    pub async fn take_out(self: Arc<Self>, playlist: String, entries: Vec<String>) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let op = Op::RemoveEntries {
            playlist: playlist.parse().map_err(Trouble::of)?,
            entries: entries.iter().map(|e| e.parse()).collect::<Result<_, _>>().map_err(Trouble::of)?,
        };
        self.on_core(async move { changed(&live, op).await }).await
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
        let entries = vec![entry.parse().map_err(Trouble::of)?];
        let before = before.map(|b| b.parse()).transpose().map_err(Trouble::of)?;
        self.on_core(async move { changed(&live, Op::MoveEntries { playlist: id, entries, before }).await }).await
    }

    pub async fn rename_playlist(self: Arc<Self>, playlist: String, name: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id: PlaylistUid = playlist.parse().map_err(Trouble::of)?;
        let name = playlist_name(&name).map_err(Trouble::of)?;
        self.on_core(async move { changed(&live, Op::RenamePlaylist { playlist: id, name }).await }).await
    }

    pub async fn delete_playlist(self: Arc<Self>, playlist: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id: PlaylistUid = playlist.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            live.session.client.delete_playlist(id).await.map_err(Trouble::of)?;
            pulled(&live).await;
            live.playlists_changed().await;
            Ok(())
        })
        .await
    }
}

async fn add(live: &Live, playlist: PlaylistUid, place: &Place) -> Result<Vec<PlaylistEntryUid>, Trouble> {
    let tracks = live.shelf().playing(place).map(|p| p.tracks).unwrap_or_default();
    let recordings: Vec<_> = tracks.into_iter().filter_map(|t| recording(live, t)).collect();
    if recordings.is_empty() {
        return Err(Trouble::of("There is no song here to add."));
    }
    let op = Op::add_entries(playlist, recordings);
    let added = if let Op::AddEntries { ids, .. } = &op { ids.clone() } else { Vec::new() };
    change(live, op).await?;
    Ok(added)
}

/// Made here at once, and on the server now or later.
async fn change(live: &Live, op: Op) -> Result<(), Trouble> {
    live.session.client.write_or_why(op).await.map_err(Trouble::of)
}

/// [`change`], and the lists on the screen follow, a refused one's too.
async fn changed(live: &Live, op: Op) -> Result<(), Trouble> {
    let done = change(live, op).await;
    live.playlists_changed().await;
    done
}

/// The server did it; the copy here catches up now, or with the next sync.
pub async fn pulled(live: &Live) {
    if let Err(e) = live.session.client.sync().await {
        tracing::warn!(error = %e, "the playlists are read again later");
    }
}
