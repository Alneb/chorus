//! The player's controls and what the screens draw of it. While another device plays and nothing plays
//! here, the controls are that device's. (The other app's `apps/chorus/src/player.rs`, for Kotlin.)

use std::collections::HashSet;
use std::time::Duration;

use chorus_client_core::audio::Volume;
use chorus_client_core::connect::{ConnectView, Standing};
use chorus_client_core::now;
use chorus_client_core::player::Command;
use chorus_client_core::playing::{self, new_seed, toggle_shuffle};
use chorus_client_core::queue_sync::aim;
use chorus_client_core::queue_view::{self, Row, Section};
use chorus_domain::id::TrackUid;
use chorus_domain::queue::{ContextRef, Entry, EntryId, Queue, QueueOp, Repeat};
use chorus_domain::shuffle::Algorithm;
use chorus_domain::time::Position;
use chorus_wire::connect::EndpointId;
use chorus_wire::per_user::TargetRef;
use chorus_wire::plays::AppPlaying;

use crate::live::Live;
use crate::shelf::{Playing, Shelf};
use crate::views::{Again, Beside, Device, Part, Place, PlayedBefore, Player, Queued, Ready, Stood};

/// The app hears of the position again when it is this far from where time brought it: a sung line isn't early.
const STRAYS_MS: u64 = 150;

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
        ready: connect
            .apps_ready
            .iter()
            .map(|a| Ready { device: a.device.to_string(), name: a.name.clone() })
            .collect(),
        on: on.map(|d| d.name.clone()),
        moving_to: controls.moving_to,
        connected: connect.connected,
        from: queue_view::context_label(queue.source(), &shelf.library),
        problems: [connect.error, snapshot.error].into_iter().flatten().collect(),
    }
}

/// The same as `last` but for the position, which is where the time `since` then brought it.
pub fn follows(view: &Player, last: &Player, since: Duration) -> bool {
    let since = if last.playing { u64::try_from(since.as_millis()).unwrap_or(u64::MAX) } else { 0 };
    let expected = last.position_ms.saturating_add(since.saturating_mul(u64::from(last.speed)) / 100);
    view.position_ms.abs_diff(expected) <= STRAYS_MS
        && *view == Player { position_ms: view.position_ms, ..last.clone() }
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
        offers: app.offers,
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
        }
        ContextRef::Library { .. } => Some(Place::Songs),
        ContextRef::Liked => Some(Place::Loved),
        ContextRef::Search { .. } | ContextRef::Mix | ContextRef::Tracks => None,
    }
}

/// The queue's rows, from what plays.
pub fn queue(live: &Live) -> Vec<Queued> {
    let queue = live.snapshots.borrow().queue.clone();
    let shelf = live.shelf();
    queue_view::rows(&queue)
        .into_iter()
        .filter_map(|row| match row {
            Row::Entry { section, entry, .. } => Some((section, entry)),
            Row::Heading { .. } => None,
        })
        .filter_map(|(section, entry)| {
            let part = match section {
                Section::Played => return None,
                Section::Now => Part::Now,
                Section::Next => Part::Next,
                Section::From => Part::From,
            };
            Some(Queued { entry: number(entry.id), part, song: shelf.song(entry.track)? })
        })
        .collect()
}

/// The most songs told of what played before.
const BEFORE: usize = 100;

/// What played before the current song, the last one first and one played again at once only once.
pub fn played(live: &Live) -> Vec<PlayedBefore> {
    let queue = live.snapshots.borrow().queue.clone();
    let shelf = live.shelf();
    let mut all: Vec<_> = queue.history().collect();
    all.dedup_by(|later, kept| later.track == kept.track);
    let some = all.into_iter().rev().take(BEFORE);
    some.filter_map(|e| Some(PlayedBefore { entry: number(e.id), song: shelf.song(e.track)? })).collect()
}

/// An entry's id as Kotlin holds it, and back.
pub fn number(id: EntryId) -> u64 {
    serde_json::to_value(id).ok().and_then(|v| v.as_u64()).unwrap_or(0)
}

pub fn entry(number: u64) -> Option<EntryId> {
    serde_json::from_value(number.into()).ok()
}

/// Why a song that was let go is where it was.
pub const NO_PLACE: &str = "The queue changed meanwhile, so the song couldn’t be moved.";

