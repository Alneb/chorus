//! The object Kotlin holds, for the whole process. Its plain methods answer from memory at once; the async
//! ones run on the core's own threads, whoever waits for them.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use chorus_client_core::accent::{self, Rgb};
use chorus_client_core::cover::{CoverError, Covers, Of};
use chorus_client_core::offline::Pin;
use chorus_client_core::search::{self, Mode};
use chorus_client_core::session::Audio;
use chorus_client_core::undo::Undo;
use chorus_client_core::writes::Op;
use chorus_domain::id::{RecordingUid, TrackUid};
use chorus_domain::like::Feeling;
use chorus_domain::queue::QueueOp;
use chorus_wire::connect::EndpointId;
use chorus_wire::lyrics::LyricsSayIn;
use tokio::runtime::Runtime;
use tokio::task::AbortHandle;

use crate::ahead;
use crate::browse::Sorting;
use crate::kept;
use crate::live::Live;
use crate::marks;
use crate::reports::Reports;
use crate::shelf::{self, cover_of};
use crate::sign_in;
use crate::steer::{self, Ask, entry};
use crate::views::{
    Account, Album, Artist, At, Found, Listener, Now, Page, Place, PlayedBefore, Playlist, Prompt, Queued, Song,
    SongBy, Status, Stood, Taker, Trouble, Way, Ways, Weight, Where, Words,
};
use crate::words;

#[derive(uniffi::Object)]
#[expect(missing_debug_implementations, reason = "it holds a login and a foreign listener")]
pub struct Chorus {
    runtime: Runtime,
    /// The app's own folder: the login, the mirror, covers, music kept offline.
    files: PathBuf,
    /// Where downloads become plain files.
    music: Option<PathBuf>,
    audio: Audio,
    listener: Arc<dyn Listener>,
    live: RwLock<Option<Live>>,
    /// Held while a login starts, so two askers don't start it twice.
    starting: Arc<tokio::sync::Mutex<()>>,
    signing: Mutex<Option<AbortHandle>>,
    /// How the last songs queued or taken out of the queue are taken back.
    undo: Mutex<Option<Undo>>,
    pub(crate) reports: Reports,
}

#[uniffi::export]
impl Chorus {
    /// `audio`: `device`; `silent` or `none` for tests. `music`: where downloads become plain files, for other apps
    /// too; none: they stay inside this one.
    #[uniffi::constructor]
    pub fn new(
        files: String,
        music: Option<String>,
        audio: String,
        listener: Arc<dyn Listener>,
    ) -> Result<Arc<Self>, Trouble> {
        log_to_system();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .thread_name("chorus-core")
            .enable_all()
            .build()
            .map_err(Trouble::of)?;
        let files = PathBuf::from(files);
        let reports = Reports::new(&files);
        reports.watch_for_crashes();
        Ok(Arc::new(Self {
            runtime,
            files,
            music: music.map(Into::into),
            audio: audio.parse().map_err(Trouble::of)?,
            listener,
            live: RwLock::default(),
            starting: Arc::default(),
            signing: Mutex::default(),
            undo: Mutex::default(),
            reports,
        }))
    }

    /// Start the stored login unless it runs already, and say who it is; `None` only when none is stored. An
    /// error is not "signed out": the login is still there and the next try may work.
    pub async fn resume(self: Arc<Self>) -> Result<Option<Account>, Trouble> {
        let me = self.clone();
        self.on_core(async move {
            let starting = me.starting.clone();
            let _one = starting.lock().await;
            if me.live().is_none() {
                let Some(account) = sign_in::stored(&me.credentials()).map_err(Trouble::of)? else { return Ok(None) };
                me.start(&account).await?;
            }
            Ok(me.account())
        })
        .await
    }

    /// Who is signed in and running.
    pub fn account(&self) -> Option<Account> {
        let session = self.live()?.session;
        Some(Account { server: session.server, user: session.user, device: session.device })
    }

    pub async fn ways(self: Arc<Self>, server: String, gate: Option<String>) -> Result<Ways, Trouble> {
        self.on_core(async move { sign_in::ways(&server, gate).await }).await
    }

