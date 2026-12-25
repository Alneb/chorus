//! The queues left by starting another: the server remembers the last ones, each with the song it was at.

use std::sync::Arc;

use chorus_client_core::queue_view;
use chorus_domain::queue::ContextRef;

use crate::app::Chorus;
use crate::shelf::capital;
use crate::steer::{self, Ask};
use crate::views::{Song, Trouble};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PastQueue {
    pub id: i64,
    /// What it was started from: "Geogaddi", "Your library", or its song.
    pub name: String,
    pub songs: u32,
    pub left_ms: i64,
    /// The song it was at, when this phone knows it.
    pub song: Option<Song>,
}

#[uniffi::export]
impl Chorus {
    /// The last one first.
    pub async fn past_queues(self: Arc<Self>) -> Result<Vec<PastQueue>, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let past = live.session.client.api().past_queues().await.map_err(Trouble::of)?;
            let shelf = live.shelf();
            let one = |q: chorus_wire::queue::PastQueueDto| {
                let song = shelf.song(q.current);
                let of_songs = matches!(q.source, ContextRef::Tracks);
                let from = song.as_ref().filter(|_| of_songs).map(|s| format!("{} and others", s.title));
                let name = q
                    .name
                    .or(from)
                    .unwrap_or_else(|| capital(&queue_view::context_label(Some(&q.source), &shelf.library)));
                PastQueue { id: q.id, name, songs: q.songs, left_ms: q.left_at.0, song }
            };
            Ok(past.into_iter().map(one).collect())
        })
        .await
    }

    /// Play it again, from the song it was at. What plays now is remembered in its turn.
    pub async fn go_back_to(self: Arc<Self>, queue: i64) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let start = live.starts.begin();
        self.on_core(async move {
            let past = live.session.client.api().past_queue(queue).await.map_err(Trouble::of)?;
            if !start.is_last() {
                return Ok(());
            }
            let now = live.snapshots.borrow().queue.clone();
            let at = usize::try_from(past.start).ok();
            live.ask(Ask::Edit(steer::start(&now, past.source, past.tracks, at, None)));
            Ok(())
        })
        .await
    }
}
