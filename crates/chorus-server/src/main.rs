//! The chorus server binary (`chorusd`). Wires store, services, jobs, auth and adapters.
//!
//! M1 in progress:
//! * `chorusd scan` indexes a library into a database (read-only on the library);
//! * `chorusd serve` answers OpenSubsonic on `/rest`, authenticating **devices** (chorus-auth),
//!   optionally scanning first;
//! * `chorusd user add`, `chorusd device add|list|revoke|password` manage accounts and devices
//!   from the server's shell (the "Devices & keys" page comes with the web UI);
//! * `chorusd sink …` connects users' ListenBrainz/Last.fm accounts, which `serve` forwards
//!   listens to; `chorusd import …` reads a listening history (docs/design/SCROBBLES.md).

use std::path::PathBuf;

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use chorus_api::ApiState;
use chorus_api::mode::{AuthMode, Deployment, ProxyTrust};
use chorus_api::pairing::{DeviceLogin, IdpDevice};
use chorus_auth::at_idp::AtIdp;
use chorus_auth::device_flow::DeviceTokens;
use chorus_auth::oidc::{Oidc, OidcPolicy};
use chorus_auth::password::hash_password;
use chorus_auth::{Authenticator, ServerKey, app_password, register_device};
use chorus_domain::device::DeviceKind;
use chorus_domain::listen::ImportFormat;
use chorus_domain::path::LibRoot;
use chorus_domain::secret::Secret;
use chorus_server::listens_cmd::ListensCmd;
use chorus_server::lyrics::{FetchingLyrics, LrclibArgs};
use chorus_server::musicbrainz::{MbLookup, MusicBrainzArgs};
use chorus_server::playlists::Mirroring;
use chorus_server::sink_cmd::SinkCmd;
use chorus_server::sinks::{self, SinkArgs};
use chorus_server::sweeping::Sweeping;
use chorus_server::{import, read_secret, scan_and_relink, scan_dirs_and_relink, seed_root};
use chorus_services::transcode::Transcoder;
use chorus_store::{Store, StoreOptions};
use chorus_subsonic::SubsonicState;
use clap::{Parser, Subcommand};
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "chorusd", version, about = "chorus: one self-hosted music system (server)")]
struct Cli {
    /// The SQLite database (created if missing).
    #[arg(long, env = "CHORUS_DB", default_value = "chorus.db")]
    db: PathBuf,
    /// The server key (32 random bytes, created on first use; default `server.key` next to the
    /// database). Every app password and signed URL derives from it: back it up with the database.
    #[arg(long, env = "CHORUS_SERVER_KEY")]
    server_key: Option<PathBuf>,
    #[command(flatten)]
    sinks: SinkArgs,
    #[command(flatten)]
    musicbrainz: MusicBrainzArgs,
    #[command(flatten)]
    metadata: chorus_server::metadata::SourceArgs,
    #[command(subcommand)]
    cmd: Cmd,
}

#[cfg(test)]
mod cli_parity;

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Scan a library root into the index. Never writes to the library.
    Scan {
        /// The library root (absolute).
        #[arg(long, env = "CHORUS_LIBRARY")]
        root: PathBuf,
    },
    /// Print library totals.
    Stats,
    /// The server settings (admin): show, change, history, undo.
    Settings {
        #[command(subcommand)]
        cmd: chorus_server::admin_cmd::SettingsCmd,
    },
    /// Background jobs (admin): MusicBrainz lookups and deliveries to ListenBrainz/Last.fm.
    Jobs,
    /// Library directories (admin): list, add, set, remove.
    Dir {
        #[command(subcommand)]
        cmd: chorus_server::admin_cmd::DirCmd,
    },
    /// Serve OpenSubsonic (`/rest`), the native API (`/api`) and logins (`/auth`). Writes to the
    /// library only under `Playlists/` (the playlist file mirror).
    Serve(Box<ServeArgs>),
    /// Manage users.
    User {
        #[command(subcommand)]
        cmd: UserCmd,
    },
    /// Manage devices and their credentials.
    Device {
        #[command(subcommand)]
        cmd: DeviceCmd,
    },
    /// Users' ListenBrainz and Last.fm accounts, where listens are forwarded.
    Sink {
        #[command(subcommand)]
        cmd: SinkCmd,
    },
    /// Listen texts and their links to recordings: what is unlinked, what may be linked wrong,
    /// and a person's fixes (docs/design/SCROBBLES.md §Link management).
    Listens {
        #[command(subcommand)]
        cmd: ListensCmd,
    },
    /// Playlist files: import the ones in the library, or sync the `Playlists/` mirror.
    Playlist {
        /// The library root (absolute).
        // Optional only to clap: a global argument can't be required (checked below).
        #[arg(long, env = "CHORUS_LIBRARY", global = true)]
        root: Option<PathBuf>,
        #[command(subcommand)]
        cmd: chorus_server::playlists::PlaylistCmd,
    },
    /// What outside sources say about the library: match it with MusicBrainz, show the counts.
    Metadata {
        #[command(subcommand)]
        cmd: chorus_server::metadata::MetadataCmd,
    },
    /// The extractor's automatic updates (admin): status, hold, release, update now.
    Extract {
        #[command(flatten)]
        discover: chorus_server::discover::DiscoverArgs,
        #[command(subcommand)]
        cmd: chorus_server::discover::ExtractCmd,
    },
    /// How well the shufflers keep artists and albums apart on this library (read-only; a
    /// developer's measurement, SHUFFLE.md §Measured).
    ShuffleMetrics(chorus_server::shuffle_cmd::ShuffleMetricsArgs),
    /// Import a listening history (never forwarded to ListenBrainz/Last.fm). Safe to run again:
    /// listens already stored are recognised and skipped.
    Import {
        /// listenbrainz | lastfm | maloja | spotify
        #[arg(value_parser = parse_import_source)]
        format: ImportFormat,
        user: String,
        /// Export files (a Spotify download folder is read whole).
        #[arg(required = true)]
        paths: Vec<PathBuf>,
    },
}

