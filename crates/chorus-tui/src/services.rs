//! The screens' only way to client-core: each call runs in a task and answers with an [`Event`],
//! so the event loop never waits. All the logic (sync, restore, the library, search and its
//! online/offline choice, covers, pages, settings) is client-core's; this is the async glue a
//! terminal UI needs, plus encoding covers for the terminal.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use chorus_client_core::account_settings::{self, Linked, Net};
use chorus_client_core::api::Failure;
use chorus_client_core::client::Client;
use chorus_client_core::details;
use chorus_client_core::discover;
use chorus_client_core::explore;
use chorus_client_core::genres::PAGE;
use chorus_client_core::imports;
use chorus_client_core::library::{self, Library};
use chorus_client_core::lyrics;
use chorus_client_core::player::Command;
use chorus_client_core::search::{self, Mode};
use chorus_client_core::session::{Session, Streams};
use chorus_client_core::sound_choice::{self, SoundChoice, SoundMenu};
use chorus_client_core::whole::{self, Place};
use chorus_client_core::writes::Op;
use chorus_domain::id::{
    ArtistUid, CopyUid, PlaylistUid, RecordingUid, ReleaseGroupUid, ReleaseUid, ScrobbleAccountUid, TrackUid,
};
use chorus_domain::listen::ImportFormat;
use chorus_domain::quality::{Quality, StreamQuality};
use chorus_wire::alerts::AlertDto;
use chorus_wire::connect::EndpointId;
use chorus_wire::metadata::LookupIn;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::art::{self, Request};
use crate::config::{Config, Files};
use crate::event::{Encoded, Event, HitUse};
use crate::genres::{Kind as GroupKind, Of};
use crate::page::{Kind, Page};

mod playlists;

/// How often a running import or library scan is re-read.
const POLL: Duration = Duration::from_secs(2);
/// Songs in a mix (`g m`): about four hours.
const MIX_SIZE: u32 = 60;

/// A search waits this long for the next keystroke before asking (the server, mostly).
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(120);
/// When a Discover search had a late provider, how long before asking again.
const DISCOVER_RETRY: Duration = Duration::from_secs(3);

#[derive(Debug, Clone)]
pub struct Services {
    pub session: Session,
    events: UnboundedSender<Event>,
    latest_search: Arc<AtomicU64>,
    /// Whether a task already re-reads the imports while one runs (one at a time).
    watching_imports: Arc<AtomicBool>,
    /// The same for a library scan.
    watching_scan: Arc<AtomicBool>,
    files: Files,
}

/// What the event loop listens to besides the terminal.
#[derive(Debug)]
pub struct Inputs {
    pub events: UnboundedReceiver<Event>,
    pub streams: Streams,
}

impl Services {
    pub fn new(session: Session, streams: Streams, files: Files) -> (Self, Inputs) {
        let (events, rx) = unbounded_channel();
        if let Some(dir) = files.dir() {
            sound_choice::restore(&session.sound, dir);
        }
        let s = Self {
            session,
            events,
            latest_search: Arc::default(),
            watching_imports: Arc::default(),
            watching_scan: Arc::default(),
            files,
        };
        (s, Inputs { events: rx, streams })
    }

    fn spawn(&self, work: impl Future<Output = Event> + Send + 'static) {
        let events = self.events.clone();
        tokio::spawn(async move { drop(events.send(work.await)) });
    }

    pub fn player(&self, cmd: Command) {
        self.session.player(cmd);
    }