    /// The address typed at the sign-in, as a browser opens it.
    pub fn web_address(&self, typed: String) -> String {
        sign_in::web_address(&typed)
    }

    /// The names of the headers sent to pass a login page in front of the server.
    pub fn gate(&self) -> Vec<String> {
        let gate = self.live().and_then(|l| l.session.client.api().gate());
        gate.map(|g| g.names().into_iter().map(str::to_owned).collect()).unwrap_or_default()
    }

    /// Pass that login page another way from now on: header lines as at the sign-in, `None` for none. Nothing
    /// changes unless the server answers that way; what plays goes on.
    pub async fn pass_gate(self: Arc<Self>, gate: Option<String>) -> Result<(), Trouble> {
        let me = self.clone();
        self.on_core(async move {
            let starting = me.starting.clone();
            let _one = starting.lock().await;
            let gate = sign_in::pass_gate(&me.credentials(), gate).await?;
            if let Some(live) = me.live() {
                live.session.client.api().line().regate(gate);
            }
            Ok(())
        })
        .await
    }

    /// Send nothing for a login page any more, though the server may be out of reach from then on.
    pub async fn drop_gate(self: Arc<Self>) -> Result<(), Trouble> {
        let me = self.clone();
        self.on_core(async move {
            let starting = me.starting.clone();
            let _one = starting.lock().await;
            sign_in::drop_gate(&me.credentials())?;
            if let Some(live) = me.live() {
                live.session.client.api().line().regate(None);
            }
            Ok(())
        })
        .await
    }

    pub async fn log_in(
        self: Arc<Self>,
        server: String,
        gate: Option<String>,
        way: Way,
        device: String,
        prompt: Arc<dyn Prompt>,
    ) -> Result<(), Trouble> {
        let path = self.credentials();
        let task = self.runtime.spawn(async move { sign_in::log_in(&path, server, gate, way, device, prompt).await });
        *self.signing.lock().unwrap_or_else(PoisonError::into_inner) = Some(task.abort_handle());
        let account = match task.await {
            Ok(done) => done?,
            Err(e) if e.is_cancelled() => return Err(Trouble::of("cancelled")),
            Err(e) => return Err(Trouble::of(e)),
        };
        let me = self.clone();
        self.on_core(async move {
            let starting = me.starting.clone();
            let _one = starting.lock().await;
            me.start(&account).await
        })
        .await
    }

    /// Stops a code login that waits for approval.
    pub fn log_in_cancel(&self) {
        if let Some(task) = self.signing.lock().unwrap_or_else(PoisonError::into_inner).take() {
            task.abort();
        }
    }

