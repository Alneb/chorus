//! The playlists of the [`Library`](super::Library), and the songs of them nobody could tell.

use std::collections::{HashMap, HashSet};

use chorus_domain::id::{PlaylistEntryUid, PlaylistFolderUid, PlaylistUid, RecordingUid, TrackUid};
use chorus_domain::link::StreamLookup;
use chorus_domain::playlist::PlaylistKind;
use chorus_wire::library::TrackDto;
use chorus_wire::playlists::{EntryDto, FolderDto, Followed};
use chorus_wire::song::SongIs;

use super::or_empty;
use crate::format::sort_key;
use crate::mirror::{Mirror, MirrorError};
use crate::reads::{ReadError, Reads};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    pub id: PlaylistUid,
    pub name: String,
    pub owner: String,
    /// The playable entries' tracks, in order (unmatched entries have none).
    pub tracks: Vec<TrackUid>,
    /// Each of `tracks`' entry, in the same order: what taking one out names.
    pub places: Vec<PlaylistEntryUid>,
    /// When each of `tracks` was added to it.
    pub added: Vec<chorus_domain::time::UnixMs>,
    /// Those of `places` whose song is only the best guess.
    pub guesses: HashSet<PlaylistEntryUid>,
    /// The entries nothing plays, in order.
    pub gaps: Vec<Gap>,
    pub entries: u32,
    /// The person may add to it (owner or editor).
    pub editable: bool,
    pub kind: PlaylistKind,
    /// It is theirs: they may rename and delete it.
    pub mine: bool,
    /// They pinned it: it stands first.
    pub pinned: bool,
    /// When it was made, and when a song was last added; an older server doesn't say.
    pub created_at: Option<chorus_domain::time::UnixMs>,
    pub last_added_at: Option<chorus_domain::time::UnixMs>,
    /// Its owner's folder: one of [`Library::folders`](super::Library::folders) only when it is the person's own.
    pub folder: Option<PlaylistFolderUid>,
    /// The ListenBrainz playlist it follows: nobody changes its songs here.
    pub follows: Option<Followed>,
}

impl Playlist {
    /// Rules fill it.
    pub fn smart(&self) -> bool {
        self.kind == PlaylistKind::Smart
    }

    /// A service or the server made it for the person.
    pub fn made(&self) -> bool {
        matches!(self.kind, PlaylistKind::External | PlaylistKind::Generated)
    }
}

/// An entry of a playlist nothing plays: nobody could tell its song, or its file went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    pub entry: PlaylistEntryUid,
    pub title: String,
    pub artist: String,
    /// How many of [`Playlist::tracks`] stand before it.
    pub after: usize,
    /// How the last look for it at the services ended; `None`: nobody looked yet.
    pub lookup: Option<StreamLookup>,
    /// The song is known, and nothing plays it any more.
    pub gone: bool,
}

impl Gap {
    /// It is known what song it is, and its stream is looked for once it is played.
    pub fn is_ready(&self) -> bool {
        !self.gone && self.lookup.is_none() && !self.artist.is_empty()
    }

    /// Worth looking for when its turn comes: no answer of before says that nobody has it.
    pub const fn may_be_found(&self) -> bool {
        !matches!(self.lookup, Some(StreamLookup::NoResult | StreamLookup::NoName))
    }

    /// Why it isn't found, in words for a row.
    pub fn why(&self) -> &'static str {
        match self.lookup {
            _ if self.gone => "Its file is gone",
            Some(StreamLookup::NoResult) => "No service has it",
            Some(StreamLookup::Unsure) => "Several could be it",
            Some(StreamLookup::NoName) => "No title or artist to look for",
            Some(StreamLookup::Failed) => "No answer yet, tried again soon",
            Some(StreamLookup::Found) | None => "Not looked for yet",
        }
    }
}

/// The track that plays an entry now, sure or the best guess.
fn playable(e: &EntryDto, known: &HashMap<RecordingUid, TrackUid>) -> Option<TrackUid> {
    let waiting = || match e.song {
        SongIs::Silent { recording } => known.get(&recording).copied(),
        _ => None,
    };
    dto(e).map(|t| t.id).or_else(waiting)
}

/// `track` is all a server from before `song` says, and never a guess.
fn dto(e: &EntryDto) -> Option<&TrackDto> {
    e.track.as_ref().or_else(|| e.song.track())
}

fn gaps(entries: &[EntryDto], known: &HashMap<RecordingUid, TrackUid>) -> Vec<Gap> {
    let (mut after, mut gaps) = (0, Vec::new());
    for e in entries {
        if playable(e, known).is_some() {
            after += 1;
        } else {
            let (lookup, gone) = match e.song {
                SongIs::Unknown { lookup } => (lookup, false),
                _ => (None, true),
            };
            let title = e.hints.title.clone().unwrap_or_else(|| "A song without a name".to_owned());
            let artist = e.hints.artist.clone().unwrap_or_default();
            gaps.push(Gap { entry: e.id, title, artist, after, lookup, gone });
        }
    }
    gaps
}

