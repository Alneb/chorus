//! Settings in the database (design/SETTINGS.md): a user's own (synced to their devices), the
//! server's (journaled, undoable) and the library directories.

use chorus_domain::id::{LibraryDirId, UserId};
use chorus_domain::path::LibDirs;
use chorus_domain::settings::{ServerSettings, ServerSettingsPatch, SettingLock, SettingsPatch, UserSettings};
use chorus_store::{Actor, LibraryDirRow, Removed, SettingEvent};

use crate::services::{area, pass, pass_write};

area!(
    /// User and server settings, library directories.
    Settings,
    settings
);

impl Settings<'_> {
    pass! {
        /// A user's settings, defaults filled in.
        fn user_settings(user: UserId) -> UserSettings;
        fn server_settings() -> ServerSettings;
        /// Those, with where the asker's own library puts its downloads.
        fn library_settings() -> ServerSettings;
        /// The settings the last start's flags hold (a change away from them is a `Conflict`).
        fn server_setting_locks() -> Vec<SettingLock>;
        /// The latest server-setting changes, newest first.
        fn setting_events(limit: u32) -> Vec<SettingEvent>;
        fn library_dirs() -> Vec<LibraryDirRow>;
        /// Where those are, to find a file by its directory and path.
        fn lib_dirs() -> LibDirs;
        /// The database file (`None` in memory), for the Server page's storage.
        fn database_file() -> Option<std::path::PathBuf>;
    }

    pass_write! {
        /// Change some of a user's settings; answers all of them.
        fn set_user_settings(user: UserId, patch: SettingsPatch) -> UserSettings;
        /// Change some server settings: one journal entry (its id, if anything changed).
        fn set_server_settings(patch: ServerSettingsPatch, actor: &Actor) -> (ServerSettings, Option<i64>);
        /// Take back one server-setting change; the undo is an entry too.
        fn undo_setting(event: i64, actor: &Actor) -> i64;
        fn add_library_dir(path: &str, label: &str) -> LibraryDirId;
        fn set_library_dir(dir: LibraryDirId, label: Option<&str>, enabled: Option<bool>) -> bool;
        fn remove_library_dir(dir: LibraryDirId, forget: bool) -> Removed;
    }
}
