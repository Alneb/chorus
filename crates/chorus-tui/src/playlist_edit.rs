//! Playlist editing [G-133]: the "Add to a playlist" picker's state. A playlist page's own
//! edits (remove, move) need no state here: they name the page's selected entry.
//!
//! Adding and removing go through client-core's write outbox, so they work offline and show at
//! once; moving and creating ask the server (the outbox has no op for them yet).

use chorus_client_core::format::plural;
use chorus_client_core::library::{Library, Track};
use chorus_domain::id::{EventUid, PlaylistEntryUid, PlaylistUid, RecordingUid};
use chorus_wire::playlists::MemberDto;
use ratatui::widgets::ListState;

/// The songs the picker adds, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Songs {
    pub recordings: Vec<RecordingUid>,
    /// How the popup and the notices name them: the one song's title in quotes, else how many.
    pub label: String,
}

impl Songs {
    /// `None` when there are none.
    pub fn of<'a>(tracks: impl IntoIterator<Item = &'a Track>) -> Option<Self> {
        let tracks: Vec<&Track> = tracks.into_iter().collect();
        let label = match tracks.as_slice() {
            [] => return None,
            [one] => format!("\u{201c}{}\u{201d}", one.title),
            many => plural(many.len(), "song"),
        };
        Some(Self { recordings: tracks.iter().map(|t| t.recording).collect(), label })
    }
}

/// One row of the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// A playlist the person may add to.
    Playlist(PlaylistUid, String),
    /// "New playlist…": type a name, the track goes in it.
    New,
}

/// What a popup read from the server: `None` while reading, the error, or the rows.
type Read<T> = Option<Result<Vec<T>, String>>;

/// The rows read so far (none while reading or after an error).
fn loaded<T>(list: Option<&Result<Vec<T>, String>>) -> &[T] {
    match list {
        Some(Ok(rows)) => rows,
        Some(Err(_)) | None => &[],
    }
}

/// Rows arrived: keep them and keep the selection on a row that exists.
fn land<T>(list: &mut Read<T>, rows: &mut ListState, got: Result<Vec<T>, String>) {
    let n = got.as_ref().map_or(0, Vec::len);
    *list = Some(got);
    crate::accounts::reselect(rows, n, 0);
}

/// One edit in a playlist's history: its line, and whether Enter may take it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub id: EventUid,
    pub line: String,
    /// Not undone yet, and not itself an undo.
    pub undoable: bool,
}

/// The playlist History popup (`u` on a playlist page).
#[derive(Debug, Default)]
pub struct History {
    pub playlist: Option<(PlaylistUid, String)>,
    /// `None` while reading.
    pub list: Read<Edit>,
    pub rows: ListState,
}

impl History {
    pub fn open(&mut self, id: PlaylistUid, name: String) {
        *self = Self { playlist: Some((id, name)), ..Self::default() };
    }

    pub fn edits(&self) -> &[Edit] {
        loaded(self.list.as_ref())
    }

    /// A playlist's history arrived; one for another playlist (the popup moved on) is dropped.
    pub fn arrived(&mut self, id: PlaylistUid, list: Result<Vec<Edit>, String>) {
        if self.playlist.as_ref().is_some_and(|(p, _)| *p == id) {
            land(&mut self.list, &mut self.rows, list);
        }
    }

    pub fn selected(&self) -> Option<&Edit> {
        self.edits().get(self.rows.selected()?)
    }
}

/// What an unmatched entry might be: a library song, or a stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub what: Match,
    pub line: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Match {
    Song(RecordingUid),
    /// A search hit's id [G-318].
    Stream(String),
}

/// The Match popup (Enter on an unmatched entry): the library's candidates for it.
#[derive(Debug, Default)]
pub struct Matching {
    /// The playlist, the entry, its place on the page, and what the file said.
    pub entry: Option<(PlaylistUid, PlaylistEntryUid, usize, String)>,
    /// `None` while searching.
    pub list: Read<Candidate>,
    /// The providers' rows, listed after the library's.
    pub streams: Vec<Candidate>,
    pub rows: ListState,
}

impl Matching {
    pub fn open(&mut self, playlist: PlaylistUid, entry: PlaylistEntryUid, at: usize, said: String) {
        *self = Self { entry: Some((playlist, entry, at, said)), ..Self::default() };
    }

    pub fn candidates(&self) -> &[Candidate] {
        loaded(self.list.as_ref())
    }

    /// The candidates for an entry; ones for another entry (the popup moved on) are dropped.
    pub fn arrived(&mut self, entry: PlaylistEntryUid, list: Result<Vec<Candidate>, String>) {
        if self.entry.as_ref().is_some_and(|e| e.1 == entry) {
            let list = list.map(|l| l.into_iter().chain(std::mem::take(&mut self.streams)).collect());
            land(&mut self.list, &mut self.rows, list);
        }
    }
}

