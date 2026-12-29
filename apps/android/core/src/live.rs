//! One login's running session, the library in memory beside it, and the tasks that tell Kotlin of news.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

use chorus_client_core::api::Failure;
use chorus_client_core::connect::ConnectView;
use chorus_client_core::flat;
use chorus_client_core::heard::{self, Heard};
use chorus_client_core::library::{self, Library};
use chorus_client_core::now::{self, Stage};
use chorus_client_core::offline::OfflineView;
use chorus_client_core::player::Snapshot;
use chorus_client_core::reads::Reads;
use chorus_client_core::session::{self, Account, Audio, Options, Session, Streams, SyncStatus, SyncView};
use chorus_client_core::sorting::Order;
use chorus_client_core::sound_choice;
use chorus_client_core::sync::SnapshotKind;
use chorus_domain::id::TrackUid;
use chorus_domain::time::UnixMs;
use chorus_wire::downloads::DownloadNowDto;
use chorus_wire::library::TrackDto;
use chorus_wire::sync::{Push, SyncPush};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;

use crate::ahead::{self, Ahead};
use crate::latest::Starts;
use crate::orders::{self, Orders};
use crate::reports::Reports;
use crate::rest::{self, Rest};
use crate::shelf::{Group, Shelf, count};
use crate::steer::{self, Ask};
use crate::views::{Copying, Listener, News, Place, Reached, Status};
use chorus_client_core::line::{Reach, Why};

/// The library is read again at most this often while the first copy runs.
const READ_EVERY: Duration = Duration::from_secs(2);
/// The lists follow what arrives at most this often.
const DRAW_EVERY: Duration = Duration::from_secs(1);
/// Songs of the queue the library doesn't hold are asked for this many at a time.
const STRANGERS: usize = 30;
/// What was played is asked for again after this long, and before it only once another song sounds.
const HEARD_EVERY: Duration = Duration::from_secs(10 * 60);

/// When what was played was read, and the song that sounded then.
#[derive(Debug)]
struct HeardAt {
    at: Instant,
    song: Option<String>,
}

/// The library is read by several at once, and the one that began last knows most.
#[derive(Debug, Default)]
struct LibraryReads {
    /// How many were begun.
    begun: AtomicU64,
    /// Which one is on the screen. Held while another is put there.
    shown: tokio::sync::Mutex<u64>,
    /// Held while the marks are read and put on the screen: of two readings the later one is shown.
    marks: tokio::sync::Mutex<()>,
}

#[derive(Clone)]
pub struct Live {
    pub session: Session,
    pub snapshots: watch::Receiver<Snapshot>,
    pub connect: watch::Receiver<ConnectView>,
    shelf: Arc<RwLock<Shelf>>,
    /// Moves when a shown song got its name or its heart, so the player is drawn again.
    redraw: Arc<watch::Sender<u64>>,
    listener: Arc<dyn Listener>,
    asks: mpsc::UnboundedSender<Ask>,
    tasks: Arc<Mutex<Vec<AbortHandle>>>,
    /// Tells a list or radio still being looked for that another was started.
    pub starts: Starts,
    /// The playlist that plays, whose next songs are looked for ([`crate::ahead`]).
    pub ahead: Ahead,
    /// What the server downloads now, and how far it is.
    pub arriving: Arc<Mutex<Option<DownloadNowDto>>>,
    reads: Arc<LibraryReads>,
    /// When what was played was read last.
    heard_at: Arc<tokio::sync::Mutex<Option<HeardAt>>>,
    /// The sleep timer.
    pub rest: Rest,
    /// Where the app's files are.
    pub files: PathBuf,
    /// What went wrong here, for the server.
    pub(crate) reports: Reports,
}

impl Live {
    /// Tell the app that something changed.
    pub(crate) fn news(&self, news: News) {
        self.listener.news(news);
    }

