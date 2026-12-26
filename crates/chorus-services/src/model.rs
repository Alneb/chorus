//! The data the services answer with and take: rows, filters and small enums, re-exported from
//! chorus-store so adapters can build their wire types without depending on the store.
//!
//! Plain data only. The store handle's methods are not reachable from here, and nothing in this
//! list may grow one that adapters would call: reads and writes go through [`crate::Services`].
//! Listed by name (no glob), so a new store type reaches adapters only when someone adds it here.

// ids and browse
pub use chorus_metadata::people::Person;
pub use chorus_store::{
    AlbumOrder, AlbumRow, ArtistRow, ComposerRow, Editions, GenreRow, HasUid, Hole, HoledAlbum, Keyset, LossyAlbum,
    PlaySource, Resolved, RowSource, SpareFile, SpareFolder, TrackOrder, TrackRow, Years,
};
// lists in any order, and what an id names
pub use chorus_store::{ListScope, Named, PlayCounts};
// the MusicBrainz ids of songs and albums
pub use chorus_store::{AlbumIds, AlbumOfMbid, ArtistOfMbid, Credited, KnownRelease, SongIds};
// artists named by their MusicBrainz ids
pub use chorus_store::KnownArtist;
pub use chorus_store::Once;
// accounts
pub use chorus_store::{
    DeviceRow, Disabled, Followed, PasswordRow, Says, SessionMethod, SessionRow, UserRow, UserSummary,
};
// catalogue
pub use chorus_store::{
    AliasRow, AppearanceRow, ArtistProfileRow, CatalogKind, CopyChoice, CopyRow, CreditPartRow, EditionRow,
    EditionTrackRow, GroupRow, MediumRow, Reached, RecordingDetail, RelationRow, RoleRow, VersionHere,
};
// settings and the journal's actor
pub use chorus_store::{Actor, LibraryDirRow, LibraryOverview, Removed, SettingEvent};
// tags written into files
pub use chorus_store::{FileScope, OpItem, OpRow, SongFolder};
// curation and edits
pub use chorus_store::{
    CreditRuleRow, Decision, Edit, EventFilter, EventRow, GenresFor, LibraryCounts, LinkCandidate, MbLookupCounts,
    MergeKind, OutboxCount, Relation, ReviewFilter, ReviewOutcome, ReviewRow, ScanFound, ScanRow, Separate,
    SeparateCopies, SideFacts,
};
// songs fetched into the library
pub use chorus_store::{DownloadRow, DownloadState};
// playlists
pub use chorus_store::{
    DeletedPlaylist, EntryEdit, EntryRow, KeptGuess, NewEntry, Place, PlaylistEditRow, PlaylistFollow, PlaylistOnLb,
    PlaylistRow, TransferBy,
};
pub use chorus_store::{ImportEnd, ImportFileRow, ImportJobRow, ImportJobState};
// per-user marks, copy rules
pub use chorus_store::{CopyPin, CopyRuleRow, Mark, MarkEvent, Personal};
// listens, links, scrobble accounts
pub use chorus_store::{
    AccountRef, Heard, HeardFamily, HeardOrder, HeardQuery, ListenDelivery, ListenOrder, ListenRange, ListenStats,
    MbCached, NewAccount, PlayedOf, Recap, RecapQuery, Relinked, SinkSummary, StatsQuery, StatsStep, StoredLike,
    StoredListen,
};
// how listens lie over a time
pub use chorus_store::{ArtistInStep, GenreAtHour, HourOfWeek, ListenStep};
// what a radio learned
pub use chorus_store::HiddenThing;
// queue and sync
pub use chorus_store::{ChangeEntry, PastQueue, QueueRefusal, StoredQueue, Waiting};
// lyrics
pub use chorus_store::StoredLyrics;
