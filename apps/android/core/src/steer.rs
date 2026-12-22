//! The player's controls and what the screens draw of it. While another device plays and nothing plays
//! here, the controls are that device's. (The other app's `apps/chorus/src/player.rs`, for Kotlin.)

use chorus_client_core::audio::Volume;
use chorus_client_core::connect::{ConnectView, Standing};
use chorus_client_core::now;
use chorus_client_core::player::Command;
use chorus_client_core::playing::{new_seed, toggle_shuffle};
use chorus_client_core::queue_view::{self, Row, Section};
use chorus_domain::queue::{ContextRef, EntryId, Queue, QueueOp, Repeat};
use chorus_domain::shuffle::Algorithm;
use chorus_domain::time::Position;
use chorus_wire::connect::EndpointId;
use chorus_wire::plays::AppPlaying;

use crate::live::Live;
use crate::shelf::Shelf;
use crate::views::{Again, Beside, Device, Part, Place, Player, Queued};

/// Songs already played that the queue's screen still shows.
const PLAYED_SHOWN: usize = 30;

/// The player as it is now.
pub fn view(live: &Live) -> Player {
    let snapshot = live.snapshots.borrow().clone();
    let connect = live.connect.borrow().clone();
    let shelf = live.shelf();
    let controls = now::controls(&snapshot, &connect, live.session.clock.as_ref(), "This phone");
    let away = controls.away;
    let queue = &snapshot.queue;
    // The other device may be on a song whose queue edit is still on its way here.
    let track = if away {
        let on = connect.player.entry;
        queue.entries().iter().find(|e| Some(e.id) == on).map(|e| e.track)
    } else {
        queue.current_track()
    };
    let known = now::sounds(&snapshot) || (away && track.is_some()) || connect.queue != Standing::Checking;
    let on = connect.devices.iter().find(|d| away && Some(d.id) == connect.player.active);
    Player {
        song: track.filter(|_| known).and_then(|t| shelf.song(t)),
        remembered: !away && !now::sounds(&snapshot) && connect.queue == Standing::Remembered,
        playing: controls.playing,
        waiting: controls.waiting,
        position_ms: controls.position_ms,
        speed: controls.speed.percent(),
        volume: controls.volume,
        shuffled: queue.shuffle().is_some(),
        again: match queue.repeat() {
            Repeat::Off => Again::Off,
            Repeat::All => Again::All,
            Repeat::One => Again::One,
        },
        devices: controls.devices.into_iter().map(Device::from).collect(),
        beside: connect.apps.iter().map(|a| beside(a, &connect, live, &shelf)).collect(),
        on: on.map(|d| d.name.clone()),
        moving_to: controls.moving_to,
        connected: connect.connected,
        from: queue_view::context_label(queue.source(), &shelf.library),
        problems: [connect.error, snapshot.error, live.problem.borrow().clone()].into_iter().flatten().collect(),
    }
}

/// An app of another API, as it stands now.
fn beside(app: &AppPlaying, connect: &ConnectView, live: &Live, shelf: &Shelf) -> Beside {
    Beside {
        device: app.device.to_string(),
        name: app.name.clone(),
        title: app.title.clone(),
        artist: app.artist.clone(),
        song: app.song.as_deref().map(|t| shelf.named(t)),
        playing: app.playing,
        position_ms: connect.position_of(app, live.session.clock.as_ref()),
        steers: app.steers,
        volume: app.loud.then(|| app.volume.unwrap_or(100)),
    }
}

/// The page of what a queue was started from: none for a search, a mix or loose songs, nor for what is gone.
pub fn place_of(source: &ContextRef, shelf: &Shelf) -> Option<Place> {
    let library = &shelf.library;
    match source {
        ContextRef::Album { id } => library.by_edition.get(id).map(|g| Place::Album { id: g.to_string() }),
        ContextRef::AlbumGroup { id } => library.album(*id).map(|_| Place::Album { id: id.to_string() }),
        ContextRef::Playlist { id } => library.playlist(*id).map(|_| Place::Playlist { id: id.to_string() }),
        ContextRef::Artist { id } => {
            library.artists.iter().any(|a| a.id == *id).then(|| Place::Artist { id: id.to_string() })
        },
        ContextRef::Library => Some(Place::Songs),
        ContextRef::Liked => Some(Place::Loved),
        ContextRef::Search { .. } | ContextRef::Mix | ContextRef::Tracks => None,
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
        Ask::Edit(ops) => return ops.into_iter().for_each(|op| session.player(Command::Edit(op))),
        Ask::Awake => return session.sync_now(),
        Ask::Transfer(to) => return now::transfer(&live.stage(), to).await,
        Ask::Toggle => Command::Toggle,
        Ask::Play => Command::Play,
        Ask::Pause => Command::Pause,
        Ask::Next => Command::Next,
        Ask::Previous => Command::Previous,
        Ask::Seek(ms) => Command::Seek(Position(ms)),
        Ask::Volume(percent) => Command::SetVolume(Volume::new(percent.min(100))),
    };
    now::control(&live.stage(), command).await;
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
