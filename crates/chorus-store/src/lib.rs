//! chorus-store: the SQLite store.
//!
//! **Shape** (docs/design/STORE.md has the long version):
//! * One database file, WAL mode. **One writer**: a pool of exactly one connection, so writes are
//!   serialised by construction (no `SQLITE_BUSY` between our own writers), and a separate pool
//!   of read-only connections that never block on it (WAL lets readers see the last commit).
//! * Every write goes through a [`WriteTx`]. Repository methods that change shared or user data
//!   call [`WriteTx::record`] with the matching [`Change`]; [`WriteTx::commit`] appends those
//!   changes to the `change` table *in the same transaction* and then announces the newest
//!   sequence number on a [`tokio::sync::watch`] channel (the WebSocket's live push, M1 sync).
//! * Queries are checked against the schema at compile time (`sqlx::query!`), from the
//!   offline data in `.sqlx/` (regenerate with `docs/scripts/sqlx-prepare.sh` after changing a
//!   query or a migration).
//! * Rows are mapped to chorus-domain types at this boundary: an enum read back from the
//!   database goes through its `wire_enum!` parser, and a value it doesn't know is a
//!   [`StoreError::Corrupt`], never a silent default.

mod album_from;
mod album_list;
mod album_order;
mod album_people;
mod album_save;
mod appears_on;
mod artist_find;
mod artist_graph;
mod artist_page;
mod artist_taste;
mod artist_top;
mod audio_facts;
mod auth;
mod background_run;
mod bandcamp;
mod bookmark;
mod browse;
mod browser_device;
mod by_mbid;
mod catalog;
mod checkpoint;
mod claim;
mod composer;
mod copy_pin;
mod copy_rule;
mod cover_mark;
mod delivery;
mod disc;
mod disc_song;
mod download;
mod extractor;
mod families;
mod following;
mod fragments;
mod genre;
mod genre_index;
mod genre_words;
mod guess;
mod guest;
mod guest_album;
mod heard;
mod heard_album;
mod holes;
mod identify;
mod identify_artists;
mod identify_beside;
mod identify_pairs;
mod import_job;
mod jobs;
mod joint_names;
mod journal;
mod known_ids;
mod labels;
mod learnt_ids;
mod leaving;
mod library;
mod library_dir;
mod library_op;
mod library_tags;
mod like;
mod links;
mod listed_songs;
mod listen_lookup;
mod listen_search;
mod listen_shape;
mod listen_stats;
mod listing;
mod lossy;
mod loudness;
mod loved_text;
mod lyrics;
mod lyrics_own;
mod lyrics_say;
mod lyrics_search;
mod main_names;
mod merge;
mod merge_marks;
mod misplaced;
mod nameless;
mod namesake;
mod narrowed;
mod once;
mod origin;
mod own_library;
mod packed;
mod past_queue;
mod picture;
mod picture_wanted;
mod playlist;
mod playlist_access;
mod playlist_create;
mod playlist_deleted;
mod playlist_entry;
mod playlist_folder;
mod playlist_lb;
mod playlist_mirror;
mod praise;
mod queue;
mod queue_deck;
mod radio;
mod radio_kin;
mod rating;
mod reach;
#[cfg(any(test, feature = "test-util"))]
mod ready;
mod recap;
mod refused;
mod relations;
mod release_facts;
mod remote;
mod report;
mod review;
mod said;
mod same_cover;
mod scan;
mod scrobble;
mod search;
mod series;
mod service_hour;
mod settings;
mod settle;
mod silent;
mod sink;
mod smart;
mod sorts_as;
mod spare;
mod starred_names;
mod stream_length;
mod stream_says;
mod suggestion;
mod sync;
mod taste;
mod taste_map;
mod title_key;
mod track_order;
mod uid;
mod unkept;
mod untagged;
mod upload;
mod uploads;
mod versions;
mod wanted;
mod wrapped;
mod write;

