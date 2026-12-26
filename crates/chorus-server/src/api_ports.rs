//! The API's ports (chorus-api `ports`), filled with this crate's pieces: the ListenBrainz and
//! Last.fm clients that check a credential before `/api/sinks` saves it (the same calls as
//! `chorusd sink lb set` and `chorusd sink lastfm link`), and the listen-history import pipeline
//! behind `/api/imports` (the same as `chorusd import`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chorus_api::ports::{BoxFuture, LastFmSession, LinkError, ListenImports, Ports, SinkLinks};
use chorus_auth::seal::Sealer;
use chorus_domain::id::UserId;
use chorus_domain::listen::ImportFormat;
use chorus_domain::outbox::{BaseUrl, Sink};
use chorus_domain::secret::Secret;
use chorus_domain::time::UnixMs;
use chorus_providers::http::ProviderError;
use chorus_providers::import::SkipReason;
use chorus_providers::lastfm::LastFm;
use chorus_providers::listenbrainz::{ListenBrainz, TokenStatus};
use chorus_services::scrobble::Scrobbles;
use chorus_store::Store;
use chorus_wire::imports::{ImportFileReport, SkipCount};

use crate::import::{FileReport, import_file};
use crate::lastfm_app::lastfm_endpoint;
use crate::sinks::SinkConfig;

/// The API's ports for `chorusd serve`: `/api/sinks` checks credentials with the same clients
/// that forward, and `/api/imports` runs `chorusd import`'s pipeline, spooling uploads in `spool`.
pub fn ports(sinks: &Arc<SinkConfig>, sealer: Sealer, scrobbles: &Scrobbles, spool: PathBuf) -> Ports {
    let links = Links { config: sinks.clone(), store: scrobbles.store().clone(), sealer };
    Ports::new(Arc::new(links), Arc::new(Imports(scrobbles.clone())))
        .with_spool(spool)
        .with_log(crate::log_ring::LOG.clone())
}

/// [`SinkLinks`] over the configured services.
#[derive(Debug)]
pub struct Links {
    config: Arc<SinkConfig>,
    store: Store,
    sealer: Sealer,
}

/// A failed call: a retryable one means the service couldn't be asked, any other is its refusal.
fn provider_err(service: &str, e: &ProviderError) -> LinkError {
    if e.class.retryable() {
        LinkError::Unavailable(format!("{service} could not be reached: {}", e.message))
    } else {
        LinkError::Refused(format!("{service} refused: {}", e.message))
    }
}

impl Links {
    fn lastfm(&self, url: &BaseUrl) -> Result<LastFm, LinkError> {
        let app = self.config.lastfm.get().ok_or(LinkError::NotConfigured(
            "this server has no Last.fm API account: an administrator enters one in Settings",
        ))?;
        LastFm::new(&lastfm_endpoint(url), &app.auth_url_for(url), app.account(), None)
            .map_err(|e| provider_err("Last.fm", &e))
    }
}

impl SinkLinks for Links {
    fn lastfm_available(&self) -> bool {
        self.config.lastfm.get().is_some()
    }

    fn lastfm_refusal(&self) -> Option<(String, UnixMs)> {
        self.config.lastfm.get()?.refusal().map(|r| (r.reason, r.since))
    }

    fn default_url(&self, protocol: Sink) -> BaseUrl {
        let configured = match protocol {
            Sink::ListenBrainz => Some(self.config.lb_url.clone()),
            Sink::LastFm => self.config.lastfm.get().map(|a| a.url.clone()),
        };
        configured.and_then(|u| BaseUrl::parse(&u).ok()).unwrap_or_else(|| protocol.default_url())
    }

