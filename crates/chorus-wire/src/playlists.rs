//! Playlists and their folders (`/api/playlists`, `/api/playlist-folders`).
//! Playlists, folders and entries are named by their own uuids; users by name.

use chorus_domain::id::{EventUid, PlaylistEntryUid, PlaylistFolderUid, PlaylistUid, RecordingUid};
use chorus_domain::playlist::{Access, EntryHints, PlaylistKind, Resolution, Role};
use chorus_domain::smart::SmartRules;
use chorus_domain::time::UnixMs;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::discover::RemoteHitDto;
use crate::library::TrackDto;
use crate::song::SongIs;

/// Where a playlist or folder goes: in a folder, or at the top (`null` on the wire). A patch
/// field of this type that is absent leaves the place as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Within {
    Top,
    Folder(PlaylistFolderUid),
}

impl Serialize for Within {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Top => s.serialize_none(),
            Self::Folder(f) => f.serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Within {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Option::<PlaylistFolderUid>::deserialize(d).map(|f| f.map_or(Self::Top, Self::Folder))
    }
}

impl Within {
    pub const fn folder(self) -> Option<PlaylistFolderUid> {
        match self {
            Self::Top => None,
            Self::Folder(f) => Some(f),
        }
    }
}

/// A present field, `null` included (serde would read a `null` as an absent `Option`).
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// A playlist as one user sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlaylistDto {
    pub id: PlaylistUid,
    pub name: String,
    /// The owner's user name.
    pub owner: String,
    /// The owner's folder (`null`: at the top). A member sees the owner's folder id, which
    /// isn't in their own folder list: put shared playlists in their own section.
    pub folder: Option<PlaylistFolderUid>,
    pub kind: PlaylistKind,
    /// What the caller may do: `viewer` reads, `editor` also changes entries, `owner` all.
    pub access: Access,
    /// The caller pinned it: it stands first in their lists.
    #[serde(default)]
    pub pinned: bool,
    pub entries: u32,
    /// Entries not matched to a library recording (kept, shown, matched again later).
    pub unresolved: u32,
    /// Bumped by every change.
    pub revision: u64,
    pub updated_at: UnixMs,
    /// When it was made, or its first song was added if that is earlier (an import).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<UnixMs>,
    /// When a song was last added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_added_at: Option<UnixMs>,
    /// Its picture, the covers of its first albums in one (signed; `size` as for a cover). Another
    /// address after each change. Absent when nothing in it is matched, and for a guest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
    /// The ListenBrainz playlist it follows: nobody changes its songs here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<Followed>,
}

/// Where a followed playlist comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Followed {
    /// Its page.
    pub address: String,
    /// Who made it there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// It is no longer there, or no longer public: the songs stay as they were.
    pub gone: bool,
}

/// `POST /api/playlists/follow`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FollowPlaylist {
    /// The address of its page at ListenBrainz.
    pub address: String,
}

/// `PUT /api/playlists/{id}/listenbrainz`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PutOnListenBrainz {
    /// Anybody may see it there; else only the owner's account.
    #[serde(default)]
    pub public: bool,
}

/// A playlist as it stands at ListenBrainz, where chorus keeps it up to date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OnListenBrainz {
    /// Its page.
    pub address: String,
    pub public: bool,
    pub songs: u32,
    /// Songs ListenBrainz can't hold: they have no MusicBrainz recording id.
    pub left_out: u32,
    pub sent_at: UnixMs,
    /// It was deleted there: nothing is sent until it is put there again.
    pub gone: bool,
    /// Why what changed since isn't there yet; it is tried again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FolderDto {
    pub id: PlaylistFolderUid,
    pub parent: Option<PlaylistFolderUid>,
    pub name: String,
}

/// `GET /api/playlists`: the caller's own and shared playlists, and their own folders.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlaylistList {
    pub playlists: Vec<PlaylistDto>,
    pub folders: Vec<FolderDto>,
}

/// Someone a playlist is shared with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MemberDto {
    pub user: String,
    pub role: Role,
}

