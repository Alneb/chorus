//! Playing a list whose songs may not be here: each gets its place when it is played, and those that must be
//! looked for join the list as they are found.

use std::sync::Arc;
use std::time::{Duration, Instant};

use chorus_client_core::format::plural;
use chorus_client_core::whole::{self, Absent};
use chorus_domain::id::TrackUid;
use chorus_domain::queue::{ContextRef, QueueOp};
use chorus_wire::whole::PlayWithDto;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::app::Chorus;
use crate::latest::Start;
use crate::live::Live;
use crate::steer::{self, Ask};
use crate::views::{Place, Song, Trouble, unanswered};

#[uniffi::export]
impl Chorus {
    /// Play a list, whole, from one of its songs. Those with a known stream start at once as one list; those
    /// still to be looked for join it where the list has them, as they are found. Answers what to tell the
    /// person at the end, if anything. `place`: what the queue says it plays from.
    pub async fn play_listed(
        self: Arc<Self>,
        songs: Vec<String>,
        from: Option<u32>,
        shuffle: bool,
        place: Option<Place>,
    ) -> Result<Option<String>, Trouble> {
        let live = self.signed_in()?;
        let from = from.and_then(|f| usize::try_from(f).ok());
        self.on_core(async move { Playlisting::new(live, &songs)?.play(from, shuffle, place).await }).await
    }

    /// Give a listed song its place here, for its menu or a playlist. Not sure which one it is: the best guess.
    pub async fn place_listed(self: Arc<Self>, play: String) -> Result<Song, Trouble> {
        let live = self.signed_in()?;
        self.on_core(async move {
            let how = How::read(&play)?;
            let track = how.track(&live, false).await?;
            crate::app::recording_of(&live, track).await?;
            live.shelf().song(track).ok_or_else(|| Trouble::of("This song isn’t known here yet."))
        })
        .await
    }
}

/// What plays a listed song, in the text Kotlin hands back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum How {
    Track(TrackUid),
    Hit(String),
    Find(String),
}

impl How {
    pub fn of(play: &PlayWithDto) -> Self {
        match play {
            PlayWithDto::Ours { track } => Self::Track(track.id),
            PlayWithDto::Hit { id } => Self::Hit(id.clone()),
            PlayWithDto::Find { id } => Self::Find(id.clone()),
        }
    }

    pub fn text(&self) -> String {
        match self {
            Self::Track(id) => format!("track {id}"),
            Self::Hit(id) => format!("hit {id}"),
            Self::Find(id) => format!("find {id}"),
        }
    }

    fn read(text: &str) -> Result<Self, Trouble> {
        match text.split_once(' ') {
            Some(("track", id)) => Ok(Self::Track(id.parse().map_err(Trouble::of)?)),
            Some(("hit", id)) => Ok(Self::Hit(id.to_owned())),
            Some(("find", id)) => Ok(Self::Find(id.to_owned())),
            _ => Err(Trouble::of("This song can’t be played.")),
        }
    }

    /// Its track, given a place when it has none; [`Trouble::Refused`] when nobody has the song.
    /// `soon`: it is to play first, so its stream is looked for meanwhile.
    async fn track(&self, live: &Live, soon: bool) -> Result<TrackUid, Trouble> {
        let play = match self {
            Self::Track(id) => return Ok(*id),
            Self::Hit(id) => PlayWithDto::Hit { id: id.clone() },
            Self::Find(id) => PlayWithDto::Find { id: id.clone() },
        };
        let found = whole::best(live.session.client.api(), &play).await.map_err(Trouble::of)?;
        let (track, _) = found.map_err(absent)?;
        let id = track.id;
        if soon {
            live.session.look_ahead(&track);
        }
        live.know([track]);
        Ok(id)
    }
}

fn absent(of: Absent) -> Trouble {
    match of {
        Absent::Nowhere(_) => Trouble::Refused { why: "No streaming service has this song.".to_owned() },
        Absent::Unanswered(why) => Trouble::of(unanswered(Some(why))),
    }
}