#[derive(Debug, clap::Args)]
struct ServeArgs {
    /// The library root (absolute).
    #[arg(long, env = "CHORUS_LIBRARY")]
    root: PathBuf,
    /// Address to listen on.
    #[arg(long, env = "CHORUS_LISTEN", default_value = "127.0.0.1:4533")]
    listen: std::net::SocketAddr,
    /// Scan the library before serving.
    #[arg(long)]
    scan: bool,
    /// Where stream transcodes are cached (default: `transcode-cache/` next to the database).
    #[arg(long, env = "CHORUS_TRANSCODE_CACHE")]
    transcode_cache: Option<PathBuf>,
    /// Transcode cache budget in MiB (least recently used entries are evicted).
    #[arg(long, env = "CHORUS_TRANSCODE_CACHE_MIB", default_value_t = 2048)]
    transcode_cache_mib: u64,
    /// Where cover art copies and thumbnails are cached (default: `art-cache/` next to the
    /// database; never inside the library).
    #[arg(long, env = "CHORUS_ART_CACHE")]
    art_cache: Option<PathBuf>,
    /// Art cache budget in MiB (least recently used entries are evicted).
    #[arg(long, env = "CHORUS_ART_CACHE_MIB", default_value_t = 512)]
    art_cache_mib: u64,
    /// The ffmpeg binary.
    #[arg(long, env = "CHORUS_FFMPEG", default_value = "ffmpeg")]
    ffmpeg: PathBuf,
    #[command(flatten)]
    loudness: chorus_server::loudness::LoudnessArgs,
    #[command(flatten)]
    hearing: chorus_server::hearing::HearingArgs,
    #[command(flatten)]
    web: chorus_server::web_ui::WebArgs,
    #[command(flatten)]
    oidc: OidcArgs,
    /// Plain-HTTP development only: session cookies without `Secure`/`__Host-`.
    #[arg(long)]
    insecure_cookies: bool,
    /// Deployment mode: local | oidc | oidc-gated | proxy-header (docs/design/AUTH.md
    /// §Deployment modes). The OIDC modes need --oidc-issuer; proxy-header needs --trusted-proxy.
    #[arg(long, env = "CHORUS_AUTH_MODE", default_value = "local", value_parser = parse_auth_mode)]
    auth_mode: AuthMode,
    /// proxy-header only: address of the proxy allowed to send `Remote-User` (repeatable).
    #[arg(long = "trusted-proxy", env = "CHORUS_TRUSTED_PROXIES", value_delimiter = ',')]
    trusted_proxies: Vec<std::net::IpAddr>,
    /// proxy-header only: members of this `Remote-Groups` group are admins.
    #[arg(long, env = "CHORUS_PROXY_ADMIN_GROUP")]
    proxy_admin_group: Option<String>,
    /// Any mode: address of a reverse proxy whose `X-Forwarded-For` names the client (repeatable),
    /// for the pairing and password-login limits and the approval page. In proxy-header the
    /// --trusted-proxy addresses count too (docs/design/AUTH.md §"Client address").
    #[arg(long = "forwarded-for-from", env = "CHORUS_FORWARDED_FOR_FROM", value_delimiter = ',')]
    forwarded_for_from: Vec<std::net::IpAddr>,
    /// Seconds between outbox passes (listens due for ListenBrainz/Last.fm); a new listen also
    /// starts a pass at once. A first-start seed: after that an admin edits it over
    /// `/api/admin/settings` and the database wins (docs/design/SETTINGS.md).
    #[arg(long, env = "CHORUS_OUTBOX_INTERVAL_SECS", default_value_t = 30)]
    outbox_interval_secs: u64,
    /// Seconds between playlist file syncs (`Playlists/<owner>/`, both ways); 0 turns the mirror
    /// off (a read-only library). A first-start seed, like --outbox-interval-secs.
    #[arg(long, env = "CHORUS_PLAYLIST_SYNC_SECS", default_value_t = 60)]
    playlist_sync_secs: u64,
    /// Read-only library mode: chorus writes nothing under a library directory (no playlist
    /// files); scans and playlist imports still read. Sets the `library_read_only` setting at
    /// every start (journaled); without the flag the stored setting stands
    /// (docs/design/SETTINGS.md §Read-only library).
    #[arg(long, env = "CHORUS_READ_ONLY_LIBRARY")]
    read_only_library: bool,
    #[command(flatten)]
    lrclib: LrclibArgs,
    #[command(flatten)]
    discover: chorus_server::discover::DiscoverArgs,
}

/// OpenID Connect login (`--auth-mode oidc` and `oidc-gated`).
#[derive(Debug, clap::Args)]
struct OidcArgs {
    /// The IdP's issuer URL (discovery at `<issuer>/.well-known/openid-configuration`).
    #[arg(long, env = "CHORUS_OIDC_ISSUER")]
    oidc_issuer: Option<String>,
    #[arg(long, env = "CHORUS_OIDC_CLIENT_ID", default_value = "chorus")]
    oidc_client_id: String,
    /// File holding the client secret (one line). Omit for a public client.
    #[arg(long, env = "CHORUS_OIDC_CLIENT_SECRET_FILE")]
    oidc_client_secret_file: Option<PathBuf>,
    /// chorus's public base URL; the callback is `<url>/auth/oidc/callback`.
    #[arg(long, env = "CHORUS_PUBLIC_URL", default_value = "http://127.0.0.1:4533")]
    public_url: String,
    /// Only members of this IdP group may log in.
    #[arg(long, env = "CHORUS_OIDC_ALLOWED_GROUP")]
    oidc_allowed_group: Option<String>,
    /// Members of this IdP group are chorus admins.
    #[arg(long, env = "CHORUS_OIDC_ADMIN_GROUP")]
    oidc_admin_group: Option<String>,
    /// Link a first OIDC login to an existing account with the same `preferred_username` (once
    /// per account). Off: a login whose name is taken is refused.
    #[arg(long, env = "CHORUS_OIDC_LINK_EXISTING")]
    oidc_link_existing: bool,
    /// The public client the TUI runs the IdP device flow as; its ID tokens are exchanged for
    /// device keys at `/api/auth/oidc/device-exchange` (docs/design/AUTH.md §"IdP device flow").
    #[arg(long, env = "CHORUS_OIDC_DEVICE_CLIENT_ID", default_value = chorus_auth::device_flow::DEFAULT_DEVICE_CLIENT_ID)]
    oidc_device_client_id: String,
}

