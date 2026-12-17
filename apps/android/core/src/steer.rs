//! The player's controls and what the screens draw of it. While another device plays and nothing plays
//! here, the controls are that device's. (The other app's `apps/chorus/src/player.rs`, for Kotlin.)

use std::sync::Arc;
use std::time::Duration;

use chorus_client_core::audio::Volume;
use chorus_client_core::connect::{ConnectView, Standing};
use chorus_client_core::player::{Command, Snapshot, Transport};
use chorus_client_core::playing::{new_seed, toggle_shuffle};
use chorus_client_core::queue_view::{self, Row, Section};
use chorus_domain::queue::{ContextRef, EntryId, Queue, QueueOp, Repeat};
use chorus_domain::shuffle::Algorithm;
use chorus_domain::time::Position;
use chorus_wire::connect::{EndpointId, Presence, Remote};

use crate::live::Live;
use crate::views::{Again, Device, Part, Player, Queued};

/// How long an edit made for another device may take to reach the server before that device is told
/// to play it.
const EDIT_WITHIN: Duration = Duration::from_secs(10);
/// Songs already played that the queue's screen still shows.
const PLAYED_SHOWN: usize = 30;

/// Another device plays and this one doesn't.
pub fn elsewhere(snapshot: &Snapshot, connect: &ConnectView) -> bool {
    connect.other_active() && !sounds(snapshot)
}

fn sounds(snapshot: &Snapshot) -> bool {
    matches!(snapshot.transport, Transport::Playing | Transport::Loading)
}

fn devices(connect: &ConnectView, away: bool) -> Vec<Device> {
    let chosen = if away { connect.player.active } else { connect.endpoint };
    let device = |d: &chorus_wire::connect::EndpointView| {
        let here = Some(d.id) == connect.endpoint;
        Device {
            id: d.id.0,
            name: if here { "This phone".into() } else { d.name.clone() },
            here,
            chosen: Some(d.id) == chosen,
            reconnecting: d.presence == Presence::Reconnecting,
        }
    };
    connect.devices.iter().filter(|d| d.can_play).map(device).collect()
}

/// The player as it is now.
pub fn view(live: &Live) -> Player {
    let snapshot = live.snapshots.borrow().clone();
    let connect = live.connect.borrow().clone();
    let shelf = live.shelf();
    let away = elsewhere(&snapshot, &connect);
    let clock = live.session.clock.as_ref();
    let queue = &snapshot.queue;
    // The other device may be on a song whose queue edit is still on its way here.
    let track = if away {
        let on = connect.player.entry;
        queue.entries().iter().find(|e| Some(e.id) == on).map(|e| e.track)
    } else {
        queue.current_track()
    };
    let known = sounds(&snapshot) || (away && track.is_some()) || connect.queue != Standing::Checking;
    let name = |id: Option<EndpointId>| {
        connect.devices.iter().find(|d| id.is_some() && Some(d.id) == id).map(|d| d.name.clone())
    };
    Player {
        song: track.filter(|_| known).and_then(|t| shelf.song(t)),
        remembered: !away && !sounds(&snapshot) && connect.queue == Standing::Remembered,
        playing: if away { connect.player.playing } else { snapshot.transport == Transport::Playing },
        waiting: !away && snapshot.transport == Transport::Loading,
        position_ms: if away { connect.position(clock) } else { snapshot.position_now(clock) }.0,
        volume: connect.player.volume.filter(|_| away).unwrap_or_else(|| snapshot.volume.percent()),
        shuffled: queue.shuffle().is_some(),
        again: match queue.repeat() {
            Repeat::Off => Again::Off,
            Repeat::All => Again::All,
            Repeat::One => Again::One,
        },
        devices: devices(&connect, away),
        on: if away { name(connect.player.active) } else { None },
        moving_to: name(connect.player.moving_to),
        connected: connect.connected,
        from: queue_view::context_label(queue.source(), &shelf.library),
        problems: [connect.error, snapshot.error, live.problem.borrow().clone()].into_iter().flatten().collect(),
    }
}

/// The queue's rows, from a little before what plays.
pub fn queue(live: &Live) -> Vec<Queued> {
    let queue = live.snapshots.borrow().queue.clone();
    let shelf = live.shelf();
    let rows: Vec<_> = queue_view::rows(&queue)
        .into_iter()
        .filter_map(|row| match row {
            Row::Entry { section, entry, .. } => Some((section, entry)),
            Row::Heading { .. } => None,
        })
        .collect();
    let played = rows.iter().take_while(|(s, _)| *s == Section::Played).count();
    rows.into_iter()
        .skip(played.saturating_sub(PLAYED_SHOWN))
        .filter_map(|(section, entry)| {
            let part = match section {
                Section::Played => Part::Played,
                Section::Now => Part::Now,
                Section::Next => Part::Next,
                Section::From => Part::From,
            };
            Some(Queued { entry: number(entry.id), part, song: shelf.song(entry.track)? })
        })
        .collect()
}

/// An entry's id as Kotlin holds it, and back.
pub fn number(id: EntryId) -> u64 {
    serde_json::to_value(id).ok().and_then(|v| v.as_u64()).unwrap_or(0)
}

pub fn entry(number: u64) -> Option<EntryId> {
    serde_json::from_value(number.into()).ok()
}