use std::panic::Location;
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use chorus_domain::time::UnixMs;
use sqlx::ConnectOptions;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous};
use thiserror::Error;
use tokio::sync::watch;

pub use album_list::{AlbumList, ListedSong, Numbered};
pub use album_order::{AlbumOrder, Editions, YearRow};
pub use album_people::AlbumPeople;
pub use album_save::{AlbumSave, Own, SaveState};
pub use artist_find::{ArtistOfSongs, ArtistToFind, UnknownArtist};
pub use artist_graph::{ArtistEdge, KnownArtist, SharedMembers};
pub use artist_page::{ArtistWithPage, ArtistsPage};
pub use artist_taste::{ArtistHeard, ArtistMarks, HEARD_PERIOD_MS, SongHeard};
pub use artist_top::ArtistTop;
pub use audio_facts::{AudioFacts, SongSound, UnheardFile, VanishedFile};
pub use auth::{
    DeviceRow, Disabled, OidcLink, PasswordRow, SEEN_EVERY_MS, Seen, SessionMethod, SessionRow, UserRow, UserSummary,
};
pub use background_run::BackgroundRun;
pub use bandcamp::{
    BandcampAccount, BoughtSong, Listed as BandcampListed, Sale as BandcampSale, SaleState, ToShow as BandcampToShow,
};
pub use bookmark::Bookmark;
pub use browse::{
    AlbumRow, ArtFile, ArtistRow, Keyset, PlaySource, PlayableFile, PlayableStream, PlayedPart, RowSource, TrackRow,
};
pub use by_mbid::{AlbumOfMbid, ArtistOfMbid};
pub use catalog::{
    AliasRow, AppearanceRow, ArtistProfileRow, CatalogKind, CopyChoice, CopyRow, CreditPartRow, EditionRow,
    EditionTrackRow, GroupRow, MediumRow, RecordingDetail, RelationRow, RoleRow,
};
pub use claim::{ClaimCount, NewClaim};
pub use composer::ComposerRow;
pub use copy_pin::CopyPin;
pub use copy_rule::CopyRuleRow;
pub use cover_mark::ToMark;
pub use delivery::{Claimed, ListenDelivery, OutgoingListen};
pub use disc::{DiscFile, DiscRow, DiscState, NewDisc};
pub use disc_song::{DiscSong, SongsOfDisc};
pub use download::{Download, DownloadFacts, DownloadRow, DownloadState, Filed, FiledAt};
pub use extractor::{EXTRACTOR_STEPS_KEPT, ExtractorEnvChange, ExtractorEnvRow, ExtractorHoldRow, ExtractorStepRow};
pub use families::HeardFamily;
pub use following::{Followed, Follows, Says};
pub use genre::{GenreRow, genre_key};
pub use genre_index::{GenreContents, GenreStamp};
pub use genre_words::{Unplaced, WordsAbout};
pub use guess::KeptGuess;
pub use heard::{Forgotten, Heard, HeardOrder, HeardQuery, Played, PlayedOf};
pub use holes::{Hole, HoledAlbum};
pub use identify::IdentifyReport;
pub use import_job::{ImportEnd, ImportFileRow, ImportJobRow, ImportJobState};
pub use jobs::{ClaimedJob, StoredJob};
pub use journal::{EventFilter, EventRow, MbLookupCounts, OutboxCount, ReviewFilter, ReviewRow, ScanRow, SideFacts};
pub use known_ids::{AlbumIds, Credited, KnownRelease, SongIds};
pub use leaving::{LEAVING_FOR_MS, Leaving};
pub use library::{
    AlbumFrom, EditionFacts, FileFingerprint, FilePart, LibraryCounts, NewLocalFile, RawTagsJson, SongInFile,
    TagArtist, TagFacts,
};
pub use library_dir::{LibraryDirRow, Removed};
pub use library_op::{FileSeen, NewItem, OpCounts, OpItem, OpRow, Outcome};
pub use library_tags::{CreditName, FileScope, IndexedFile, KnownPath, LibraryTags, SongFolder, printed};
pub use like::{LikeKey, LikeSet, Personal, StoredLike, UnlinkedLike};
pub use links::{MbCached, RecordingFacts, Relinked, ReviewLink, TextProgress, UnlinkedGroup};
pub use listen_lookup::{RetryBefore, TextToLookUp};
pub use listen_shape::{ArtistInStep, GenreAtHour, HourOfWeek, ListenStep};
pub use listen_stats::{ListenStats, StatsPoint, StatsQuery, StatsStep};
pub use listing::{ListFacts, ListScope, Named, PlayCounts};
pub use lossy::LossyAlbum;
pub use loudness::Unmeasured;
pub use lyrics::{SidecarVersion, StoredLyrics};
pub use lyrics_say::{LyricsSay, MOST_MOVED_MS};
pub use lyrics_search::LyricsHit;
pub use merge::{
    Actor, CreditRuleRow, Decision, Edit, EntryEdit, GenresFor, LinkCandidate, Linked, LookupAnswer, Mark, MarkEvent,
    MergeKind, PlaylistEditRow, Relation, Separate, SeparateCopies, SettingEvent, SourceCounts, SourceLink,
    StoredSourceLink,
};
pub use namesake::MixedAlbum;
pub use once::Once;
pub use own_library::{
    Asker, LibraryChange, LibraryOverview, LibraryRow, current as current_library, over_all, pass_on, within,
};
pub use past_queue::PastQueue;
pub use picture::{KeptPicture, NewPicture, PictureOf};
pub use picture_wanted::{ArtistToPicture, FacelessArtist, ReleaseToPicture, StreamToPicture, face_key};
pub use playlist::{DeletedImport, PlaylistRow};
pub use playlist_access::{MemberRow, TransferBy};
pub use playlist_deleted::DeletedPlaylist;
pub use playlist_entry::{EntryRow, EntryToLookUp, NewEntry, Place};
pub use playlist_folder::FolderRow;
pub use playlist_lb::{PlaylistFollow, PlaylistOnLb, ReadAgain};
pub use playlist_mirror::{ChangedPlaylists, Desired, EditReport, EntryFacts, PlaylistFileRow, PlaylistPlace};
pub use praise::{PraiseRow, ReviewerAsked};
pub use queue::{QueueRefusal, StoredQueue};
pub use queue_deck::Deck;
pub use radio::{ArtistGenres, PlayedThrough, RadioArtist};
pub use reach::Reached;
pub use recap::{Recap, RecapQuery, Streak};
pub use release_facts::{NamedRelease, RecordingToAsk, ReleaseFacts, ReleaseToAsk};
pub use remote::{FoundStream, LoneStream, Materialised, NewStream, Placed, TrackPlace, read_as_known};
pub use report::{NewReport, ReportRow};
pub use review::{Outcome as ReviewOutcome, Verdict as ReviewVerdict, decidable as review_decidable};
pub use said::{ArtistSay, HiddenThing};
pub use scan::{IndexedFiles, ScanCounts, ScanFound, ScanId};
pub use scrobble::{
    DeletedListen, ListenInsert, ListenOrder, ListenRange, OriginPlay, PlayHeader, PlayProgress, PlayRefusal,
    RecordingNames, StoredLink, StoredListen, StoredPlay, TrackListenFacts, UnlinkedKey,
};
pub use series::SeriesRow;
pub use service_hour::ServiceHour;
#[cfg(any(test, feature = "test-util"))]
pub use sink::test_support as sink_test_support;
pub use sink::{AccountRef, NewAccount, Past, PastLeft, SinkAccount, SinkError, SinkNote, SinkSummary};
pub use smart::{Asked, SmartPlaylist};
pub use spare::{SpareFile, SpareFolder, Spares};
pub use stream_says::StreamSays;
pub use suggestion::{Met, Suggestion, SuggestionKind};
pub use sync::{ChangeEntry, SyncWindow, Waiting};
pub use taste::{MixCandidate, SongHistory, Years, one_each, one_of_each};
pub use taste_map::ArtistYear;
pub use track_order::TrackOrder;
pub use uid::{HasUid, Resolved};
pub use untagged::{TagProposal, UntaggedFile};
pub use upload::SameSize;
pub use uploads::Uploaded;
pub use versions::{RelatedHere, VersionHere};
pub use wanted::{AlbumFiles, NewWanted, WantedArtistRow, WantedRow};
pub use wrapped::{SongFacts, Told};
pub use write::WriteTx;

