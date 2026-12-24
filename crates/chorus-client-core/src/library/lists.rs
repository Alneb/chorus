//! The playlists of the [`Library`](super::Library), and the songs of them nobody could tell.

use std::collections::HashMap;

use chorus_domain::id::{PlaylistEntryUid, PlaylistFolderUid, PlaylistUid, RecordingUid, TrackUid};
use chorus_domain::link::StreamLookup;
use chorus_domain::playlist::PlaylistKind;
use chorus_wire::playlists::{EntryDto, FolderDto};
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
    /// The entries nobody could tell the song of, in order.
    pub gaps: Vec<Gap>,
    pub entries: u32,
    /// The person may add to it (owner or editor).
    pub editable: bool,
    pub kind: PlaylistKind,
    /// It is theirs: they may rename and delete it.
    pub mine: bool,
    /// When it was made, and when a song was last added; an older server doesn't say.
    pub created_at: Option<chorus_domain::time::UnixMs>,
    pub last_added_at: Option<chorus_domain::time::UnixMs>,
    /// Its owner's folder: one of [`Library::folders`](super::Library::folders) only when it is the person's own.
    pub folder: Option<PlaylistFolderUid>,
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

/// An entry of a playlist whose song nobody could tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    pub entry: PlaylistEntryUid,
    pub title: String,
    pub artist: String,
    /// How many of [`Playlist::tracks`] stand before it.
    pub after: usize,
    /// How the last look for it at the services ended; `None`: nobody looked yet.
    pub lookup: Option<StreamLookup>,
}

impl Gap {
    /// Why it isn't found, in words for a row.
    pub fn why(&self) -> &'static str {
        match self.lookup {
            Some(StreamLookup::NoResult) => "No service has it",
            Some(StreamLookup::Unsure) => "Several could be it",
            Some(StreamLookup::NoName) => "No title or artist to look for",
            Some(StreamLookup::Failed) => "No answer yet, tried again soon",
            Some(StreamLookup::Found) | None => "Not looked for yet",
        }
    }
}

/// The track that plays an entry now.
fn playable(e: &EntryDto, known: &HashMap<RecordingUid, TrackUid>) -> Option<TrackUid> {
    let waiting = || match e.song {
        SongIs::Silent { recording } => known.get(&recording).copied(),
        _ => None,
    };
    e.track.as_ref().map(|t| t.id).or_else(waiting)
}

fn gaps(entries: &[EntryDto], known: &HashMap<RecordingUid, TrackUid>) -> Vec<Gap> {
    let (mut after, mut gaps) = (0, Vec::new());
    for e in entries {
        if playable(e, known).is_some() {
            after += 1;
        } else if let SongIs::Unknown { lookup } = e.song {
            let title = e.hints.title.clone().unwrap_or_else(|| "A song without a name".to_owned());
            let artist = e.hints.artist.clone().unwrap_or_default();
            gaps.push(Gap { entry: e.id, title, artist, after, lookup });
        }
    }
    gaps
}

/// `known`: a song added without the server has no track yet, so the library's copy of it stands in.
pub(super) async fn playlists(
    mirror: &Mirror,
    known: &HashMap<RecordingUid, TrackUid>,
) -> Result<(Vec<Playlist>, Vec<FolderDto>), MirrorError> {
    let (list, mut folders) = or_empty(mirror.playlists().await.map(|l| (l.playlists, l.folders)))?;
    let mut out = Vec::with_capacity(list.len());
    for p in list {
        let all = match mirror.playlist(p.id).await {
            Ok(d) => d.entries,
            Err(ReadError::NotFound | ReadError::Api(_)) => Vec::new(),
            Err(ReadError::Mirror(e)) => return Err(e),
        };
        let gaps = gaps(&all, known);
        let (tracks, (places, added)) =
            all.iter().filter_map(|e| Some((playable(e, known)?, (e.id, e.added_at)))).unzip();
        let editable = p.kind.by_hand() && p.access != chorus_domain::playlist::Access::Viewer;
        out.push(Playlist {
            id: p.id,
            name: p.name,
            owner: p.owner,
            tracks,
            places,
            added,
            gaps,
            entries: p.entries,
            editable,
            kind: p.kind,
            mine: p.access == chorus_domain::playlist::Access::Owner,
            created_at: p.created_at,
            last_added_at: p.last_added_at,
            folder: p.folder,
        });
    }
    out.sort_by_key(|p| sort_key(&p.name));
    folders.sort_by_key(|f| sort_key(&f.name));
    Ok((out, folders))
}
