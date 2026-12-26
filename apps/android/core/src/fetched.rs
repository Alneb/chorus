//! The songs the server downloads for its library: the one arriving now, those that wait, those that failed, and
//! those that came. The music kept on this phone is [`crate::kept`]'s.

use std::collections::HashMap;
use std::sync::Arc;

use chorus_client_core::offline::size_label;
use chorus_domain::id::RecordingUid;
use chorus_domain::stream::ProviderId;
use chorus_domain::time::UnixMs;
use chorus_wire::downloads::{
    DownloadDto, DownloadFormat, DownloadNowDto, DownloadStateDto, DownloadStepDto, DownloadsDto,
};

use crate::app::Chorus;
use crate::shelf::{Shelf, Way};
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

/// How far a song's download is, in the web's words (`downloadMark.ts`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Arrival {
    pub says: String,
    /// In percent; `None` while nobody can tell.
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

    /// How far these songs' downloads are: of the one the server is at, else of the first that waits or failed.
    pub fn arriving(&self, songs: Vec<String>) -> Option<Arrival> {
        let live = self.live()?;
        let songs: Vec<_> = songs.iter().filter_map(|s| crate::app::recording(&live, s.parse().ok()?)).collect();
        let now = live.arriving.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        arrival(&songs, live.shelf().coming.as_deref()?, now.as_ref())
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

/// A download that ended this lately may not be in the copy of the library here yet.
const JUST_CAME_MS: i64 = 10 * 60_000;

/// How each song on the server's list stands; those that came long ago are in the library here.
pub fn ways(all: &DownloadsDto, now: UnixMs) -> HashMap<RecordingUid, Way> {
    let way = |d: &DownloadDto| match d.state {
        DownloadStateDto::Waiting => Some(Way::Coming { from: d.from, why: why(d) }),
        DownloadStateDto::Filed => Some(Way::Filed),
        DownloadStateDto::Done => {
            d.finished_at.is_some_and(|at| now.0.saturating_sub(at.0) < JUST_CAME_MS).then_some(Way::Came)
        }
        DownloadStateDto::Failed => Some(Way::Failed(why(d).unwrap_or_default())),
    };
    all.items.iter().filter_map(|d| Some((d.recording, way(d)?))).collect()
}

/// Why it didn't come, and what helps.
fn why(d: &DownloadDto) -> Option<String> {
    d.trouble.as_ref().map(|t| format!("{} {}", t.says, t.help).trim().to_owned()).or_else(|| d.reason.clone())
}

fn arrival(songs: &[RecordingUid], ways: &HashMap<RecordingUid, Way>, now: Option<&DownloadNowDto>) -> Option<Arrival> {
    if let Some(now) = now.filter(|n| songs.contains(&n.recording))
        && let Some(Way::Coming { from, .. }) = ways.get(&now.recording)
    {
        let part = if now.step == DownloadStepDto::Filing { Some(100) } else { part(now) };
        return Some(Arrival { says: going(now, *from), part });
    }
    songs.iter().find_map(|s| {
        let (says, part) = match ways.get(s)? {
            Way::Coming { why: None, .. } => ("Waiting its turn".to_owned(), Some(0)),
            Way::Coming { why: Some(why), .. } => (format!("Not yet: {why}"), Some(0)),
            Way::Filed => ("Adding to the library…".to_owned(), Some(100)),
            Way::Failed(why) => (format!("Couldn’t be downloaded. {why}").trim().to_owned(), None),
            Way::Came => return None,
        };
        Some(Arrival { says, part })
    })
}

/// What the server does with the song it is at.
fn going(n: &DownloadNowDto, from: Option<ProviderId>) -> String {
    match n.step {
        DownloadStepDto::Resolving => {
            format!("Asking {}…", from.map_or_else(|| "the service".to_owned(), crate::shelf::service))
        }
        DownloadStepDto::Fetching => match part(n) {
            Some(part) => format!("Downloading, {part}%"),
            None => format!("Downloading, {} so far", size_label(n.bytes)),
        },
        DownloadStepDto::Converting => "Converting…".to_owned(),
        DownloadStepDto::Filing => "Adding to the library…".to_owned(),
    }
}

fn shown(shelf: &Shelf, all: &DownloadsDto) -> Fetches {
    let arriving = all.now.as_ref().map(|n| n.recording);
    let of = |state: DownloadStateDto| all.items.iter().filter(move |d| d.state == state);
    let row = |d: &DownloadDto| one(shelf, d);
    let groups = |rows: Vec<&DownloadDto>| grouped(shelf, &rows, all);
    let now = all.now.as_ref().map(|n| {
        let known = all.items.iter().find(|d| d.recording == n.recording);
        let fetch = known.map_or_else(|| nameless(n.recording.to_string()), row);
        Fetch { says: step(n, known.and_then(|d| d.from)), part: part(n), ..fetch }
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
        _ if d.state == DownloadStateDto::Filed => ("Adding to the library…".to_owned(), String::new()),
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

/// Of a song that is fetched, or copied where it goes.
fn part(n: &DownloadNowDto) -> Option<u8> {
    let total = n.total.filter(|t| *t > 0)?;
    u8::try_from((n.bytes.saturating_mul(100) / total).min(100)).ok()
}

/// The same as [`going`] with its size, for the list of downloads.
fn step(n: &DownloadNowDto, from: Option<ProviderId>) -> String {
    match (n.step, n.total) {
        (DownloadStepDto::Fetching, Some(total)) => {
            format!("Downloading · {} of {}", size_label(n.bytes), size_label(total))
        }
        (DownloadStepDto::Fetching, None) => format!("Downloading · {}", size_label(n.bytes)),
        _ => going(n, from),
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;
    use chorus_wire::downloads::DownloadTroubleDto;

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

    fn now(step: DownloadStepDto, bytes: u64, total: Option<u64>) -> DownloadNowDto {
        DownloadNowDto { recording: Uid::from_u128(1), step, bytes, total, started_at: UnixMs(0), elapsed_ms: 0 }
    }

    fn list(items: Vec<DownloadDto>, now: Option<DownloadNowDto>) -> DownloadsDto {
        DownloadsDto {
            read_only: false,
            items,
            now,
            format: DownloadFormat::default(),
            free_bytes: None,
            each_ms: None,
            pause: None,
            most_tries: 4,
        }
    }

    #[test]
    fn the_one_arriving_is_apart_from_those_that_wait() {
        let items = vec![
            asked(1, DownloadStateDto::Waiting),
            asked(2, DownloadStateDto::Waiting),
            asked(3, DownloadStateDto::Failed),
            asked(4, DownloadStateDto::Filed),
        ];
        let all = list(items, Some(now(DownloadStepDto::Fetching, 2 << 20, Some(8 << 20))));
        let f = shown(&crate::shelf::tests::shelf(), &all);
        let arriving = f.now.unwrap();
        assert_eq!((arriving.says.as_str(), arriving.part), ("Downloading · 2 MB of 8 MB", Some(25)));
        assert_eq!(
            f.waiting.iter().map(|w| w.rows[0].says.as_str()).collect::<Vec<_>>(),
            ["Adding to the library…", ""]
        );
        assert_eq!(f.failed[0].rows[0].says, "gone from the service");
        assert_eq!(f.done, []);
    }

    /// The ring only turned, and went on for ten minutes after the file had come (2026-12-26).
    #[test]
    fn the_mark_of_a_download_says_each_step_and_ends_with_it() {
        let song = Uid::from_u128(1);
        let says = |state: DownloadStateDto, n: Option<DownloadNowDto>| {
            let d =
                DownloadDto { from: Some(ProviderId::YtMusic), finished_at: Some(UnixMs(1_000)), ..asked(1, state) };
            let ways = ways(&list(vec![d], None), UnixMs(2_000));
            arrival(&[song], &ways, n.as_ref()).map(|a| (a.says, a.part))
        };
        let is = |says: &str, part| Some((says.to_owned(), part));
        let waiting = |n| says(DownloadStateDto::Waiting, n);
        assert_eq!(waiting(None), is("Waiting its turn", Some(0)));
        assert_eq!(waiting(Some(now(DownloadStepDto::Resolving, 0, None))), is("Asking YouTube Music…", None));
        assert_eq!(waiting(Some(now(DownloadStepDto::Fetching, 40, Some(100)))), is("Downloading, 40%", Some(40)));
        assert_eq!(waiting(Some(now(DownloadStepDto::Fetching, 2 << 20, None))), is("Downloading, 2 MB so far", None));
        assert_eq!(waiting(Some(now(DownloadStepDto::Filing, 0, None))), is("Adding to the library…", Some(100)));
        assert_eq!(says(DownloadStateDto::Filed, None), is("Adding to the library…", Some(100)));
        assert_eq!(says(DownloadStateDto::Failed, None), is("Couldn’t be downloaded. gone from the service", None));
        assert_eq!(says(DownloadStateDto::Done, None), None);
        assert_eq!(says(DownloadStateDto::Done, Some(now(DownloadStepDto::Filing, 0, None))), None);
    }

    #[test]
    fn one_that_waits_for_another_try_says_why() {
        let mut d = asked(1, DownloadStateDto::Waiting);
        d.trouble = Some(DownloadTroubleDto { says: "The service refused.".into(), help: "Wait.".into() });
        assert_eq!(why(&d).as_deref(), Some("The service refused. Wait."));
    }
}