impl OidcArgs {
    /// The browser login and the IdP device flow (an OIDC mode needs both). Both are found at
    /// the IdP at first use and retried in the background, so chorus starts while the IdP is
    /// down; only a bad setting (no issuer, an unreadable secret file) stops it here.
    fn at_idp(self) -> anyhow::Result<(Arc<AtIdp<Oidc>>, IdpDevice)> {
        let issuer = self.oidc_issuer.context("an OIDC mode needs --oidc-issuer")?;
        let secret = self.oidc_client_secret_file.as_deref().map(read_secret).transpose()?;
        let redirect = format!("{}/auth/oidc/callback", self.public_url.trim_end_matches('/'));
        let policy = OidcPolicy {
            allowed_group: self.oidc_allowed_group,
            admin_group: self.oidc_admin_group,
            link_existing: self.oidc_link_existing,
        };
        let tokens = {
            let (issuer, client) = (issuer.clone(), self.oidc_device_client_id.clone());
            Arc::new(AtIdp::new("the device flow's keys", move || {
                let (issuer, client) = (issuer.clone(), client.clone());
                async move { DeviceTokens::discover(&issuer, &client).await }
            }))
        };
        tokens.keep_trying();
        let device = IdpDevice {
            issuer: issuer.clone(),
            client_id: self.oidc_device_client_id.clone(),
            tokens,
            policy: policy.clone(),
        };
        let client_id = self.oidc_client_id;
        let oidc = Arc::new(AtIdp::new("the OIDC login", move || {
            let (issuer, client_id, secret, redirect, policy) =
                (issuer.clone(), client_id.clone(), secret.clone(), redirect.clone(), policy.clone());
            async move { Oidc::discover(&issuer, &client_id, secret, &redirect, policy).await }
        }));
        oidc.keep_trying();
        Ok((oidc, device))
    }
}

/// A path next to the database file (caches and spools live with the data, not in `/tmp`).
fn beside_db(db: &std::path::Path, name: &str) -> std::path::PathBuf {
    db.parent().unwrap_or_else(|| std::path::Path::new(".")).join(name)
}

/// Whose `X-Forwarded-For` is believed: the listed peers plus the trusted proxies (a proxy trusted
/// to vouch for a person is trusted to report the client's address too; `validate` allowed
/// --trusted-proxy in proxy-header only).
fn forwarded_for(
    from: Vec<std::net::IpAddr>,
    trusted_proxies: &[std::net::IpAddr],
) -> anyhow::Result<chorus_api::client_addr::ForwardedFor> {
    let forwarded_for =
        chorus_api::client_addr::ForwardedFor::new(from.into_iter().chain(trusted_proxies.iter().copied()))
            .map_err(|e| anyhow::anyhow!("--forwarded-for-from: {e}"))?;
    if !forwarded_for.proxies().is_empty() {
        tracing::info!(proxies = ?forwarded_for.proxies(), "X-Forwarded-For is read from these peers only");
    }
    Ok(forwarded_for)
}

/// The transcode and art caches, each a directory with a budget in MiB.
fn open_caches(
    ffmpeg: PathBuf,
    (transcode, transcode_mib): (&std::path::Path, u64),
    (art, art_mib): (&std::path::Path, u64),
) -> anyhow::Result<(Transcoder, chorus_services::art::ArtCache)> {
    let transcoder = Transcoder::new(ffmpeg, transcode, transcode_mib * 1024 * 1024)
        .with_context(|| format!("preparing the transcode cache {}", transcode.display()))?;
    let art_cache = chorus_services::art::ArtCache::new(art, art_mib * 1024 * 1024)
        .with_context(|| format!("preparing the art cache {}", art.display()))?;
    Ok((transcoder, art_cache))
}

/// With a read-only library, none of chorus's own files (`ours`) may lie inside it.
async fn check_read_only(
    store: &Store,
    settings: &tokio::sync::watch::Sender<chorus_domain::settings::ServerSettings>,
    ours: &[&std::path::Path],
) -> anyhow::Result<()> {
    if settings.borrow().library_writes.is_read_only() {
        let ours: Vec<_> = ours.iter().map(|p| (*p).to_owned()).collect();
        chorus_server::outside_library(store, &ours).await?;
    }
    Ok(())
}