/// The migrations, embedded in the binary.
static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),
    #[error("migration failed: {0}")]
    Migrate(sqlx::migrate::MigrateError),
    /// An older version started on a database that a newer one has changed: nothing here can take that back.
    #[error(
        "a newer version of chorus has used this database (its step {0} is unknown here). Start that version again, \
         or restore the backup made before the update: docs/DEPLOY.md, Updating and going back"
    )]
    Newer(i64),
    /// A stored value that chorus-domain refuses (an unknown enum name, an invalid path). It means
    /// the database was edited by hand or written by a newer chorus; it is never papered over.
    #[error("corrupt value in {table}.{column}: {value:?}")]
    Corrupt { table: &'static str, column: &'static str, value: String },
    /// A file whose tags credit no artist (or no album artist). Every release and recording has a
    /// first credit; the browse lists rely on it (the "by artist" order walks an index of first
    /// credits, so an uncredited release would silently vanish from it). The scanner never sends
    /// one: it falls back to "Unknown Artist".
    #[error("a file must credit at least one artist and one album artist: {0}")]
    Uncredited(String),
    /// A request the current state refuses (a review already decided, a kind not decidable
    /// yet): the caller's mistake, reported as is.
    #[error("refused: {0}")]
    Refused(String),
    /// No such thing, or the user may not see it (the two look the same, so existence never
    /// leaks to someone without access).
    #[error("not found: {0}")]
    NotFound(&'static str),
    /// The user may see it but not do this (a viewer editing a shared playlist).
    #[error("not allowed: {0}")]
    Forbidden(&'static str),
    /// A change that how the server was started forbids (a setting locked by a start flag): not
    /// the caller's mistake in the request, nor ours; the message names what to change.
    #[error("conflict: {0}")]
    Conflict(String),
}

impl From<sqlx::migrate::MigrateError> for StoreError {
    fn from(e: sqlx::migrate::MigrateError) -> Self {
        match e {
            sqlx::migrate::MigrateError::VersionMissing(step) => Self::Newer(step),
            e => Self::Migrate(e),
        }
    }
}

impl StoreError {
    /// A UNIQUE constraint refused the write (a duplicate name, say): the caller's fault, not ours.
    pub fn is_unique_violation(&self) -> bool {
        matches!(self, Self::Db(sqlx::Error::Database(e)) if e.is_unique_violation())
    }
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// Tuning that rarely changes; defaults are chosen for a home server on an SSD.
#[derive(Debug, Clone)]
pub struct StoreOptions {
    /// Read connections for what somebody waits for.
    pub readers: u32,
    /// Read connections for the background jobs ([`behind`]).
    pub behind: u32,
    /// Memory-mapped I/O size (bytes). Reads of hot pages skip a copy.
    pub mmap_size: u64,
}

impl Default for StoreOptions {
    fn default() -> Self {
        Self { readers: 8, behind: 4, mmap_size: 256 * 1024 * 1024 }
    }
}

tokio::task_local! {
    static BEHIND: ();
}

/// Run `work` as a background job: its reads have connections of their own, so that nobody's page waits for them.
/// After days switched off every job is due at once, and a read waited up to 30 s for one of the shared connections
/// (measured 2026-12-24). A task marker, which isn't passed on to a task spawned inside.
pub async fn behind<F: Future>(work: F) -> F::Output {
    BEHIND.scope((), work).await
}

/// The store: a write pool of one connection, the read pools, and the change-log notifier.
#[derive(Debug, Clone)]
pub struct Store {
    writer: SqlitePool,
    reader: SqlitePool,
    behind: SqlitePool,
    /// Read connections kept to one library each ([`narrowed`]), and how those are opened.
    narrowed: Arc<narrowed::Pools>,
    /// The same for the background jobs: what they make for a person reads that person's library, for seconds, and
    /// whoever opened a page waited behind it (up to 7 s, measured 2026-12-28).
    narrowed_behind: Arc<narrowed::Pools>,
    read_only: SqliteConnectOptions,
    /// How the writer is opened.
    writing: SqliteConnectOptions,
    /// There is more than one library.
    several: Arc<AtomicBool>,
    /// What people listened to, artist by artist, as last counted.
    heard: Arc<artist_taste::Counted>,
    signals: write::Signals,
}

/// Make a new database readable by its owner only: it holds everybody's password hashes and history.
/// `SQLite` gives the files it puts beside it (`-wal`, `-shm`) the same rights. One that exists keeps the
/// rights it has: a backup may read it as somebody else. What fails here `SQLite` reports on opening.
fn create_private(path: &Path) {
    let mut new = std::fs::OpenOptions::new();
    new.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
    drop(new.open(path));
}

impl Store {
    /// Open (creating if needed) the database at `path` and run pending migrations.
    pub async fn open(path: &Path, opts: &StoreOptions) -> Result<Self> {
        #[cfg(any(test, feature = "test-util"))]
        let ready = ready::lay(path).await?;
        create_private(path);
        let base = SqliteConnectOptions::from_str("sqlite:")?
            .filename(path)
            .journal_mode(SqliteJournalMode::Wal)
            // NORMAL is durable in WAL mode except for the last transactions before a power cut,
            // which a rescan or a client resend recovers. FULL would fsync every commit.
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5))
            .pragma("mmap_size", opts.mmap_size.to_string())
            .pragma("temp_store", "memory")
            .pragma("cache_size", "-16000") // 16 MB page cache per connection
            // Not a warning: the Server page lists those, and nobody reading it can do anything here.
            .log_slow_statements(log::LevelFilter::Info, Duration::from_secs(1));

        // The log is brought into the file beside the writer ([`checkpoint`]).
        let writing = base.clone().pragma("wal_autocheckpoint", checkpoint::AT_MOST.to_string());
        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .min_connections(1)
            // Kept: made anew every half hour, each time the planner's numbers were read again meanwhile, for up to
            // 4 s, and whoever saved something waited (measured 2026-12-26).
            .max_lifetime(None)
            .idle_timeout(None)
            .connect_with(writing.clone().create_if_missing(true).optimize_on_close(true, None))
            .await?;
        MIGRATOR.run(&writer).await?;
        #[cfg(any(test, feature = "test-util"))]
        if ready {
            ready::own(&writer).await?;
        }
        title_key::fill(&writer).await?;
        sorts_as::fill(&writer).await?;
        labels::fill(&writer).await?;

        // Readers are opened up front (min = max): a lazily opened connection made the first API
        // request after start-up take ~1 s on the real library (measured 2026-12-08).
        let read_only = base.read_only(true);
        let readers = opts.readers.max(1);
        let reader = SqlitePoolOptions::new()
            .max_connections(readers)
            .min_connections(readers)
            // Kept, with the pages and statements they know.
            .max_lifetime(None)
            .idle_timeout(None)
            .connect_with(read_only.clone())
            .await?;
        let behind =
            // The jobs wait for each other by design, at a start above all: nothing to warn of.
            SqlitePoolOptions::new()
                .max_connections(opts.behind.max(1))
                .acquire_slow_level(log::LevelFilter::Debug)
                .connect_with(read_only.clone())
                .await?;

        let seq = sqlx::query_scalar!(r#"SELECT COALESCE(MAX(seq), 0) AS "seq!: i64" FROM change"#)
            .fetch_one(&reader)
            .await?;
        let signals = write::Signals { latest_seq: watch::Sender::new(seq), downloads: watch::Sender::new(0) };
        let libraries: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM library").fetch_one(&reader).await?;
        let several = Arc::new(AtomicBool::new(libraries > 1));
        Ok(Self {
            writer,
            reader,
            behind,
            narrowed: Arc::new(narrowed::Pools::new(opts.readers)),
            narrowed_behind: Arc::new(narrowed::Pools::new(opts.behind)),
            read_only,
            writing,
            several,
            heard: Arc::default(),
            signals,
        })
    }

    /// Start a write transaction. `BEGIN IMMEDIATE` takes the write lock up front, so a
    /// transaction never fails half-way on a lock upgrade.
    #[track_caller]
    pub fn write(&self) -> impl Future<Output = Result<WriteTx>> + Send + '_ {
        // Not an `async fn`: those don't know their caller.
        let by = Location::caller();
        async move {
            let tx = self.writer.begin_with("BEGIN IMMEDIATE").await?;
            Ok(WriteTx::new(tx, now(), self.signals.clone(), write::Held::new(by)))
        }
    }

    /// Touch the hot read paths once (library totals, an album page, a track), so the first client
    /// request after start-up finds warm pages and prepared statements. Returns elapsed ms.
    pub async fn warm(&self) -> Result<u128> {
        let started = std::time::Instant::now();
        self.counts().await?;
        self.albums(AlbumOrder::AlphabeticalByName, Editions::Every, 0, 500).await?;
        self.tracks_page(1, 0).await?;
        Ok(started.elapsed().as_millis())
    }

    /// Subscribe to the newest committed change sequence number.
    pub fn subscribe(&self) -> watch::Receiver<i64> {
        self.signals.latest_seq.subscribe()
    }

    /// Changes whenever a commit changed the download list.
    pub fn subscribe_downloads(&self) -> watch::Receiver<u64> {
        self.signals.downloads.subscribe()
    }

    /// The read pool (repositories' read methods use it): one library's inside [`within`], the jobs' own inside [`behind`].
    pub(crate) fn reader(&self) -> &SqlitePool {
        let behind = BEHIND.try_with(|()| ()).is_ok();
        if let Some(library) = own_library::current() {
            let pools = if behind { &self.narrowed_behind } else { &self.narrowed };
            return pools.of(library, &self.read_only);
        }
        if behind { &self.behind } else { &self.reader }
    }

    /// The database file on disk (`None` in memory): its size on the Server page.
    pub async fn database_file(&self) -> Result<Option<std::path::PathBuf>> {
        let row: Option<(String,)> = sqlx::query_as("SELECT file FROM pragma_database_list WHERE name = 'main'")
            .fetch_optional(self.reader())
            .await?;
        Ok(row.map(|(f,)| f).filter(|f| !f.is_empty()).map(std::path::PathBuf::from))
    }

    /// Close the pools (flushes WAL, runs `PRAGMA optimize` on the writer).
    pub async fn close(&self) {
        self.narrowed.close().await;
        self.narrowed_behind.close().await;
        self.behind.close().await;
        self.reader.close().await;
        self.writer.close().await;
    }
}

