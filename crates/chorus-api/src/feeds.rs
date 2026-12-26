//! What moves by itself, pushed over the event socket (`sync.rs`): the download being made, the listener's
//! apps of other APIs and their loading streams. The sources tell when something
//! changed; nobody polls.
//!
//! Each socket remembers what it told and sends only what differs, at most every [`GAP`].

use std::collections::VecDeque;
use std::future::pending;
use std::time::Duration;

use chorus_domain::id::DeviceId;
use chorus_domain::scope::Scope;
use chorus_services::scrobble::apps::App;
use chorus_services::stream_status::Viewer;
use chorus_wire::downloads::DownloadNowDto;
use chorus_wire::streams::StreamActivityDto;
use chorus_wire::sync::SyncPush;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, sleep_until};

use crate::service_call::service_err;
use crate::{ApiError, ApiState, Principal, apps, downloads, media};

/// The shortest time between two looks: bytes arrive in thousands of pieces.
const GAP: Duration = Duration::from_millis(500);
/// How often a running download's bytes are looked at: many a song is here in a second or two.
const PROGRESS: Duration = Duration::from_millis(500);
/// How often it is looked whether an app fell silent.
const APPS: Duration = Duration::from_secs(10);

pub(crate) struct Feeds {
    list: watch::Receiver<u64>,
    steps: watch::Receiver<u64>,
    streams: watch::Receiver<u64>,
    apps: watch::Receiver<u64>,
    /// Something changed since the last look; the list itself did.
    stale: bool,
    listed: bool,
    due: Instant,
    /// What the client was told last.
    now: Option<DownloadNowDto>,
    playing: Vec<StreamActivityDto>,
    /// The apps told of, by when each was heard from: a position alone is no news between two of its reports.
    told: Vec<App>,
    /// The connected ones told of that play nothing.
    ready: Vec<DeviceId>,
    out: VecDeque<SyncPush>,
}

impl Feeds {
    pub(crate) fn new(state: &ApiState) -> Self {
        Self {
            list: state.svc().downloads().changes(),
            steps: state.discover.downloads_board().subscribe(),
            streams: state.discover.streams_board().subscribe(),
            apps: state.scrobbles.apps_moved(),
            // The first look tells a client that connects in the middle of something.
            stale: true,
            listed: false,
            due: Instant::now(),
            now: None,
            playing: Vec::new(),
            told: Vec::new(),
            ready: Vec::new(),
            out: VecDeque::new(),
        }
    }

    /// The next thing to tell `who`. Cancel safe: what was noticed is kept in `self`.
    pub(crate) async fn next(&mut self, state: &ApiState, who: &Principal) -> SyncPush {
        loop {
            if let Some(push) = self.out.pop_front() {
                return push;
            }
            if !self.stale {
                tokio::select! {
                    Ok(()) = self.list.changed() => self.listed = true,
                    Ok(()) = self.steps.changed() => {}
                    Ok(()) = self.streams.changed() => {}
                    Ok(()) = self.apps.changed() => {}
                    // One that fell silent says nothing of it.
                    () = sleep(APPS), if !self.told.is_empty() => {}
                    () = sleep(PROGRESS), if self.now.is_some() => {}
                    // the server is going away
                    else => pending().await,
                }
                self.stale = true;
            }
            sleep_until(self.due).await;
            if let Err(e) = self.look(state, who).await {
                tracing::warn!(error = ?e, "event socket: could not read what is moving");
                self.stale = false;
            }
            self.due = Instant::now() + GAP;
        }
    }

    async fn look(&mut self, state: &ApiState, who: &Principal) -> Result<(), ApiError> {
        // Who may read `GET /api/downloads` and `GET /api/streams` is told the same.
        let theirs = async {
            let adds = who.adds(state);
            Ok::<_, ApiError>((adds, if adds { downloads::now(state).await? } else { None }))
        };
        let (adds, now) = state.svc().as_seen_by(who.user().id, theirs).await.map_err(service_err)??;
        let playing = if who.allows(Scope::Stream) {
            media::stream_activities(state, Viewer::User(who.user().id)).await?
        } else {
            Vec::new()
        };
        let moved = now.as_ref().map(step_of) != self.now.as_ref().map(step_of);
        if adds && (moved || self.listed) {
            self.out.push_back(SyncPush::Downloads { now: now.clone(), changed: self.listed });
        }
        if playing != self.playing {
            self.out.push_back(SyncPush::Streams { items: playing.clone() });
        }
        let apps = state.scrobbles.apps(who.user().id);
        let ready = state.scrobbles.apps_ready(who.user().id);
        if apps != self.told || ready != self.ready {
            self.out.push_back(apps::shown(state, who, &apps, &ready).await?);
            (self.told, self.ready) = (apps, ready);
        }
        (self.now, self.playing) = (now, playing);
        (self.stale, self.listed) = (false, false);
        Ok(())
    }
}

/// `now` without its clock, which alone is no news.
fn step_of(now: &DownloadNowDto) -> DownloadNowDto {
    DownloadNowDto { elapsed_ms: 0, ..now.clone() }
}