/// `chorusd serve`: wire the store, auth, transcoder and adapters, then listen until stopped.
async fn serve(
    store: &Store,
    db: &std::path::Path,
    server_key: Option<&std::path::Path>,
    sink_config: Arc<sinks::SinkConfig>,
    musicbrainz: &MusicBrainzArgs,
    sources: &chorus_server::metadata::SourceArgs,
    args: ServeArgs,
) -> anyhow::Result<()> {
    let ServeArgs {
        root,
        listen,
        scan,
        transcode_cache,
        transcode_cache_mib,
        art_cache,
        art_cache_mib,
        ffmpeg,
        loudness,
        hearing,
        web,
        oidc,
        insecure_cookies,
        auth_mode,
        trusted_proxies,
        proxy_admin_group,
        forwarded_for_from,
        outbox_interval_secs,
        playlist_sync_secs,
        read_only_library,
        lrclib,
        discover,
    } = args;
    let public_origin = check_flags(auth_mode, &oidc, &trusted_proxies, insecure_cookies, listen)?;
    // A dual-stack listener reports IPv4 peers as ::ffff:a.b.c.d; both sides are compared canonical.
    let trusted_proxies: Vec<_> = trusted_proxies.into_iter().map(|ip| ip.to_canonical()).collect();
    let forwarded_for = forwarded_for(forwarded_for_from, &trusted_proxies)?;
    let root = LibRoot::new(root).context("the library root must be an absolute path")?;
    seed_root(store, &root).await?;
    // Settings before the scan: the scan's playlist import and read-only mode read them.
    let settings = seed_settings(store, outbox_interval_secs, playlist_sync_secs, read_only_library).await?;
    let cache = transcode_cache.unwrap_or_else(|| beside_db(db, "transcode-cache"));
    let art_dir = art_cache.unwrap_or_else(|| beside_db(db, "art-cache"));
    let key_file = key_path(db, server_key);
    check_read_only(store, &settings, &[db, &key_file, &cache, &art_dir, &beside_db(db, "import-spool")]).await?;
    let ears = hearing.ears(&ffmpeg);
    if scan {
        scan_dirs_and_relink(store, &ears).await?;
    }
    let warm_ms = store.warm().await?;
    tracing::info!(warm_ms, "store warmed up");
    let auth = Authenticator { store: store.clone(), key: ServerKey::load_or_create(&key_file)? };
    let measuring = loudness.measuring(store, &ffmpeg);
    let (transcoder, art) = open_caches(ffmpeg, (&cache, transcode_cache_mib), (&art_dir, art_cache_mib))?;
    // Builds its first index in the background: serving does not wait for it.
    let search = chorus_services::search::Search::start(store.clone());
    // One scrobble service for every ingress: "now playing" is shared between them.
    let scrobbles = chorus_services::scrobble::Scrobbles::new(store.clone());
    // LRCLIB: one client for the background sweep and the API's on-demand lookups (G-220).
    let lrclib_client = lrclib.client()?;
    // Stream providers over the supervised extractor sidecar (DISCOVERY.md §2); off, with the
    // reason logged, when no extractor environment is found.
    let discover = chorus_server::discover::build(&discover, db, store)?;
    let media = (transcoder.clone(), art.clone(), discover.clone());
    // One scan at a time, whoever asks: the native API and Subsonic share the handle.
    let scans = chorus_services::scans::Scans::with_ears(store.clone(), ears.clone());
    let state = Arc::new(SubsonicState::new(
        store.clone(),
        search.clone(),
        root.clone(),
        auth,
        media,
        scrobbles.clone(),
        scans.clone(),
    ));
    // One set of sources for the sweeps and the API's on-demand reads: one rate limit.
    let mb_client = musicbrainz.client()?;
    let metadata = sources.all(store, mb_client.clone(), &musicbrainz.agent(), art.clone(), &ears).await?;
    let public_url = oidc.public_url.clone();
    let (deployment, idp_device) = deployment(auth_mode, oidc, trusted_proxies, proxy_admin_group)?;
    tracing::info!(mode = %auth_mode, logins = ?auth_mode.login_methods(), "auth mode");
    let lyrics = chorus_server::lyrics::OnDemand { store: store.clone(), lookup: lrclib_client.clone() };
    let api = Arc::new(ApiState {
        store: store.clone(),
        search,
        scans,
        root,
        transcoder,
        art: art.clone(),
        // The same key file, loaded again: `ServerKey` is deliberately not `Clone`.
        key: ServerKey::load_or_create(&key_file)?,
        deployment,
        connect: chorus_services::connect::Hub::new(),
        secure_cookies: !insecure_cookies,
        public_origin,
        logouts: tokio::sync::watch::Sender::new(0),
        device_login: DeviceLogin::new(Some(public_url), idp_device),
        scrobbles: scrobbles.clone(),
        forwarded_for,
        ports: chorus_server::api_ports::ports(&sink_config, &scrobbles, beside_db(db, "import-spool"))
            .with_lyrics(Arc::new(lyrics))
            .with_metadata(metadata.clone()),
        server_settings: settings.clone(),
        discover: discover.clone(),
    });
    let sealer = chorus_auth::seal::Sealer::for_sinks(&ServerKey::load_or_create(&key_file)?);
    let lrclib_sweep = lrclib_client.map(|c| (c, secs(lrclib.lrclib_sweep_secs)));
    let discovering = chorus_server::discover::background(&api, db, metadata.clone(), &key_file)?;
    let mut sweeps = metadata_sweeps(&scrobbles, mb_client, metadata, musicbrainz, sources);
    sweeps.extend(discovering.into_iter().chain(measuring).chain(hearing.sweep(store, &ears)));
    let background = Background::start(store, &scrobbles, sealer, &sink_config, &settings, sweeps, lrclib_sweep);
    // Listen imports a restart interrupted continue in the background (G-002).
    chorus_api::imports::resume(&api).await;
    let lb = Arc::new(chorus_lb::LbState { scrobbles });
    let app = chorus_subsonic::router(state).merge(chorus_api::router(api)).merge(chorus_lb::router(lb));
    let served = listen_until_stopped(web.over(app)?, listen).await;
    // Whatever ended the server, stop the background tasks too.
    background.stop().await;
    served
}

/// Refuse flags that contradict each other; the public origin `--public-url` names.
fn check_flags(
    auth_mode: AuthMode,
    oidc: &OidcArgs,
    trusted_proxies: &[std::net::IpAddr],
    insecure_cookies: bool,
    listen: std::net::SocketAddr,
) -> anyhow::Result<String> {
    chorus_api::mode::validate(auth_mode, oidc.oidc_issuer.is_some(), trusted_proxies).map_err(anyhow::Error::msg)?;
    // Plain cookies are for development on this machine only: refused anywhere else.
    anyhow::ensure!(
        !insecure_cookies || listen.ip().to_canonical().is_loopback(),
        "--insecure-cookies is only allowed when listening on loopback (127.0.0.1 or ::1), not {listen}"
    );
    chorus_api::origin_of(&oidc.public_url)
        .with_context(|| format!("--public-url {} must be an http(s) URL", oidc.public_url))
}