/// The current wall-clock time.
pub(crate) fn now() -> UnixMs {
    UnixMs::from(std::time::SystemTime::now())
}

#[cfg(test)]
mod private_tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[tokio::test]
    async fn a_new_database_is_its_owners_and_an_old_one_keeps_its_rights() {
        let dir = tempfile::tempdir().unwrap();
        let rights = |name: &str| std::fs::metadata(dir.path().join(name)).unwrap().permissions().mode() & 0o777;
        let at = dir.path().join("chorus.db");
        let store = Store::open(&at, &StoreOptions::default()).await.unwrap();
        assert_eq!((rights("chorus.db"), rights("chorus.db-wal")), (0o600, 0o600));
        drop(store);
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o640)).unwrap();
        Store::open(&at, &StoreOptions::default()).await.unwrap();
        assert_eq!(rights("chorus.db"), 0o640);
    }
}

#[cfg(test)]
mod newer_tests {
    use super::*;

    /// Somebody goes back a version without the backup: the message is all they have to go by.
    #[tokio::test]
    async fn an_older_version_says_that_a_newer_one_was_here() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("chorus.db");
        let store = Store::open(&at, &StoreOptions::default()).await.unwrap();
        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
             VALUES (999999, 'of a newer version', 1, x'00', 0)",
        )
        .execute(&store.writer)
        .await
        .unwrap();
        store.close().await;
        let e = Store::open(&at, &StoreOptions::default()).await.unwrap_err();
        assert!(matches!(e, StoreError::Newer(999_999)), "{e}");
        assert!(e.to_string().contains("restore the backup"), "{e}");
    }
}

