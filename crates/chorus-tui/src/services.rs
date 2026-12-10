//! The screens' only way to client-core: each call runs in a task and answers with an [`Event`],
//! so the event loop never waits. All the logic (sync, restore, the library, search, likes) is
//! client-core's ([`Session`], [`Library`]); this is the async glue a terminal UI needs.

use std::sync::Arc;

use chorus_client_core::library::{self, Library};
use chorus_client_core::player::Command;
use chorus_client_core::session::{Session, Streams};
use chorus_client_core::writes::Op;
use chorus_wire::connect::EndpointId;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::event::Event;

#[derive(Debug, Clone)]
pub struct Services {
    pub session: Session,
    events: UnboundedSender<Event>,
}

/// What the event loop listens to besides the terminal.
#[derive(Debug)]
pub struct Inputs {
    pub events: UnboundedReceiver<Event>,
    pub streams: Streams,
}

impl Services {
    pub fn new(session: Session, streams: Streams) -> (Self, Inputs) {
        let (events, rx) = unbounded_channel();
        (Self { session, events }, Inputs { events: rx, streams })
    }

    pub fn player(&self, cmd: Command) {
        self.session.player(cmd);
    }

    /// Read the library from the mirror.
    pub fn load_library(&self) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        tokio::spawn(async move {
            let loaded = Library::load(client.reads()).await.map(Arc::new).map_err(|e| e.to_string());
            let _ = events.send(Event::Library(loaded));
        });
    }

    /// Search the mirror; the answer comes back tagged `seq`.
    pub fn search(&self, seq: u64, query: String, library: Arc<Library>) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        tokio::spawn(async move {
            let hits = library.search(client.reads(), &query).await.map_err(|e| e.to_string());
            let _ = events.send(Event::Search { seq, hits });
        });
    }

    /// A safe write (a like): shown through the mirror at once, sent when possible; the likes
    /// come back re-read.
    pub fn write(&self, op: Op) {
        let (client, events) = (self.session.client.clone(), self.events.clone());
        tokio::spawn(async move {
            if let Err(e) = client.write(op).await {
                return drop(events.send(Event::Notice(format!("couldn't save: {e}"))));
            }
            let ev = library::likes(client.reads()).await.map_or_else(|e| Event::Notice(e.to_string()), Event::Likes);
            let _ = events.send(ev);
        });
    }

    /// Move playback to another device.
    pub fn transfer(&self, to: EndpointId) {
        let Some(c) = self.session.connect().cloned() else {
            return drop(self.events.send(Event::Notice("Connect is off (--no-connect)".into())));
        };
        tokio::spawn(async move { c.transfer(to, true).await });
    }
}