/// What a screen asks of the player.
#[derive(Debug)]
pub enum Ask {
    /// Queue edits, in order.
    Edit(Vec<QueueOp>),
    Toggle,
    Play,
    Pause,
    Next,
    Previous,
    Seek(u64),
    Volume(u8),
    Transfer(EndpointId),
    Awake,
}

pub async fn ask(live: &Live, ask: Ask) {
    let session = &live.session;
    let command = match ask {
        Ask::Edit(ops) => return edit(live, ops),
        Ask::Awake => return session.sync_now(),
        Ask::Transfer(to) => return transfer(live, to).await,
        Ask::Toggle => Command::Toggle,
        Ask::Play => Command::Play,
        Ask::Pause => Command::Pause,
        Ask::Next => Command::Next,
        Ask::Previous => Command::Previous,
        Ask::Seek(ms) => Command::Seek(Position(ms)),
        Ask::Volume(percent) => Command::SetVolume(Volume::new(percent.min(100))),
    };
    crate::now::control(live, command).await;
}

/// One that plays something plays it on the device that plays.
fn edit(live: &Live, ops: Vec<QueueOp>) {
    let plays = ops.iter().any(|op| matches!(op, QueueOp::PlayContext { .. } | QueueOp::Jump { .. }));
    let away = elsewhere(&live.snapshots.borrow(), &live.connect.borrow());
    let before = live.snapshots.borrow().queue.clone();
    for op in ops {
        live.session.player(Command::Edit(op));
    }
    if away && plays {
        tokio::spawn(play_there(live.clone(), before));
    }
}

async fn transfer(live: &Live, to: EndpointId) {
    let Some(connect) = live.session.connect() else { return };
    let (here, playing_there) = {
        let view = live.connect.borrow();
        (view.endpoint, view.player.playing)
    };
    if Some(to) == here {
        connect.play_here().await;
    } else {
        let playing = playing_there || live.snapshots.borrow().transport == Transport::Playing;
        connect.transfer(to, playing).await;
    }
}

/// A song picked here for the device that plays: once the server has the edit, that device is told to
/// play it. One that was playing follows the queue by itself; a paused one wouldn't. Until the player has
/// another queue than `before` it hasn't taken the edit, and nothing is pending either.
async fn play_there(live: Live, before: Arc<Queue>) {
    let mut snapshots = live.snapshots.clone();
    let arrived = snapshots.wait_for(|s| s.pending_edits == 0 && !Arc::ptr_eq(&s.queue, &before));
    let entry = match tokio::time::timeout(EDIT_WITHIN, arrived).await {
        Ok(Ok(snapshot)) => snapshot.queue.current(),
        // Offline: the edit is kept and reaches the queue later, but nobody plays it now.
        _ => return tracing::info!("the song picked for another device hasn't reached the server"),
    };
    if let (Some(entry), Some(connect)) = (entry, live.session.connect()) {
        connect.command(None, Remote::PlayEntry { entry }).await;
    }
}

/// Start `tracks`: at the row tapped, else from the top (with shuffle on, anywhere). `shuffle` turns it
/// on first, with that shuffler; what was queued by hand goes, as in every player the owner compares with.
pub fn start(
    queue: &Queue,
    source: ContextRef,
    tracks: Vec<chorus_domain::id::TrackUid>,
    at: Option<usize>,
    shuffle: Option<Algorithm>,
) -> Vec<QueueOp> {
    let mut ops = Vec::new();
    let shuffled = queue.shuffle().is_some();
    if shuffle.is_some() && !shuffled {
        ops.push(QueueOp::SetShuffle { shuffle, seed: new_seed() });
    }
    let start = at.or((!shuffled && shuffle.is_none()).then_some(0));
    ops.push(QueueOp::PlayContext { source, tracks, start, seed: new_seed() });
    ops
}

pub fn shuffle_button(queue: &Queue, shuffler: Algorithm) -> QueueOp {
    toggle_shuffle(queue, shuffler)
}

/// The repeat button: off, all, one.
pub fn repeat_button(queue: &Queue) -> QueueOp {
    QueueOp::SetRepeat {
        repeat: match queue.repeat() {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        },
    }
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;

    use super::*;

    #[test]
    fn an_entrys_number_comes_back() {
        let id = entry(7).unwrap();
        assert_eq!(number(id), 7);
    }

    #[test]
    fn a_tapped_row_plays_first_and_play_starts_at_the_top_unless_shuffled() {
        let tracks: Vec<_> = (1..=3).map(Uid::from_u128).collect();
        let begun = |queue: &Queue, at, shuffle: bool| {
            let mut queue = queue.clone();
            for op in start(&queue.clone(), ContextRef::Tracks, tracks.clone(), at, shuffle.then(Algorithm::default)) {
                queue.apply(op).unwrap();
            }
            queue
        };
        let queue = begun(&Queue::default(), None, false);
        assert_eq!(queue.current_track(), Some(tracks[0]));
        assert_eq!(queue.entries().len(), 3);
        assert_eq!(begun(&queue, Some(2), false).current_track(), Some(tracks[2]));
        let shuffled = begun(&queue, None, true);
        assert!(shuffled.shuffle().is_some());
        assert_eq!(
            begun(&shuffled, Some(1), false).current_track(),
            Some(tracks[1]),
            "the tapped song, shuffled or not"
        );
    }
}
