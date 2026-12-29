//! Several phones of one person against the real server, while everything goes wrong that can on the way: answers that
//! are late, overtaken or lost, passes broken off, apps killed and opened again, a log cut short, a library changed
//! or swapped underneath. What must hold then is written in docs/design/SYNC.md §What always holds; it is looked at
//! after every step, not only at the end.
//!
//! `STORM_SEED` runs one seed and `STORM_SEEDS` that many (from `STORM_FROM`), of `STORM_STEPS` steps. A failure says
//! its seed and what was done; `STORM_SHRINK=1` then looks for the fewest steps that still fail, and `STORM_ONLY`
//! ("3,8,20") runs those alone.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use chorus_client_core::client::Client;
use chorus_client_core::mirror::{DocKind, Mirror};
use chorus_client_core::reads::Reads;
use chorus_client_core::sync::IN_HASTE;
use chorus_client_core::writes::{Op, StarTarget};
use chorus_domain::id::{ArtistUid, PlaylistEntryUid, PlaylistUid, RecordingUid, ReleaseGroupUid};
use chorus_domain::like::Feeling;
use chorus_domain::rating::{ExclusionScope, Stars};
use chorus_wire::catalog::{ArtistProfile, RecordingPage, ReleaseGroupPage};
use chorus_wire::per_user::TargetRef;
use chorus_wire::playlists::PlaylistDetail;
use futures_util::FutureExt;
use tokio::task::JoinHandle;

use crate::parity::{Ids, compare, ids_of, own_agree};
use crate::parity_random::{Dice, World, from_env};
use crate::support::faults::Fault;
use crate::support::{self, Faults};

/// One thing a person can say, and see said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fact {
    Like(RecordingUid),
    Rating(RecordingUid),
    Star(ReleaseGroupUid),
    Out(ArtistUid),
    Listed(PlaylistUid),
    Name(PlaylistUid),
    Pinned(PlaylistUid),
    Entry(PlaylistUid, PlaylistEntryUid),
}

impl Fact {
    /// Of the library, which may be merged away under it.
    const fn is_mark(self) -> bool {
        matches!(self, Self::Like(_) | Self::Rating(_) | Self::Star(_) | Self::Out(_))
    }

    fn list(self) -> Option<PlaylistUid> {
        match self {
            Self::Listed(p) | Self::Name(p) | Self::Pinned(p) | Self::Entry(p, _) => Some(p),
            _ => None,
        }
    }
}

/// What `op` makes true.
fn facts(op: &Op) -> Vec<(Fact, Option<String>)> {
    let yes = |on: bool| on.then(|| "yes".to_owned());
    match op {
        Op::Like { recording, feeling } => vec![(Fact::Like(*recording), feeling.map(|f| f.as_str().to_owned()))],
        Op::Rate { target: TargetRef::Recording(r), stars } => {
            let feeling = |s: Stars| s.feeling_after_rating().map(|f| f.as_str().to_owned());
            let mut all = vec![(Fact::Rating(*r), stars.map(|s| s.get().to_string()))];
            all.extend(stars.map(|s| (Fact::Like(*r), feeling(s))));
            all
        }
        Op::Star { target: StarTarget::ReleaseGroup(g), on } => vec![(Fact::Star(*g), yes(*on))],
        Op::Exclude { target: TargetRef::Artist(a), on, .. } => vec![(Fact::Out(*a), yes(*on))],
        Op::CreatePlaylist { playlist, name } => {
            vec![(Fact::Listed(*playlist), yes(true)), (Fact::Name(*playlist), Some(name.clone()))]
        }
        Op::RenamePlaylist { playlist, name } => vec![(Fact::Name(*playlist), Some(name.clone()))],
        Op::PinPlaylist { playlist, on } => vec![(Fact::Pinned(*playlist), yes(*on))],
        Op::AddEntries { playlist, ids, .. } => ids.iter().map(|e| (Fact::Entry(*playlist, *e), yes(true))).collect(),
        Op::RemoveEntries { playlist, entries } => entries.iter().map(|e| (Fact::Entry(*playlist, *e), None)).collect(),
        _ => Vec::new(),
    }
}

