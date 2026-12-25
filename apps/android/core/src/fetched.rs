//! The songs the server downloads for its library: the one arriving now, those that wait, those that failed, and
//! those that came. The music kept on this phone is [`crate::kept`]'s.

use std::collections::HashMap;
use std::sync::Arc;

use chorus_client_core::offline::size_label;
use chorus_wire::downloads::{
    DownloadDto, DownloadFormat, DownloadNowDto, DownloadStateDto, DownloadStepDto, DownloadsDto,
};

use crate::app::Chorus;
use crate::shelf::Shelf;
use crate::views::{Song, Trouble};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Fetches {
    /// The music folders can't be written, so nothing is downloaded until an admin changes that.
    pub read_only: bool,
    pub now: Option<Fetch>,
    pub waiting: Vec<FetchGroup>,
    pub failed: Vec<FetchGroup>,
    /// The last one first.
    pub done: Vec<Song>,
    /// The same with their files.
    pub came: Vec<FetchGroup>,
    /// YouTube isn't asked now: why, and until when.
    pub pause: Option<FetchPause>,
    /// "2.1 TB", free for music on the server, or in one's library when that has a limit.
    pub free: Option<String>,
    /// "about 12 min" for all that waits, when the last songs tell.
    pub left: Option<String>,
    /// How often a song is tried.
    pub most_tries: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FetchPause {
    pub says: String,
    pub until: i64,
}

/// Songs of one album, or one song alone.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FetchGroup {
    pub key: String,
    pub rows: Vec<Fetch>,
    /// Of the album's songs on the whole list, those that came.
    pub came: u32,
    pub asked: u32,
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
    pub album: String,
    /// How far it is, or why it failed; empty for one that only waits its turn.
    pub says: String,
    /// What one can do about it.
    pub help: String,
    /// The service it comes from.
    pub from: Option<String>,
    /// "Opus · 135 kbps · 4 MB", once its file is here.
    pub quality: String,
    pub asked_at: i64,
    /// Who asked, when several people use the server.
    pub by: Option<String>,
    pub finished_at: Option<i64>,
    pub next_at: Option<i64>,
    pub tries: u32,
    /// What it is made as.
    pub made_as: String,
    /// Its file, in the music folder.
    pub path: Option<String>,
    /// The failure in the service's own words.
    pub reason: Option<String>,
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
    let groups = |rows: Vec<&DownloadDto>| grouped(shelf, &rows, all);
    let now = all.now.as_ref().map(|n| {
        let known = all.items.iter().find(|d| d.recording == n.recording).map(row);
        let fetch = known.unwrap_or_else(|| nameless(n.recording.to_string()));
        Fetch { says: step(n), part: part(n), ..fetch }
    });
    let filed = of(DownloadStateDto::Filed);
    let waiting: Vec<_> =
        filed.chain(of(DownloadStateDto::Waiting).filter(|d| Some(d.recording) != arriving)).collect();
    let held = all.read_only || all.pause.is_some();
    let songs = waiting.len() as u64 + u64::from(now.is_some());
    Fetches {
        read_only: all.read_only,
        now,
        left: all.each_ms.filter(|_| !held).and_then(|each| left(songs, each)),
        waiting: groups(waiting),
        failed: groups(of(DownloadStateDto::Failed).collect()),
        came: groups(of(DownloadStateDto::Done).collect()),
        pause: all.pause.as_ref().map(|p| FetchPause { says: p.says.clone(), until: p.until.0 }),
        free: all.free_bytes.map(size_label),
        most_tries: all.most_tries,
        done: of(DownloadStateDto::Done).filter_map(|d| d.track.as_ref()).map(|t| shelf.named(t)).collect(),
    }
}

/// "about 12 min" for `songs` of `each` ms.
fn left(songs: u64, each: u64) -> Option<String> {
    let minutes = songs.saturating_mul(each).div_ceil(60_000);
    match minutes {
        0 => None,
        1..60 => Some(format!("about {minutes} min")),
        _ => Some(format!("about {} h", (minutes + 30) / 60)),
    }
}

