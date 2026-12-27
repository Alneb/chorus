//! The admin routes (`/api/admin/*`): server settings, library folders, the extractor, and the Server
//! page's reads (docs/design/SERVER-PAGE.md). Split from api.rs, which had grown past 1000 lines.

use chorus_wire::discover::{ExtractorAdmin, SetExtractorHold};
use chorus_wire::settings::{ServerSettingsPage, ServerSettingsPatch};
use reqwest::Method;
use reqwest::header::CONTENT_TYPE;

use super::{Api, Failure, decode};

impl Api {
    /// The server's settings and their latest changes (admins).
    pub async fn admin_settings(&self) -> Result<ServerSettingsPage, Failure> {
        self.get("api/admin/settings").await
    }

    /// Change some server settings (admins); applied live, journaled.
    pub async fn set_admin_settings(&self, patch: &ServerSettingsPatch) -> Result<ServerSettingsPage, Failure> {
        self.send(Method::PATCH, "api/admin/settings", Some(patch)).await
    }

    /// Where a download pattern would put an example song, or why it can't be used (admins).
    pub async fn preview_download_pattern(
        &self,
        body: &chorus_wire::downloads::PreviewPattern,
    ) -> Result<chorus_wire::downloads::PatternPreview, Failure> {
        self.send(Method::POST, "api/downloads/preview", Some(body)).await
    }

    /// The server at a glance (admins; docs/design/SERVER-PAGE.md).
    pub async fn admin_overview(&self) -> Result<chorus_wire::status::ServerOverview, Failure> {
        self.get("api/admin/overview").await
    }

    /// The database and each cache (admins).
    pub async fn admin_storage(&self) -> Result<chorus_wire::status::Storage, Failure> {
        self.get("api/admin/storage").await
    }

    /// Empty one cache (admins); answers the storage after.
    pub async fn admin_empty_cache(
        &self,
        cache: chorus_wire::status::CacheName,
    ) -> Result<chorus_wire::status::Storage, Failure> {
        use chorus_wire::status::CacheName;
        let name = match cache {
            CacheName::Streams => "streams",
            CacheName::Bought => "bought",
            CacheName::Transcodes => "transcodes",
            CacheName::Art => "art",
        };
        self.send::<(), _>(Method::POST, &format!("api/admin/storage/{name}/empty"), None).await
    }

    /// The server's CD drives and the audio CDs it copied (admins) [G-483].
    pub async fn admin_discs(&self) -> Result<chorus_wire::discs::Discs, Failure> {
        self.get("api/admin/discs").await
    }

    /// Copy a disc once more, now or when it is next put in (admins).
    pub async fn admin_copy_disc_again(&self, id: i64) -> Result<chorus_wire::discs::Discs, Failure> {
        self.send::<(), _>(Method::POST, &format!("api/admin/discs/{id}/again"), None).await
    }

    /// The outside services' health since the server started (admins).
    pub async fn admin_sources(&self) -> Result<Vec<chorus_wire::status::SourceHealth>, Failure> {
        self.get("api/admin/sources").await
    }

    /// The server's recent warnings and errors, newest first (admins); `Some(Error)` for errors only.
    pub async fn admin_log(
        &self,
        level: Option<chorus_wire::status::LogLevel>,
    ) -> Result<Vec<chorus_wire::status::LogLine>, Failure> {
        let q: Vec<(&str, String)> = match level {
            Some(chorus_wire::status::LogLevel::Error) => vec![("level", "error".to_owned())],
            Some(chorus_wire::status::LogLevel::Warn) => vec![("level", "warn".to_owned())],
            None => Vec::new(),
        };
        self.with_query::<(), _>(Method::GET, "api/admin/log", &q, None).await
    }

    /// What went wrong, told by the apps, the server and people (admins).
    pub async fn admin_reports(&self) -> Result<Vec<chorus_wire::reports::ReportDto>, Failure> {
        self.get("api/admin/reports").await
    }

    /// One report was dealt with (admins).
    pub async fn admin_finish_report(&self, id: i64) -> Result<(), Failure> {
        self.send_empty::<()>(Method::POST, &format!("api/admin/reports/{id}/done"), None).await
    }

    /// What the server does by itself, and how each job last went (admins) [G-456].
    pub async fn admin_background(&self) -> Result<Vec<chorus_wire::status::BackgroundJob>, Failure> {
        self.get("api/admin/background").await
    }

    /// Run a background job now (admins).
    pub async fn admin_run_background(&self, name: &str) -> Result<Vec<chorus_wire::status::BackgroundJob>, Failure> {
        let job = chorus_wire::status::JobName { name: name.to_owned() };
        self.send(Method::POST, "api/admin/background/run", Some(&job)).await
    }

    /// Stop the round a background job is in (admins).
    pub async fn admin_stop_background(&self, name: &str) -> Result<Vec<chorus_wire::status::BackgroundJob>, Failure> {
        let job = chorus_wire::status::JobName { name: name.to_owned() };
        self.send(Method::POST, "api/admin/background/stop", Some(&job)).await
    }