    /// The server revokes this phone's key (offline: it is taken off the list by hand), the core stops, and the
    /// login is forgotten. Music kept here stays until the next sign-in.
    pub async fn sign_out(self: Arc<Self>) -> Result<(), Trouble> {
        let me = self.clone();
        self.on_core(async move {
            // A car or the widget may ask for the stored login meanwhile: it must not start again.
            let starting = me.starting.clone();
            let _one = starting.lock().await;
            let running = me.live.write().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(live) = running {
                if let Err(e) = live.session.client.api().sign_out().await {
                    tracing::warn!(error = %e, "signed out here, but the server could not be told");
                }
                live.stop().await;
            }
            me.reports.forget();
            // Those who told of the music and the downloads are gone: without this the phone would stay awake
            // for them, and show the song on its lock screen.
            me.listener.now(Now { title: "Chorus".to_owned(), speed: 100, volume: 100, ..Now::default() });
            me.listener.status(Status::default());
            match std::fs::remove_file(me.credentials()) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Trouble::of(e)),
                _ => Ok(()),
            }
        })
        .await
    }

    // ---- the library, from memory ----

    pub fn albums(&self, how: Sorting, at: Where) -> Vec<Album> {
        self.live().map(|l| l.shelf().albums(&how, at)).unwrap_or_default()
    }

    pub fn artists(&self, how: Sorting, at: Where) -> Vec<Artist> {
        self.live().map(|l| l.shelf().artists(&how, at)).unwrap_or_default()
    }

    pub fn playlists(&self, how: Sorting) -> Vec<Playlist> {
        self.live().map(|l| l.shelf().playlists(&how)).unwrap_or_default()
    }

    /// Where this could be added.
    pub fn takers(&self, place: Place) -> Vec<Taker> {
        self.live().map(|l| l.shelf().takers(&[place])).unwrap_or_default()
    }

    pub fn songs(&self, how: Sorting, at: Where) -> Vec<Song> {
        self.live().map(|l| l.shelf().songs(&how, at)).unwrap_or_default()
    }

    pub fn page(&self, place: Place) -> Option<Page> {
        self.live()?.shelf().page(&place)
    }

    /// The server's ranked search; without it, this phone's own copy.
    pub async fn search(self: Arc<Self>, words: String) -> Result<Found, Trouble> {
        let Some(live) = self.live() else { return Ok(Found::default()) };
        self.on_core(async move {
            let shelf = live.shelf();
            let away = live.away();
            let mode = if away { Mode::Offline } else { Mode::Auto };
            let answer =
                search::search(&live.session.client, &shelf.library, &words, mode).await.map_err(Trouble::of)?;
            let own = shelf.found(answer.hits, away);
            let Some(whole) = answer.whole else { return Ok(own) };
            live.know(whole.tracks.iter().chain(whole.lyrics.iter().map(|h| &h.track)).cloned());
            Ok(Found { playlists: own.playlists, ..live.shelf().found_on_server(whole) })
        })
        .await
    }

    /// The file of a cover named by a list (a picture of something not here goes by its address), at most about `edge` pixels a side (64, 128, 256, 512 or 1024, as
    /// the web asks): kept, else from the server and then kept. `None`: there is none to be had now.
    pub async fn cover(self: Arc<Self>, name: String, edge: u32) -> Option<String> {
        let live = self.live()?;
        let what = if name.starts_with('/') || name.starts_with("http") {
            Pictured::Address(name)
        } else {
            Pictured::Named(cover_of(&name)?)
        };
        // One lost answer must not leave a letter in a cover's place: whoever draws it asks once. Each try is a
        // task of its own, so one who scrolled on (and dropped this) isn't tried for any more.
        for wait in COVER_TRIES {
            let (covers, what) = (live.session.covers.clone(), what.clone());
            let tried = self.runtime.spawn(async move {
                tokio::time::sleep(wait).await;
                what.soon(&covers, edge).await
            });
            match tried.await.ok()? {
                Ok(path) => return path?.to_str().map(str::to_owned),
                Err(_) if live.away() => break,
                Err(_) => {}
            }
        }
        let covers = &live.session.covers;
        let kept = match &what {
            Pictured::Address(at) => covers.kept_picture(at, edge),
            Pictured::Named(of) => covers.kept_named(*of, edge),
        };
        kept?.to_str().map(str::to_owned)
    }

    /// A song by its id, as every list shows it.
    pub fn song(&self, id: String) -> Option<Song> {
        self.live()?.shelf().song(id.parse().ok()?)
    }

    /// `ground`, on which `ink` and `accent` are written, with a little of a cover's colour in it
    /// ([`Self::cover`]'s names); `None` for a grey one, or none. Colours are `0xRRGGBB`.
    pub async fn tint(self: Arc<Self>, cover: String, ground: u32, ink: u32, accent: u32) -> Option<u32> {
        let path = self.clone().cover(cover, TINT_EDGE).await?;
        let work = self.runtime.spawn_blocking(move || {
            let (_, pick) = chorus_client_core::cover::decode(&std::fs::read(path).ok()?).ok()?;
            Some(number(accent::tint(pick?, rgb(ground), rgb(ink), rgb(accent))))
        });
        work.await.ok()?
    }

    // ---- what a person does with songs ----

    /// Play `place`: from the row tapped, else from the top; `shuffle` turns shuffle on first.
    /// What to tell the person, when it can't begin there.
    pub fn play(&self, place: Place, at: Option<At>, shuffle: bool) -> Option<String> {
        let live = self.live()?;
        let Some(list) = live.shelf().playing(&place).filter(|l| !l.tracks.is_empty()) else {
            return Some(match ahead::steps(&live.shelf(), &place).filter(|(_, s)| s.iter().any(|s| s.wanted)) {
                Some((list, steps)) => {
                    let start = live.starts.begin();
                    self.runtime.spawn(ahead::first(live, list, steps, start));
                    "Looking for its songs…".to_owned()
                }
                None => "There is nothing to play in it.".to_owned(),
            });
        };
        let at = at.and_then(|at| position(&list.tracks, &at));
        let wanted = shuffle.then_some(live.shelf().shuffler);
        let queue = live.snapshots.borrow().queue.clone();
        let shuffled = shuffle || queue.shuffle().is_some();
        let (list, at) = steer::fitting(&live, list, at, shuffled);
        let begun = steer::begin(&live, &list.tracks, at, shuffled);
        if !begun.nothing {
            live.starts.begin();
            live.ahead.begin(&live.shelf(), &place);
            let at = begun.at.or_else(|| steer::opens(&live, &queue, &list.tracks, wanted));
            live.ask(Ask::Edit(steer::start(&queue, list.source, list.tracks, at, wanted)));
        }
        begun.says
    }

    /// The songs of `place` before the rest of the queue (`next`: right after what plays). `false`: it has none.
    pub fn enqueue(&self, place: Place, next: bool) -> bool {
        let tracks = self.live().and_then(|l| l.shelf().playing(&place)).map(|l| l.tracks).unwrap_or_default();
        if tracks.is_empty() {
            return false;
        }
        self.edit(if next { QueueOp::PlayNext { tracks } } else { QueueOp::Append { tracks } });
        true
    }

    /// Give a song a heart, or take it back: shown at once, sent when the server can be reached.
    pub async fn love(self: Arc<Self>, song: String, on: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let track: TrackUid = song.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let recording = recording_of(&live, track).await?;
            // Shown with the press; what is written after it says the same.
            live.mark(|s| {
                let loved = Arc::make_mut(&mut s.loved);
                if on {
                    loved.insert(recording)
                } else {
                    loved.remove(&recording)
                };
            });
            marks::send(live, Op::Like { recording, feeling: on.then_some(Feeling::Love) }).await
        })
        .await
    }

    /// The song's words: from the server, which looks them up when it has none, else those kept on this phone.
    pub async fn words(self: Arc<Self>, song: String) -> Result<Option<Words>, Trouble> {
        self.worded(song, None).await
    }

    /// Have the lines of a version come `moved_ms` sooner (negative: later), and show it before the others
    /// (`first`) or where it belongs; the words as they are then.
    pub async fn say_words(
        self: Arc<Self>,
        song: String,
        version: String,
        moved_ms: i64,
        first: bool,
    ) -> Result<Option<Words>, Trouble> {
        self.worded(song, Some(LyricsSayIn { version, offset_ms: moved_ms, first })).await
    }

    /// Keep all of `place` on this phone, or no longer.
    pub async fn keep(self: Arc<Self>, place: Place, on: bool) -> Result<(), Trouble> {
        let live = self.signed_in()?;
        let pin = shelf::pin(&place).ok_or_else(|| Trouble::of("That can’t be kept on this phone."))?;
        self.on_core(async move { keep(&live, &[pin], on).await }).await
    }

    /// Keep several albums, artists, playlists and songs on this phone.
    pub async fn keep_all(self: Arc<Self>, places: Vec<Place>) -> Result<(), Trouble> {
        let Some(live) = self.live() else { return Ok(()) };
        let pins: Vec<_> = places.iter().filter_map(shelf::pin).collect();
        self.on_core(async move { keep(&live, &pins, true).await }).await
    }

    /// The songs of several places, each once: for playing and queueing what was picked.
    pub fn songs_of(&self, places: Vec<Place>) -> Vec<String> {
        self.live().map(|l| l.shelf().songs_of(&places)).unwrap_or_default().iter().map(ToString::to_string).collect()
    }

    /// What downloading them would come to.
    pub fn weigh(&self, places: Vec<Place>) -> Weight {
        self.live().map(|l| l.shelf().weigh(&places)).unwrap_or_default()
    }

    /// The page of who made a song, when the library has one.
    pub fn artist_of(&self, song: String) -> Option<String> {
        let shelf = self.live()?.shelf();
        let album = shelf.library.track(song.parse().ok()?)?.album?;
        shelf.library.artists.iter().find(|a| a.albums.contains(&album)).map(|a| a.id.to_string())
    }

    /// Everybody credited on a song, the main artist first; also one the library has no page of.
    pub fn credited(&self, song: String) -> Vec<SongBy> {
        let (Some(live), Ok(id)) = (self.live(), song.parse()) else { return Vec::new() };
        live.shelf().credited(id)
    }

    // ---- the player ----

    pub fn toggle(&self) {
        self.ask(Ask::Toggle);
    }

    pub fn resume_playing(&self) {
        self.ask(Ask::Play);
    }

    pub fn pause(&self) {
        self.ask(Ask::Pause);
    }

    pub fn next(&self) {
        self.ask(Ask::Next);
    }

    pub fn previous(&self) {
        self.ask(Ask::Previous);
    }

    pub fn seek(&self, ms: u64) {
        self.ask(Ask::Seek(ms));
    }

    pub fn volume(&self, percent: u8) {
        self.ask(Ask::Volume(percent));
    }

    /// Move playback to a device of the picker.
    pub fn play_on(&self, device: u64) {
        self.ask(Ask::Transfer(EndpointId(device)));
    }

    /// The app is looked at again: catch up now.
    pub fn awake(&self) {
        self.ask(Ask::Awake);
    }

    pub fn shuffle(&self) {
        if let Some(live) = self.live() {
            let op = steer::shuffle_button(&live.snapshots.borrow().queue, live.shelf().shuffler);
            self.edit(op);
        }
    }

    pub fn again(&self) {
        if let Some(live) = self.live() {
            let op = steer::repeat_button(&live.snapshots.borrow().queue);
            self.edit(op);
        }
    }

    pub fn queue(&self) -> Vec<Queued> {
        self.live().map(|l| steer::queue(&l)).unwrap_or_default()
    }

    /// What played in this queue before, the last one first ([`Self::jump`] plays one again).
    pub fn queue_played(&self) -> Vec<PlayedBefore> {
        self.live().map(|l| steer::played(&l)).unwrap_or_default()
    }

    /// What to tell the person, when that one can't play now.
    pub fn jump(&self, to: u64) -> Option<String> {
        let (goes, says) = steer::jump(&self.live()?, entry(to)?);
        if let Some(entry) = goes {
            self.edit(QueueOp::Jump { entry });
        }
        says
    }

    /// Drop the row `what` right after (or before) the row `beside`. `around`: the rows as they stand on the screen, with
    /// `what` where it was put. The queue may have changed while the finger held it. What to tell the person, when it
    /// has no place there any more.
    pub fn arrange(&self, what: u64, beside: u64, after: bool, around: Vec<Stood>) -> Option<String> {
        let live = self.live()?;
        let ops = steer::arranged(&live.snapshots.borrow().queue, what, beside, after, &around);
        let says = ops.is_empty().then(|| steer::NO_PLACE.to_owned());
        for op in ops {
            self.edit(op);
        }
        says
    }

    pub fn unqueue(&self, what: u64) {
        if let Some(entry) = entry(what) {
            self.edit(QueueOp::Remove { entries: vec![entry] });
        }
    }

    /// Forget what was queued by hand; the list that was started goes on.
    pub fn clear_queued(&self) {
        self.edit(QueueOp::ClearUserQueue);
    }

    /// Take back the last songs queued, or taken out.
    pub fn take_back(&self) {
        let Some(live) = self.live() else { return };
        let undo = self.undo.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(undo) = undo {
            let ops = undo.ops(&live.snapshots.borrow().queue);
            live.ask(Ask::Edit(ops));
        }
    }

    /// The page of what was started, when it has one.
    pub fn queue_place(&self) -> Option<Place> {
        let live = self.live()?;
        let source = live.snapshots.borrow().queue.source().cloned()?;
        steer::place_of(&source, &live.shelf())
    }
}