/// The track of a [`crate::beyond::Listed::play`], given a place when it has none.
pub async fn had(live: &Live, play: &str) -> Result<TrackUid, Trouble> {
    How::read(play)?.track(live, false).await
}

/// Songs after the first whose place is asked for at a time.
const AT_ONCE: usize = 3;

/// Songs whose place here is being asked for, by their number in the list.
type Asked = JoinSet<(usize, Result<TrackUid, Trouble>)>;

/// A list on its way to the player.
struct Playlisting {
    live: Live,
    songs: Vec<How>,
    got: Vec<Option<TrackUid>>,
    start: Start,
    /// Why the last song that couldn't be asked for wasn't, unlike one nobody has.
    trouble: Option<String>,
    /// When it was tapped.
    tapped: Instant,
}

impl Playlisting {
    fn new(live: Live, songs: &[String]) -> Result<Self, Trouble> {
        let songs = songs.iter().map(|s| How::read(s)).collect::<Result<Vec<_>, _>>()?;
        let start = live.starts.begin();
        Ok(Self { live, got: vec![None; songs.len()], songs, start, trouble: None, tapped: Instant::now() })
    }

    async fn play(
        mut self,
        from: Option<usize>,
        shuffle: bool,
        place: Option<Place>,
    ) -> Result<Option<String>, Trouble> {
        let mut asked = self.known(from.unwrap_or(0)).await;
        // The song asked for begins, however long it takes to find; else the first there is.
        let mut slow: Vec<usize> = (0..self.songs.len()).filter(|i| matches!(self.songs[*i], How::Find(_))).collect();
        if let Some(from) = from.filter(|f| slow.contains(f)) {
            self.find(from).await;
            slow.retain(|i| *i != from);
        }
        while self.got.iter().all(Option::is_none) {
            if let Some(Ok((i, answer))) = asked.join_next().await {
                self.put(i, answer);
            } else if slow.is_empty() {
                break;
            } else {
                self.find(slow.remove(0)).await;
            }
        }
        if !self.start.is_last() {
            return Ok(None);
        }
        let there: Vec<(usize, TrackUid)> = self.got.iter().enumerate().filter_map(|(i, t)| Some((i, (*t)?))).collect();
        if there.is_empty() {
            return Err(Trouble::of(if self.live.away() {
                "These songs are looked for by your server, and it can’t be reached.".to_owned()
            } else {
                self.trouble.unwrap_or_else(|| "None of these songs could be found.".to_owned())
            }));
        }
        let at = from.map(|f| there.iter().position(|(i, _)| *i >= f).unwrap_or(0));
        let shelf = self.live.shelf();
        let source = place.and_then(|p| shelf.playing(&p)).map_or(ContextRef::Tracks, |p| p.source);
        let queue = self.live.snapshots.borrow().queue.clone();
        let tracks: Vec<_> = there.into_iter().map(|(_, t)| t).collect();
        let begun = steer::begin(&self.live, &tracks, at, shuffle || queue.shuffle().is_some());
        if begun.nothing {
            return Ok(begun.says);
        }
        let wanted = shuffle.then_some(shelf.shuffler);
        let at = begun.at.or_else(|| steer::opens(&self.live, &queue, &tracks, wanted));
        let waited = self.tapped.elapsed();
        if waited > Duration::from_secs(1)
            && let Some(connect) = self.live.session.connect()
        {
            connect.tell(format!("a tapped list took {:.1} s to get to the player", waited.as_secs_f32()));
        }
        self.live.ask(Ask::Edit(steer::start(&queue, source, tracks, at, wanted)));
        if !self.others(asked, slow).await {
            return Ok(begun.says);
        }
        let left = self.got.iter().filter(|t| t.is_none()).count();
        let lost = self.trouble.map_or_else(|| ".".to_owned(), |why| format!(": {why}"));
        Ok(begun.says.or_else(|| (left > 0).then(|| format!("{} couldn’t be found{lost}", plural(left, "song")))))
    }