/// The sweeps that ask the metadata sources, each only when its source is on.
fn metadata_sweeps(
    scrobbles: &chorus_services::scrobble::Scrobbles,
    mb_client: Option<Arc<chorus_metadata_sources::musicbrainz::MusicBrainz>>,
    metadata: chorus_services::metadata::Metadata,
    musicbrainz: &MusicBrainzArgs,
    sources: &chorus_server::metadata::SourceArgs,
) -> Vec<Sweeping> {
    let (every, catalogue) = (secs(musicbrainz.musicbrainz_sweep_secs), sources.catalogue.is_some());
    let mut sweeps = Vec::new();
    if let Some(client) = mb_client {
        // The listen resolver and the release matching, both on MusicBrainz's one client: they
        // send listen texts and album titles out (off with --musicbrainz false).
        sweeps.push(chorus_server::musicbrainz::resolving(scrobbles, MbLookup(client), every));
        sweeps.push(chorus_server::metadata::matching(metadata.clone(), every));
    }
    if metadata.gathers() {
        sweeps.push(chorus_server::metadata::gathering(metadata.clone(), every));
    }
    if catalogue {
        sweeps.push(chorus_server::metadata::linking(metadata.clone(), every));
    }
    if metadata.on().contains(&chorus_metadata::model::Source::ListenBrainz) {
        sweeps.push(chorus_server::metadata::relating(metadata, every));
    }
    sweeps
}

/// Answer HTTP on `listen` until a shutdown signal.
async fn listen_until_stopped(app: axum::Router, listen: std::net::SocketAddr) -> anyhow::Result<()> {
    // The span records the method and *path* only: Subsonic puts credentials in the query
    // string (p=, t=, s=, apiKey=), so the URI must never reach a log, at any level.
    let trace = TraceLayer::new_for_http().make_span_with(|req: &axum::http::Request<axum::body::Body>| {
        tracing::info_span!("http", method = %req.method(), path = %req.uri().path())
    });
    let listener = tokio::net::TcpListener::bind(listen).await.with_context(|| format!("binding {listen}"))?;
    tracing::info!(
        %listen,
        "serving OpenSubsonic on /rest, the native API on /api, logins on /auth, ListenBrainz on /1 and Last.fm on /2.0"
    );
    // Connect info gives handlers the TCP peer (the gate trusts only its proxy's address).
    let svc = app.layer(trace).into_make_service_with_connect_info::<std::net::SocketAddr>();
    axum::serve(listener, svc).with_graceful_shutdown(shutdown()).await?;
    Ok(())
}

/// The server settings in force: the command line's values seed keys never stored; stored
/// values win (docs/design/SETTINGS.md). Logged, so a flag that no longer applies is visible.
async fn seed_settings(
    store: &Store,
    outbox_interval_secs: u64,
    playlist_sync_secs: u64,
    read_only_library: bool,
) -> anyhow::Result<tokio::sync::watch::Sender<chorus_domain::settings::ServerSettings>> {
    use chorus_domain::settings::{ServerSettingKey, ServerSettings, SettingLock, SettingValue};
    let seed = ServerSettings {
        outbox_interval_secs: u32::try_from(outbox_interval_secs).context("--outbox-interval-secs is too large")?,
        playlist_sync_secs: u32::try_from(playlist_sync_secs).context("--playlist-sync-secs is too large")?,
        // No flag: set over the API or `chorusd settings set playlist_dir`.
        playlist_dir: None,
        ..ServerSettings::default()
    };
    if let Some(why) = seed.invalid() {
        anyhow::bail!("{why}");
    }
    let mut tx = store.write().await?;
    let mut now = tx.seed_server_settings(&seed).await?;
    // Unlike the seeds, the read-only flag is forced at every start: a safety switch that a
    // stored "writable" could silently override would be no switch. It also locks the setting
    // until a start without the flag (owner, session 012): the API, `chorusd settings set` and
    // undo refuse to turn it off. A start without the flag lifts every lock.
    let mut locks = Vec::new();
    if read_only_library {
        if !now.library_writes.is_read_only() {
            let flag = SettingValue::Flag(true);
            now = tx.set_server_setting(ServerSettingKey::LibraryReadOnly, flag, &chorus_store::Actor::Auto).await?.0;
            tracing::info!("--read-only-library: library_read_only set");
        }
        locks.push(SettingLock::ReadOnlyLibraryFlag);
    }
    tx.set_server_setting_locks(&locks).await?;
    if !locks.is_empty() {
        tracing::info!(?locks, "settings locked by the command line until a start without these flags");
    }
    tx.commit().await?;
    if now == seed {
        tracing::info!(?now, "server settings");
    } else {
        tracing::info!(?now, flags = ?seed, "server settings come from the database (edit them at /api/admin/settings)");
    }
    Ok(tokio::sync::watch::Sender::new(now))
}

/// A whole number of seconds, at least one.
fn secs(n: u64) -> Duration {
    Duration::from_secs(n.max(1))
}

/// What runs beside the server, stopped with it.
struct Background {
    housekeeping: chorus_server::housekeeping::Housekeeping,
    forwarding: sinks::Forwarding,
    mirroring: Mirroring,
    /// The metadata and loudness sweeps.
    sweeps: Vec<Sweeping>,
    lyrics: Option<FetchingLyrics>,
}