/// One entry, in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EntryDto {
    pub id: PlaylistEntryUid,
    pub resolution: Resolution,
    /// The matched recording (`resolved` only).
    pub recording: Option<RecordingUid>,
    /// The track that plays it now; `null` when unmatched, or matched with no playable copy.
    pub track: Option<TrackDto>,
    /// What the entry said (shown for an unmatched one; kept so it can be matched again).
    pub hints: EntryHints,
    pub added_at: UnixMs,
    /// Who added it (`null`: an import, or a user since deleted).
    pub added_by: Option<String>,
    /// The song, as every list shows it: sure (as `track`), a kept best guess, or not known yet.
    /// One field for a client to read instead of `resolution`, `recording` and `track`.
    #[serde(default)]
    pub song: SongIs,
}

/// `GET /api/playlists/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlaylistDetail {
    pub playlist: PlaylistDto,
    pub members: Vec<MemberDto>,
    pub entries: Vec<EntryDto>,
    /// What fills it (a `smart` one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<SmartRules>,
    /// How it stands at ListenBrainz, when its owner put it there (for the owner only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_listenbrainz: Option<OnListenBrainz>,
}

/// The songs some rules would hold now (`POST /api/playlists/preview`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SmartPreview {
    pub songs: u32,
    /// The first of them.
    pub first: Vec<TrackDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewPlaylist {
    pub name: String,
    /// One of the caller's folders (absent or `null`: at the top).
    #[serde(default)]
    pub folder: Option<PlaylistFolderUid>,
    /// Given: a smart playlist, which these fill and nobody edits by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<SmartRules>,
    /// The new playlist's id, chosen by the client (absent: the server picks). One the caller has
    /// already is answered as it is, so a replayed request (an offline client's outbox) makes no second
    /// one; an id used elsewhere, or together with `rules`, is a 400.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<PlaylistUid>,
}

/// "Save a copy" of a playlist the caller can see (typically a chorus-made one, which is
/// read-only): a new static playlist of the caller's with the same entries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CopyPlaylist {
    /// Absent: the original's name.
    #[serde(default)]
    pub name: Option<String>,
    /// One of the caller's folders (absent or `null`: at the top).
    #[serde(default)]
    pub folder: Option<PlaylistFolderUid>,
}

/// Rename, move, and/or change a smart playlist's rules (owner only). An absent field is left as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlaylistPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A folder of the owner's, or `null` for the top.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<PlaylistFolderUid>))]
    pub folder: Option<Within>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<SmartRules>,
    /// Pinned to the top of the caller's own lists, or no longer: also a playlist somebody shares with them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
}

/// Love every song of a playlist (`POST /api/playlists/{id}/like-all`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LikeAll {
    /// Also send the loves to the person's ListenBrainz and Last.fm (off: songs brought in at once
    /// would arrive there as a flood of loves).
    #[serde(default)]
    pub forward: bool,
}

/// What liking a playlist's songs did, counted by entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LikedAll {
    /// Newly loved (a song not in the library by its title and artist, linked when it arrives).
    pub liked: u32,
    /// Loved already, or hated (a hate stays).
    pub kept: u32,
    /// Entries without a title and artist to name them by.
    pub skipped: u32,
}

/// Add library recordings (a merged-away uuid is followed to its survivor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AddEntries {
    pub recordings: Vec<RecordingUid>,
    /// Insert just before this entry (absent or `null`: at the end).
    #[serde(default)]
    pub before: Option<PlaylistEntryUid>,
    /// The new entries' ids, chosen by the client (one per recording; absent or empty: the
    /// server picks). An id already in this playlist is skipped, so a replayed add (an offline
    /// client's outbox) is harmless; an id used elsewhere is a 400.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<PlaylistEntryUid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EntriesAdded {
    pub playlist: PlaylistDto,
    /// The new entries, in the order given.
    pub entries: Vec<PlaylistEntryUid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MoveEntry {
    pub entry: PlaylistEntryUid,
    /// More entries that go along, right after it in this order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<PlaylistEntryUid>,
    /// Just before this entry (absent or `null`: to the end).
    #[serde(default)]
    pub before: Option<PlaylistEntryUid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RemoveEntries {
    pub entries: Vec<PlaylistEntryUid>,
}

/// Match an entry to a recording by hand (an unmatched or ambiguous one, or a wrong match).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MatchEntry {
    pub entry: PlaylistEntryUid,
    pub recording: RecordingUid,
}