/// What `m` shows of it.
async fn shown(m: &Mirror, fact: Fact) -> Option<String> {
    let yes = || Some("yes".to_owned());
    let page = async |p| m.playlist(p).await.ok();
    match fact {
        Fact::Like(r) => {
            let all = Reads::likes(m, u32::MAX).await.ok()?;
            all.iter().find(|l| l.recording == Some(r)).map(|l| l.feeling.as_str().to_owned())
        }
        Fact::Rating(r) => {
            let all = Reads::ratings(m).await.ok()?;
            all.iter().find(|x| x.target == TargetRef::Recording(r)).map(|x| x.stars.get().to_string())
        }
        Fact::Star(g) => {
            let all = Reads::stars(m).await.ok()?;
            all.iter().any(|s| s.target == TargetRef::ReleaseGroup(g)).then(yes)?
        }
        Fact::Out(a) => {
            let all = Reads::exclusions(m, None).await.ok()?;
            all.iter().any(|e| e.target == TargetRef::Artist(a)).then(yes)?
        }
        Fact::Listed(p) => {
            let listed = Reads::playlists(m).await.is_ok_and(|l| l.playlists.iter().any(|x| x.id == p));
            match (listed, page(p).await.is_some()) {
                (true, true) => yes(),
                (false, false) => None,
                (listed, page) => Some(format!("in the list: {listed}, its page: {page}")),
            }
        }
        Fact::Name(p) => page(p).await.map(|d| d.playlist.name),
        Fact::Pinned(p) => {
            let list = Reads::playlists(m).await.ok()?.playlists.into_iter().find(|x| x.id == p);
            match (list.is_some_and(|l| l.pinned), page(p).await.is_some_and(|d| d.playlist.pinned)) {
                (true, true) => yes(),
                (false, false) => None,
                (list, page) => Some(format!("in the list: {list}, on its page: {page}")),
            }
        }
        Fact::Entry(p, e) => page(p).await?.entries.iter().any(|x| x.id == e).then(yes)?,
    }
}

/// Whether what a mark is on is here as itself: merged into another, the mark is the other's now.
async fn knows(m: &Mirror, fact: Fact) -> bool {
    match fact {
        Fact::Like(r) | Fact::Rating(r) => Reads::recording(m, r).await.is_ok_and(|p| p.id == r),
        Fact::Star(g) => Reads::release_group(m, g).await.is_ok_and(|p| p.group.id == g),
        Fact::Out(a) => Reads::artist_profile(m, a).await.is_ok_and(|p| p.id == a),
        Fact::Listed(_) | Fact::Name(_) | Fact::Pinned(_) | Fact::Entry(..) => true,
    }
}

struct Phone {
    name: &'static str,
    dir: tempfile::TempDir,
    key: String,
    app: Client,
    /// What was said here last, and by nobody else since.
    said: BTreeMap<Fact, Option<String>>,
    /// Waiting writes the server has done: only their answer was lost.
    landed: BTreeSet<i64>,
    refused: usize,
    /// The newest revision seen of each playlist, and of the queue: neither goes back.
    newest: BTreeMap<PlaylistUid, u64>,
    queue: u64,
}

impl Phone {
    async fn new(w: &World, name: &'static str) -> Self {
        let (dir, key) = (tempfile::tempdir().unwrap(), w.server.device_key(name).await);
        let app = open(w, dir.path(), &key).await;
        let (said, landed, newest) = (BTreeMap::new(), BTreeSet::new(), BTreeMap::new());
        Self { name, dir, key, app, said, landed, refused: 0, newest, queue: 0 }
    }

    fn mirror(&self) -> &Mirror {
        self.app.reads()
    }

    /// What it shows that it must not.
    async fn wrong(&mut self) -> Vec<String> {
        let mut wrong = Vec::new();
        for (&fact, says) in &self.said {
            if !knows(self.app.reads(), fact).await {
                continue;
            }
            let now = shown(self.app.reads(), fact).await;
            if now != *says {
                wrong.push(format!("{}: {fact:?} was said to be {says:?} and shows as {now:?}", self.name));
            }
        }
        for page in self.app.reads().list_all::<PlaylistDetail>(DocKind::Playlist).await.unwrap() {
            let (id, revision) = (page.playlist.id, page.playlist.revision);
            let newest = self.newest.entry(id).or_default();
            if revision < *newest {
                wrong.push(format!("{}: playlist {id} went back from {newest} to {revision}", self.name));
            }
            *newest = revision;
        }
        if let Ok(Some(queue)) = self.app.reads().queue().await {
            if queue.version.0 < self.queue {
                wrong.push(format!("{}: the queue went back from {} to {}", self.name, self.queue, queue.version.0));
            }
            self.queue = queue.version.0;
        }
        wrong
    }