#[cfg(test)]
mod behind_tests {
    use super::*;

    /// Every connection of the jobs is taken; what a person asks for is answered, and one more job waits.
    #[tokio::test]
    async fn nobody_waits_for_the_background_jobs() {
        let (store, _dir) = testutil::store_with_lib().await;
        let taken = behind(async {
            let mut taken = Vec::new();
            for _ in 0..StoreOptions::default().behind {
                taken.push(store.reader().acquire().await.unwrap());
            }
            taken
        })
        .await;
        store.counts().await.unwrap();
        let one_more = tokio::time::timeout(Duration::from_millis(200), behind(store.counts())).await;
        assert!(one_more.is_err(), "the jobs have connections of their own only");
        drop(taken);
        behind(store.counts()).await.unwrap();
    }
}

/// Fixtures for tests, here and in other crates (feature `test-util`).
#[cfg(any(test, feature = "test-util"))]
// Fixtures panic on failure by design: a broken fixture is a failed test.
#[allow(clippy::unwrap_used, clippy::missing_panics_doc)]
pub mod testutil {
    use chorus_domain::audio::Codec;
    use chorus_domain::device::DeviceKind;
    use chorus_domain::id::{DeviceId, Id, RecordingId, TrackId, UserId};
    use chorus_domain::path::LibPath;
    use chorus_domain::time::{DurationMs, UnixMs};
    use chorus_domain::user::UserName;

