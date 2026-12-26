//! The user's scrobble accounts (`/api/sinks`, scope `scrobble`), named by uuid, and listens brought in from
//! elsewhere (`/api/imports`).
//!
//! Devices, one's password and "log out everywhere" are session-only routes: a device key (this client) is refused
//! there by design, so they have no method here.

use std::time::Duration;

use chorus_domain::id::ScrobbleAccountUid;
use chorus_domain::listen::ImportFormat;
use chorus_wire::imports::{BringPlaylist, ExportFound, ImportId, ImportStatus, PlaylistLink};
use chorus_wire::playlists::PlaylistDto;
use chorus_wire::sinks::{
    AccountTarget, LastFmFinish, LastFmStarted, LbToken, PastSent, PastWaiting, PastWanted, Retried, SinkDto, SinkList,
};
use reqwest::Method;

use super::{Api, Failure, decode};

impl Api {
    /// The user's accounts and whether this server can link Last.fm.
    pub async fn sinks(&self) -> Result<SinkList, Failure> {
        self.get("api/sinks").await
    }

    /// Connect a ListenBrainz-protocol account at `target` (or replace the token of the one
    /// already there); the token is checked by the server first.
    pub async fn set_listenbrainz_token(&self, token: &str, target: AccountTarget) -> Result<SinkDto, Failure> {
        let body = LbToken { token: token.to_owned(), target };
        self.send(Method::PUT, "api/sinks/listenbrainz/token", Some(&body)).await
    }

    /// Start linking a Last.fm-protocol account at `target`: open `url`, approve, then
    /// [`Self::lastfm_finish`].
    pub async fn lastfm_start(&self, target: AccountTarget) -> Result<LastFmStarted, Failure> {
        self.send(Method::POST, "api/sinks/lastfm/start", Some(&target)).await
    }

    /// Finish linking Last.fm; a 409 means "not approved yet" (ask again later).
    pub async fn lastfm_finish(&self, token: &str) -> Result<SinkDto, Failure> {
        let body = LastFmFinish { token: token.to_owned() };
        self.send(Method::POST, "api/sinks/lastfm/finish", Some(&body)).await
    }

    /// Switch forwarding to `account` on or off.
    pub async fn set_sink_enabled(&self, account: ScrobbleAccountUid, on: bool) -> Result<SinkDto, Failure> {
        let action = if on { "enable" } else { "disable" };
        let id = account.to_string();
        self.json_at::<(), _>(Method::POST, &["api", "sinks", &id, action], None).await
    }

    /// Forget `account`, with its queue.
    pub async fn remove_sink(&self, account: ScrobbleAccountUid) -> Result<(), Failure> {
        self.no_content::<()>(Method::DELETE, &["api", "sinks", &account.to_string()], None).await
    }

    /// Send every waiting delivery to `account` now.
    pub async fn retry_sink(&self, account: ScrobbleAccountUid) -> Result<Retried, Failure> {
        self.json_at::<(), _>(Method::POST, &["api", "sinks", &account.to_string(), "retry"], None).await
    }

    /// How much of one's history a `ListenBrainz` account that is connected already wasn't sent.
    pub async fn past(&self, account: ScrobbleAccountUid) -> Result<PastWaiting, Failure> {
        self.json_at::<(), _>(Method::GET, &["api", "sinks", &account.to_string(), "past"], None).await
    }

    /// Send it there.
    pub async fn send_past(&self, account: ScrobbleAccountUid, wanted: PastWanted) -> Result<PastSent, Failure> {
        let mut url = self.at_segments(&["api", "sinks", &account.to_string(), "past"])?;
        url.query_pairs_mut().append_pair("from_there", if wanted.from_there { "true" } else { "false" });
        decode("api/sinks/past", &self.checked(self.asking(Method::POST, url)).await?)
    }

    /// Upload export files (`(file name, bytes)`) as one listen import of `format`; it runs on
    /// the server, poll [`Self::import`].
    pub async fn start_import(
        &self,
        format: ImportFormat,
        files: Vec<(String, Vec<u8>)>,
    ) -> Result<ImportStatus, Failure> {
        let mut url = self.at("api/imports")?;
        url.query_pairs_mut().append_pair("format", format.as_str());
        let req = self.line.client().post(url).bearer_auth(self.key.expose()).timeout(LONG).multipart(form_of(files));
        decode("api/imports", &self.checked(req).await?)
    }

    /// The playlists in an export's files (`(file name, bytes)`), to choose from: [`Self::bring_playlist`].
    pub async fn look_at_export(&self, files: Vec<(String, Vec<u8>)>) -> Result<ExportFound, Failure> {
        let path = "api/playlists/exports";
        let req = self.line.client().post(self.at(path)?).bearer_auth(self.key.expose());
        let req = req.timeout(LONG).multipart(form_of(files));
        decode(path, &self.checked(req).await?)
    }

    /// The same for a playlist at YouTube, by its address.
    pub async fn look_at_playlist_link(&self, link: &str) -> Result<ExportFound, Failure> {
        let path = "api/playlists/exports/link";
        let body = PlaylistLink { link: link.to_owned() };
        decode(path, &self.checked(self.asking(Method::POST, self.at(path)?).timeout(LONG).json(&body)).await?)
    }

    /// Make the playlist at this place of an export's the user's.
    pub async fn bring_playlist(&self, export: &str, playlist: u32) -> Result<PlaylistDto, Failure> {
        let at = self.at_segments(&["api", "playlists", "exports", export])?;
        let req = self.asking(Method::POST, at).timeout(LONG).json(&BringPlaylist { playlist });
        decode("api/playlists/exports", &self.checked(req).await?)
    }

    /// The user's listen imports since the server started, newest first.
    pub async fn imports(&self) -> Result<Vec<ImportStatus>, Failure> {
        self.get("api/imports").await
    }

    pub async fn import(&self, id: ImportId) -> Result<ImportStatus, Failure> {
        self.get(&format!("api/imports/{id}")).await
    }
}

/// For what the server reads or makes while it is asked: given up on sooner, a playlist was there all the same, and
/// asked for again it was there twice.
const LONG: Duration = Duration::from_secs(10 * 60);

fn form_of(files: Vec<(String, Vec<u8>)>) -> reqwest::multipart::Form {
    files.into_iter().fold(reqwest::multipart::Form::new(), |form, (name, bytes)| {
        form.part("file", reqwest::multipart::Part::bytes(bytes).file_name(name))
    })
}