impl Background {
    fn start(
        store: &Store,
        scrobbles: &chorus_services::scrobble::Scrobbles,
        sealer: chorus_auth::seal::Sealer,
        sink_config: &Arc<sinks::SinkConfig>,
        settings: &tokio::sync::watch::Sender<chorus_domain::settings::ServerSettings>,
        sweeps: Vec<Sweeping>,
        // LRCLIB's client (shared with on-demand lookups) and the sweep's period; `None`: off.
        lrclib_sweep: Option<(Arc<chorus_server::lyrics::LrclibLookup>, std::time::Duration)>,
    ) -> Self {
        Self {
            // Expired sessions and the playlist-entry re-match, hourly.
            housekeeping: chorus_server::housekeeping::Housekeeping::start(store.clone()),
            // Forwarding to each user's ListenBrainz/Last.fm accounts, stopped with the server.
            forwarding: sinks::Forwarding::start(scrobbles, sealer, sink_config, settings.subscribe()),
            // The playlist file mirror (after the startup scan, so new library files are matched
            // first); paused while its period is 0.
            mirroring: Mirroring::start(store.clone(), settings.subscribe()),
            sweeps,
            // Lyrics from LRCLIB for songs the files have none for: on unless --lrclib false.
            // The same client as on-demand lookups, so both share its pacing.
            lyrics: lrclib_sweep.map(|(c, every)| FetchingLyrics::start(store.clone(), c, every)),
        }
    }

    async fn stop(self) {
        self.housekeeping.stop().await;
        self.forwarding.stop().await;
        self.mirroring.stop().await;
        for sweep in self.sweeps {
            sweep.stop().await;
        }
        if let Some(l) = self.lyrics {
            l.stop().await;
        }
    }
}

/// `chorusd import`'s format, by its wire name.
fn parse_import_source(s: &str) -> Result<ImportFormat, String> {
    ImportFormat::parse(s).ok_or_else(|| {
        let all: Vec<_> = ImportFormat::ALL.iter().map(|m| m.as_str()).collect();
        format!("unknown format `{s}`; use one of {}", all.join(", "))
    })
}

/// The deployment for `mode`. The IdP device flow exists in the OIDC modes only; pairing works
/// in every mode.
fn deployment(
    mode: AuthMode,
    oidc: OidcArgs,
    trusted_proxies: Vec<std::net::IpAddr>,
    admin_group: Option<String>,
) -> anyhow::Result<(Deployment, Option<IdpDevice>)> {
    Ok(match mode {
        AuthMode::Local => (Deployment::local(), None),
        AuthMode::Oidc => {
            let (o, d) = oidc.at_idp()?;
            (Deployment::Oidc(o), Some(d))
        }
        AuthMode::OidcGated => {
            let (o, d) = oidc.at_idp()?;
            (Deployment::OidcGated(o), Some(d))
        }
        AuthMode::ProxyHeader => (Deployment::ProxyHeader(ProxyTrust { trusted_proxies, admin_group }), None),
    })
}

/// `--auth-mode`, by its wire name.
fn parse_auth_mode(s: &str) -> Result<AuthMode, String> {
    AuthMode::parse(s).ok_or_else(|| {
        let all: Vec<_> = AuthMode::ALL.iter().map(|m| m.as_str()).collect();
        format!("unknown auth mode `{s}`; use one of {}", all.join(", "))
    })
}

#[derive(Debug, Subcommand)]
enum UserCmd {
    /// Create a user.
    Add {
        name: String,
        #[arg(long)]
        admin: bool,
    },
    /// Set a user's password (for `--auth-mode local`): prompted twice without echo, or read
    /// from the first line of stdin with `--password-stdin`.
    Passwd {
        name: String,
        #[arg(long)]
        password_stdin: bool,
    },
    /// Log a user out everywhere: delete every browser session and invalidate the URLs signed
    /// for them. Devices keep working (revoke those with `chorusd device revoke`). A running
    /// server notices within a minute (open sockets re-check on their next timer).
    Logout { name: String },
    /// Disable a user: every sign-in is refused, their sessions end and their devices are
    /// revoked. Nothing of their data is deleted. Never the last enabled admin.
    Disable { name: String },
    /// Enable a disabled user again (their devices stay revoked: register or pair new ones).
    Enable { name: String },
    /// List users.
    List,
    /// Make a user an admin, or (`--off`) no longer one. Never the last enabled admin.
    Admin {
        name: String,
        #[arg(long)]
        off: bool,
    },
    /// Grant a user the `curate` scope (review inbox, merges, edits), or (`--off`) take it back.
    /// Admins curate regardless.
    Curate {
        name: String,
        #[arg(long)]
        off: bool,
    },
}

#[derive(Debug, Subcommand)]
enum DeviceCmd {
    /// Register a device; prints its API key (shown once) and, for Subsonic apps, its app password.
    Add {
        #[arg(long, default_value = "owner")]
        user: String,
        /// A name you'll recognise in the list ("Symfonium on the phone").
        #[arg(long)]
        name: String,
        /// chorus_app | subsonic_app | scrobbler | capture
        #[arg(long, default_value = "subsonic_app")]
        kind: String,
    },
    /// List devices.
    List,
    /// Print a device's app password again (it is derived, not stored). `id`: the device's id
    /// as `device list` prints it, or any unique start of it.
    Password { id: String },
    /// Revoke a device: its keys, app password and signed URLs stop working at once.
    Revoke { id: String },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();
    let cli = Cli::parse();
    let store = Store::open(&cli.db, &StoreOptions::default())
        .await
        .with_context(|| format!("opening the database {}", cli.db.display()))?;
    match cli.cmd {
        Cmd::Scan { root } => {
            let root = LibRoot::new(root).context("the library root must be an absolute path")?;
            scan_and_relink(&store, root).await?;
            print_stats(&store).await?;
        }
        cmd @ (Cmd::Stats | Cmd::Settings { .. } | Cmd::Jobs | Cmd::ShuffleMetrics(_)) => {
            report_cmd(&store, cmd).await?;
        }
        Cmd::Extract { discover, cmd } => chorus_server::discover::extract_cmd(&discover, &cli.db, &store, cmd).await?,
        Cmd::Dir { cmd } => chorus_server::admin_cmd::dirs(&store, cmd).await?,
        Cmd::User { cmd } => user_cmd(&store, cmd).await?,
        Cmd::Device { cmd } => device_cmd(&store, &key_path(&cli.db, cli.server_key.as_deref()), cmd).await?,
        Cmd::Sink { cmd } => {
            let key = ServerKey::load_or_create(&key_path(&cli.db, cli.server_key.as_deref()))?;
            chorus_server::sink_cmd::run(&store, &key, &cli.sinks.resolve()?, cmd).await?;
        }
        Cmd::Import { format, user, paths } => import_cmd(&store, format, &user, &paths).await?,
        Cmd::Listens { cmd } => chorus_server::listens_cmd::run(&store, &cli.musicbrainz, cmd).await?,
        Cmd::Metadata { cmd } => {
            let art = beside_db(&cli.db, "art-cache");
            chorus_server::metadata::run(&store, &cli.musicbrainz, &cli.metadata, &art, cmd).await?;
        }
        Cmd::Playlist { root, cmd } => {
            let root = root.context("--root (or CHORUS_LIBRARY) is required")?;
            let root = LibRoot::new(root).context("the library root must be an absolute path")?;
            chorus_server::playlists::run(&store, root.as_path(), cmd).await?;
        }
        Cmd::Serve(args) => {
            let sinks = Arc::new(cli.sinks.resolve()?);
            serve(&store, &cli.db, cli.server_key.as_deref(), sinks, &cli.musicbrainz, &cli.metadata, *args).await?;
        }
    }
    store.close().await;
    Ok(())
}