/// The edits that put the row `what` beside another one, in the queue as it is by now ([`aim`]).
pub fn arranged(queue: &Queue, what: u64, beside: u64, after: bool, around: &[Stood]) -> Vec<QueueOp> {
    let (Some(what), Some(beside)) = (entry(what), entry(beside)) else { return Vec::new() };
    let seen = around.iter().filter_map(|s| Some(Entry { id: entry(s.entry)?, track: s.song.parse().ok()? }));
    let seen: Vec<Entry> = seen.collect();
    aim(queue, &seen, (&[what], beside, after)).map(|a| a.ops).unwrap_or_default()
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

/// `list` as a queue can hold it, and where `at` is in it. All songs shuffled go on for as long as there are any:
/// the server deals them [G-224]. Without it, this phone's songs are the ones to have.
pub fn fitting(live: &Live, list: Playing, at: Option<usize>, shuffled: bool) -> (Playing, Option<usize>) {
    let (away, shelf) = (live.away(), live.shelf());
    let source = match list.source {
        ContextRef::Library { .. } => ContextRef::Library { whole: shuffled && !away },
        other => other,
    };
    let can = |t: TrackUid| !away || shelf.here.contains(&t);
    let (tracks, at) = playing::fitting(list.tracks, at, shuffled.then(new_seed), can);
    (Playing { source, tracks }, at)
}

/// How a list begins when some of its songs may be out of reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Begun {
    /// The row it begins at; `None`: wherever the queue says.
    pub at: Option<usize>,
    /// Nothing of it can play now: what plays stays as it is.
    pub nothing: bool,
    /// What to tell the person.
    pub says: Option<String>,
}

/// Where `tracks` begins: at `at`, else at the top (`anywhere`: shuffled). Without the server a song that isn't
/// on this phone gives way to the next one that is, and that is said.
pub fn begin(live: &Live, tracks: &[TrackUid], at: Option<usize>, anywhere: bool) -> Begun {
    let line = live.session.client.api().line();
    if line.away().is_none() {
        return Begun { at, nothing: false, says: None };
    }
    let shelf = live.shelf();
    let begun = begin_among(tracks, at, anywhere, &shelf.here, |t| shelf.song(t).map(|s| s.title));
    if begun.nothing {
        // Perhaps it is back, and nobody noticed yet.
        line.look();
    }
    begun
}

fn begin_among(
    tracks: &[TrackUid],
    at: Option<usize>,
    anywhere: bool,
    here: &HashSet<TrackUid>,
    title: impl Fn(TrackUid) -> Option<String>,
) -> Begun {
    let named = |i: usize| tracks.get(i).and_then(|t| title(*t)).map_or("This song".to_owned(), |t| format!("“{t}”"));
    let plays = |i: &usize| tracks.get(*i).is_some_and(|t| here.contains(t));
    let first = at.unwrap_or(0);
    let Some(next) = (first..tracks.len()).chain(0..first.min(tracks.len())).find(plays) else {
        let says = if at.is_some() || tracks.len() == 1 {
            format!("{} isn’t on this phone, and your server can’t be reached.", named(first))
        } else {
            "None of these songs is on this phone, and your server can’t be reached.".to_owned()
        };
        return Begun { at, nothing: true, says: Some(says) };
    };
    if next == first || (at.is_none() && anywhere) {
        return Begun { at, nothing: false, says: None };
    }
    let says = format!(
        "{} isn’t on this phone, and your server can’t be reached. {} plays instead.",
        named(first),
        named(next)
    );
    Begun { at: Some(next), nothing: false, says: Some(says) }
}

/// The queue's row `to` plays now, or the next one that can ([`begin`]). What to tell the person.
pub fn jump(live: &Live, to: EntryId) -> (Option<EntryId>, Option<String>) {
    if !live.away() {
        return (Some(to), None);
    }
    let queue = live.snapshots.borrow().queue.clone();
    let rest = queue_view::rows(&queue).into_iter().filter_map(|row| match row {
        Row::Entry { entry, .. } => Some((entry.id, entry.track)),
        Row::Heading { .. } => None,
    });
    let (entries, tracks): (Vec<_>, Vec<_>) = rest.skip_while(|(id, _)| *id != to).unzip();
    if entries.is_empty() {
        return (Some(to), None);
    }
    let begun = begin(live, &tracks, Some(0), false);
    let goes = begun.at.filter(|_| !begun.nothing).and_then(|i| entries.get(i).copied());
    (goes, begun.says)
}