    use super::{EditionFacts, NewLocalFile, Store, StoreOptions, TagArtist, TagFacts, WriteTx};

    /// The one text column a query asks for.
    pub async fn texts(store: &Store, sql: &'static str) -> Vec<String> {
        sqlx::query_scalar(sql).fetch_all(store.reader()).await.unwrap()
    }

    /// The album added last is the first of the series `mbid`, as MusicBrainz would say.
    pub async fn newest_album_in_series(store: &Store, mbid: &str, name: &str) {
        use chorus_metadata::model::{FieldId, RecordKind, RecordRef, ReleaseGroupField, Share, Source};
        let group: i64 =
            sqlx::query_scalar("SELECT max(release_group_id) FROM release").fetch_one(store.reader()).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let record = RecordRef::new(Source::MusicBrainz, RecordKind::ReleaseGroup, mbid).unwrap();
        let row = tx.put_payload(&record, "{}").await.unwrap();
        let claim = super::NewClaim {
            field: FieldId::ReleaseGroup(ReleaseGroupField::Series),
            entity: group,
            value: chorus_metadata::series::SeriesPlace::new(mbid, name, Some("1")).unwrap().to_string(),
            source: Source::MusicBrainz,
            share: Share::FULL,
        };
        tx.put_claims(super::claim::Origin::Record(row), &[claim]).await.unwrap();
        tx.commit().await.unwrap();
    }