/// `rows` with an album's songs together, at the place of its first.
fn grouped(shelf: &Shelf, rows: &[&DownloadDto], all: &DownloadsDto) -> Vec<FetchGroup> {
    let key = |d: &DownloadDto| d.track.as_ref().map_or_else(|| d.recording.to_string(), |t| t.album_id.to_string());
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<FetchGroup> = Vec::new();
    for d in rows {
        let key = key(d);
        let i = *at.entry(key.clone()).or_insert_with(|| {
            groups.push(FetchGroup { key, rows: Vec::new(), came: 0, asked: 0 });
            groups.len() - 1
        });
        groups[i].rows.push(one(shelf, d));
    }
    for d in &all.items {
        let Some(g) = at.get(&key(d)).map(|i| &mut groups[*i]) else { continue };
        g.asked += 1;
        g.came += u32::from(matches!(d.state, DownloadStateDto::Done | DownloadStateDto::Filed));
    }
    groups
}

fn made_as(format: Option<DownloadFormat>) -> &'static str {
    match format {
        None => "As the server is set",
        Some(DownloadFormat::Original) => "As the service sends it",
        Some(DownloadFormat::Opus) => "Opus",
        Some(DownloadFormat::M4a) => "M4A",
        Some(DownloadFormat::Mp3) => "MP3",
    }
}

fn one(shelf: &Shelf, d: &DownloadDto) -> Fetch {
    let id = d.recording.to_string();
    let named = d.track.as_ref().map(|t| shelf.named(t));
    let row = named.map_or_else(
        || nameless(id.clone()),
        |s| Fetch {
            song: Some(s.id),
            title: s.title,
            artist: s.artist,
            album: s.album,
            cover: s.cover,
            ..nameless(id.clone())
        },
    );
    // A waiting one that was tried before says why it waits.
    let (says, help) = match &d.trouble {
        _ if d.state == DownloadStateDto::Filed => ("Downloaded, being added".to_owned(), String::new()),
        Some(t) => (t.says.clone(), t.help.clone()),
        None => (d.reason.clone().unwrap_or_default(), String::new()),
    };
    let here = d.track.as_ref().filter(|t| d.state == DownloadStateDto::Done && t.streamed.is_none());
    let sounds = here.map(|t| crate::listen::format(t.codec, t.bitrate_kbps));
    let quality: Vec<String> = sounds.into_iter().chain(d.size.map(size_label)).collect();
    Fetch {
        says,
        help,
        from: d.from.map(crate::shelf::service),
        quality: quality.join(" · "),
        asked_at: d.asked_at.0,
        by: d.by.clone(),
        finished_at: d.finished_at.map(|t| t.0),
        next_at: d.next_at.map(|t| t.0),
        tries: d.attempts,
        made_as: made_as(d.format).into(),
        path: d.path.clone(),
        reason: d.reason.clone(),
        ..row
    }
}

fn nameless(id: String) -> Fetch {
    Fetch {
        id,
        song: None,
        title: "A song".into(),
        artist: String::new(),
        cover: None,
        album: String::new(),
        says: String::new(),
        help: String::new(),
        from: None,
        quality: String::new(),
        asked_at: 0,
        by: None,
        finished_at: None,
        next_at: None,
        tries: 0,
        made_as: String::new(),
        path: None,
        reason: None,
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
            from: None,
            by: None,
            size: None,
            trouble: None,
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
            format: DownloadFormat::default(),
            free_bytes: None,
            each_ms: None,
            pause: None,
            most_tries: 4,
        };
        let f = shown(&crate::shelf::tests::shelf(), &all);
        let arriving = f.now.unwrap();
        assert_eq!((arriving.says.as_str(), arriving.part), ("Downloading · 2 MB of 8 MB", Some(25)));
        assert_eq!(
            f.waiting.iter().map(|w| w.rows[0].says.as_str()).collect::<Vec<_>>(),
            ["Downloaded, being added", ""]
        );
        assert_eq!(f.failed[0].rows[0].says, "gone from the service");
        assert_eq!(f.done, []);
    }
}
