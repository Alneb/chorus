//! A playlist of one's own kept at ListenBrainz, and somebody's public one there followed here. The server does the
//! work and keeps both up to date (docs/design/SINKS-IMPORTS.md, "Playlists at ListenBrainz").

use std::sync::Arc;

use chorus_wire::playlists::OnListenBrainz;

use crate::app::Chorus;
use crate::lists::changed;
use crate::views::Trouble;

/// How a playlist stands at ListenBrainz.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct ThereNow {
    /// It is there, and kept as it is here.
    pub on: bool,
    /// It was put there once, and somebody deleted it there.
    pub gone: bool,
    /// Its page.
    pub address: String,
    /// Anybody may see it there.
    pub public: bool,
    pub songs: u32,
    /// Songs ListenBrainz can't hold.
    pub left_out: u32,
    /// Why the last change isn't there yet.
    pub failure: Option<String>,
}

fn there(now: Option<OnListenBrainz>) -> ThereNow {
    let Some(now) = now else { return ThereNow::default() };
    ThereNow {
        on: !now.gone,
        gone: now.gone,
        address: now.address,
        public: now.public,
        songs: now.songs,
        left_out: now.left_out,
        failure: now.failure,
    }
}

#[uniffi::export]
impl Chorus {
    /// How a playlist of the person's own stands at ListenBrainz.
    pub async fn on_listenbrainz(self: Arc<Self>, playlist: String) -> Result<ThereNow, Trouble> {
        let (live, id) = self.playlist(&playlist)?;
        self.on_core(async move {
            let detail = live.session.client.api().playlist(id).await.map_err(Trouble::of)?;
            Ok(there(detail.on_listenbrainz))
        })
        .await
    }

    /// Put it there, or change who sees it there.
    pub async fn put_on_listenbrainz(self: Arc<Self>, playlist: String, public: bool) -> Result<ThereNow, Trouble> {
        let (live, id) = self.playlist(&playlist)?;
        self.on_core(async move {
            let now = live.session.client.api().put_on_listenbrainz(id, public).await.map_err(Trouble::of)?;
            Ok(there(Some(now)))
        })
        .await
    }

    /// Stop keeping it there. `delete`: the copy there goes too.
    pub async fn take_off_listenbrainz(self: Arc<Self>, playlist: String, delete: bool) -> Result<(), Trouble> {
        let (live, id) = self.playlist(&playlist)?;
        self.on_core(async move {
            live.session.client.api().take_off_listenbrainz(id, delete).await.map_err(Trouble::of)?;
            Ok(())
        })
        .await
    }

    /// Follow the public playlist at `address`; the id of the one here.
    pub async fn follow_playlist(self: Arc<Self>, address: String) -> Result<String, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let made = live.session.client.api().follow_playlist(address.trim()).await.map_err(Trouble::of)?;
            changed(&live, Some(made.id)).await;
            Ok(made.id.to_string())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::time::UnixMs;

    use super::*;

    #[test]
    fn one_deleted_there_is_no_longer_on() {
        assert_eq!(there(None), ThereNow::default());
        let now = OnListenBrainz {
            address: "https://listenbrainz.org/playlist/1".into(),
            public: true,
            songs: 3,
            left_out: 1,
            sent_at: UnixMs(5),
            gone: false,
            failure: None,
        };
        let kept = there(Some(now.clone()));
        assert!(kept.on && kept.public && !kept.gone);
        assert_eq!((kept.songs, kept.left_out), (3, 1));
        let lost = there(Some(OnListenBrainz { gone: true, ..now }));
        assert!(lost.gone && !lost.on);
    }
}