/// Shown with the press, and taken back when it couldn't be written.
async fn keep(live: &Live, pins: &[Pin], on: bool) -> Result<(), Trouble> {
    let mut held = Vec::new();
    live.mark(|s| held = s.pin(pins, on));
    for (i, pin) in pins.iter().enumerate() {
        if let Err(e) = live.session.offline.pin(*pin, on).await {
            live.mark(|s| s.unpin(&pins[i..], &held));
            return Err(Trouble::of(e));
        }
    }
    if let (true, [pin]) = (on, pins)
        && let Some(says) = kept::at_once(&live.shelf(), *pin)
    {
        live.tell(says);
    }
    Ok(())
}

impl Chorus {
    pub(crate) fn live(&self) -> Option<Live> {
        self.live.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn music(&self) -> Option<PathBuf> {
        self.music.clone()
    }

    pub(crate) fn signed_in(&self) -> Result<Live, Trouble> {
        self.live().ok_or_else(|| Trouble::of("Sign in first."))
    }

    fn credentials(&self) -> PathBuf {
        self.files.join("credentials.json")
    }

    async fn start(&self, account: &chorus_client_core::session::Account) -> Result<(), Trouble> {
        let live = Live::start(
            account,
            self.files.clone(),
            self.music.clone(),
            self.audio,
            self.listener.clone(),
            self.reports.clone(),
        )
        .await
        .map_err(|e| Trouble::of(format!("{e:#}")))?;
        let old = self.live.write().unwrap_or_else(PoisonError::into_inner).replace(live);
        if let Some(old) = old {
            old.stop().await;
        }
        Ok(())
    }

    /// Run `work` on the core's threads: Kotlin's have no Tokio.
    pub(crate) async fn on_core<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, Trouble>> + Send + 'static,
    ) -> Result<T, Trouble> {
        self.runtime.spawn(work).await.map_err(Trouble::of)?
    }