    /// Read the library from the mirror.
    pub fn load_library(&self) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let started = std::time::Instant::now();
            let loaded = Library::load(client.reads()).await;
            if let Ok(l) = &loaded {
                // How long the library takes to appear (first sync timings, docs/design/PERF.md).
                tracing::info!(
                    albums = l.albums.len(),
                    tracks = l.tracks.len(),
                    ms = started.elapsed().as_millis(),
                    "library read from the mirror"
                );
            }
            Event::Library(loaded.map(Arc::new).map_err(|e| e.to_string()))
        });
    }

    /// Search (client-core picks the server or the mirror); the answer comes back tagged `seq`.
    pub fn search(&self, seq: u64, query: String, library: Arc<Library>, mode: Mode) {
        self.latest_search.store(seq, Ordering::SeqCst);
        let (client, latest, events) = (self.session.client.clone(), self.latest_search.clone(), self.events.clone());
        tokio::spawn(async move {
            tokio::time::sleep(SEARCH_DEBOUNCE).await;
            if latest.load(Ordering::SeqCst) != seq {
                return; // a newer keystroke replaced it
            }
            let answer = search::search(&client, &library, &query, mode).await.map_err(|e| e.to_string());
            let _ = events.send(Event::Search { seq, answer });
        });
    }

    /// A safe write (a like): shown through the mirror at once, sent when possible; the likes
    /// come back re-read.
    pub fn write(&self, op: Op) {
        let client = self.session.client.clone();
        self.spawn(async move {
            if let Err(e) = client.write(op).await {
                return Event::Notice(format!("couldn't save: {e}"));
            }
            library::likes(client.reads()).await.map_or_else(|e| Event::Notice(e.to_string()), Event::Likes)
        });
    }

    /// Move playback to another device.
    pub fn transfer(&self, to: EndpointId) {
        let Some(c) = self.session.connect().cloned() else {
            return drop(self.events.send(Event::Notice("Connect is off (--no-connect)".into())));
        };
        tokio::spawn(async move { c.transfer(to, true).await });
    }

    /// Cover work: load (disk, else server) or encode for the terminal (CPU: a blocking task).
    /// How many run at once is `art::Art`'s call (`MAX_LOADS`, `MAX_ENCODES`); both log timings
    /// at debug (`CHORUS_LOG=info,chorus_client_core::cover=debug,chorus_tui=debug`).
    pub fn art(&self, request: Request, picker: Option<ratatui_image::picker::Picker>) {
        match request {
            Request::Load(of) => {
                let covers = self.session.covers.clone();
                self.spawn(async move {
                    let result = covers.load(of).await.map(|c| c.map(Arc::new)).map_err(|e| e.to_string());
                    Event::Cover { of, result }
                });
            }
            Request::Encode { of, size, cover } => {
                let Some(picker) = picker else { return };
                self.spawn(async move {
                    let started = std::time::Instant::now();
                    let result = tokio::task::spawn_blocking(move || art::encode(&picker, &cover.image, size))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map(Encoded));
                    tracing::debug!(%of, ?size, encode_ms = started.elapsed().as_millis(), ok = result.is_ok(), "cover encoded");
                    Event::Encoded { of, size, result }
                });
            }
        }
    }

    pub fn artist_page(&self, id: ArtistUid) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let page = explore::artist_page(client.reads(), id).await;
            Event::Page { page: page.map(|p| Page::new(Kind::Artist(p))).map_err(|e| e.to_string()), replace: false }
        });
    }

    /// An album page; `replace` the page on top (showing another edition of the same album).
    pub fn album_page(&self, id: ReleaseGroupUid, edition: Option<ReleaseUid>, replace: bool) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let page = explore::album_page(client.reads(), id, edition).await;
            Event::Page { page: page.map(|p| Page::new(Kind::Album(p))).map_err(|e| e.to_string()), replace }
        });
    }

    pub fn playlist_page(&self, id: PlaylistUid) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let page = explore::playlist_page(client.reads(), id).await;
            Event::Page { page: page.map(|p| Page::new(Kind::Playlist(p))).map_err(|e| e.to_string()), replace: false }
        });
    }

    /// A song's page (TUI.md §Details): read from the mirror, so it opens offline too.
    pub fn song_page(&self, id: RecordingUid) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let page = details::song_page(client.reads(), id).await;
            Event::Page { page: page.map(|p| Page::new(Kind::Song(p))).map_err(|e| e.to_string()), replace: false }
        });
    }

    pub fn copies(&self, recording: RecordingUid) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let rows = explore::copies(client.reads(), recording).await.unwrap_or_default();
            Event::Copies { recording, rows }
        });
    }

    /// A recording's lyrics (the server's, else the copy on disk when it can't be reached).
    pub fn lyrics(&self, recording: RecordingUid) {
        let store = self.session.lyrics.clone();
        self.spawn(async move {
            let result = store.load(recording).await.map(|l| lyrics::best(&l)).map_err(|e| e.to_string());
            Event::Lyrics { recording, result }
        });
    }

    /// Search the stream providers through the server. When a provider was late, ask once more
    /// a few seconds later: the server keeps the late answer, so the repeat has its rows.
    pub fn discover(&self, seq: u64, query: String) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        tokio::spawn(async move {
            let first = discover::search(client.api(), &query).await.map_err(|e| e.to_string());
            let again = first.as_ref().is_ok_and(|a| a.incomplete);
            let _ = events.send(Event::Discover { seq, answer: first });
            if again {
                tokio::time::sleep(DISCOVER_RETRY).await;
                let second = discover::search(client.api(), &query).await.map_err(|e| e.to_string());
                let _ = events.send(Event::Discover { seq, answer: second });
            }
        });
    }

    /// Give a Discover row a track, then do `then` with it.
    pub fn use_hit(&self, hit: String, then: HitUse) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let placed = client.api().materialise(&hit).await;
            Event::Materialised { track: placed.map(|m| Box::new(m.track)).map_err(|e| e.to_string()), then }
        });
    }

    /// An album or artist with everything on it, ours or not.
    pub fn open_full(&self, place: Place) {
        let client = self.session.client.clone();
        self.spawn(async move {
            Event::Full(whole::open(client.api(), place).await.map(Box::new).map_err(|e| e.to_string()))
        });
    }

    /// Look for a listed song's stream, then do `then` with it, or ask which one it is.
    pub fn find_song(&self, id: String, title: String, then: HitUse) {
        let client = self.session.client.clone();
        self.spawn(async move {
            match whole::find(client.api(), &id, title.trim()).await {
                Ok(whole::Found::Sure(hit)) => {
                    let placed = client.api().materialise(&hit).await;
                    Event::Materialised { track: placed.map(|m| Box::new(m.track)).map_err(|e| e.to_string()), then }
                }
                Ok(whole::Found::Choose(page)) => Event::Full(Ok(Box::new(page))),
                Ok(whole::Found::Nothing(why)) => Event::Notice(why.to_owned()),
                Err(e) => Event::Notice(format!("can't look for it: {e}")),
            }
        });
    }

    /// Love an album that isn't (all) here, and keep its streams.
    pub fn save_album(&self, at: String) {
        let client = self.session.client.clone();
        self.spawn(async move {
            Event::Notice(whole::save(client.api(), &at).await.unwrap_or_else(|e| format!("can't save it: {e}")))
        });
    }

    /// Ask for the song's file [G-168].
    pub fn download(&self, song: RecordingUid) {
        let client = self.session.client.clone();
        self.spawn(async move {
            Event::Notice(match client.api().ask_downloads(vec![song]).await {
                Ok(0) => "it is a file already, or on its way".to_owned(),
                Ok(_) => "fetching it into the library".to_owned(),
                Err(e) => format!("can't fetch it: {e}"),
            })
        });
    }

    /// What the server calls these tracks, which the mirror lacks.
    pub fn name_tracks(&self, ids: Vec<TrackUid>) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let mut found = Vec::new();
            for id in ids {
                match client.api().track(id).await {
                    Ok(t) => found.push(t),
                    Err(e) => tracing::warn!(error = %e, %id, "a queued track has no name"),
                }
            }
            Event::Outside(found)
        });
    }

    /// The Discover home's shelves [G-314].
    pub fn discover_home(&self) {
        let client = self.session.client.clone();
        self.spawn(async move { Event::DiscoverHome(discover::home(client.api()).await.map_err(|e| e.to_string())) });
    }

    /// Never suggest this artist again; only a failure is told.
    pub fn dismiss_artist(&self, mbid: chorus_domain::id::Mbid<chorus_domain::entity::Artist>) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        tokio::spawn(async move {
            if let Err(e) = client.api().dismiss_artist(mbid, true).await {
                let _ = events.send(Event::Notice(format!("can't remember that: {e}")));
            }
        });
    }

    /// The stream providers' health line [G-189].
    pub fn discover_providers(&self) {
        let client = self.session.client.clone();
        self.spawn(async move {
            Event::DiscoverProviders(discover::providers(client.api()).await.map_err(|e| e.to_string()))
        });
    }

    /// The server's alerts for this user, one line each (`AlertDto::line`) [G-033].
    pub fn load_alerts(&self) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let lines = client.api().alerts().await.map(|a| a.alerts.iter().map(AlertDto::line).collect());
            Event::Alerts(lines.map_err(|e| e.to_string()))
        });
    }

    pub fn load_settings(&self) {
        let client = self.session.client.clone();
        self.spawn(async move { Event::Settings(account_settings::current(&client).await.map_err(|e| e.to_string())) });
        self.load_sinks();
        self.load_stats();
        let client = self.session.client.clone();
        self.spawn(async move { Event::CopyRules(client.api().copy_rules().await.map_err(|e| e.to_string())) });
        let (client, device) = (self.session.client.clone(), self.session.device_id);
        self.spawn(async move {
            Event::DeviceQuality(account_settings::device_quality(&client, device).await.map_err(|e| e.to_string()))
        });
    }

    pub fn load_stats(&self) {
        let client = self.session.client.clone();
        self.spawn(async move {
            Event::Stats(client.api().library_stats().await.map(|s| stats_line(&s)).map_err(|e| e.to_string()))
        });
    }

    /// Send what `read` answers, again every [`POLL`] while it says the work still runs; one
    /// task per `watching` flag.
    fn watch<F, R>(&self, watching: &Arc<AtomicBool>, read: F)
    where
        F: Fn(Client) -> R + Send + 'static,
        R: Future<Output = (Event, bool)> + Send,
    {
        if watching.swap(true, Ordering::SeqCst) {
            return;
        }
        let (client, events, watching) = (self.session.client.clone(), self.events.clone(), watching.clone());
        tokio::spawn(async move {
            loop {
                let (event, running) = read(client.clone()).await;
                if events.send(event).is_err() || !running {
                    break;
                }
                tokio::time::sleep(POLL).await;
            }
            watching.store(false, Ordering::SeqCst);
        });
    }

    /// The listen imports, followed while one runs [G-158].
    pub fn watch_imports(&self) {
        self.watch(&self.watching_imports, |client| async move {
            let list = client.api().imports().await.map_err(|e| e.to_string());
            let running = list.as_deref().is_ok_and(imports::any_running);
            (Event::Imports(list), running)
        });
    }

    /// The library scan, followed while one runs [G-216].
    pub fn watch_scan(&self) {
        self.watch(&self.watching_scan, |client| async move {
            let status = client.api().scan_status().await.map_err(|e| e.to_string());
            let running = status.as_ref().is_ok_and(|s| s.running.is_some());
            (Event::Scan(status), running)
        });
    }

    /// Start a library scan and follow it (the server refuses a second one while one runs: that
    /// one is followed instead).
    pub fn start_scan(&self) {
        let (s, events) = (self.clone(), self.events.clone());
        tokio::spawn(async move {
            let said = match s.session.client.api().start_scan().await {
                Ok(_) => "library scan started: it runs on the server".to_owned(),
                Err(e) => format!("no new scan: {e}"),
            };
            drop(events.send(Event::Notice(said)));
            s.watch_scan();
        });
    }

    /// An entity's sources [G-304] (online only).
    pub fn load_sources(&self, about: crate::sources::About) {
        let client = self.session.client.clone();
        self.spawn(async move { sources(&client, about).await });
    }

    /// Ask MusicBrainz about an album's edition now; nothing is linked [G-304].
    pub fn lookup_edition(&self, about: crate::sources::About, edition: chorus_domain::id::ReleaseUid) {
        let source = chorus_domain::source::Source::MusicBrainz;
        let ask = LookupIn { source, release: Some(edition), recording: None, query: None, limit: None };
        self.lookup(about, ask);
    }

    /// Ask AcoustID which recordings a song sounds like; nothing is linked [G-017].
    pub fn lookup_sound(&self, about: crate::sources::About, song: RecordingUid) {
        let source = chorus_domain::source::Source::AcoustId;
        let ask = LookupIn { source, release: None, recording: Some(song), query: None, limit: None };
        self.lookup(about, ask);
    }

    fn lookup(&self, about: crate::sources::About, ask: LookupIn) {
        let client = self.session.client.clone();
        self.spawn(
            async move { Event::Lookup(about, client.api().metadata_lookup(&ask).await.map_err(|e| e.to_string())) },
        );
    }

    /// Link (`Some(record)`, to `kind`/`id`) or unlink (`None`, from `source`), then re-read the
    /// popup's sources. Needs `curate`: the server's refusal is the notice.
    pub fn relink(
        &self,
        about: crate::sources::About,
        target: (chorus_domain::rating::TargetKind, String),
        change: Result<chorus_wire::metadata::RecordRefDto, chorus_domain::source::Source>,
    ) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let (kind, id) = target;
            let said = match change {
                Ok(record) => match client.api().link_entity_source(kind, &id, record).await {
                    Ok(o) if o.taken > 0 => {
                        "linked; another album already has that MusicBrainz id (a duplicate)".to_owned()
                    }
                    Ok(o) if o.changed == 0 => "already linked".to_owned(),
                    Ok(_) => "linked".to_owned(),
                    Err(e) => format!("not linked: {e}"),
                },
                Err(source) => match client.api().unlink_entity_source(kind, &id, source).await {
                    Ok(_) => format!("unlinked from {source}: it won't be linked again by itself"),
                    Err(e) => format!("not unlinked: {e}"),
                },
            };
            drop(events.send(Event::Notice(said)));
            sources(&client, about).await
        });
    }

    /// "Use this value": the field takes the claim's value (curate); then the sources again.
    pub fn use_claim(&self, about: crate::sources::About, field: String, claim: chorus_wire::metadata::UseClaimIn) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let said = match client.api().use_entity_claim(about.kind, &about.id, &field, &claim).await {
                Ok(_) => format!("{field} is now {}'s value (undo it in the history)", claim.source.as_str()),
                Err(e) => format!("not changed: {e}"),
            };
            drop(events.send(Event::Notice(said)));
            sources(&client, about).await
        });
    }

    /// A book of the Journal popup [G-132] (online only).
    pub fn load_journal(&self, book: crate::journal::Book) {
        let client = self.session.client.clone();
        self.spawn(async move { journal(&client, book).await });
    }

    /// Undo a line of the Journal (my change, or a library event), or decide a review item;
    /// then read the book again. The server's refusal is the notice.
    pub fn journal_act(
        &self,
        book: crate::journal::Book,
        about: crate::journal::About,
        verdict: Option<chorus_domain::curation::Verdict>,
    ) {
        use crate::journal::About;
        use chorus_domain::curation::Verdict;
        let (session, events) = (self.session.clone(), self.events.clone());
        self.spawn(async move {
            let api = session.client.api();
            let said = match (about, verdict) {
                (About::Mark(id, _), _) => api.undo_my_change(id).await.map(|_| "undone".to_owned()),
                (About::Event(id, _), _) => api.undo_event(id).await.map(|_| "undone".to_owned()),
                (About::Review(id, _), Some(v)) => api.decide_review(id, v).await.map(|_| match v {
                    Verdict::Accept => "merged (undo it in Library history)".to_owned(),
                    Verdict::Reject => "kept apart for good".to_owned(),
                }),
                (About::Review(..), None) => Ok("y merges, n keeps apart".to_owned()),
            };
            drop(events.send(Event::Notice(said.unwrap_or_else(|e| format!("not done: {e}")))));
            session.sync_now();
            journal(&session.client, book).await
        });
    }

    /// A metadata source's own record, as lines (online only) [G-304].
    pub fn load_record(&self, record: chorus_wire::metadata::RecordRefDto) {
        use crate::reading::Topic;
        let client = self.session.client.clone();
        self.spawn(async move {
            let got =
                client.api().metadata_record(&record).await.map(|r| chorus_client_core::sources::record_lines(&r));
            Event::Reading(Topic::Record(record), got.map_err(|e| e.to_string()))
        });
    }

    /// Every metadata source's status, one line each (online only) [G-304].
    pub fn load_source_statuses(&self) {
        use crate::reading::Topic;
        let client = self.session.client.clone();
        self.spawn(async move {
            let got = client
                .api()
                .metadata_sources()
                .await
                .map(|ss| ss.iter().map(chorus_client_core::sources::source_status_line).collect());
            Event::Reading(Topic::Sources, got.map_err(|e| e.to_string()))
        });
    }

    /// What the server's sources say about an artist or album, as lines (online only) [G-247].
    pub fn load_info(&self, topic: crate::reading::Topic) {
        use crate::reading::Topic;
        let client = self.session.client.clone();
        self.spawn(async move {
            let got = match &topic {
                Topic::Artist(a) => client.api().artist_info(*a).await,
                Topic::Album(g) => client.api().release_group_info(*g).await,
                Topic::Record(_) | Topic::Sources => return Event::Notice("nothing to read there".into()),
            };
            let lines = got.map(|i| chorus_client_core::info::info_lines(&i, crate::reading::WIDTH));
            Event::Reading(topic, lines.map_err(|e| e.to_string()))
        });
    }

    /// A shelf of the Listens popup [G-086] (online only).
    pub fn load_listens(&self, which: crate::listens::Shelf) {
        let client = self.session.client.clone();
        self.spawn(async move { listens(&client, which).await });
    }

    /// The library's songs an unlinked text might be: the server's search for "artist title",
    /// else (a typo, a live version) the artist's songs, so the person can pick.
    pub fn find_candidates(&self, key: String, artist: String, title: String) {
        use crate::listens::{Item, Line};
        let client = self.session.client.clone();
        self.spawn(async move {
            let hits = library_candidates(&client, &artist, &title).await;
            if hits.is_empty() {
                return Event::Notice(format!("no song in the library matches {artist} \u{2014} {title}"));
            }
            let found = hits
                .iter()
                .map(|t| Line {
                    text: format!("\u{2192} link to {} \u{2014} {} ({})", t.artist, t.title, t.album),
                    item: Item::Candidate { key: key.clone(), recording: t.recording },
                })
                .collect();
            Event::Candidates(key, found)
        });
    }

    /// Delete a listen, link or unlink a text, or run the resolver; then read the shelf again.
    pub fn listens_act(&self, which: crate::listens::Shelf, item: Option<crate::listens::Item>) {
        use crate::listens::Item;
        let (session, events) = (self.session.clone(), self.events.clone());
        self.spawn(async move {
            let api = session.client.api();
            let said = match item {
                Some(Item::Listen(id)) => api.delete_listen(id).await.map(|d| match d.deleting_at.len() {
                    0 => "listen deleted".to_owned(),
                    n => format!("listen deleted (also at {n} scrobble account(s))"),
                }),
                Some(Item::Candidate { key, recording }) => api.link_text(&key, recording).await.map(|o| {
                    format!(
                        "linked {}",
                        chorus_client_core::format::plural(usize::try_from(o.listens).unwrap_or(0), "listen")
                    )
                }),
                Some(Item::Suspect { key }) => {
                    api.unlink_text(&key, Some(true)).await.map(|_| "unlinked; it stays unlinked".to_owned())
                }
                Some(Item::Text { .. }) => Ok("Enter lists the library's candidates".to_owned()),
                None => api.resolve_listens().await.map(|r| format!("the resolver linked {}", r.linked)),
            };
            drop(events.send(Event::Notice(said.unwrap_or_else(|e| format!("not done: {e}")))));
            listens(&session.client, which).await
        });
    }

    /// The deleted imports (online only) [G-217].
    pub fn load_deleted(&self) {
        let client = self.session.client.clone();
        self.spawn(async move { deleted(&client).await });
    }

    /// Let a deleted import come back, then re-read the list.
    pub fn restore_import(&self, source: String, name: String) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let said = match client.api().restore_import(&source).await {
                Ok(true) => format!("{name} comes back with the next import"),
                Ok(false) => format!("{name} was already restored"),
                Err(e) => format!("not restored: {e}"),
            };
            drop(events.send(Event::Notice(said)));
            deleted(&client).await
        });
    }

    /// Choose which copy of a song plays (`None`: the automatic pick) [G-212]; a sync pass then
    /// brings it into the mirror.
    pub fn pin_copy(&self, song: RecordingUid, edition: Option<ReleaseUid>, copy: Option<CopyUid>) {
        let session = self.session.clone();
        self.spawn(async move {
            let page = details::pin_copy(&session.client, song, edition, copy).await;
            session.sync_now();
            Event::Pinned(page.map_err(|e| e.to_string()))
        });
    }

    /// Upload the file or folder at `typed` as one import of `format`, then follow it.
    pub fn start_import(&self, format: ImportFormat, typed: String) {
        let (s, events) = (self.clone(), self.events.clone());
        tokio::spawn(async move {
            let path = imports::expand(&typed);
            let read = tokio::task::spawn_blocking(move || imports::files_at(&path).map_err(|e| e.to_string())).await;
            let files = match read.map_err(|e| e.to_string()).and_then(|r| r) {
                Ok(files) => files,
                Err(e) => return drop(events.send(Event::Notice(format!("nothing imported: {e}")))),
            };
            let n = files.len();
            drop(events.send(Event::Notice(format!("uploading {n} files…"))));
            let said = match s.session.client.api().start_import(format, files).await {
                Ok(_) => format!("import started ({n} files): it runs on the server"),
                Err(e) => format!("import not started: {e}"),
            };
            drop(events.send(Event::Notice(said)));
            s.watch_imports();
        });
    }

    /// A random mix from the server, by the user's shuffler [G-259].
    pub fn mix(&self, genre: Option<chorus_domain::id::GenreUid>) {
        let client = self.session.client.clone();
        self.spawn(async move {
            Event::Mix(client.api().random_tracks(MIX_SIZE, genre, None).await.map_err(|e| e.to_string()))
        });
    }

    /// The genres or composers (online only) [G-245, G-119].
    pub fn load_genres(&self, kind: GroupKind) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let list = match kind {
                GroupKind::Genres => client.api().genres().await.map(|l| l.into_iter().map(Into::into).collect()),
                GroupKind::Composers => client.api().composers().await.map(|l| l.into_iter().map(Into::into).collect()),
            };
            Event::Genres(kind, list.map_err(|e| e.to_string()))
        });
    }

    /// The songs of one, the first page of them: enough to pick one to start from.
    pub fn load_genre_songs(&self, of: Of) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let songs = match of {
                Of::Genre(id) => client.api().genre_tracks(id, 0, PAGE).await,
                Of::Composer(id) => client.api().composer_tracks(id, 0, PAGE).await,
            };
            Event::GenreSongs(of, songs.map(|p| p.items).map_err(|e| e.to_string()))
        });
    }

    /// The scrobble accounts (online only) [G-215].
    pub fn load_sinks(&self) {
        let client = self.session.client.clone();
        self.spawn(async move { sinks(&client).await });
    }

    /// Run one account change, say how it went, then re-read the list (every change answers
    /// with the list as the server now holds it).
    fn sink_change<F>(&self, work: impl FnOnce(Client) -> F + Send + 'static)
    where
        F: Future<Output = Result<String, Failure>> + Send,
    {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let said = work(client.clone()).await.unwrap_or_else(|e| format!("not done: {e}"));
            drop(events.send(Event::Notice(said)));
            sinks(&client).await
        });
    }

    pub fn set_sink_enabled(&self, account: ScrobbleAccountUid, on: bool) {
        self.sink_change(move |c| async move {
            let s = c.api().set_sink_enabled(account, on).await?;
            Ok(format!("{}: {}", s.account_name, if s.enabled { "forwarding on" } else { "forwarding off" }))
        });
    }

    pub fn retry_sink(&self, account: ScrobbleAccountUid) {
        self.sink_change(move |c| async move {
            let r = c.api().retry_sink(account).await?;
            Ok(format!("{} waiting deliveries go out on the next pass", r.due))
        });
    }

    pub fn remove_sink(&self, account: ScrobbleAccountUid) {
        self.sink_change(move |c| async move {
            c.api().remove_sink(account).await?;
            Ok("account removed, with its queue".to_owned())
        });
    }

    pub fn connect_listenbrainz(&self, token: String) {
        self.sink_change(move |c| async move {
            let s = account_settings::connect_listenbrainz(&c, &token).await?;
            Ok(format!("ListenBrainz connected as {}", s.account_name))
        });
    }

    /// Start a Last.fm link: its page comes back to show (`Event::LastFm`).
    pub fn start_lastfm(&self) {
        let client = self.session.client.clone();
        self.spawn(async move {
            match account_settings::start_lastfm(&client).await {
                Ok(started) => Event::LastFm(Some(started)),
                Err(e) => Event::Notice(format!("Last.fm can't be linked now: {e}")),
            }
        });
    }

    /// Ask whether the link was approved; once it is, the waiting link is cleared.
    pub fn finish_lastfm(&self, token: String) {
        let events = self.events.clone();
        self.sink_change(move |c| async move {
            match account_settings::finish_lastfm(&c, &token).await? {
                Linked::Done(s) => {
                    drop(events.send(Event::LastFm(None)));
                    Ok(format!("Last.fm linked as {}", s.account_name))
                }
                Linked::NotApproved => Ok("not approved yet: approve chorus on that page, then Enter again".to_owned()),
            }
        });
    }

    /// This device's own override (online only; no sync needed: the server applies it per stream).
    pub fn set_device_quality(&self, quality: Option<StreamQuality>) {
        let (client, device) = (self.session.client.clone(), self.session.device_id);
        self.spawn(async move {
            let r = account_settings::set_device_quality(&client, device, quality).await;
            Event::DeviceQuality(r.map_err(|e| format!("not saved (needs the server): {e}")))
        });
    }

    /// Online-only writes; a sync pass then brings the change into the mirror.
    pub fn set_quality(&self, now: StreamQuality, net: Net, value: Quality) {
        let session = self.session.clone();
        self.spawn(async move {
            let r = account_settings::set_quality(&session.client, now, net, value).await;
            session.sync_now();
            Event::Settings(r.map_err(|e| format!("not saved (needs the server): {e}")))
        });
    }

    pub fn change_settings(&self, patch: chorus_wire::settings::UserSettingsPatch) {
        let session = self.session.clone();
        self.spawn(async move {
            let r = account_settings::change(&session.client, &patch).await;
            session.sync_now();
            Event::Settings(r.map_err(|e| format!("not saved (needs the server): {e}")))
        });
    }

    pub fn set_shuffle_algorithm(&self, algorithm: chorus_domain::shuffle::Algorithm) {
        let session = self.session.clone();
        self.spawn(async move {
            let r = account_settings::set_shuffle_algorithm(&session.client, algorithm).await;
            session.sync_now();
            Event::Settings(r.map_err(|e| format!("not saved (needs the server): {e}")))
        });
    }

    /// Set (or remove) the general copy preference [G-212].
    pub fn set_copy_preference(&self, prefer: Option<chorus_wire::per_user::PreferDto>) {
        let client = self.session.client.clone();
        self.spawn(async move {
            let r =
                chorus_client_core::copy_rules::set(&client, chorus_wire::per_user::RuleTargetDto::All, prefer).await;
            Event::CopyRules(r.map_err(|e| format!("not saved (needs the server): {e}")))
        });
    }

    /// How this device sounds.
    pub fn sound(&self) -> SoundMenu {
        sound_choice::menu(&self.session.sound)
    }

    pub fn change_sound(&self, to: SoundChoice) {
        let Some(dir) = self.files.dir() else { return };
        if let Err(e) = sound_choice::choose(&self.session.sound, dir, to) {
            let _ = self.events.send(Event::Notice(format!("couldn't save the settings: {e}")));
        }
    }

    /// Write `tui.toml` (a blocking task; a failure becomes a notice).
    pub fn save_config(&self, config: Config) {
        let files = self.files.clone();
        let events = self.events.clone();
        tokio::task::spawn_blocking(move || {
            if let Err(e) = files.save(&config) {
                let _ = events.send(Event::Notice(format!("couldn't save the settings: {e}")));
            }
        });
    }
}