/// The playlists, the person's folders, and the tracks the entries came with.
/// `known`: a song added without the server has no track yet, so the library's copy of it stands in.
pub(super) async fn playlists(
    mirror: &Mirror,
    known: &HashMap<RecordingUid, TrackUid>,
) -> Result<(Vec<Playlist>, Vec<FolderDto>, Vec<TrackDto>), MirrorError> {
    let (list, mut folders) = or_empty(mirror.playlists().await.map(|l| (l.playlists, l.folders)))?;
    let (mut out, mut came) = (Vec::with_capacity(list.len()), Vec::new());
    for p in list {
        let all = match mirror.playlist(p.id).await {
            Ok(d) => d.entries,
            Err(ReadError::NotFound | ReadError::Api(_)) => Vec::new(),
            Err(ReadError::Mirror(e)) => return Err(e),
        };
        let gaps = gaps(&all, known);
        let guesses = all.iter().filter(|e| matches!(e.song, SongIs::Guess { .. })).map(|e| e.id).collect();
        came.extend(all.iter().filter_map(dto).cloned());
        let (tracks, (places, added)) =
            all.iter().filter_map(|e| Some((playable(e, known)?, (e.id, e.added_at)))).unzip();
        let editable = p.kind.by_hand() && p.follows.is_none() && p.access != chorus_domain::playlist::Access::Viewer;
        out.push(Playlist {
            id: p.id,
            name: p.name,
            owner: p.owner,
            tracks,
            places,
            added,
            guesses,
            gaps,
            entries: p.entries,
            editable,
            kind: p.kind,
            mine: p.access == chorus_domain::playlist::Access::Owner,
            pinned: p.pinned,
            created_at: p.created_at,
            last_added_at: p.last_added_at,
            folder: p.folder,
            follows: p.follows,
        });
    }
    out.sort_by_key(|p| sort_key(&p.name));
    folders.sort_by_key(|f| sort_key(&f.name));
    Ok((out, folders, came))
}

#[cfg(test)]
mod tests {
    use chorus_domain::audio::Codec;
    use chorus_domain::id::Uid;
    use chorus_domain::playlist::{EntryHints, Resolution};
    use chorus_domain::time::UnixMs;

    use super::*;

    fn track(n: u128) -> TrackDto {
        TrackDto {
            id: Uid::from_u128(n),
            recording: Uid::from_u128(n + 100),
            title: "Song".into(),
            artist: "Artist".into(),
            artist_id: None,
            artists: Vec::new(),
            album: String::new(),
            album_id: Uid::from_u128(1),
            disc: None,
            number: None,
            year: None,
            duration_ms: None,
            codec: Codec::Opus,
            codec_known: true,
            explicit: false,
            bitrate_kbps: None,
            streamed: None,
            also_streams: None,
            loudness: None,
            cover_url: None,
            stream_url: None,
        }
    }

    fn entry(n: u128, resolution: Resolution, song: SongIs) -> EntryDto {
        EntryDto {
            id: Uid::from_u128(n),
            resolution,
            recording: None,
            track: None,
            hints: EntryHints { title: Some(format!("Named {n}")), ..EntryHints::default() },
            added_at: UnixMs(0),
            added_by: None,
            song,
        }
    }

    /// No entry is left out: 622 best guesses of 35 playlists were neither played nor listed (2026-12-23).
    #[test]
    fn a_best_guess_plays_and_what_nothing_plays_is_listed_with_why() {
        let all = [
            entry(1, Resolution::Unresolved, SongIs::Guess { track: Box::new(track(7)), others: Vec::new() }),
            entry(2, Resolution::Resolved, SongIs::Silent { recording: Uid::from_u128(50) }),
            entry(3, Resolution::Resolved, SongIs::Silent { recording: Uid::from_u128(51) }),
            entry(4, Resolution::Unresolved, SongIs::Unknown { lookup: Some(StreamLookup::NoResult) }),
        ];
        let known = HashMap::from([(Uid::from_u128(50), Uid::from_u128(8))]);
        let plays: Vec<_> = all.iter().map(|e| playable(e, &known)).collect();
        assert_eq!(plays, [Some(Uid::from_u128(7)), Some(Uid::from_u128(8)), None, None]);
        let gaps: Vec<_> = gaps(&all, &known).iter().map(|g| (g.title.clone(), g.after, g.why())).collect();
        assert_eq!(gaps, [("Named 3".into(), 2, "Its file is gone"), ("Named 4".into(), 2, "No service has it")]);
    }

    #[test]
    fn a_song_that_is_only_not_looked_for_yet_is_ready_to_play() {
        let gap = |artist: &str, lookup, gone| Gap {
            entry: Uid::from_u128(1),
            title: "Named".into(),
            artist: artist.into(),
            after: 0,
            lookup,
            gone,
        };
        assert!(gap("Somebody", None, false).is_ready());
        assert!(!gap("", None, false).is_ready(), "a bare address has no name to show");
        assert!(!gap("Somebody", None, true).is_ready() && gap("Somebody", None, true).may_be_found());
        let answered = |a| gap("Somebody", Some(a), false).may_be_found();
        assert!(answered(StreamLookup::Failed) && !answered(StreamLookup::NoResult));
    }
}
