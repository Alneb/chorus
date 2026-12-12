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
use chorus_client_core::explore;
use chorus_client_core::imports;
use chorus_client_core::library::{self, Library};
use chorus_client_core::lyrics;
use chorus_client_core::player::Command;
use chorus_client_core::search::{self, Mode};
use chorus_client_core::session::{Session, Streams};
use chorus_client_core::writes::Op;
use chorus_domain::id::{
    ArtistUid, CopyUid, PlaylistEntryUid, PlaylistUid, RecordingUid, ReleaseGroupUid, ReleaseUid, ScrobbleAccountUid,
};
use chorus_domain::listen::ImportFormat;
use chorus_domain::quality::{Quality, StreamQuality};
use chorus_wire::alerts::AlertDto;
use chorus_wire::connect::EndpointId;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::art::{self, Request};
use crate::config::{Config, Files};
use crate::event::{Encoded, Event};
use crate::page::{Kind, Page};

/// How often a running import or library scan is re-read.
const POLL: Duration = Duration::from_secs(2);
/// Songs in a mix (`g m`): about four hours.
const MIX_SIZE: u32 = 60;

/// A search waits this long for the next keystroke before asking (the server, mostly).
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(120);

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
            Request::Load(edition) => {
                let covers = self.session.covers.clone();
                self.spawn(async move {
                    let result = covers.load(edition).await.map(|c| c.map(Arc::new)).map_err(|e| e.to_string());
                    Event::Cover { edition, result }
                });
            }
            Request::Encode { edition, size, cover } => {
                let Some(picker) = picker else { return };
                self.spawn(async move {
                    let started = std::time::Instant::now();
                    let result = tokio::task::spawn_blocking(move || art::encode(&picker, &cover.image, size))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map(Encoded));
                    tracing::debug!(%edition, ?size, encode_ms = started.elapsed().as_millis(), ok = result.is_ok(), "cover encoded");
                    Event::Encoded { edition, size, result }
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
        let client = self.session.client.clone();
        self.spawn(async move {
            let ask = chorus_wire::metadata::LookupIn {
                source: chorus_domain::source::Source::MusicBrainz,
                release: Some(edition),
                query: None,
                limit: None,
            };
            Event::Lookup(about, client.api().metadata_lookup(&ask).await.map_err(|e| e.to_string()))
        });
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

    /// Take an entry out of a playlist (the outbox: works offline), then show the page again
    /// with the selection where the entry was [G-133].
    pub fn remove_entry(&self, playlist: PlaylistUid, entry: PlaylistEntryUid, at: usize) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            match client.write(Op::RemoveEntries { playlist, entries: vec![entry] }).await {
                Ok(_) => drop(events.send(Event::Notice("removed from the playlist".into()))),
                Err(e) => return Event::Notice(format!("couldn't remove: {e}")),
            }
            playlist_again(&client, playlist, at).await
        });
    }

    /// Move an entry to stand before `before` (`None`: the end): online, then a sync brings the
    /// new order into the mirror and the page is read again with the entry at `to`.
    pub fn move_entry(
        &self,
        playlist: PlaylistUid,
        entry: PlaylistEntryUid,
        before: Option<PlaylistEntryUid>,
        to: usize,
    ) {
        let client = self.session.client.clone();
        self.spawn(async move {
            if let Err(e) = client.api().move_entry(playlist, entry, before).await {
                return Event::Notice(format!("couldn't move it (moving needs the server): {e}"));
            }
            if let Err(e) = client.sync().await {
                return Event::Notice(format!("moved; the page shows the new order after a sync ({e})"));
            }
            playlist_again(&client, playlist, to).await
        });
    }

    /// Add a song at the end of a playlist (the outbox: works offline).
    pub fn add_to_playlist(&self, playlist: PlaylistUid, name: String, song: (RecordingUid, String)) {
        let client = self.session.client.clone();
        self.spawn(async move {
            match client.write(Op::add_entries(playlist, vec![song.0])).await {
                Ok(_) => Event::Notice(format!("added \u{201c}{}\u{201d} to {name}", song.1)),
                Err(e) => Event::Notice(format!("couldn't add: {e}")),
            }
        });
    }

    /// Make a playlist named `name` with the song in it (making one needs the server), then read
    /// the library again so the new playlist is listed.
    pub fn create_playlist_with(&self, name: String, song: (RecordingUid, String)) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let made = match client.api().create_playlist(&name, None).await {
                Ok(p) => p,
                Err(e) => return Event::Notice(format!("couldn't make the playlist (that needs the server): {e}")),
            };
            // The sync brings the new playlist into the mirror, so the add shows there at once.
            let added = async {
                client.sync().await.map_err(|e| e.to_string())?;
                client.write(Op::add_entries(made.id, vec![song.0])).await.map_err(|e| e.to_string())
            };
            let said = match added.await {
                Ok(_) => format!("made {name} with \u{201c}{}\u{201d} in it", song.1),
                Err(e) => format!("made {name}; adding \u{201c}{}\u{201d} failed: {e}", song.1),
            };
            drop(events.send(Event::Notice(said)));
            Event::Library(Library::load(client.reads()).await.map(Arc::new).map_err(|e| e.to_string()))
        });
    }

    /// Rename a playlist or save a copy of it (both need the server), then the library again.
    pub fn name_playlist(&self, naming: crate::playlist_edit::Naming, name: String) {
        use crate::playlist_edit::Naming;
        use chorus_wire::playlists::{CopyPlaylist, PlaylistPatch};
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let api = client.api();
            let done = match naming {
                Naming::Rename(id) => {
                    let patch = PlaylistPatch { name: Some(name.clone()), ..PlaylistPatch::default() };
                    api.patch_playlist(id, &patch).await.map(|p| format!("renamed to {}", p.name))
                }
                Naming::Copy(id) => {
                    let copy = CopyPlaylist { name: Some(name.clone()), ..CopyPlaylist::default() };
                    api.copy_playlist(id, &copy).await.map(|p| format!("saved a copy: {}", p.name))
                }
            };
            library_after(&client, &events, done).await
        });
    }

    /// Delete a playlist (needs the server), then the library again.
    pub fn delete_playlist(&self, id: PlaylistUid, name: String) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        self.spawn(async move {
            let done = client.api().delete_playlist(id).await.map(|()| format!("deleted {name}"));
            library_after(&client, &events, done).await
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
            let api = client.api();
            let mut hits =
                api.search(&format!("{artist} {title}"), Some(5)).await.map(|r| r.tracks).unwrap_or_default();
            if hits.is_empty() {
                hits = api.search(&artist, Some(10)).await.map(|r| r.tracks).unwrap_or_default();
            }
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
    pub fn pin_copy(&self, song: RecordingUid, copy: Option<CopyUid>) {
        let session = self.session.clone();
        self.spawn(async move {
            let page = details::pin_copy(&session.client, song, copy).await;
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
    pub fn mix(&self) {
        let client = self.session.client.clone();
        self.spawn(
            async move { Event::Mix(client.api().random_tracks(MIX_SIZE, None).await.map_err(|e| e.to_string())) },
        );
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

    pub fn set_show_hidden(&self, on: bool) {
        let session = self.session.clone();
        self.spawn(async move {
            let r = account_settings::set_show_hidden(&session.client, on).await;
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

/// After a change the server made: say so, sync, and read the library again (its playlists).
async fn library_after(client: &Client, events: &UnboundedSender<Event>, done: Result<String, Failure>) -> Event {
    match done {
        Ok(said) => drop(events.send(Event::Notice(said))),
        Err(e) => return Event::Notice(format!("not done (that needs the server): {e}")),
    }
    if let Err(e) = client.sync().await {
        return Event::Notice(format!("done; the list catches up at the next sync ({e})"));
    }
    Event::Library(Library::load(client.reads()).await.map(Arc::new).map_err(|e| e.to_string()))
}

/// A playlist's page read again from the mirror, the selection on entry `at` (or the last).
async fn playlist_again(client: &Client, id: PlaylistUid, at: usize) -> Event {
    match explore::playlist_page(client.reads(), id).await {
        Ok(p) => {
            let last = p.entries.len().checked_sub(1);
            let mut page = Page::new(Kind::Playlist(p));
            page.select(last.map(|l| at.min(l)));
            Event::PlaylistAgain(page)
        }
        Err(e) => Event::Notice(format!("can't read the playlist again: {e}")),
    }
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
