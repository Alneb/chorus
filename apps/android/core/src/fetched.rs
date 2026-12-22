//! The songs the server downloads for its library: the one arriving now, those that wait, those that failed, and
//! those that came. The music kept on this phone is [`crate::kept`]'s.

use std::sync::Arc;

use chorus_client_core::offline::size_label;
use chorus_wire::downloads::{DownloadDto, DownloadNowDto, DownloadStateDto, DownloadStepDto, DownloadsDto};

use crate::app::Chorus;
use crate::shelf::Shelf;
use crate::views::{Song, Trouble};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Fetches {
    /// The music folders can't be written, so nothing is downloaded until an admin changes that.
    pub read_only: bool,
    pub now: Option<Fetch>,
    pub waiting: Vec<Fetch>,
    pub failed: Vec<Fetch>,
    /// The last one first.
    pub done: Vec<Song>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Fetch {
    /// What `retry_fetch` and `forget_fetch` take.
    pub id: String,
    /// What plays it, when something does.
    pub song: Option<String>,
    pub title: String,
    pub artist: String,
    pub cover: Option<String>,
    /// How far it is, or why it failed; empty for one that only waits its turn.
    pub says: String,
    /// In percent, when the whole is known.
    pub part: Option<u8>,
}

#[uniffi::export]
impl Chorus {
    pub async fn fetches(self: Arc<Self>) -> Result<Fetches, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let all = live.session.client.api().downloads().await.map_err(Trouble::of)?;
            // So that a tap plays them, whether the library holds them yet or not.
            live.know(all.items.iter().filter_map(|d| d.track.clone()));
            Ok(shown(&live.shelf(), &all))
        })
        .await
    }

    /// How far the server is with this song, in percent; `None` while it waits, or when nobody can tell.
    pub fn arriving(&self, song: String) -> Option<u8> {
        let live = self.live()?;
        let song = crate::app::recording(&live, song.parse().ok()?)?;
        let now = *live.arriving.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        now.filter(|(of, _)| *of == song)?.1
    }

    /// Try one again now.
    pub async fn retry_fetch(self: Arc<Self>, id: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let song = id.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let api = live.session.client.api();
            // Asked again in the format it was asked in.
            let all = api.downloads().await.map_err(Trouble::of)?;
            let format = all.items.iter().find(|d| d.recording == song).and_then(|d| d.format);
            api.ask_downloads(vec![song], format).await.map(|_| ()).map_err(Trouble::of)
        })
        .await
    }

    /// Take one off the list; a file it became already stays.
    pub async fn forget_fetch(self: Arc<Self>, id: String) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let song = id.parse().map_err(Trouble::of)?;
        self.on_core(async move { live.session.client.api().forget_download(song).await.map_err(Trouble::of) }).await
    }

    /// Forget those that failed, or (`failed: false`) the list of those that came; the files stay.
    pub async fn clear_fetches(self: Arc<Self>, failed: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let state = if failed { DownloadStateDto::Failed } else { DownloadStateDto::Done };
        self.on_core(
            async move { live.session.client.api().clear_downloads(state).await.map(|_| ()).map_err(Trouble::of) },
        )
        .await
    }
}

fn shown(shelf: &Shelf, all: &DownloadsDto) -> Fetches {
    let arriving = all.now.as_ref().map(|n| n.recording);
    let of = |state: DownloadStateDto| all.items.iter().filter(move |d| d.state == state);
    let row = |d: &DownloadDto| one(shelf, d);
    let now = all.now.as_ref().map(|n| {
        let known = all.items.iter().find(|d| d.recording == n.recording).map(row);
        let fetch = known.unwrap_or_else(|| nameless(n.recording.to_string()));
        Fetch { says: step(n), part: part(n), ..fetch }
    });
    let filed = of(DownloadStateDto::Filed).map(|d| Fetch { says: "Downloaded, being added".into(), ..row(d) });
    let waiting = of(DownloadStateDto::Waiting).filter(|d| Some(d.recording) != arriving).map(row);
    Fetches {
        read_only: all.read_only,
        now,
        waiting: filed.chain(waiting).collect(),
        failed: of(DownloadStateDto::Failed).map(row).collect(),
        done: of(DownloadStateDto::Done).filter_map(|d| d.track.as_ref()).map(|t| shelf.named(t)).collect(),
    }
}

fn one(shelf: &Shelf, d: &DownloadDto) -> Fetch {
    let id = d.recording.to_string();
    let named = d.track.as_ref().map(|t| shelf.named(t));
    let row = named.map_or_else(
        || nameless(id.clone()),
        |s| Fetch { song: Some(s.id), title: s.title, artist: s.artist, cover: s.cover, ..nameless(id.clone()) },
    );
    // A waiting one that was tried before says why it waits.
    Fetch { says: d.reason.clone().unwrap_or_default(), ..row }
}

fn nameless(id: String) -> Fetch {
    Fetch {
        id,
        song: None,
        title: "A song".into(),
        artist: String::new(),
        cover: None,
        says: String::new(),
        part: None,
    }
}

pub fn part(n: &DownloadNowDto) -> Option<u8> {
    let total = n.total.filter(|t| *t > 0)?;
    u8::try_from((n.bytes.saturating_mul(100) / total).min(100)).ok()
}

fn step(n: &DownloadNowDto) -> String {
    let says = match n.step {
        DownloadStepDto::Resolving => "Asking the service where the audio is",
        DownloadStepDto::Fetching => "Downloading",
        DownloadStepDto::Converting => "Converting",
        DownloadStepDto::Filing => "Tagging and filing",
    };
    match (n.step, n.total) {
        (DownloadStepDto::Fetching, Some(total)) => {
            format!("{says} · {} of {}", size_label(n.bytes), size_label(total))
        }
        (DownloadStepDto::Fetching, None) => format!("{says} · {}", size_label(n.bytes)),
        _ => says.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;
    use chorus_domain::time::UnixMs;

    use super::*;

    fn asked(n: u128, state: DownloadStateDto) -> DownloadDto {
        DownloadDto {
            recording: Uid::from_u128(n),
            track: None,
            state,
            reason: (state == DownloadStateDto::Failed).then(|| "gone from the service".into()),
            asked_at: UnixMs(0),
            finished_at: None,
            path: None,
            format: None,
            attempts: 0,
            next_at: None,
        }
    }

    #[test]
    fn the_one_arriving_is_apart_from_those_that_wait() {
        let now = DownloadNowDto {
            recording: Uid::from_u128(1),
            step: DownloadStepDto::Fetching,
            bytes: 2 << 20,
            total: Some(8 << 20),
            started_at: UnixMs(0),
            elapsed_ms: 0,
        };
        let all = DownloadsDto {
            read_only: false,
            items: vec![
                asked(1, DownloadStateDto::Waiting),
                asked(2, DownloadStateDto::Waiting),
                asked(3, DownloadStateDto::Failed),
                asked(4, DownloadStateDto::Filed),
            ],
            now: Some(now),
            format: chorus_wire::downloads::DownloadFormat::default(),
        };
        let f = shown(&crate::shelf::tests::shelf(), &all);
        let arriving = f.now.unwrap();
        assert_eq!((arriving.says.as_str(), arriving.part), ("Downloading · 2 MB of 8 MB", Some(25)));
        assert_eq!(f.waiting.iter().map(|w| w.says.as_str()).collect::<Vec<_>>(), ["Downloaded, being added", ""]);
        assert_eq!(f.failed[0].says, "gone from the service");
        assert!(f.done.is_empty());
    }
}