    /// The rest join the list that plays, as they are found; `false` when that list is gone.
    async fn others(&mut self, mut asked: Asked, slow: Vec<usize>) -> bool {
        while let Some(Ok((i, answer))) = asked.join_next().await {
            self.put(i, answer);
            if !self.start.is_last() || !self.join(i).await {
                return false;
            }
        }
        for i in slow {
            self.find(i).await;
            if !self.start.is_last() || !self.join(i).await {
                return false;
            }
        }
        true
    }

    /// The songs that have a place here, and song `first`, which begins. The others whose stream is known are asked
    /// for without anybody waiting for them: a song kept on the phone began only once the server had answered for
    /// every other one of its album (the owner, 2026-12-26). They are asked for after it, a few at a time: the server
    /// gives one song its place after the other, and among forty asked for at once the tapped one could be the last
    /// (16.8 s, reports of 2026-12-28).
    async fn known(&mut self, first: usize) -> Asked {
        if matches!(self.songs.get(first), Some(How::Hit(_))) {
            let answer = self.songs[first].track(&self.live, true).await;
            self.put(first, answer);
        }
        let (mut asked, few) = (JoinSet::new(), Arc::new(Semaphore::new(AT_ONCE)));
        for (i, song) in self.songs.iter().enumerate() {
            match song {
                How::Track(track) => self.got[i] = Some(*track),
                How::Hit(_) if i != first => {
                    let (live, song, few) = (self.live.clone(), song.clone(), few.clone());
                    asked.spawn(async move {
                        let _turn = few.acquire().await;
                        (i, song.track(&live, false).await)
                    });
                }
                How::Hit(_) | How::Find(_) => {}
            }
        }
        asked
    }

    async fn find(&mut self, i: usize) {
        let answer = self.songs[i].track(&self.live, self.got.iter().all(Option::is_none)).await;
        self.put(i, answer);
    }

    fn put(&mut self, i: usize, answer: Result<TrackUid, Trouble>) {
        match answer {
            Ok(track) => self.got[i] = Some(track),
            Err(Trouble::Refused { .. }) => {}
            Err(e) => {
                tracing::warn!(error = %e, "a listed song couldn't be had");
                self.trouble = Some(e.to_string());
            }
        }
    }

    /// Song `i` goes beside its nearest neighbour in the list that plays; `false` when that list is gone.
    async fn join(&self, i: usize) -> bool {
        let Some(track) = self.got[i] else { return true };
        let Some((beside, after)) = neighbour(&self.got, i) else { return false };
        // The player may not have its new list yet.
        for _ in 0..10 {
            let entry = self.live.snapshots.borrow().queue.entries().iter().find(|e| e.track == beside).map(|e| e.id);
            if let Some(beside) = entry {
                self.live.ask(Ask::Edit(vec![QueueOp::Fill { tracks: vec![track], beside, after }]));
                return true;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        false
    }
}

/// The song nearest before `i` that is there (and `i` goes after it), else the nearest one after it.
fn neighbour(got: &[Option<TrackUid>], i: usize) -> Option<(TrackUid, bool)> {
    let before = got.iter().take(i).rev().flatten().next().map(|t| (*t, true));
    before.or_else(|| got.iter().skip(i + 1).flatten().next().map(|t| (*t, false)))
}

#[cfg(test)]
mod tests {
    use chorus_domain::id::Uid;

    use super::*;

    #[test]
    fn a_listed_song_is_handed_back_as_text() {
        let track: TrackUid = Uid::from_u128(3);
        assert_eq!(How::read(&format!("track {track}")).unwrap(), How::Track(track));
        let find = PlayWithDto::Find { id: "a b".into() };
        assert_eq!(How::read(&How::of(&find).text()).unwrap(), How::Find("a b".into()));
        assert!(How::read("archangel").is_err());
    }

    #[test]
    fn a_song_found_late_goes_beside_its_nearest_neighbour() {
        let [a, b]: [TrackUid; 2] = [1, 2].map(Uid::from_u128);
        assert_eq!(neighbour(&[Some(a), None, None, Some(b)], 2), Some((a, true)));
        assert_eq!(neighbour(&[None, None, Some(b)], 0), Some((b, false)));
        assert_eq!(neighbour(&[None, None], 1), None);
    }
}