    /// Where a recording's present copy begins and ends in its file (milliseconds).
    pub async fn cut(store: &Store, recording: RecordingId) -> (Option<i64>, Option<i64>) {
        sqlx::query_as(
            "SELECT segment_start_ms, segment_end_ms FROM copy WHERE recording_id = ? AND status = 'present'",
        )
        .bind(recording.raw())
        .fetch_one(store.reader())
        .await
        .unwrap()
    }

    pub fn artist(name: &str) -> TagArtist {
        TagArtist { name: name.into(), join: String::new(), mbid: None }
    }

    pub fn file(path: &str, title: &str, track: u32, codec: Codec) -> NewLocalFile {
        NewLocalFile {
            path: LibPath::existing(path).unwrap(),
            codec,
            size: 1000,
            mtime: UnixMs(5),
            duration: Some(DurationMs(200_000)),
            bitrate_kbps: Some(160),
            sample_rate: Some(48_000),
            channels: Some(2),
            has_lrc: false,
            raw_tags: None,
            tags: TagFacts {
                title: title.into(),
                artists: vec![artist("Burial")],
                album: "Untrue".into(),
                album_artists: vec![artist("Burial")],
                disc: Some(1),
                track: Some(track),
                edition: EditionFacts::dated(2007),
                recording_mbid: None,
                release_mbid: None,
                isrcs: Vec::new(),
                people: Vec::new(),
                genres: Vec::new(),
            },
            explicit: false,
        }
    }

