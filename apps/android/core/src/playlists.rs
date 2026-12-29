//! Playlists made and changed. All but deleting works without the server (it is sent later).

use std::sync::Arc;

use chorus_client_core::writes::{Op, playlist_name};
use chorus_domain::id::{PlaylistUid, RecordingUid};

use crate::app::{Chorus, recording, recording_of};
use crate::live::Live;
use crate::shelf::count;
use crate::views::{Added, Place, Trouble};

#[uniffi::export]
impl Chorus {
    /// A new playlist, with the songs of `with` in it. None is made when none of them can be had.
    pub async fn make_playlist(self: Arc<Self>, name: String, with: Option<Place>) -> Result<Added, Trouble> {
        let live = self.signed_in()?;
        let (made, op) = Op::create_playlist(playlist_name(&name).map_err(Trouble::of)?);
        self.on_core(async move {
            let songs = match with {
                Some(place) => Some(songs(&live, &place).await?),
                None => None,
            };
            changed(&live, op).await?;
            match songs {
                Some(songs) => add(&live, made, songs).await,
                None => Ok(Added { playlist: made.to_string(), entries: Vec::new(), unknown: 0 }),
            }
        })
        .await
    }

    /// The songs of `place`, at the end of `playlist`.
    pub async fn add_to_playlist(self: Arc<Self>, playlist: String, place: Place) -> Result<Added, Trouble> {
        let live = self.signed_in()?;
        let playlist = playlist.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let songs = songs(&live, &place).await?;
            add(&live, playlist, songs).await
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

    /// Pin a playlist to the top of the person's own lists, or take the pin off.
    pub async fn pin_playlist(self: Arc<Self>, playlist: String, on: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id: PlaylistUid = playlist.parse().map_err(Trouble::of)?;
        self.on_core(async move { changed(&live, Op::PinPlaylist { playlist: id, on }).await }).await
    }

    pub async fn delete_playlist(self: Arc<Self>, playlist: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let id: PlaylistUid = playlist.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            live.session.client.delete_playlist(id).await.map_err(Trouble::of)?;
            live.playlists_changed().await;
            Ok(())
        })
        .await
    }
}

/// The songs of `place`, asked of the server where this phone was not told of them, and how many stay unknown.
async fn songs(live: &Live, place: &Place) -> Result<(Vec<RecordingUid>, u32), Trouble> {
    let tracks = live.shelf().playing(place).map(|p| p.tracks).unwrap_or_default();
    let [only] = tracks[..] else {
        let unknown: Vec<_> = tracks.iter().copied().filter(|t| recording(live, *t).is_none()).collect();
        if !unknown.is_empty() {
            live.learn(unknown).await;
        }
        let known: Vec<_> = tracks.iter().filter_map(|t| recording(live, *t)).collect();
        if known.is_empty() {
            return Err(Trouble::of("There is no song here to add."));
        }
        let unknown = count(tracks.len() - known.len());
        return Ok((known, unknown));
    };
    Ok((vec![recording_of(live, only).await?], 0))
}

pub(crate) async fn add(live: &Live, playlist: PlaylistUid, songs: (Vec<RecordingUid>, u32)) -> Result<Added, Trouble> {
    let (songs, unknown) = songs;
    let op = Op::add_entries(playlist, songs);
    let entries = if let Op::AddEntries { ids, .. } = &op { ids.clone() } else { Vec::new() };
    changed(live, op).await?;
    Ok(Added { playlist: playlist.to_string(), entries: entries.iter().map(ToString::to_string).collect(), unknown })
}

/// Made here at once, and on the server now or later; the lists on the screen follow, a refused one's too.
pub(crate) async fn changed(live: &Live, op: Op) -> Result<(), Trouble> {
    let done = live.session.client.write_and_see(op).await.map_err(Trouble::of);
    live.playlists_changed().await;
    done
}

/// The server did it; the copy here catches up now, or with the next sync.
pub async fn pulled(live: &Live) {
    if let Err(e) = live.session.client.sync().await {
        tracing::warn!(error = %e, "the playlists are read again later");
    }
}
