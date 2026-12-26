//! Which song a listen was: a person says it, and every listen with the same words follows.

use std::sync::Arc;

use crate::app::{Chorus, recording_of};
use crate::listed::{How, had};
use crate::views::{Song, Trouble};

/// What a listen's words stand for now.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WasSong {
    /// `None` when it plays nothing.
    pub song: Option<Song>,
    /// As many listens have these words.
    pub listens: u32,
    /// For [`Chorus::listen_was`], to take it back.
    pub before: Option<String>,
}

#[uniffi::export]
impl Chorus {
    /// The listens with these words ([`crate::views::Listen::key`]) are this song ([`crate::beyond::Listed::play`]).
    pub async fn listen_is(self: Arc<Self>, key: String, play: String) -> Result<WasSong, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let track = had(&live, &play).await?;
            let recording = recording_of(&live, track).await?;
            let done = live.session.client.api().link_text(&key, recording).await.map_err(Trouble::of)?;
            Ok(was(live.shelf().song(track), done))
        })
        .await
    }

    /// They are another song than the one shown: they play nothing, and no other is guessed for them.
    pub async fn listen_is_not(self: Arc<Self>, key: String) -> Result<WasSong, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let done = live.session.client.api().unlink_text(&key, Some(true)).await.map_err(Trouble::of)?;
            Ok(was(None, done))
        })
        .await
    }

    /// Take back what was said: the song of before, or none chosen by a person.
    pub async fn listen_was(self: Arc<Self>, key: String, before: Option<String>) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let before = before.map(|b| b.parse().map_err(Trouble::of)).transpose()?;
        self.on_core(async move {
            let api = live.session.client.api();
            match before {
                Some(recording) => api.link_text(&key, recording).await,
                None => api.unlink_text(&key, Some(false)).await,
            }
            .map_err(Trouble::of)?;
            Ok(())
        })
        .await
    }

    /// A song of the library or this phone ([`Song::id`]) as one that can be chosen.
    pub fn choosable(&self, song: String) -> Result<String, Trouble> {
        Ok(How::Track(song.parse().map_err(Trouble::of)?).text())
    }
}

fn was(song: Option<Song>, done: chorus_wire::links::LinkOut) -> WasSong {
    let listens = u32::try_from(done.listens).unwrap_or(u32::MAX);
    WasSong { song, listens, before: done.before.map(|b| b.to_string()) }
}