/// Find the stream an unmatched entry names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FindEntry {
    pub entry: PlaylistEntryUid,
}

/// How a lookup ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum EntryLookup {
    /// `track` plays it.
    Found,
    /// Nothing sure: `offers` may be it.
    Unsure,
    /// The entry has no title or no artist.
    NoName,
    NoResult,
    /// No stream provider answered; worth asking again.
    NoProvider,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EntryFound {
    pub outcome: EntryLookup,
    /// `found` only.
    pub track: Option<TrackDto>,
    /// The entry keeps the match (the caller may edit the playlist); else it only plays now.
    pub kept: bool,
    /// `unsure` only, the likeliest first. Choosing one: give it a track
    /// (`/api/discover/materialise`), then match the entry to its recording.
    pub offers: Vec<RemoteHitDto>,
    /// `unsure` only: the best of `offers`, which plays for the entry until a person says which song it is.
    #[serde(default)]
    pub guess: Option<TrackDto>,
    /// `no_provider` only: who gave no answer and why, a sentence without its end.
    #[serde(default)]
    pub why: Option<String>,
}

/// Invite a user, change their role, or (`role: null`) take them off. Owner only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SetMember {
    pub user: String,
    pub role: Option<Role>,
}

/// Hand a playlist to another user, by name. Owner only; the old owner stays on as an editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TransferPlaylist {
    pub user: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Members {
    /// False when it was already so.
    pub changed: bool,
    pub members: Vec<MemberDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewFolder {
    pub name: String,
    #[serde(default)]
    pub parent: Option<PlaylistFolderUid>,
}

/// Rename and/or move a folder. An absent field is left as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FolderPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Another folder of the caller's, or `null` for the top.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<PlaylistFolderUid>))]
    pub parent: Option<Within>,
}

/// A playlist the caller deleted: for 30 days it can come back whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeletedPlaylistDto {
    pub id: PlaylistUid,
    pub name: String,
    /// How many entries it had.
    pub entries: u32,
    pub deleted_at: UnixMs,
}

/// An imported playlist its owner deleted: importing skips its source until restored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeletedImportDto {
    /// A library path, or an external playlist's source URI.
    pub source: String,
    pub name: String,
    pub deleted_at: UnixMs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RestoreImport {
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Restored {
    /// False: there was no such deleted import.
    pub restored: bool,
}

/// What a playlist edit did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum PlaylistEditOp {
    Added,
    Removed,
    Moved,
    /// An entry matched to a library recording by hand.
    Matched,
    /// The playlist's name (`before`, `after`). Only told when asked for `all`, as `member`.
    Renamed,
    /// What `member` may do (`before`, `after`: a role, or absent for somebody not let in).
    Member,
}

/// One edit in a playlist's history: who changed what, and whether it was taken back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlaylistEditDto {
    pub id: EventUid,
    pub at: UnixMs,
    /// Who made it; `null` when the account is gone.
    pub by: Option<String>,
    pub op: PlaylistEditOp,
    /// How many entries it touched.
    pub entries: u32,
    /// The title of the first of them, as far as it is still known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// This edit took back that one.
    pub undoes: Option<EventUid>,
    pub undone_by: Option<EventUid>,
}

/// `GET /api/playlists/{id}/history`: newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PlaylistHistory {
    pub items: Vec<PlaylistEditDto>,
    /// Pass as `before` for the next page.
    pub next: Option<EventUid>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_tells_absent_from_null() {
        let absent: PlaylistPatch = serde_json::from_str(r#"{"name":"x"}"#).unwrap();
        assert_eq!(absent.folder, None);
        let top: PlaylistPatch = serde_json::from_str(r#"{"folder":null}"#).unwrap();
        assert_eq!(top.folder, Some(Within::Top));
        for p in [absent, top] {
            assert_eq!(serde_json::from_str::<PlaylistPatch>(&serde_json::to_string(&p).unwrap()).unwrap(), p);
        }
    }
}