/// One row of the Sharing popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareRow {
    Member(usize),
    /// "Invite someone…" (the owner only).
    Invite,
}

/// The Sharing popup (`w` on a playlist page): who else may listen or edit, changed by the owner.
#[derive(Debug, Default)]
pub struct Sharing {
    pub playlist: Option<(PlaylistUid, String)>,
    pub members: Vec<MemberDto>,
    /// The person owns it; else the popup only shows.
    pub owned: bool,
    pub rows: ListState,
    /// The name being typed for an invitation.
    pub name: Option<String>,
    /// A hand-over waiting for its second press: to whom.
    pub confirm: Option<String>,
}

impl Sharing {
    pub fn open(&mut self, id: PlaylistUid, name: String, members: Vec<MemberDto>, owned: bool) {
        *self = Self { playlist: Some((id, name)), members, owned, ..Self::default() };
        self.rows.select(Some(0));
    }

    pub fn rows(&self) -> Vec<ShareRow> {
        let invite = self.owned.then_some(ShareRow::Invite);
        (0..self.members.len()).map(ShareRow::Member).chain(invite).collect()
    }

    pub fn selected(&self) -> Option<ShareRow> {
        self.rows().get(self.rows.selected()?).copied()
    }

    pub fn member(&self, row: ShareRow) -> Option<&MemberDto> {
        match row {
            ShareRow::Member(i) => self.members.get(i),
            ShareRow::Invite => None,
        }
    }

    /// The server's new member list for this playlist (one for another is dropped).
    pub fn arrived(&mut self, id: PlaylistUid, members: Vec<MemberDto>) {
        if self.playlist.as_ref().is_some_and(|(p, _)| *p == id) {
            self.members = members;
            self.confirm = None;
            let n = self.rows().len();
            crate::accounts::reselect(&mut self.rows, n, 0);
        }
    }
}

/// What a name box is for, on the Playlists view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Naming {
    Rename(PlaylistUid),
    /// "Save a copy" (a new playlist of the person's, same entries).
    Copy(PlaylistUid),
}

impl Naming {
    /// What Enter does, for the box's label.
    pub const fn verb(self) -> &'static str {
        match self {
            Self::Rename(_) => "rename",
            Self::Copy(_) => "copy",
        }
    }
}

/// The Playlists view's edits in progress: a name being typed, a delete waiting for its
/// second press.
#[derive(Debug, Default)]
pub struct Edits {
    pub naming: Option<(Naming, String)>,
    pub confirm: Option<PlaylistUid>,
}

/// The picker: which song goes where.
#[derive(Debug, Default)]
pub struct AddTo {
    pub songs: Option<Songs>,
    pub rows: ListState,
    /// The new playlist's name while it is typed.
    pub name: Option<String>,
}

impl AddTo {
    pub fn open(&mut self, songs: Songs) {
        *self = Self { songs: Some(songs), ..Self::default() };
        self.rows.select(Some(0));
    }

    /// The editable playlists, by name, then "New playlist…".
    pub fn choices(library: &Library) -> Vec<Choice> {
        let mut out: Vec<Choice> =
            library.playlists.iter().filter(|p| p.editable).map(|p| Choice::Playlist(p.id, p.name.clone())).collect();
        out.push(Choice::New);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chorus_client_core::library::Playlist;
    use chorus_domain::id::Uid;

    #[test]
    fn only_the_owner_may_invite() {
        let mut s = Sharing::default();
        let friend = MemberDto { user: "friend".into(), role: chorus_domain::playlist::Role::Viewer };
        s.open(Uid::from_u128(1), "p".into(), vec![friend.clone()], false);
        assert_eq!(s.rows(), [ShareRow::Member(0)]);
        s.open(Uid::from_u128(1), "p".into(), vec![friend], true);
        assert_eq!(s.rows(), [ShareRow::Member(0), ShareRow::Invite]);
        s.arrived(Uid::from_u128(2), vec![]);
        assert_eq!(s.members.len(), 1, "another playlist's members are dropped");
    }

    #[test]
    fn only_playlists_one_may_change_are_offered_and_new_comes_last() {
        let pl = |n: u128, name: &str, editable: bool| Playlist {
            id: Uid::from_u128(n),
            name: name.into(),
            owner: "o".into(),
            tracks: vec![],
            places: vec![],
            added: vec![],
            guesses: std::collections::HashSet::new(),
            gaps: vec![],
            entries: 0,
            editable,
            kind: chorus_domain::playlist::PlaylistKind::Static,
            mine: editable,
            pinned: false,
            created_at: None,
            last_added_at: None,
            folder: None,
            follows: None,
        };
        let library = Library { playlists: vec![pl(1, "Mine", true), pl(2, "Theirs", false)], ..Library::default() };
        assert_eq!(AddTo::choices(&library), [Choice::Playlist(Uid::from_u128(1), "Mine".into()), Choice::New]);
    }
}