    /// The song's words, after the person said something of them.
    async fn worded(&self, song: String, say: Option<LyricsSayIn>) -> Result<Option<Words>, Trouble> {
        let Some(live) = self.live() else { return Ok(None) };
        let track: TrackUid = song.parse().map_err(Trouble::of)?;
        self.on_core(async move {
            let Some(recording) = recording(&live, track) else { return Ok(None) };
            let lyrics = &live.session.lyrics;
            let list = match say {
                Some(say) => lyrics.say(recording, &say).await,
                None => lyrics.load(recording).await,
            };
            Ok(words::of(&list.map_err(Trouble::of)?))
        })
        .await
    }

    fn ask(&self, ask: Ask) {
        if let Some(live) = self.live() {
            live.ask(ask);
        }
    }

    fn edit(&self, op: QueueOp) {
        if let Some(undo) = self.live().and_then(|l| Undo::of(&l.snapshots.borrow().queue, &op)) {
            *self.undo.lock().unwrap_or_else(PoisonError::into_inner) = Some(undo);
        }
        self.ask(Ask::Edit(vec![op]));
    }
}

/// A cover this small says its colours as well as a large one.
const TINT_EDGE: u32 = 64;

fn rgb(n: u32) -> Rgb {
    let [_, r, g, b] = n.to_be_bytes();
    Rgb(r, g, b)
}