    /// After something was sent: what the server refused is taken back, and isn't said any more.
    async fn sent(&mut self) {
        let refused = self.app.writes().refused().await.unwrap();
        for r in &refused[self.refused..] {
            for (fact, _) in facts(&r.pending.op) {
                self.said.remove(&fact);
            }
        }
        self.refused = refused.len();
        let waits: BTreeSet<i64> = self.app.writes().pending().await.unwrap().iter().map(|p| p.seq).collect();
        self.landed.retain(|seq| waits.contains(seq));
    }

    /// What its waiting writes say that the server doesn't know.
    async fn unsent(&self) -> BTreeSet<Fact> {
        let waits = self.app.writes().pending().await.unwrap();
        let unheard = waits.iter().filter(|p| !self.landed.contains(&p.seq));
        unheard.flat_map(|p| facts(&p.op)).map(|(fact, _)| fact).collect()
    }
}

async fn open(w: &World, dir: &std::path::Path, key: &str) -> Client {
    let api = chorus_client_core::api::Api::new(&w.server.url, key.to_owned()).unwrap();
    Client::new(api, w.server.mirror(dir).await)
}

/// How a write goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// There is no server: it waits.
    Waits,
    Sent,
    /// Done, but nobody says so.
    AnswerLost,
    NeverCame,
}

struct Storm {
    w: World,
    phones: Vec<Phone>,
    ever: Ids,
    /// Playlists deleted, or perhaps: what is written to them is lost, and told.
    dead: BTreeSet<PlaylistUid>,
    made: usize,
    second_library: Option<chorus_domain::id::LibraryId>,
}

impl Storm {
    async fn new() -> Self {
        let server = support::start().await;
        let admin = server.admin_api();
        let mut w = World { server, admin, dice: Dice(7), mtime: 100, said: Vec::new() };
        for _ in 0..5 {
            w.a_file().await;
        }
        let phones = vec![Phone::new(&w, "phone").await, Phone::new(&w, "tablet").await];
        Self { w, phones, ever: Ids::default(), dead: BTreeSet::new(), made: 0, second_library: None }
    }

    fn faults(&self) -> &Faults {
        &self.w.server.faults
    }

    fn note(&mut self, what: String) {
        self.w.said.push(what);
    }

    async fn an_op(&mut self, at: usize) -> Option<Op> {
        let m = self.phones[at].mirror().clone();
        let songs: Vec<RecordingUid> =
            m.list_all::<RecordingPage>(DocKind::Recording).await.unwrap().iter().map(|r| r.id).collect();
        let lists: Vec<PlaylistDetail> = m.list_all(DocKind::Playlist).await.unwrap();
        let dice = &mut self.w.dice;
        let (song, on) = (dice.of(&songs), dice.below(3) > 0);
        let list = dice.of(&lists);
        let entries = |l: &PlaylistDetail| l.entries.iter().map(|e| e.id).collect::<Vec<_>>();
        Some(match dice.below(13) {
            0 | 1 => {
                let feeling = dice.of(&[Feeling::Love, Feeling::Hate]).filter(|_| on);
                Op::Like { recording: song?, feeling }
            }
            2 => Op::Rate {
                target: TargetRef::Recording(song?),
                stars: Stars::new(u8::try_from(dice.below(5) + 1).unwrap()).filter(|_| on),
            },
            3 => {
                let all: Vec<ReleaseGroupPage> = m.list_all(DocKind::Group).await.unwrap();
                Op::Star { target: StarTarget::ReleaseGroup(dice.of(&all)?.group.id), on }
            }
            4 => {
                let all: Vec<ArtistProfile> = m.list_all(DocKind::Artist).await.unwrap();
                let target = TargetRef::Artist(dice.of(&all)?.id);
                Op::Exclude { target, scope: ExclusionScope::ShuffleRadio, on }
            }
            5 | 6 => {
                self.made += 1;
                Op::create_playlist(format!("{} {}", dice.word(), self.made)).1
            }
            7 | 8 => {
                let songs = (0..=dice.below(3)).filter_map(|_| dice.of(&songs)).collect();
                Op::add_entries(list?.playlist.id, songs)
            }
            9 => {
                let list = list?;
                Op::RemoveEntries { playlist: list.playlist.id, entries: vec![dice.of(&entries(&list))?] }
            }
            10 => {
                self.made += 1;
                Op::RenamePlaylist { playlist: list?.playlist.id, name: format!("{} {}", dice.word(), self.made) }
            }
            11 => Op::PinPlaylist { playlist: list?.playlist.id, on },
            _ => {
                let list = list?;
                let all = entries(&list);
                let before = dice.of(&all).filter(|_| on);
                Op::MoveEntries { playlist: list.playlist.id, entries: vec![dice.of(&all)?], before }
            }
        })
    }

