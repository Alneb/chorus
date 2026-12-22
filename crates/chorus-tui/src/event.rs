//! What [`crate::services::Services`]' tasks send the event loop; the loop only applies them to
//! memory.

use std::collections::HashMap;
use std::sync::Arc;

use chorus_client_core::cover::{Cover, Of};
use chorus_client_core::explore::CopyRow;
use chorus_client_core::library::Library;
use chorus_client_core::search::Answer;
use chorus_domain::id::RecordingUid;
use chorus_domain::like::Feeling;
use chorus_domain::lyrics::Lyrics;
use chorus_wire::library::TrackDto;
use chorus_wire::settings::UserSettingsDto;
use chorus_wire::sinks::{LastFmStarted, SinkList};
use ratatui::layout::Size;
use ratatui_image::protocol::Protocol;

use crate::page::Page;

/// An encoded image (ratatui-image's `Protocol` has no `Debug`).
pub struct Encoded(pub Protocol);

impl std::fmt::Debug for Encoded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Encoded({:?})", self.0.size())
    }
}

/// What to do with a Discover row once it has a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitUse {
    Play,
    Append,
    PlayNext,
    Feel(Feeling),
}

#[derive(Debug)]
pub enum Event {
    /// The library as read from the mirror.
    Library(Result<Arc<Library>, String>),
    /// The likes after a love/hate.
    Likes(HashMap<RecordingUid, Feeling>),
    /// Answers to search number `seq` (older answers are dropped).
    Search {
        seq: u64,
        answer: Result<Answer, String>,
    },
    /// Answers to Discover search number `seq` (a second one may follow when a provider was
    /// late).
    Discover {
        seq: u64,
        answer: Result<chorus_client_core::discover::Answer, String>,
    },
    /// A Discover row as the server placed it in the library, and what was asked of it.
    Materialised {
        track: Result<Box<TrackDto>, String>,
        then: HitUse,
    },
    /// Tracks of the queue the mirror doesn't have (streams nobody kept).
    Outside(Vec<TrackDto>),
    /// The stream providers' health, one line (Discover's header before a search).
    DiscoverProviders(Result<String, String>),
    /// An album or artist in full, or the offers to choose a song from.
    Full(Result<Box<chorus_client_core::whole::FullPage>, String>),
    /// The Discover home's rows.
    DiscoverHome(Result<Vec<chorus_client_core::discover::HomeRow>, String>),
    /// One line for the status bar.
    Notice(String),
    Cover {
        of: Of,
        result: Result<Option<Arc<Cover>>, String>,
    },
    Encoded {
        of: Of,
        size: Size,
        result: Result<Encoded, String>,
    },
    /// A page to show; `replace`: instead of the one on top (another edition of an album).
    Page {
        page: Result<Page, String>,
        replace: bool,
    },
    Copies {
        recording: RecordingUid,
        rows: Vec<CopyRow>,
    },
    /// A recording's lyrics: the version to follow and its offset (`None`: it has none).
    Lyrics {
        recording: RecordingUid,
        result: Result<Option<(Lyrics, i64)>, String>,
    },
    /// The user's settings (read, or as the server answered a change).
    Settings(Result<UserSettingsDto, String>),
    /// The scrobble accounts (read, or re-read after a change) [G-215].
    Sinks(Result<SinkList, String>),
    /// A Last.fm link started (`Some`: show its page, wait for approval) or done/abandoned.
    LastFm(Option<LastFmStarted>),
    /// The library's totals as one line (online only) [G-214].
    Stats(Result<String, String>),
    /// What the server says needs the user, one line each [G-033] (online only).
    Alerts(Result<Vec<String>, String>),
    /// This device's stream-quality override (`Ok(None)`: it follows the account's setting).
    DeviceQuality(Result<Option<chorus_domain::quality::StreamQuality>, String>),
    /// The user's copy rules, read or just changed [G-212].
    CopyRules(Result<Vec<chorus_wire::per_user::CopyRuleDto>, String>),
    /// The user's listen imports, newest first [G-158] (online only).
    Imports(Result<Vec<chorus_wire::imports::ImportStatus>, String>),
    /// The library scan running now and the last one [G-216] (online only).
    Scan(Result<chorus_wire::curation::ScanStatus, String>),
    /// The imported playlists the user deleted [G-217] (online only).
    Deleted(Result<Vec<chorus_wire::playlists::DeletedImportDto>, String>),
    /// A song's page after its copy was pinned or unpinned [G-212].
    Pinned(Result<chorus_client_core::details::SongPage, String>),
    /// An entity's sources, for the Sources popup [G-304] (online only).
    Sources(crate::sources::About, Result<chorus_wire::metadata::EntitySources, String>),
    /// MusicBrainz's candidates for an album's edition [G-304].
    Lookup(crate::sources::About, Result<chorus_wire::metadata::LookupOut, String>),
    /// A book of the Journal popup and, for the inbox, its open items in all [G-132].
    Journal(crate::journal::Book, Result<Vec<crate::journal::Entry>, String>, Option<u64>),
    /// A playlist page read again after an edit: it replaces the open page of that playlist
    /// (if it is still open) [G-133].
    PlaylistAgain(crate::page::Page),
    /// Lines for the read-only popup [G-304].
    Reading(crate::reading::Topic, Result<Vec<String>, String>),
    /// The stream lookup of an unmatched playlist entry ended [G-318].
    EntryFound(crate::app::Lookup, Result<Box<chorus_wire::playlists::EntryFound>, String>),
    /// The library's candidates for an unmatched playlist entry [G-133].
    Matches(chorus_domain::id::PlaylistEntryUid, Result<Vec<crate::playlist_edit::Candidate>, String>),
    /// The rules of a smart playlist, and the songs some rules hold [G-117].
    Rules(crate::rules::News),
    /// A playlist's members as the server now has them [G-133].
    Members(chorus_domain::id::PlaylistUid, Vec<chorus_wire::playlists::MemberDto>),
    /// A playlist's history of entry edits [G-133].
    PlaylistHistory(chorus_domain::id::PlaylistUid, Result<Vec<crate::playlist_edit::Edit>, String>),
    /// A shelf of the Listens popup and, for Unlinked, the texts in all [G-086].
    Listens(crate::listens::Shelf, Result<Vec<crate::listens::Line>, String>, Option<u64>),
    /// The library's candidates for an unlinked text (its key) [G-086].
    Candidates(String, Vec<crate::listens::Line>),
    /// The library's genres [G-245] or composers [G-119] (online only).
    Genres(crate::genres::Kind, Result<Vec<crate::genres::Group>, String>),
    /// The songs of one.
    GenreSongs(crate::genres::Of, Result<Vec<TrackDto>, String>),
    /// A random mix the server picked [G-259] (online only).
    Mix(Result<chorus_wire::library::RandomTracks, String>),
}