    pub async fn start(
        account: &Account,
        files: PathBuf,
        music: Option<PathBuf>,
        audio: Audio,
        listener: Arc<dyn Listener>,
        reports: Reports,
    ) -> anyhow::Result<Self> {
        let began = Instant::now();
        let options = Options { audio, connect: true, data_dir: files.clone(), music_dir: music };
        let (session, streams) = session::start(account, &options).await?;
        let Streams { snapshots, connect, sync, problems, .. } = streams;
        let (asks, mut asked) = mpsc::unbounded_channel();
        let live = Self {
            session,
            snapshots,
            connect,
            shelf: Arc::default(),
            redraw: Arc::new(watch::channel(0).0),
            listener,
            asks,
            tasks: Arc::default(),
            starts: Starts::default(),
            ahead: Ahead::default(),
            arriving: Arc::default(),
            reads: Arc::default(),
            heard_at: Arc::default(),
            rest: Rest::default(),
            files,
            reports,
        };
        sound_choice::restore(&live.session.sound, &live.files);
        // Before anything is drawn: the library is there with the first frame, with or without the server.
        let opened = began.elapsed();
        live.read_library().await;
        let read = began.elapsed().saturating_sub(opened);
        tracing::info!(?opened, ?read, albums = live.shelf().library.albums.len(), "the library is here");
        live.put_heard(Heard::kept(&live.session.mirror_path));
        live.change(|s| s.sorts = Arc::new(orders::kept(&live.files)));
        live.follow(refusals(live.listener.clone(), problems));
        live.follow(crate::reports::follow(live.clone(), live.snapshots.clone()));
        let (here, mut pushes) = (live.clone(), live.session.pushes());
        let (fetched, fetches) = watch::channel(());
        live.follow(owning(live.clone(), fetches));
        live.follow(async move {
            loop {
                match pushes.recv().await {
                    Ok(Push::Sync(SyncPush::Downloads { changed, now })) => {
                        *here.arriving.lock().unwrap_or_else(PoisonError::into_inner) = now;
                        if changed {
                            fetched.send_replace(());
                        }
                        here.listener.news(News::Fetches);
                    }
                    Err(RecvError::Lagged(_)) => {
                        fetched.send_replace(());
                        here.listener.news(News::Fetches);
                    }
                    Ok(_) => {}
                    Err(RecvError::Closed) => return,
                }
            }
        });
        // One after another: two drags in a row must not change places.
        let here = live.clone();
        live.follow(async move {
            while let Some(ask) = asked.recv().await {
                steer::ask(&here, ask).await;
            }
        });
        live.follow(player(live.clone()));
        live.follow(copying(live.clone(), sync));
        live.follow(kept(live.clone()));
        live.follow(crate::own_music::follow(live.clone()));
        live.follow(rest::watch(live.clone()));
        let told = live.listener.clone();
        live.follow(now::follow(live.stage(), move |now| told.now(now.into())));
        Ok(live)
    }

    /// What plays here or on another device, for the controls.
    pub fn stage(&self) -> Stage {
        Stage { session: self.session.clone(), snapshots: self.snapshots.clone(), connect: self.connect.clone() }
    }

    fn follow(&self, task: impl Future<Output = ()> + Send + 'static) {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner).push(tokio::spawn(task).abort_handle());
    }

    pub async fn stop(&self) {
        for task in self.tasks.lock().unwrap_or_else(PoisonError::into_inner).drain(..) {
            task.abort();
        }
        self.session.shutdown().await;
    }

    /// The server can't be reached now.
    pub fn away(&self) -> bool {
        self.session.client.api().line().away().is_some()
    }

    pub fn ask(&self, ask: Ask) {
        let _ = self.asks.send(ask);
    }