    /// `fact` was said on phone `at`: elsewhere it may change from now on, and here it holds unless another's
    /// earlier word is still on its way.
    async fn says(&mut self, at: usize, fact: Fact, value: Option<String>) {
        let mut contested = false;
        for (_, phone) in self.phones.iter_mut().enumerate().filter(|(n, _)| *n != at) {
            phone.said.remove(&fact);
            contested |= phone.unsent().await.contains(&fact);
        }
        if contested || fact.list().is_some_and(|p| self.dead.contains(&p)) {
            self.phones[at].said.remove(&fact);
        } else {
            self.phones[at].said.insert(fact, value);
        }
    }

    async fn write(&mut self, at: usize, way: Way) {
        let Some(op) = self.an_op(at).await else { return };
        self.note(format!("{}: {op:?} {way:?}", self.phones[at].name));
        for (fact, value) in facts(&op) {
            self.says(at, fact, value).await;
        }
        let (app, key) = (self.phones[at].app.clone(), self.phones[at].key.clone());
        match way {
            Way::Sent => drop(app.write_and_see(op).await),
            Way::Waits => drop(app.writes().queue(op).await.unwrap()),
            Way::AnswerLost | Way::NeverCame => {
                app.writes().queue(op).await.unwrap();
                let first = app.writes().pending().await.unwrap()[0].seq;
                let fault = if way == Way::AnswerLost { Fault::CutAfter } else { Fault::CutBefore };
                self.faults().next_write(&key, fault);
                app.send_writes().await.unwrap();
                if self.faults().landed(&key) {
                    self.phones[at].landed.insert(first);
                }
            }
        }
        self.phones[at].sent().await;
    }

    async fn delete(&mut self, at: usize, way: Way) {
        let lists: Vec<PlaylistDetail> = self.phones[at].mirror().list_all(DocKind::Playlist).await.unwrap();
        let Some(id) = self.w.dice.of(&lists).map(|l| l.playlist.id) else { return };
        let (app, key) = (self.phones[at].app.clone(), self.phones[at].key.clone());
        if way == Way::AnswerLost {
            self.faults().next_write(&key, Fault::CutAfter);
        }
        let done = app.delete_playlist(id).await;
        self.faults().landed(&key);
        self.note(format!(
            "{}: delete {id} {way:?} -> {:?}",
            self.phones[at].name,
            done.as_ref().map_err(ToString::to_string)
        ));
        for phone in &mut self.phones {
            phone.said.retain(|f, _| f.list() != Some(id));
        }
        self.dead.insert(id);
        // Else nobody knows whether it is gone.
        if done.is_ok() {
            self.phones[at].said.insert(Fact::Listed(id), None);
        }
        self.phones[at].sent().await;
    }

    /// What the server itself does to the library: what was said of it may be another thing's now.
    async fn library(&mut self) {
        let ids = ids_of(&self.w.admin, &Ids::default()).await;
        match self.w.dice.below(6) {
            0 | 1 => self.w.a_file().await,
            2 => self.w.merge(&ids).await,
            3 => self.w.undo().await,
            _ => self.w.library(&ids).await,
        }
        self.unsay_marks();
    }

    fn unsay_marks(&mut self) {
        for phone in &mut self.phones {
            phone.said.retain(|f, _| !f.is_mark());
        }
    }

    async fn kill(&mut self, at: usize) {
        let phone = &self.phones[at];
        let app = open(&self.w, phone.dir.path(), &phone.key).await;
        self.phones[at].app = app;
        self.note(format!("{}: killed and opened", self.phones[at].name));
    }

    /// Something that happens while phone `at` waits for an answer; whether its app was killed.
    async fn meanwhile(&mut self, at: usize, pass: &mut JoinHandle<Result<(), String>>) -> bool {
        match self.w.dice.below(10) {
            0..=3 => self.write(at, Way::Sent).await,
            4 => self.write(at, Way::Waits).await,
            5 => self.delete(at, Way::Sent).await,
            6 => self.write(1 - at, Way::Sent).await,
            7 => self.library().await,
            _ => {
                pass.abort();
                let _ = pass.await;
                self.kill(at).await;
                return true;
            }
        }
        false
    }