/// The commands that read the server's state and print it (the settings' changes are journaled
/// edits of the same table), kept out of `main`'s dispatch.
async fn report_cmd(store: &Store, cmd: Cmd) -> anyhow::Result<()> {
    match cmd {
        Cmd::Stats => print_stats(store).await,
        Cmd::Settings { cmd } => chorus_server::admin_cmd::settings(store, cmd).await,
        Cmd::Jobs => chorus_server::admin_cmd::jobs(store).await,
        Cmd::ShuffleMetrics(args) => chorus_server::shuffle_cmd::run(store, &args).await,
        _ => anyhow::bail!("not a report command"),
    }
}

async fn import_cmd(store: &Store, format: ImportFormat, user: &str, paths: &[PathBuf]) -> anyhow::Result<()> {
    let id = store.user_by_name(user).await?.with_context(|| format!("no user `{user}`"))?.id;
    let scrobbles = chorus_services::scrobble::Scrobbles::new(store.clone());
    let (mut stored, mut known) = (0, 0);
    for path in paths {
        for file in import::files_for(format, path)? {
            let r = import::import_file(&scrobbles, id, format, &file).await.with_context(|| {
                format!("importing {} (listens before the error are kept; run again to finish)", file.display())
            })?;
            import::print_report(&r);
            (stored, known) = (stored + r.inserted, known + r.duplicates);
        }
    }
    println!("{user}: {stored} listens imported, {known} already there (imports are never forwarded)");
    Ok(())
}

fn key_path(db: &std::path::Path, explicit: Option<&std::path::Path>) -> PathBuf {
    explicit.map_or_else(|| db.parent().unwrap_or_else(|| std::path::Path::new(".")).join("server.key"), PathBuf::from)
}

async fn user_cmd(store: &Store, cmd: UserCmd) -> anyhow::Result<()> {
    match cmd {
        UserCmd::Add { name, admin } => {
            let name = chorus_domain::user::UserName::parse(&name)?;
            let mut tx = store.write().await?;
            let id = tx.create_user(&name, admin).await.with_context(|| format!("creating user `{name}`"))?;
            tx.commit().await?;
            let uid = store.user_by_id(id).await?.with_context(|| format!("user `{name}` vanished"))?.uid;
            println!("user {name} created ({uid})");
        }
        UserCmd::Passwd { name, password_stdin } => {
            let user = store.user_by_name(&name).await?.with_context(|| format!("no user `{name}`"))?;
            let password = read_new_password(password_stdin)?;
            let phc = hash_password(password.expose())?;
            let mut tx = store.write().await?;
            tx.set_password_hash(user.id, Some(&phc)).await?;
            tx.commit().await?;
            println!("password set for {name} (used only with --auth-mode local)");
        }
        UserCmd::Logout { name } => {
            let user = store.user_by_name(&name).await?.with_context(|| format!("no user `{name}`"))?;
            let mut tx = store.write().await?;
            let n = tx.logout_user(user.id).await?.with_context(|| format!("user `{name}` vanished"))?;
            tx.commit().await?;
            println!("{name} logged out everywhere: {n} session(s) ended, session-signed URLs invalidated");
        }
        UserCmd::Disable { name } => set_disabled(store, &name, true).await?,
        UserCmd::Enable { name } => set_disabled(store, &name, false).await?,
        UserCmd::Admin { name, off } => {
            let user = store.user_by_name(&name).await?.with_context(|| format!("no user `{name}`"))?;
            let mut tx = store.write().await?;
            tx.change_admin(user.id, !off).await?;
            tx.commit().await?;
            println!("{name} is {}", if off { "no longer an admin" } else { "an admin" });
        }
        UserCmd::Curate { name, off } => {
            let user = store.user_by_name(&name).await?.with_context(|| format!("no user `{name}`"))?;
            let mut tx = store.write().await?;
            tx.set_curator(user.id, !off).await?;
            tx.commit().await?;
            println!("{name} {} curate", if off { "may no longer" } else { "may" });
        }
        UserCmd::List => {
            for u in store.users().await? {
                let role = if u.user.is_admin { "admin" } else { "user" };
                let state = if u.user.disabled { "disabled" } else { "enabled" };
                println!("{}  {:<16} {:<5} {:<8} {} device(s)", u.user.uid, u.user.name, role, state, u.live_devices);
            }
        }
    }
    Ok(())
}