    /// Index one file (its own scan) and return its recording and track.
    pub async fn add_file(store: &Store, f: &NewLocalFile) -> (RecordingId, TrackId) {
        let scan = store.begin_scan(crate::testutil::DIR).await.unwrap();
        let mut tx = store.write().await.unwrap();
        let rec = tx.upsert_local_file(f, scan).await.unwrap();
        tx.commit().await.unwrap();
        let path = f.path.as_path().to_string_lossy().into_owned();
        let track = sqlx::query_scalar!(
            r#"SELECT c.track_id AS "id!: i64" FROM copy c JOIN file f ON f.id = c.file_id WHERE f.path = ?"#,
            path
        )
        .fetch_one(store.reader())
        .await
        .unwrap();
        (rec, Id::from_raw(track))
    }

    /// The first user, an administrator.
    pub async fn owner(store: &Store) -> UserId {
        let mut tx = store.write().await.unwrap();
        let user = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
        tx.commit().await.unwrap();
        user
    }

    /// An administrator, and a scrobbling client of theirs to submit listens with.
    pub async fn scrobbler(tx: &mut WriteTx) -> (UserId, DeviceId) {
        let user = tx.create_user(&UserName::parse("owner").unwrap(), true).await.unwrap();
        let kind = DeviceKind::Scrobbler;
        let client = tx.create_device(user, "pano", kind, kind.default_scopes(), false).await.unwrap();
        (user, client)
    }

    /// A fresh store in a temporary directory (kept alive by the returned guard).
    pub async fn store() -> (Store, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("chorus.db"), &StoreOptions::default()).await.unwrap();
        let seeded = store.seed_library_dir(&dir.path().to_string_lossy()).await.unwrap();
        assert_eq!(seeded, DIR, "the test store's one library directory");
        (store, dir)
    }

    /// A fresh store whose one library directory ([`DIR`]) is `lib/` in the temp dir: for
    /// fixtures that keep the database beside the library, as a server does.
    pub async fn store_with_lib() -> (Store, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("chorus.db"), &StoreOptions::default()).await.unwrap();
        seed_lib(&store, &dir.path().join("lib")).await;
        (store, dir)
    }

    /// Make `lib` (created) the store's first library directory, [`DIR`].
    pub async fn seed_lib(store: &Store, lib: &std::path::Path) {
        std::fs::create_dir_all(lib).unwrap();
        let seeded = store.seed_library_dir(&lib.to_string_lossy()).await.unwrap();
        assert_eq!(seeded, DIR, "the test store's first library directory");
    }

    /// The test store's one library directory (the temp dir [`store`] returns).
    pub const DIR: chorus_domain::id::LibraryDirId = Id::from_raw(1);
}