    /// `work` on phone `at` with a line that is as bad as `rate` says, and something else in the middle of it.
    async fn during(&mut self, at: usize, rate: u64, work: Work) -> Vec<String> {
        let (app, key) = (self.phones[at].app.clone(), self.phones[at].key.clone());
        let seed = self.w.dice.0;
        self.faults().storm(&key, rate, seed);
        let skip = self.w.dice.below(8);
        let (mut held, go) = self.faults().hold(&key, skip);
        let mut pass = tokio::spawn(async move { Box::pin(work.done(&app)).await });
        let mut wrong = Vec::new();
        let met = tokio::select! {
            what = &mut held => what.ok(),
            _ = &mut pass => None,
        };
        if let Some(what) = met {
            self.note(format!("{}: {work:?} at {rate}, waits for {what}", self.phones[at].name));
            let killed = self.meanwhile(at, &mut pass).await;
            wrong.extend(self.wrong().await);
            let _ = go.send(());
            if !killed && let Err(e) = (&mut pass).await.unwrap() {
                self.note(format!("{}: {e}", self.phones[at].name));
            }
        } else {
            self.note(format!("{}: {work:?} at {rate}", self.phones[at].name));
        }
        self.faults().calm();
        self.phones[at].sent().await;
        wrong
    }

    async fn wrong(&mut self) -> Vec<String> {
        let mut wrong = Vec::new();
        for phone in &mut self.phones {
            wrong.extend(phone.wrong().await);
        }
        wrong
    }

    /// The person moves to another library of this server, or back.
    async fn another_library(&mut self) {
        let store = self.w.server.store.clone();
        let to = if self.second_library.take().is_some() {
            chorus_domain::id::Id::from_raw(1)
        } else {
            self.made += 1;
            let new = store.add_library(&format!("Other {}", self.made)).await.unwrap();
            self.second_library = Some(new);
            new
        };
        let mut tx = store.write().await.unwrap();
        assert!(tx.use_library(self.w.server.user, to).await.unwrap());
        tx.commit().await.unwrap();
        self.unsay_marks();
        // The server still shows a page of the other library to who knows its id; a phone doesn't keep it.
        self.ever = Ids { playlists: std::mem::take(&mut self.ever.playlists), ..Ids::default() };
        self.note(format!("the person has library {to:?}"));
    }

    async fn step(&mut self) -> Vec<String> {
        let at = self.w.dice.below(self.phones.len());
        let mut wrong = Vec::new();
        match self.w.dice.below(24) {
            0..=2 => self.write(at, Way::Waits).await,
            3..=4 => self.write(at, Way::Sent).await,
            5..=6 => self.write(at, Way::AnswerLost).await,
            7 => self.write(at, Way::NeverCame).await,
            8 => self.delete(at, Way::Sent).await,
            9 => self.delete(at, Way::AnswerLost).await,
            10..=14 => {
                let rate = self.w.dice.of(&[0, 0, 60, 250]).unwrap();
                wrong = self.during(at, rate, Work::Sync).await;
            }
            15 => wrong = self.during(at, 60, Work::TwoAtOnce).await,
            16 => wrong = self.during(at, 60, Work::Look).await,
            17..=18 => self.library().await,
            19 => {
                let ids = ids_of(&self.w.admin, &Ids::default()).await;
                self.w.a_setting(&ids).await;
            }
            20 => self.kill(at).await,
            21 => {
                self.w.server.many_changes(2_100).await;
                self.note("a busy night".to_owned());
            }
            22 => {
                let keep = i64::try_from(self.w.dice.below(6)).unwrap();
                self.w.server.store.compact_changes(Duration::ZERO, keep).await.unwrap();
                self.note(format!("the log is cut to {keep}"));
            }
            _ => self.another_library().await,
        }
        wrong.extend(self.wrong().await);
        wrong
    }

    /// Nothing goes wrong any more: every phone comes to show what the server has, without looking itself over.
    async fn quiet(&mut self) -> Vec<String> {
        self.faults().calm();
        let mut wrong = Vec::new();
        // Twice: the first sends what waits, which the other may have read before.
        for _ in 0..2 {
            for phone in &mut self.phones {
                match phone.app.sync().await {
                    Ok(done) if done.flush.left == 0 && done.pass.is_some() => {}
                    other => wrong.push(format!("{}: with a good line: {other:?}", phone.name)),
                }
                phone.sent().await;
            }
        }
        wrong.extend(self.wrong().await);
        self.ever = ids_of(&self.w.admin, &self.ever).await;
        for phone in &self.phones {
            // As the phone asks: a page out of this person's sight is gone for it.
            let api = &phone.app.api().clone().for_keeping();
            let mut d = own_agree(api, phone.mirror(), &self.ever).await;
            if d.is_empty() {
                let engine = phone.app.engine();
                engine.mend(engine.look_over().await.unwrap()).await.unwrap();
                d = compare(api, phone.mirror(), &self.ever).await;
                // The server places a name in another script by its reading, a phone by the name itself.
            }
            wrong.extend(d.into_iter().map(|d| format!("{}: {d}", phone.name)));
        }
        wrong
    }
}