async fn sources(client: &Client, about: crate::sources::About) -> Event {
    let got = client.api().entity_sources(about.kind, &about.id).await.map_err(|e| e.to_string());
    Event::Sources(about, got)
}

async fn journal(client: &Client, book: crate::journal::Book) -> Event {
    use crate::journal::{About, Book, Entry};
    use chorus_client_core::journal as lines;
    const PAGE: u32 = 100;
    let api = client.api();
    let (got, open) = match book {
        Book::Mine => match api.my_journal(None, Some(PAGE)).await {
            Ok(page) => {
                let names = lines::names_for(client.reads(), lines::keys(&page.items, &[])).await.unwrap_or_default();
                let to = |m: &chorus_wire::per_user::MarkEventDto| Entry {
                    text: lines::mark_line(m, &names),
                    about: About::Mark(m.id, m.undone_by.is_none() && m.undoes.is_none()),
                };
                (Ok(page.items.iter().map(to).collect()), None)
            }
            Err(e) => (Err(e.to_string()), None),
        },
        Book::Library => match api.history(None, None, None, PAGE).await {
            Ok(page) => {
                let names = lines::names_for(client.reads(), lines::keys(&[], &page.items)).await.unwrap_or_default();
                let texts = lines::event_lines(&page.items, &names);
                let to = |(e, text): (&chorus_wire::curation::EventDto, String)| Entry {
                    text,
                    about: About::Event(e.id, e.undoable),
                };
                (Ok(page.items.iter().zip(texts).map(to).collect()), None)
            }
            Err(e) => (Err(e.to_string()), None),
        },
        Book::Inbox => match api.reviews(None, Some(chorus_domain::curation::ReviewState::Open), PAGE, 0).await {
            Ok(page) => {
                let to = |r: &chorus_wire::curation::ReviewDto| Entry {
                    text: lines::review_line(r),
                    about: About::Review(r.id, r.decidable),
                };
                (Ok(page.items.iter().map(to).collect()), Some(page.open))
            }
            Err(e) => (Err(e.to_string()), None),
        },
    };
    Event::Journal(book, got, open)
}