    fn check_lb_token<'a>(
        &'a self,
        url: &'a BaseUrl,
        token: &'a Secret<String>,
    ) -> BoxFuture<'a, Result<String, LinkError>> {
        Box::pin(async move {
            let lb = ListenBrainz::new(url.as_str(), Secret::new(token.expose().clone()))
                .map_err(|e| provider_err("ListenBrainz", &e))?;
            match lb.validate_token().await.map_err(|e| provider_err("ListenBrainz", &e))? {
                TokenStatus::Valid { user_name } => Ok(user_name),
                TokenStatus::Invalid => Err(LinkError::Refused("ListenBrainz says this token is not valid".into())),
            }
        })
    }

    fn lb_listens<'a>(&'a self, url: &'a BaseUrl, user: &'a str) -> BoxFuture<'a, Option<u64>> {
        Box::pin(async move {
            let lb = ListenBrainz::new(url.as_str(), Secret::new(String::new())).ok()?;
            match lb.listen_count(user).await {
                Ok(n) => Some(n),
                Err(e) => {
                    tracing::warn!(error = %e, "how many listens an account has can't be read");
                    None
                }
            }
        })
    }

    fn set_lastfm_app(&self, key: Secret<String>, secret: Secret<String>) -> BoxFuture<'_, Result<(), LinkError>> {
        Box::pin(async move {
            let slot = &self.config.lastfm;
            if slot.from_flags() {
                return Err(LinkError::Refused(
                    "the server's start flags hold the Last.fm API account: change it there".into(),
                ));
            }
            let app = slot.app(key.expose().clone(), secret.expose().clone());
            // A signed call: it fails when either half is wrong.
            LastFm::new(&lastfm_endpoint(&self.default_url(Sink::LastFm)), &app.auth_url, app.account(), None)
                .map_err(|e| provider_err("Last.fm", &e))?
                .get_token()
                .await
                .map_err(|e| provider_err("Last.fm", &e))?;
            slot.save(&self.store, &self.sealer, app).await.map_err(|e| LinkError::Unavailable(e.to_string()))
        })
    }

    fn lastfm_start<'a>(&'a self, url: &'a BaseUrl) -> BoxFuture<'a, Result<(String, String), LinkError>> {
        Box::pin(async move {
            let lfm = self.lastfm(url)?;
            let token = lfm.get_token().await.map_err(|e| provider_err("Last.fm", &e))?;
            let url = lfm.auth_url(&token);
            Ok((token.expose().clone(), url))
        })
    }

    fn lastfm_session<'a>(
        &'a self,
        url: &'a BaseUrl,
        token: &'a str,
    ) -> BoxFuture<'a, Result<Option<LastFmSession>, LinkError>> {
        Box::pin(async move {
            let lfm = self.lastfm(url)?;
            let session =
                lfm.poll_session(&Secret::new(token.to_owned())).await.map_err(|e| provider_err("Last.fm", &e))?;
            Ok(session.map(|s| LastFmSession { name: s.name, key: s.key }))
        })
    }
}

/// [`ListenImports`] over [`import_file`].
#[derive(Debug, Clone)]
pub struct Imports(pub Scrobbles);

impl ListenImports for Imports {
    fn import_file<'a>(
        &'a self,
        user: UserId,
        format: ImportFormat,
        name: &'a str,
        path: &'a Path,
        forward: bool,
    ) -> BoxFuture<'a, Result<ImportFileReport, String>> {
        Box::pin(async move {
            // A Spotify download holds video and podcast histories too: only the audio ones are
            // listens (what `chorusd import` reads from a folder).
            if format == ImportFormat::Spotify && !chorus_providers::import::spotify::is_history(Path::new(name)) {
                return Ok(ImportFileReport { name: name.to_owned(), ignored: true, ..ImportFileReport::default() });
            }
            let r = import_file(&self.0, user, format, path, forward).await.map_err(|e| format!("{e:#}"))?;
            Ok(wire_report(name, &r))
        })
    }
}

const fn skip_name(r: SkipReason) -> &'static str {
    match r {
        SkipReason::Unreadable => "unreadable",
        SkipReason::NoArtist => "no_artist",
        SkipReason::NoTitle => "no_title",
        SkipReason::NoTime => "no_time",
        SkipReason::BadTime => "bad_time",
        SkipReason::NowPlaying => "now_playing",
        SkipReason::Podcast => "podcast",
        SkipReason::Audiobook => "audiobook",
        SkipReason::NotMusic => "not_music",
        SkipReason::NoTrackMetadata => "no_track_metadata",
        SkipReason::TooShortToCount => "too_short_to_count",
        SkipReason::TooLarge => "too_large",
    }
}

fn wire_report(name: &str, r: &FileReport) -> ImportFileReport {
    ImportFileReport {
        name: name.to_owned(),
        ignored: false,
        rows: r.parsed.rows,
        listens: r.parsed.listens,
        stored: r.inserted,
        already_there: r.duplicates,
        deleted_before: r.deleted_before,
        refused: r.refused,
        undecided: 0,
        not_listens: r.not_listens,
        skipped: r
            .parsed
            .skipped
            .iter()
            .map(|(why, n)| SkipCount { reason: skip_name(*why).to_owned(), count: *n })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_reasons_have_distinct_wire_names() {
        let all = [
            SkipReason::Unreadable,
            SkipReason::NoArtist,
            SkipReason::NoTitle,
            SkipReason::NoTime,
            SkipReason::BadTime,
            SkipReason::NowPlaying,
            SkipReason::Podcast,
            SkipReason::Audiobook,
            SkipReason::NotMusic,
            SkipReason::NoTrackMetadata,
            SkipReason::TooShortToCount,
            SkipReason::TooLarge,
        ];
        let names: std::collections::HashSet<_> = all.iter().map(|r| skip_name(*r)).collect();
        assert_eq!(names.len(), all.len());
    }
}