fn number(c: Rgb) -> u32 {
    u32::from_be_bytes([0, c.0, c.1, c.2])
}

/// The song a track is a copy of.
pub(crate) fn recording(live: &Live, track: TrackUid) -> Option<RecordingUid> {
    let shelf = live.shelf();
    let here = shelf.library.track(track).map(|t| t.recording);
    here.or_else(|| shelf.strangers.get(&track).map(|t| t.recording))
}

/// [`recording`], asked of the server for a song this phone was not told of yet.
pub(crate) async fn recording_of(live: &Live, track: TrackUid) -> Result<RecordingUid, Trouble> {
    if let Some(known) = recording(live, track) {
        return Ok(known);
    }
    live.learn(vec![track]).await;
    let why = if live.away() {
        "This song isn’t on this phone yet, and the server can’t be reached."
    } else {
        "The server didn’t say which song this is. Try again in a moment."
    };
    recording(live, track).ok_or_else(|| Trouble::of(why))
}

/// Where the tapped row is in `tracks` now.
fn position(tracks: &[TrackUid], at: &At) -> Option<usize> {
    let song: TrackUid = at.song.parse().ok()?;
    let index = usize::try_from(at.index).ok()?;
    if tracks.get(index) == Some(&song) { Some(index) } else { tracks.iter().position(|t| *t == song) }
}