/// The library's songs a scrobbled or listed text might be: the server's search for "artist
/// title", else (a typo, a live version, a remaster) the artist's songs, so the person picks.
async fn library_candidates(client: &Client, artist: &str, title: &str) -> Vec<chorus_wire::library::TrackDto> {
    let api = client.api();
    let hits = api.search(&format!("{artist} {title}"), Some(5)).await.map(|r| r.tracks).unwrap_or_default();
    if !hits.is_empty() || artist.trim().is_empty() {
        return hits;
    }
    api.search(artist, Some(10)).await.map(|r| r.tracks).unwrap_or_default()
}

async fn listens(client: &Client, which: crate::listens::Shelf) -> Event {
    use crate::listens::{Item, Line, Shelf};
    use chorus_client_core::listens as lines;
    const PAGE: u32 = 100;
    let api = client.api();
    let (got, total) = match which {
        Shelf::History => (
            api.listens(None, Some(PAGE))
                .await
                .map(|ls| ls.iter().map(|l| Line { text: lines::listen_line(l), item: Item::Listen(l.id) }).collect()),
            None,
        ),
        Shelf::Unlinked => match api.unlinked(Some(PAGE), None).await {
            Ok(page) => {
                let to = |u: &chorus_wire::links::UnlinkedDto| Line {
                    text: lines::unlinked_line(u),
                    item: Item::Text { key: u.key.clone(), artist: u.text.artist.clone(), title: u.text.title.clone() },
                };
                (Ok(page.items.iter().map(to).collect()), Some(page.total))
            }
            Err(e) => (Err(e), None),
        },
        Shelf::Suspicious => (
            api.suspicious(None, Some(PAGE)).await.map(|ss| {
                ss.iter()
                    .map(|s| Line { text: lines::suspect_line(s), item: Item::Suspect { key: s.key.clone() } })
                    .collect()
            }),
            None,
        ),
    };
    Event::Listens(which, got.map_err(|e| e.to_string()), total)
}

