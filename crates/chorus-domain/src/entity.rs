//! Marker types for the entities chorus stores.
//!
//! They carry no data; they exist so that [`crate::id::Id`] and [`crate::id::Mbid`] can be
//! parameterised (`Id<Recording>` vs `Id<Release>`). They are uninhabited enums, so nobody can
//! build a value of them by mistake. The MusicBrainz model is followed on purpose (artist,
//! release group, release, recording, track), because MusicBrainz is chorus's primary identity
//! source and ListenBrainz listens carry its MBIDs.

/// A person or group credited on music.
#[derive(Debug)]
pub enum Artist {}
/// The abstract "album" (all its editions together).
#[derive(Debug)]
pub enum ReleaseGroup {}
/// One concrete edition of an album (a CD pressing, a digital release).
#[derive(Debug)]
pub enum Release {}
/// A distinct performance of a song, the unit that is listened to and recommended.
#[derive(Debug)]
pub enum Recording {}
/// A recording as it appears on one release (track number, disc).
#[derive(Debug)]
pub enum Track {}
/// One playable source of a recording (a library file, a cached or remote stream, a segment of
/// a file): the `copy` table, the [`crate::asset`] model. Named after the table; refer to
/// it by path (`entity::Copy`), since importing it would shadow the `Copy` trait.
#[derive(Debug)]
pub enum Copy {}
/// A chorus user (multi-user ready, tuned for one owner).
#[derive(Debug)]
pub enum User {}
/// A registered client device (phone, TUI, desktop, a third-party app's key).
#[derive(Debug)]
pub enum Device {}
/// A playlist (static, smart, or generated).
#[derive(Debug)]
pub enum Playlist {}
/// A folder of playlists (nestable; mirrored as a directory under `Playlists/<owner>/`).
#[derive(Debug)]
pub enum PlaylistFolder {}
/// One entry of a playlist (a recording, or hints while unresolved).
#[derive(Debug)]
pub enum PlaylistEntry {}
/// A counted listen (see [`crate::listen`]).
#[derive(Debug)]
pub enum Listen {}
/// A raw playback event (see [`crate::listen::PlayEventKind`]).
#[derive(Debug)]
pub enum PlayEvent {}
/// An acquisition request (from a capture, a like, the radar, or by hand).
#[derive(Debug)]
pub enum Request {}
/// A background job.
#[derive(Debug)]
pub enum Job {}
/// A journal event (a scan, a merge, a person's edit): what history lists and undo names.
#[derive(Debug)]
pub enum Event {}
/// A review item: a question chorus asks the curators (design/API-CURATION.md).
#[derive(Debug)]
pub enum Review {}
/// A user's rule for which copy plays (`copy_rule`, design/COPY-RULES.md).
#[derive(Debug)]
pub enum CopyRule {}
/// A library: whose music a folder holds (`library`).
#[derive(Debug)]
pub enum Library {}
/// A library directory (`library_dir`): a folder chorus scans.
#[derive(Debug)]
pub enum LibraryDir {}
/// A user's account at a scrobble service (`scrobble_account`).
#[derive(Debug)]
pub enum ScrobbleAccount {}
/// A listen-history import (`import_job`, design/API-ADMIN.md §Resumable imports).
#[derive(Debug)]
pub enum ImportJob {}

/// A genre of the curated list (`genre`, docs/design/GENRES.md).
#[derive(Debug)]
pub enum Genre {}

/// An entity marker's wire name. Ids are described to clients as named integer schemas
/// (`TrackId`, `ArtistId`…, see the `openapi` module), so the generated TypeScript can brand them
/// and keep the compile-time separation [`crate::id::Id`] gives here.
pub trait Entity {
    /// PascalCase, singular (`"Track"`).
    const NAME: &'static str;
}

macro_rules! entities {
    ($($t:ident),+ $(,)?) => { $( impl Entity for $t { const NAME: &'static str = stringify!($t); } )+ };
}
entities!(
    Artist,
    ReleaseGroup,
    Release,
    Recording,
    Track,
    Copy,
    User,
    Device,
    Playlist,
    PlaylistFolder,
    PlaylistEntry,
    Listen,
    PlayEvent,
    Request,
    Job,
    Event,
    Review,
    CopyRule,
    Library,
    LibraryDir,
    ScrobbleAccount,
    ImportJob,
    Genre
);