    /// The library as it is now: cheap, everything in it is shared.
    pub fn shelf(&self) -> Shelf {
        self.shelf.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn change(&self, how: impl FnOnce(&mut Shelf)) {
        how(&mut self.shelf.write().unwrap_or_else(PoisonError::into_inner));
        self.redraw.send_modify(|n| *n += 1);
    }

    /// Change marks, and tell which rows are drawn differently.
    pub fn mark(&self, how: impl FnOnce(&mut Shelf)) {
        let before = self.shelf();
        self.change(how);
        let now = self.shelf();
        self.listener.news(News::Songs { songs: now.changed(&before), here: now.here != before.here });
    }

    async fn read_library(&self) {
        let turn = self.reads.begun.fetch_add(1, Ordering::Relaxed) + 1;
        let read = Library::load(self.session.client.reads()).await;
        let mut shown = self.reads.shown.lock().await;
        if turn < *shown {
            // One that was begun later is on the screen already.
            return;
        }
        let first = *shown == 0;
        *shown = turn;
        match read {
            // Sorting thousands of names is work of its own, so the lock isn't held for it.
            Ok(library) => {
                let mut shelf = self.shelf();
                shelf.put(library);
                if let Ok(settings) = self.session.client.reads().my_settings().await {
                    shelf.shuffler = settings.shuffle_algorithm;
                }
                self.change(|now| {
                    // These may have changed while it was read.
                    shelf.here = now.here.clone();
                    shelf.pins = now.pins.clone();
                    shelf.missed = now.missed.clone();
                    shelf.coming.clone_from(&now.coming);
                    shelf.strangers = now.strangers.clone();
                    shelf.heard = now.heard.clone();
                    shelf.groups = now.groups.clone();
                    shelf.sorts = now.sorts.clone();
                    shelf.plays = now.plays.clone();
                    if !first {
                        shelf.keep_marks(now);
                    }
                    shelf.cover_pins();
                    *now = shelf;
                });
                // Reading it takes seconds: a playlist made or a heart given meanwhile isn't in it.
                self.put_playlists().await;
                self.read_marks().await;
            }
            Err(e) => tracing::warn!(error = %e, "the library couldn't be read"),
        }
    }

    /// The playlists as they are now into the library on the screen. For who holds [`LibraryReads::shown`].
    async fn put_playlists(&self) {
        let mut library = (*self.shelf().library).clone();
        match library.read_playlists(self.session.client.reads()).await {
            Ok(()) => self.change(|s| {
                s.library = Arc::new(library);
                s.cover_pins();
            }),
            Err(e) => tracing::warn!(error = %e, "the playlists couldn't be read"),
        }
    }

    /// What was played, asked of the server and kept for the next start.
    pub async fn read_heard(&self) -> Result<(), Failure> {
        // Asked for by a screen that is drawn again and again as the app starts: one at a time.
        let mut last = self.heard_at.lock().await;
        let view = steer::view(self);
        let sounds = view.song.filter(|_| view.playing || view.waiting).map(|s| s.id);
        if let Some(last) = &*last
            && last.at.elapsed() < HEARD_EVERY
            && (sounds.is_none() || sounds == last.song)
        {
            return Ok(());
        }
        let known = self.shelf().heard;
        let heard = Box::pin(heard::read(self.session.client.api(), &known, unix_now())).await?;
        let before = last.take().and_then(|l| l.song);
        *last = Some(HeardAt { at: Instant::now(), song: sounds.or(before) });
        drop(last);
        if heard == *self.shelf().heard {
            return Ok(());
        }
        if let Err(e) = heard.keep(&self.session.mirror_path) {
            tracing::warn!(error = %e, "what was played couldn't be kept");
        }
        self.put_heard(heard);
        // Only where a list is sorted by it.
        if self.shelf().sorts.values().any(|c| c.by == Order::Plays) {
            self.read_plays().await?;
        }
        Ok(())
    }

    fn put_heard(&self, heard: Heard) {
        self.know(heard.songs.iter().map(|h| h.track.clone()));
        self.change(|s| s.heard = Arc::new(heard));
    }

    /// Keep the names of songs the library may not hold.
    pub fn know(&self, tracks: impl IntoIterator<Item = TrackDto>) {
        let shelf = self.shelf();
        let new: Vec<_> = tracks.into_iter().filter(|t| shelf.song(t.id).is_none()).map(|t| (t.id, t)).collect();
        if new.is_empty() {
            return;
        }
        self.change(|s| {
            let mut all = (*s.strangers).clone();
            all.extend(new);
            s.strangers = Arc::new(all);
        });
    }

    /// Change the orders playlists are looked at in; their pages are read again.
    pub fn sort(&self, how: impl FnOnce(&mut Orders)) {
        self.change(|s| how(Arc::make_mut(&mut s.sorts)));
        self.listener.news(News::Songs { songs: Vec::new(), here: false });
    }

    /// How often each song was played, for sorting by it.
    pub async fn read_plays(&self) -> Result<(), Failure> {
        let counts = self.session.client.api().play_counts().await?;
        let plays = counts.into_iter().map(|c| (c.recording, i64::from(c.plays))).collect();
        self.change(|s| s.plays = Arc::new(plays));
        Ok(())
    }

    pub fn put_group(&self, place: Place, group: Group) {
        self.change(|s| {
            Arc::make_mut(&mut s.groups).insert(place, group);
        });
    }

    /// Playlists, read again after one was changed here. Only they: the whole library takes seconds.
    pub async fn playlists_changed(&self) {
        let shown = self.reads.shown.lock().await;
        self.put_playlists().await;
        drop(shown);
        self.listener.news(News::Library);
    }

    /// All of it, read again after more than playlists changed.
    pub async fn library_changed(&self) {
        self.read_library().await;
        self.listener.news(News::Library);
    }

    /// Hearts and the other marks, read again after one was given.
    pub async fn read_marks(&self) {
        let _turn = self.reads.marks.lock().await;
        let reads = self.session.client.reads();
        match (library::likes(reads).await, library::marks(reads).await) {
            (Ok(likes), Ok(marks)) => {
                self.mark(|s| {
                    s.love(&likes);
                    s.marks = Arc::new(marks);
                });
            }
            (Err(e), _) | (_, Err(e)) => tracing::warn!(error = %e, "the marks couldn't be read"),
        }
    }

    /// Say something to the person.
    pub fn tell(&self, says: String) {
        self.listener.news(News::Said { says });
    }

    /// Say which changes made without the server it didn't take afterwards.
    async fn tell_refused(&self) {
        match self.session.client.writes().untold().await {
            Ok(Some(says)) => self.listener.news(News::Said { says }),
            Ok(None) => {}
            Err(e) => tracing::warn!(error = %e, "the refused changes couldn't be read"),
        }
    }

    /// What the server downloads, and whether this person can have it download at all.
    pub async fn read_coming(&self) {
        let coming = match self.session.client.api().downloads().await {
            // Its music folders can't be written: nothing would come of asking.
            Ok(all) if all.read_only => None,
            Ok(all) => Some(crate::fetched::ways(&all, unix_now())),
            // Who may not add files.
            Err(Failure::Status { status, .. }) if status.as_u16() == 403 => None,
            Err(e) => {
                tracing::debug!(error = %e, "what the server downloads couldn't be read");
                return;
            }
        };
        if self.shelf().coming.as_deref() != coming.as_ref() {
            self.mark(|s| s.coming = coming.map(Arc::new));
        }
    }

    /// Learn what songs are called that the library doesn't hold (streamed ones, or newer than the copy).
    pub(crate) async fn learn(&self, tracks: Vec<TrackUid>) {
        let here = flat::tracks(self.session.client.reads(), &tracks).await.unwrap_or_default();
        let mut learnt: HashMap<TrackUid, TrackDto> = here.into_iter().map(|s| (s.id, s)).collect();
        let missing: Vec<_> = tracks.into_iter().filter(|t| !learnt.contains_key(t)).collect();
        for track in missing {
            learnt.extend(self.session.client.api().track(track).await.ok().map(|s| (track, s)));
        }
        if learnt.is_empty() {
            return;
        }
        self.know(learnt.into_values());
        self.listener.news(News::Queue);
    }

    /// The queue's songs without a name, from what plays on.
    fn strangers(&self) -> Vec<TrackUid> {
        let queue = self.snapshots.borrow().queue.clone();
        let shelf = self.shelf();
        let entries = queue.entries();
        let from = queue.current().and_then(|c| entries.iter().position(|e| e.id == c)).unwrap_or(0);
        let unknown = entries.iter().skip(from).map(|e| e.track).filter(|t| shelf.song(*t).is_none());
        unknown.take(STRANGERS).collect()
    }
}

/// The phone's clock.
pub fn unix_now() -> UnixMs {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    UnixMs(i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

/// The player's view, whenever it changes.
async fn player(live: Live) {
    let (mut stage, mut redraw) = (live.stage(), live.redraw.subscribe());
    let mut queue = None;
    let mut told = None;
    let mut asked = None;
    let mut reach = live.session.client.api().line().reach();
    loop {
        let now = live.snapshots.borrow().queue.clone();
        if !queue.as_ref().is_some_and(|q| Arc::ptr_eq(q, &now)) {
            queue = Some(now);
            live.listener.news(News::Queue);
            ahead::look(&live);
        }
        // Each set of unknown songs is asked for once; the next song or edit asks again, and so does the
        // server's return.
        let unknown = live.strangers();
        if !unknown.is_empty() && asked.as_ref() != Some(&unknown) {
            let live = live.clone();
            asked = Some(unknown.clone());
            tokio::spawn(async move { live.learn(unknown).await });
        }
        let view = steer::view(&live);
        let at = live.session.clock.monotonic();
        // The app moves the position on by itself: with the screen off, a song that plays on wakes nothing.
        if told.as_ref().is_none_or(|(last, then)| !steer::follows(&view, last, at.saturating_sub(*then))) {
            live.listener.player(view.clone());
            told = Some((view, at));
        }
        tokio::select! {
            goes_on = stage.changed() => if !goes_on { return },
            r = redraw.changed() => if r.is_err() { return },
            r = reach.changed() => {
                if r.is_err() {
                    return;
                }
                asked = None;
            }
        }
    }
}

/// The copy of the library: read again when it changed, and said how far along it is.
async fn copying(live: Live, mut sync: watch::Receiver<SyncView>) {
    let mut generation = sync.borrow().generation;
    let mut offline = live.session.offline.view();
    let mut reach = live.session.client.api().line().reach();
    let mut told = None;
    loop {
        let view = *sync.borrow_and_update();
        let status = status(view, *reach.borrow_and_update(), &offline.borrow_and_update());
        if told.as_ref() != Some(&status) {
            live.listener.status(status.clone());
            told = Some(status);
        }
        if view.status != SyncStatus::Running {
            live.tell_refused().await;
        }
        if view.generation != generation {
            generation = view.generation;
            live.read_library().await;
            live.listener.news(News::Library);
            if view.progress.is_some() {
                tokio::time::sleep(READ_EVERY).await;
            }
        }
        tokio::select! {
            r = sync.changed() => if r.is_err() { return },
            r = offline.changed() => if r.is_err() { return },
            r = reach.changed() => if r.is_err() { return },
        }
    }
}

fn status(view: SyncView, reach: Reach, offline: &OfflineView) -> Status {
    let counts = view.progress.map(|p| SnapshotKind::ALL.map(|k| p.count(k))).unwrap_or_default();
    Status {
        reached: match reach {
            Reach::Unknown | Reach::Here => Reached::Here,
            Reach::Away(Why::Chosen) => Reached::Chosen,
            Reach::Away(Why::NoNetwork) => Reached::NoNetwork,
            Reach::Away(Why::NoAnswer) => Reached::NoAnswer,
            Reach::Away(Why::LoginPage) => Reached::LoginPage,
        },
        copying: match view.status {
            SyncStatus::Starting => Copying::Starting,
            SyncStatus::Running => Copying::Running,
            SyncStatus::Done { .. } => Copying::Done,
            SyncStatus::HeldForCredentials => Copying::Refused,
            SyncStatus::Offline => Copying::Offline,
        },
        done: counts.iter().map(|c| c.done).sum(),
        total: counts.iter().filter_map(|c| c.total).sum(),
        kept: offline.line(),
        left: count(offline.left),
        wanted: count(offline.wanted),
        failed: count(offline.failed.len()),
        full: offline.full,
    }
}

/// What the server downloads: read when it can be reached again, and when its list changed.
async fn owning(live: Live, mut fetches: watch::Receiver<()>) {
    let mut reach = live.session.client.api().line().reach();
    loop {
        let away = matches!(*reach.borrow_and_update(), Reach::Away(_));
        fetches.mark_unchanged();
        if !away {
            live.read_coming().await;
            // An album's songs come one after another: the list is read once for several.
            tokio::time::sleep(READ_EVERY).await;
        }
        tokio::select! {
            r = fetches.changed() => if r.is_err() { return },
            r = reach.changed() => if r.is_err() { return },
        }
    }
}

/// Say what the player refused.
async fn refusals(told: Arc<dyn Listener>, mut problems: mpsc::UnboundedReceiver<String>) {
    while let Some(says) = problems.recv().await {
        tracing::warn!(problem = %says, "the player refused a command");
        told.news(News::Said { says });
    }
}

/// Songs that couldn't be brought here and weren't told yet, as one trouble.
fn tell_missed(live: &Live, before: &Shelf, failed: &[(TrackUid, String)]) {
    if live.away() {
        return;
    }
    let known = |t: &TrackUid| before.library.track(*t).is_some_and(|t| before.missed.contains(&t.recording));
    let new: Vec<_> = failed.iter().filter(|(t, _)| !known(t)).collect();
    if let Some((track, why)) = new.first() {
        let title = before.song(*track).map_or_else(|| "A song".to_owned(), |s| s.title);
        let what = format!("“{title}” couldn't be downloaded to the phone ({} in all): {why}", new.len());
        live.reports.trouble(live, &what);
    }
}

/// What is on this phone.
async fn kept(live: Live) {
    let mut view = live.session.offline.view();
    let mut settings = view.borrow().settings;
    loop {
        let (here, pins, failed, chosen) = {
            let v = view.borrow_and_update();
            (v.here.clone(), v.pins.clone(), v.failed.clone(), v.settings)
        };
        let before = live.shelf();
        // The song, whichever of its albums the file was asked for with.
        let missed: HashSet<_> =
            failed.iter().filter_map(|(t, _)| before.library.track(*t).map(|t| t.recording)).collect();
        // One's own songs that are in no library have their names from the server, kept with the folder.
        live.know(live.session.own_files.names());
        // A switch moves on the screen also where nothing is kept yet that would come or go with it.
        tell_missed(&live, &before, &failed);
        let switched = std::mem::replace(&mut settings, chosen) != chosen;
        if switched || before.here != here || *before.pins != pins || *before.missed != missed {
            live.mark(|s| {
                s.missed = Arc::new(missed);
                s.here = here;
                s.pins = Arc::new(pins);
                s.cover_pins();
            });
            // Songs arrive one after another: a list is drawn again once for several.
            tokio::time::sleep(DRAW_EVERY).await;
        }
        if view.changed().await.is_err() {
            return;
        }
    }
}