/// Start `tracks`: at the row tapped, else from the top (with shuffle on, anywhere). `shuffle` turns it
/// on first, with that shuffler; what was queued by hand goes, as in every player the owner compares with.
pub fn start(
    queue: &Queue,
    source: ContextRef,
    tracks: Vec<TrackUid>,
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

/// The song a shuffled `tracks` opens with, picked here and kept: the server orders the rest by what it knows,
/// and its own first song would take the place of one already on the screen. Never one that is `out`: hated or hidden. `None`: the
/// server's first song it is, for the shufflers that are about it.
pub fn opener(tracks: &[TrackUid], how: Option<Algorithm>, seed: u64, out: impl Fn(TrackUid) -> bool) -> Option<usize> {
    if !matches!(how?, Algorithm::Pure | Algorithm::Spread | Algorithm::Weighted) {
        return None;
    }
    let may: Vec<usize> = (0..tracks.len()).filter(|i| !out(tracks[*i])).collect();
    let nth = usize::try_from(seed % u64::try_from(may.len()).ok()?.max(1)).ok()?;
    may.get(nth).copied()
}

/// [`opener`] for a list about to play on `live`; a queue that is shuffled already keeps its shuffler.
pub fn opens(live: &Live, queue: &Queue, tracks: &[TrackUid], wanted: Option<Algorithm>) -> Option<usize> {
    let shelf = live.shelf();
    let hidden = |on: TargetRef| shelf.marks.hidden.contains(&on);
    let out = |t| {
        shelf.library.track(t).is_some_and(|t| {
            shelf.hated.contains(&t.recording)
                || hidden(TargetRef::Recording(t.recording))
                || t.album.is_some_and(|a| hidden(TargetRef::ReleaseGroup(a)))
        })
    };
    opener(tracks, queue.shuffle().or(wanted), new_seed(), out)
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
    fn a_song_that_plays_on_is_no_news() {
        let last = Player { playing: true, speed: 150, position_ms: 10_000, ..Player::default() };
        let at = |position_ms| Player { position_ms, ..last.clone() };
        let second = Duration::from_secs(1);
        assert!(follows(&at(11_500), &last, second) && follows(&at(11_420), &last, second));
        assert!(!follows(&at(10_000), &last, second), "it stands still");
        assert!(!follows(&at(60_000), &last, second), "somebody sought");
        assert!(!follows(&Player { playing: false, ..at(11_500) }, &last, second));
        let paused = Player { playing: false, ..last.clone() };
        assert!(follows(&paused, &paused, second));
    }

    #[test]
    fn an_entrys_number_comes_back() {
        let id = entry(7).unwrap();
        assert_eq!(number(id), 7);
    }

    /// The radio chose other songs while the finger held one.
    #[test]
    fn a_row_let_go_lands_though_the_rows_around_it_changed() {
        let tracks: Vec<TrackUid> = (1..=5).map(Uid::from_u128).collect();
        let mut queue = Queue::default();
        queue.apply(QueueOp::Replace { tracks: tracks.clone(), start: 0 }).unwrap();
        let ids: Vec<EntryId> = queue.entries().iter().map(|e| e.id).collect();
        let around: Vec<Stood> =
            [0, 1, 2, 4, 3].map(|i| Stood { entry: number(ids[i]), song: tracks[i].to_string() }).into();
        let let_go = |queue: &Queue| {
            let mut after = queue.clone();
            let ops = arranged(queue, number(ids[4]), number(ids[2]), true, &around);
            for op in ops {
                after.apply(op).unwrap();
            }
            after.entries().iter().map(|e| e.track).collect::<Vec<_>>()
        };
        assert_eq!(let_go(&queue), [0, 1, 2, 4, 3].map(|i| tracks[i]));
        let mut other = queue.clone();
        other.apply(QueueOp::Remove { entries: vec![ids[2], ids[4]] }).unwrap();
        assert_eq!(let_go(&other), [0, 1, 4, 3].map(|i| tracks[i]));
        queue.apply(QueueOp::Clear).unwrap();
        assert_eq!(arranged(&queue, number(ids[4]), number(ids[2]), true, &around), []);
    }

    #[test]
    fn without_the_server_the_next_song_that_is_here_begins_and_that_is_said() {
        let tracks: Vec<TrackUid> = (1..=4).map(Uid::from_u128).collect();
        let begun = |at, anywhere, here: &[usize]| {
            let here: HashSet<TrackUid> = here.iter().map(|i| tracks[*i]).collect();
            let title = |t: TrackUid| tracks.iter().position(|o| *o == t).map(|i| format!("Song {i}"));
            begin_among(&tracks, at, anywhere, &here, title)
        };
        let quiet = |at| Begun { at, nothing: false, says: None };
        assert_eq!(begun(Some(1), false, &[1, 2]), quiet(Some(1)));
        assert_eq!(begun(None, false, &[0]), quiet(None));
        assert_eq!(begun(None, true, &[3]), quiet(None), "shuffled: the player finds one");
        let other = begun(Some(1), false, &[0, 3]);
        assert_eq!(other.at, Some(3), "the next one, not the first");
        let says = "“Song 1” isn’t on this phone, and your server can’t be reached. “Song 3” plays instead.";
        assert_eq!(other.says.as_deref(), Some(says));
        assert_eq!(begun(Some(2), false, &[0]).at, Some(0), "none after it: from the top");
        assert_eq!(begun(None, false, &[2]).at, Some(2));
        let none = begun(Some(2), false, &[]);
        assert!(none.nothing);
        assert_eq!(none.says.as_deref(), Some("“Song 2” isn’t on this phone, and your server can’t be reached."));
        assert!(begun(None, true, &[]).says.unwrap().starts_with("None of these songs"));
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

    #[test]
    fn a_shuffled_list_opens_with_a_song_of_its_own_choice() {
        let tracks: Vec<TrackUid> = (1..=3).map(Uid::from_u128).collect();
        let opens = |how, seed| opener(&tracks, how, seed, |t| t == tracks[1]);
        assert_eq!(
            [opens(Some(Algorithm::Spread), 0), opens(Some(Algorithm::Pure), 1)],
            [Some(0), Some(2)],
            "never the hated one"
        );
        assert_eq!(opens(None, 0), None, "not shuffled");
        assert_eq!(opens(Some(Algorithm::Forgotten), 0), None, "the server knows what was forgotten");
        assert_eq!(opener(&tracks, Some(Algorithm::Pure), 5, |_| true), None);
    }
}