async fn deleted(client: &Client) -> Event {
    Event::Deleted(client.api().deleted_imports().await.map_err(|e| e.to_string()))
}

async fn sinks(client: &Client) -> Event {
    Event::Sinks(client.api().sinks().await.map_err(|e| e.to_string()))
}

/// "2,951 artists · 7,723 albums · 100,003 files (flac 61,200 · opus 30,100 · mp3 8,703)" [G-214].
fn stats_line(s: &chorus_wire::curation::LibraryStats) -> String {
    let n = |v: u64| {
        let d = v.to_string();
        let mut out = String::new();
        for (i, ch) in d.chars().enumerate() {
            if i > 0 && (d.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(ch);
        }
        out
    };
    let codecs: Vec<String> = s.by_codec.iter().take(3).map(|c| format!("{} {}", c.codec, n(c.files))).collect();
    format!(
        "{} artists · {} albums · {} songs · {} files ({})",
        n(s.artists),
        n(s.releases),
        n(s.recordings),
        n(s.files),
        codecs.join(" · ")
    )
}

#[cfg(test)]
mod tests {
    use chorus_wire::curation::{CodecCount, LibraryStats};

    #[test]
    fn the_stats_line_groups_thousands_and_names_the_top_codecs() {
        let c = |codec: &str, files| CodecCount { codec: codec.into(), files };
        let s = LibraryStats {
            artists: 597,
            releases: 825,
            recordings: 2731,
            files: 1_002_739,
            by_codec: vec![c("flac", 1_000_000), c("opus", 2000), c("mp3", 739), c("aac", 1)],
        };
        assert_eq!(
            super::stats_line(&s),
            "597 artists · 825 albums · 2,731 songs · 1,002,739 files (flac 1,000,000 · opus 2,000 · mp3 739)"
        );
    }
}