/// How long to wait before each try for a cover.
const COVER_TRIES: [Duration; 4] =
    [Duration::ZERO, Duration::from_secs(1), Duration::from_secs(4), Duration::from_secs(15)];

/// How long the server may take before the cover kept with an album's songs is shown instead.
const COVER_PATIENCE: Duration = Duration::from_millis(1500);

/// What a list names a picture by.
#[derive(Debug, Clone)]
enum Pictured {
    /// Of something not here: the address the server gave.
    Address(String),
    Named(Of),
}

impl Pictured {
    /// Its file; `Ok(None)`: there is none.
    async fn get(self, covers: &Covers, edge: u32) -> Result<Option<PathBuf>, CoverError> {
        match self {
            Self::Address(at) => covers.picture(&at, edge).await,
            Self::Named(of) => covers.named(of, edge).await,
        }
    }

    /// [`Self::get`]; when that takes long or fails, the whole cover kept with an album's songs. What the server
    /// sends after that is kept for the next time.
    async fn soon(self, covers: &Covers, edge: u32) -> Result<Option<PathBuf>, CoverError> {
        let whole = match &self {
            Self::Named(of @ Of::Edition(_)) => covers.cached(*of)?,
            _ => None,
        };
        let Some(whole) = whole else { return self.get(covers, edge).await };
        let asked = covers.clone();
        let brought = tokio::spawn(async move { self.get(&asked, edge).await });
        match tokio::time::timeout(COVER_PATIENCE, brought).await {
            Ok(Ok(Ok(found))) => Ok(found),
            _ => Ok(Some(whole)),
        }
    }
}

/// The log goes to Android's; on a computer (tests), to standard error.
fn log_to_system() {
    let filter = tracing_subscriber::EnvFilter::new("warn,chorus_android=info,chorus_client_core=info");
    let log = tracing_subscriber::fmt().with_env_filter(filter).with_ansi(false).without_time();
    #[cfg(target_os = "android")]
    let _ = log.with_writer(|| crate::vm::Logcat).try_init();
    #[cfg(not(target_os = "android"))]
    let _ = log.with_writer(std::io::stderr).try_init();
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;

    use super::*;
    use crate::views::{News, Player, State};

    /// What the phone was told last.
    #[derive(Default)]
    struct Told(Mutex<(Option<Now>, Option<Status>)>);

    impl Listener for Told {
        fn player(&self, _: Player) {}
        fn status(&self, status: Status) {
            self.0.lock().unwrap().1 = Some(status);
        }
        fn news(&self, _: News) {}
        fn now(&self, now: Now) {
            self.0.lock().unwrap().0 = Some(now);
        }
    }

    #[test]
    fn signed_out_nothing_plays_or_arrives() {
        let files = tempfile::tempdir().unwrap();
        let told = Arc::new(Told::default());
        let core =
            Chorus::new(files.path().to_str().unwrap().to_owned(), None, "none".to_owned(), told.clone()).unwrap();
        core.runtime.block_on(core.clone().sign_out()).unwrap();
        let (now, status) = told.0.lock().unwrap().clone();
        assert_eq!(now.unwrap().state, State::Stopped);
        assert_eq!(status.unwrap().left, 0);
    }

    #[test]
    fn a_row_is_found_again_in_a_list_that_changed() {
        let tracks: Vec<TrackUid> = [5, 6, 5].map(Uid::from_u128).to_vec();
        let at = |index, song: u128| At { index, song: TrackUid::from_u128(song).to_string() };
        assert_eq!(position(&tracks, &at(2, 5)), Some(2), "the second time it is on the list");
        assert_eq!(position(&tracks, &at(0, 6)), Some(1));
        assert_eq!(position(&tracks, &at(0, 9)), None);
    }
}