/// `chorusd user disable|enable`: the same store call as `PUT /api/admin/users/{user}/disabled`.
async fn set_disabled(store: &Store, name: &str, disabled: bool) -> anyhow::Result<()> {
    let user = store.user_by_name(name).await?.with_context(|| format!("no user `{name}`"))?;
    let mut tx = store.write().await?;
    let done = tx.set_disabled(user.id, disabled).await?.with_context(|| format!("user `{name}` vanished"))?;
    tx.commit().await?;
    if disabled {
        println!("{name} disabled: {} session(s) ended, {} device(s) revoked; data kept", done.sessions, done.devices);
    } else {
        println!("{name} enabled again (devices stay revoked: register or pair new ones)");
    }
    Ok(())
}

/// A device named on the command line by its uuid, or any unique start of it (as `device list`
/// prints them): the CLI names devices the way the API does, never by row id.
async fn device_named(store: &Store, prefix: &str) -> anyhow::Result<chorus_store::DeviceRow> {
    let p = prefix.trim().to_ascii_lowercase();
    anyhow::ensure!(p.len() >= 4, "give at least 4 characters of the device id");
    let mut hits = store.devices().await?.into_iter().filter(|d| d.uid.to_string().starts_with(&p));
    let d = hits.next().with_context(|| format!("no device {prefix}"))?;
    anyhow::ensure!(hits.next().is_none(), "`{prefix}` matches several devices; give more of the id");
    Ok(d)
}

/// A new password from the terminal (twice, no echo) or stdin's first line. Never logged.
fn read_new_password(from_stdin: bool) -> anyhow::Result<Secret<String>> {
    if from_stdin {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).context("reading the password from stdin")?;
        return Ok(Secret::new(line.trim_end_matches(['\r', '\n']).to_owned()));
    }
    let first = Secret::new(rpassword::prompt_password("new password: ").context("reading the password")?);
    let again = Secret::new(rpassword::prompt_password("again: ").context("reading the password")?);
    anyhow::ensure!(first.expose() == again.expose(), "the passwords differ; nothing changed");
    Ok(first)
}

async fn device_cmd(store: &Store, key_path: &std::path::Path, cmd: DeviceCmd) -> anyhow::Result<()> {
    let key = ServerKey::load_or_create(key_path)?;
    match cmd {
        DeviceCmd::Add { user, name, kind } => {
            let kind = DeviceKind::parse(&kind).with_context(|| {
                let all: Vec<_> = DeviceKind::ALL.iter().map(|k| k.as_str()).collect();
                format!("unknown device kind `{kind}`; use one of {}", all.join(", "))
            })?;
            let owner = store
                .user_by_name(&user)
                .await?
                .with_context(|| format!("no user `{user}`; create it first with `chorusd user add {user} --admin`"))?;
            let new = register_device(store, owner.id, &name, kind).await?;
            let (device, api_key) = (new.device, new.api_key);
            println!("device {} `{}` ({}) for {}", device.uid, name, kind, user);
            println!("  scopes:       {}", scope_list(&device));
            // Printed to the terminal of whoever ran the command, once: this is how it is handed over.
            println!("  API key:      {}   (shown once; apps with OpenSubsonic apiKey support)", api_key.expose());
            if device.legacy_login {
                println!(
                    "  app password: {}   (username `{}`; for apps that only know user + password)",
                    app_password(&key, &device).expose(),
                    user
                );
            }
        }
        DeviceCmd::List => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
            for d in store.devices().await? {
                let state = if d.revoked { "revoked" } else { "active" };
                println!(
                    "{}  {:<24} {:<13} {:<8} user {:<10} seen {:<12} {}",
                    d.uid,
                    d.name,
                    d.kind,
                    state,
                    d.user.name,
                    seen_ago(d.last_seen_ms, now),
                    scope_list(&d)
                );
            }
        }
        DeviceCmd::Password { id } => {
            let d = device_named(store, &id).await?;
            anyhow::ensure!(!d.revoked, "device {id} is revoked");
            anyhow::ensure!(d.legacy_login, "device {id} has no app password (legacy login is off for {})", d.kind);
            println!("{}", app_password(&key, &d).expose());
        }
        DeviceCmd::Revoke { id } => {
            let d = device_named(store, &id).await?;
            let mut tx = store.write().await?;
            tx.revoke_device(d.id).await?;
            tx.commit().await?;
            println!("device {} revoked: its API keys, app password and signed URLs no longer work", d.uid);
        }
    }
    Ok(())
}

fn scope_list(d: &chorus_store::DeviceRow) -> String {
    d.scopes.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(",")
}

/// `last_seen_at` as "never", "just now" or "5 min ago"; it is only written once a minute, so
/// anything finer would be false precision.
fn seen_ago(last_seen_ms: Option<i64>, now_ms: i64) -> String {
    let Some(t) = last_seen_ms else { return "never".to_owned() };
    let min = (now_ms - t).max(0) / 60_000;
    match min {
        0 => "just now".to_owned(),
        1..60 => format!("{min} min ago"),
        60..1440 => format!("{} h ago", min / 60),
        _ => format!("{} d ago", min / 1440),
    }
}

/// Stop on Ctrl-C (or SIGTERM from systemd/podman).
async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { () = ctrl_c => {}, () = term => {} }
    tracing::info!("shutting down");
}

async fn print_stats(store: &Store) -> anyhow::Result<()> {
    let c = store.counts().await?;
    println!("artists {}  releases {}  recordings {}  files {}", c.artists, c.releases, c.recordings, c.files);
    for (codec, n) in &c.by_codec {
        println!("  {codec:<8} {n}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::seen_ago;

    #[test]
    fn seen_ago_is_coarse_and_readable() {
        let now = 1_000_000_000_000;
        assert_eq!(seen_ago(None, now), "never");
        assert_eq!(seen_ago(Some(now - 59_999), now), "just now");
        assert_eq!(seen_ago(Some(now + 5_000), now), "just now", "clock skew");
        assert_eq!(seen_ago(Some(now - 5 * 60_000), now), "5 min ago");
        assert_eq!(seen_ago(Some(now - 3 * 3_600_000), now), "3 h ago");
        assert_eq!(seen_ago(Some(now - 2 * 86_400_000), now), "2 d ago");
    }
}
