//! The screens' only way to client-core: each call runs in a task and answers with an [`Event`],
//! so the event loop never waits. All the logic (sync, restore, the library, search and its
//! online/offline choice, covers, pages, settings) is client-core's; this is the async glue a
//! terminal UI needs, plus encoding covers for the terminal.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chorus_client_core::account_settings::{self, Net};
use chorus_client_core::discover;
use chorus_client_core::explore;
use chorus_client_core::library::{self, Library};
use chorus_client_core::lyrics;
use chorus_client_core::player::Command;
use chorus_client_core::search::{self, Mode};
use chorus_client_core::session::{Session, Streams};
use chorus_client_core::writes::Op;
use chorus_domain::id::{ArtistUid, PlaylistUid, RecordingUid, ReleaseGroupUid, ReleaseUid};
use chorus_domain::quality::{Quality, StreamQuality};
use chorus_wire::alerts::AlertDto;
use chorus_wire::connect::EndpointId;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::art::{self, Request};
use crate::config::{Config, Files};
use crate::event::{Encoded, Event};
use crate::page::{Kind, Page};

/// A search waits this long for the next keystroke before asking (the server, mostly).
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(120);
/// When a Discover search had a late provider, how long before asking again.
const DISCOVER_RETRY: Duration = Duration::from_secs(3);

#[derive(Debug, Clone)]
pub struct Services {
    pub session: Session,
    events: UnboundedSender<Event>,
    latest_search: Arc<AtomicU64>,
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
        let s = Self { session, events, latest_search: Arc::default(), files };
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
        let client = self.session.client.clone();
        self.spawn(async move {
            let lines =
                client.api().sinks().await.map(|l| l.accounts.iter().map(account_settings::account_line).collect());
            Event::Accounts(lines.map_err(|e| e.to_string()))
        });
        let client = self.session.client.clone();
        self.spawn(async move {
            Event::Stats(client.api().library_stats().await.map(|s| stats_line(&s)).map_err(|e| e.to_string()))
        });
        let (client, device) = (self.session.client.clone(), self.session.device_id);
        self.spawn(async move {
            Event::DeviceQuality(account_settings::device_quality(&client, device).await.map_err(|e| e.to_string()))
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