    /// The extractor, its environments and its update history (admins) [G-161].
    pub async fn admin_extractor(&self) -> Result<ExtractorAdmin, Failure> {
        self.get("api/admin/extractor").await
    }

    /// Pin the active extractor environment (`hold`), or let updates run again (admins).
    pub async fn set_extractor_hold(&self, hold: bool, reason: Option<String>) -> Result<ExtractorAdmin, Failure> {
        self.send(Method::POST, "api/admin/extractor/hold", Some(&SetExtractorHold { hold, reason })).await
    }

    /// Ask the server to check for a newer extractor now (admins); the steps show in the history.
    pub async fn check_extractor(&self) -> Result<(), Failure> {
        self.send_empty::<()>(Method::POST, "api/admin/extractor/check", None).await
    }

    /// Upload a YouTube account's cookies.txt (admins), in place of any there was.
    pub async fn upload_youtube_cookies(&self, file: String) -> Result<ExtractorAdmin, Failure> {
        let path = "api/admin/extractor/cookies";
        let req = self.asking(Method::PUT, self.at(path)?).header(CONTENT_TYPE, "text/plain").body(file);
        decode(path, &self.checked(req).await?)
    }

    /// Remove the uploaded YouTube cookies (admins).
    pub async fn remove_youtube_cookies(&self) -> Result<ExtractorAdmin, Failure> {
        self.send::<(), _>(Method::DELETE, "api/admin/extractor/cookies", None).await
    }

    /// Take back one server-setting change (admins), by its history entry's `id`.
    pub async fn undo_admin_setting(&self, id: &str) -> Result<ServerSettingsPage, Failure> {
        self.send::<(), _>(Method::POST, &format!("api/admin/settings/history/{id}/undo"), None).await
    }

    /// The server's libraries: their folders, what they hold and who uses them (admin).
    pub async fn admin_libraries(&self) -> Result<chorus_wire::settings::LibrariesDto, Failure> {
        self.get("api/admin/libraries").await
    }

    /// Make a library and give it to somebody (admin); answers them all.
    pub async fn admin_add_library(
        &self,
        library: &chorus_wire::settings::NewLibrary,
    ) -> Result<chorus_wire::settings::LibrariesDto, Failure> {
        self.send(Method::POST, "api/admin/libraries", Some(library)).await
    }

    /// Change a library's name, or where its downloads go (admin); answers them all.
    pub async fn admin_set_library(
        &self,
        id: chorus_domain::id::LibraryUid,
        patch: &chorus_wire::settings::LibraryPatch,
    ) -> Result<chorus_wire::settings::LibrariesDto, Failure> {
        self.send(Method::PATCH, &format!("api/admin/libraries/{id}"), Some(patch)).await
    }

    /// Forget a library nobody uses (admin); its files stay. Answers the rest.
    pub async fn admin_remove_library(
        &self,
        id: chorus_domain::id::LibraryUid,
    ) -> Result<chorus_wire::settings::LibrariesDto, Failure> {
        self.send::<(), _>(Method::DELETE, &format!("api/admin/libraries/{id}"), None).await
    }

    /// Give somebody another library to use (admin); a guest is one no more.
    pub async fn admin_use_library(
        &self,
        user: chorus_domain::id::UserUid,
        library: &chorus_wire::settings::SetLibrary,
    ) -> Result<(), Failure> {
        self.send(Method::PUT, &format!("api/admin/users/{user}/library"), Some(library)).await
    }

    /// The library directories (admin).
    pub async fn admin_library_dirs(&self) -> Result<Vec<chorus_wire::settings::LibraryDirDto>, Failure> {
        self.get("api/admin/library-dirs").await
    }

    /// Add a library directory (admin); answers them all.
    pub async fn admin_add_library_dir(
        &self,
        dir: &chorus_wire::settings::NewLibraryDir,
    ) -> Result<Vec<chorus_wire::settings::LibraryDirDto>, Failure> {
        self.send(Method::POST, "api/admin/library-dirs", Some(dir)).await
    }

    /// Change a library directory (admin); answers them all.
    pub async fn admin_set_library_dir(
        &self,
        id: chorus_domain::id::LibraryDirUid,
        patch: &chorus_wire::settings::LibraryDirPatch,
    ) -> Result<Vec<chorus_wire::settings::LibraryDirDto>, Failure> {
        self.send(Method::PATCH, &format!("api/admin/library-dirs/{id}"), Some(patch)).await
    }

    /// Remove a library directory (admin; `forget` drops its files); answers the rest.
    pub async fn admin_remove_library_dir(
        &self,
        id: chorus_domain::id::LibraryDirUid,
        forget: bool,
    ) -> Result<Vec<chorus_wire::settings::LibraryDirDto>, Failure> {
        let q = [("forget", forget.to_string())];
        self.with_query::<(), _>(Method::DELETE, &format!("api/admin/library-dirs/{id}"), &q, None).await
    }
}