/// What a phone does over a bad line.
#[derive(Debug, Clone, Copy)]
enum Work {
    Sync,
    /// As when a page asks for a pass while the session runs one.
    TwoAtOnce,
    /// Compares itself with the server, and mends.
    Look,
}

impl Work {
    async fn done(self, app: &Client) -> Result<(), String> {
        let said = |e: chorus_client_core::sync::SyncError| e.to_string();
        match self {
            Self::Sync => app.sync().await.map(drop).map_err(said),
            Self::TwoAtOnce => {
                let (one, two) = tokio::join!(app.sync(), app.sync());
                one.and(two).map(drop).map_err(said)
            }
            Self::Look => {
                let found = app.engine().look_over().await.map_err(said)?;
                app.engine().mend(found).await.map(drop).map_err(said)
            }
        }
    }
}

/// One storm: the steps `only` of `seed`, a quiet moment after every tenth; what was wrong, and what led to it.
async fn storm(seed: u64, only: &[usize]) -> Result<(), String> {
    let mut s = Storm::new().await;
    let done = AssertUnwindSafe(blown(&mut s, seed, only)).catch_unwind().await;
    let Err(wrong) = done.unwrap_or_else(|_| Err("something in it panicked (see above)".to_owned())) else {
        return Ok(());
    };
    let from = s.w.said.len().saturating_sub(60);
    Err(format!("{wrong}\nafter\n  {}", s.w.said[from..].join("\n  ")))
}

async fn blown(s: &mut Storm, seed: u64, only: &[usize]) -> Result<(), String> {
    for (n, &step) in only.iter().enumerate() {
        s.w.dice = Dice(seed.wrapping_mul(1_000_003).wrapping_add(step as u64));
        s.note(format!("--- step {step}"));
        let mut wrong = s.step().await;
        if wrong.is_empty() && (step % 10 == 9 || n + 1 == only.len()) {
            s.note("quiet".to_owned());
            wrong = s.quiet().await;
        }
        if !wrong.is_empty() {
            return Err(wrong.join("\n"));
        }
    }
    Ok(())
}

/// The fewest steps of `steps` found that still fail, and how.
async fn shrunk(seed: u64, mut steps: Vec<usize>, mut why: String) -> (Vec<usize>, String) {
    let mut size = steps.len() / 2;
    while size > 0 {
        let mut at = 0;
        while at < steps.len() {
            let mut fewer = steps.clone();
            fewer.drain(at..(at + size).min(steps.len()));
            match Box::pin(storm(seed, &fewer)).await {
                Err(e) if !fewer.is_empty() => (steps, why) = (fewer, e),
                _ => at += size,
            }
        }
        size /= 2;
    }
    (steps, why)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn phones_and_server_agree_after_any_storm() {
    IN_HASTE.store(true, Relaxed);
    let steps = usize::try_from(from_env("STORM_STEPS", 40)).unwrap();
    let only: Option<Vec<usize>> =
        std::env::var("STORM_ONLY").ok().map(|v| v.split(',').map(|n| n.trim().parse().unwrap()).collect());
    let (from, many) = match from_env("STORM_SEED", 0) {
        0 => (from_env("STORM_FROM", 1), from_env("STORM_SEEDS", 8)),
        one => (one, 1),
    };
    let mut failed = Vec::new();
    for seed in from..from + many {
        let steps = only.clone().unwrap_or_else(|| (0..steps).collect());
        let Err(mut why) = Box::pin(storm(seed, &steps)).await else { continue };
        let mut fewest = steps;
        if std::env::var_os("STORM_SHRINK").is_some() {
            (fewest, why) = Box::pin(shrunk(seed, fewest, why)).await;
        }
        eprintln!(
            "=== STORM_SEED={seed} STORM_ONLY={}\n{why}\n",
            fewest.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
        );
        failed.push(seed);
        if std::env::var_os("STORM_STOP").is_some() {
            break;
        }
    }
    assert!(failed.is_empty(), "{} of {many} storms left something wrong; seeds {failed:?}", failed.len());
}
