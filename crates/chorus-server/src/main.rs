//! The chorus server binary (`chorusd`). Wires store, services, jobs, auth and adapters.
//!
//! M1 in progress:
//! * `chorusd scan` indexes a library into a database (read-only on the library);
//! * `chorusd serve` answers OpenSubsonic on `/rest` and Jellyfin on `/jellyfin`, authenticating **devices** (chorus-auth),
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
use chorus_api::mode::AuthMode;
use chorus_api::pairing::DeviceLogin;
use chorus_auth::{Authenticator, ServerKey};
use chorus_domain::listen::ImportFormat;
use chorus_domain::path::LibRoot;
use chorus_server::account_cmd::{self, DeviceCmd, UserCmd};
use chorus_server::housekeeping::open_caches;
use chorus_server::listens_cmd::ListensCmd;
use chorus_server::lyrics::LrclibArgs;
use chorus_server::musicbrainz::{MbLookup, MusicBrainzArgs};
use chorus_server::sink_cmd::SinkCmd;
use chorus_server::sinks::{self, SinkArgs};
use chorus_server::{import, scan_and_relink, scan_dirs_and_relink, seed_root};
use chorus_services::background::Job;
use chorus_store::{Store, StoreOptions};
use chorus_subsonic::SubsonicState;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "chorusd", version, about = "chorus: one self-hosted music system (server)")]
struct Cli {
    /// A file with any of these flags by name (`listen = "0.0.0.0:4533"`); a flag and its environment variable win
    /// over it. Left out: `chorusd.toml` in the current folder, if there is one.
    #[arg(long, env = "CHORUS_CONFIG", global = true)]
    #[expect(dead_code, reason = "read before the other flags are (`config_file::read`)")]
    config: Option<PathBuf>,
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
mod idp;

use idp::{OidcArgs, deployment};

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
    /// The files' own tags: what they hold, writing what the library knows into them, and taking that back. Files
    /// are changed only by `apply` and `undo`.
    Tags(chorus_server::tags_cmd::TagsArgs),
    /// How well the shufflers keep artists and albums apart on this library (read-only; a
    /// developer's measurement, SHUFFLE.md §Measured).
    ShuffleMetrics(chorus_server::shuffle_cmd::ShuffleMetricsArgs),
    /// How the plays of lists, shuffles, radios and suggestions went, for each user (read-only; a developer's
    /// measurement, SCROBBLES.md §Where a play came from). It names no song.
    PlayOrigins(chorus_server::origins_cmd::PlayOriginsArgs),
    /// Import a listening history. Safe to run again:
    /// listens already stored are recognised and skipped.
    Import {
        /// listenbrainz | lastfm | maloja | spotify | youtube_music
        #[arg(value_parser = parse_import_source)]
        format: ImportFormat,
        user: String,
        /// Export files (a Spotify download folder is read whole).
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        /// Send the listens on to the user's scrobble accounts too (never to the service they came
        /// from). Last.fm refuses scrobbles older than about two weeks.
        #[arg(long)]
        forward: bool,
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
    /// Scan the library at the start: in the background, or before serving while the library is empty.
    #[arg(long)]
    scan: bool,
    #[command(flatten)]
    watching: WatchArgs,
    /// Where stream transcodes are cached (default: `transcode-cache/` next to the database).
    #[arg(long, env = "CHORUS_TRANSCODE_CACHE")]
    transcode_cache: Option<PathBuf>,
    /// Transcode cache budget in MiB (least recently used entries are evicted). A first-start seed, like
    /// --outbox-interval-secs.
    #[arg(long, env = "CHORUS_TRANSCODE_CACHE_MIB", default_value_t = 2048)]
    transcode_cache_mib: u32,
    /// Where cover art copies and thumbnails are cached (default: `art-cache/` next to the
    /// database; never inside the library).
    #[arg(long, env = "CHORUS_ART_CACHE")]
    art_cache: Option<PathBuf>,
    /// Art cache budget in MiB (least recently used entries are evicted). A first-start seed, like
    /// --outbox-interval-secs.
    #[arg(long, env = "CHORUS_ART_CACHE_MIB", default_value_t = 512)]
    art_cache_mib: u32,
    /// The ffmpeg binary.
    #[arg(long, env = "CHORUS_FFMPEG", default_value = "ffmpeg")]
    ffmpeg: PathBuf,
    #[command(flatten)]
    loudness: chorus_server::loudness::LoudnessArgs,
    #[command(flatten)]
    hearing: chorus_server::hearing::HearingArgs,
    #[command(flatten)]
    discs: chorus_server::discs::DiscArgs,
    #[command(flatten)]
    web: chorus_server::web_ui::WebArgs,
    #[command(flatten)]
    oidc: OidcArgs,
    /// Plain-HTTP development only: session cookies without `Secure`/`__Host-`.
    #[arg(long)]
    insecure_cookies: bool,
    #[command(flatten)]
    found_by: chorus_server::found_by::FoundByArgs,
    /// Deployment mode: local | oidc | oidc-gated | proxy-header (docs/design/AUTH.md
    /// §Deployment modes). The OIDC modes need --oidc-issuer; proxy-header needs --trusted-proxy.
    #[arg(long, env = "CHORUS_AUTH_MODE", default_value = "local", value_parser = parse_auth_mode)]
    auth_mode: AuthMode,
    /// proxy-header only: address of the proxy allowed to send `Remote-User` (repeatable).
    #[arg(long = "trusted-proxy", env = "CHORUS_TRUSTED_PROXIES", value_delimiter = ',')]
    trusted_proxies: Vec<std::net::IpAddr>,
    #[command(flatten)]
    proxy_groups: idp::ProxyGroups,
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
    /// Seconds between the passes over every playlist file (`Playlists/<owner>/`, both ways); a playlist
    /// that changes is written at once. 0 starts with the `playlist_files` setting off. A first-start
    /// seed, like --outbox-interval-secs.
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

/// The library watcher (`--watch`), its own group like the metadata flags.
#[derive(Debug, clap::Args)]
struct WatchArgs {
    /// Watch the library directories and scan when their files change: a burst becomes one scan
    /// after a quiet moment, and scans never overlap. `--watch false` (or `CHORUS_WATCH=false`)
    /// leaves only the start-up scan and the ones a person asks for.
    #[arg(long, env = "CHORUS_WATCH", default_value_t = true, action = clap::ArgAction::Set)]
    watch: bool,
}

/// A path next to the database file (caches and spools live with the data, not in `/tmp`).
fn beside_db(db: &std::path::Path, name: &str) -> std::path::PathBuf {
    db.parent().unwrap_or_else(|| std::path::Path::new(".")).join(name)
}

/// The trusted proxies, and whose `X-Forwarded-For` is believed: the listed peers plus the trusted proxies (a proxy trusted
/// to vouch for a person is trusted to report the client's address too; `validate` allowed
/// --trusted-proxy in proxy-header only).
fn believed(
    trusted_proxies: Vec<std::net::IpAddr>,
    from: Vec<std::net::IpAddr>,
) -> anyhow::Result<(Vec<std::net::IpAddr>, chorus_api::client_addr::ForwardedFor)> {
    // A dual-stack listener reports IPv4 peers as ::ffff:a.b.c.d; both sides are compared canonical.
    let trusted_proxies: Vec<_> = trusted_proxies.into_iter().map(|ip| ip.to_canonical()).collect();
    let forwarded_for =
        chorus_api::client_addr::ForwardedFor::new(from.into_iter().chain(trusted_proxies.iter().copied()))
            .map_err(|e| anyhow::anyhow!("--forwarded-for-from: {e}"))?;
    if !forwarded_for.proxies().is_empty() {
        tracing::info!(proxies = ?forwarded_for.proxies(), "X-Forwarded-For is read from these peers only");
    }
    Ok((trusted_proxies, forwarded_for))
}

/// What seals the accounts' secrets for the services songs are reported to.
fn sealer(key_file: &std::path::Path) -> anyhow::Result<chorus_auth::seal::Sealer> {
    Ok(chorus_auth::seal::Sealer::for_sinks(&ServerKey::load_or_create(key_file)?))
}

/// The server's scan handle, once what a stopped server was writing into files is settled: a scan
/// reads that log. `scan`: the folders are read at once. The server waits for that only while the library is empty;
/// songs that are known already play meanwhile. The store is warm then.
async fn open_scans(
    store: &Store,
    ears: &chorus_services::hearing::Ears,
    scan: bool,
) -> anyhow::Result<chorus_services::scans::Scans> {
    chorus_services::library_files::ops::recover(store).await.context("closing interrupted tag writes")?;
    let scans = chorus_services::scans::Scans::with_ears(store.clone(), ears.clone());
    if scan && store.counts().await?.files == 0 {
        scan_dirs_and_relink(store, ears).await?;
    } else if scan {
        scans.start()?;
    }
    tracing::info!(warm_ms = store.warm().await?, "store warmed up");
    let kept = store.clone();
    tokio::spawn(async move {
        if let Err(e) = kept.keep_log_short().await {
            tracing::warn!(error = %e, "the database's log is left to whoever saves something");
        }
    });
    Ok(scans)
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

/// One router for every protocol chorus speaks.
fn every_door(subsonic: Arc<SubsonicState>, api: Arc<ApiState>) -> axum::Router {
    let lb = Arc::new(chorus_lb::LbState { scrobbles: api.scrobbles.clone() });
    let jellyfin = chorus_server::jellyfin::router(&api);
    let players = chorus_subsonic::router(subsonic).merge(jellyfin).layer(chorus_server::from_any_page());
    players.merge(chorus_api::router(api)).merge(chorus_lb::router(lb))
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
        watching,
        transcode_cache,
        transcode_cache_mib,
        art_cache,
        art_cache_mib,
        ffmpeg,
        loudness,
        hearing,
        discs,
        web,
        oidc,
        insecure_cookies,
        found_by,
        auth_mode,
        trusted_proxies,
        proxy_groups,
        forwarded_for_from,
        outbox_interval_secs,
        playlist_sync_secs,
        read_only_library,
        lrclib,
        discover,
    } = args;
    let public_origin = check_flags(auth_mode, &oidc, &trusted_proxies, insecure_cookies, listen)?;
    let (trusted_proxies, forwarded_for) = believed(trusted_proxies, forwarded_for_from)?;
    seed_root(store, &LibRoot::new(root).context("the library root must be an absolute path")?).await?;
    // Settings before the scan: the scan's playlist import and read-only mode read them.
    let (waits, mib) = ((outbox_interval_secs, playlist_sync_secs), (transcode_cache_mib, art_cache_mib));
    let settings = seed_settings(store, waits, mib, discover.sites(), read_only_library).await?;
    let cache = transcode_cache.unwrap_or_else(|| beside_db(db, "transcode-cache"));
    let art_dir = art_cache.unwrap_or_else(|| beside_db(db, "art-cache"));
    let (key_file, spool) = (key_path(db, server_key), beside_db(db, "import-spool"));
    check_read_only(store, &settings, &[db, &key_file, &cache, &art_dir, &spool]).await?;
    let ears = hearing.ears(&ffmpeg);
    let scans = open_scans(store, &ears, scan).await?;
    let auth = Authenticator { store: store.clone(), key: ServerKey::load_or_create(&key_file)? };
    let (transcoder, art) = open_caches(ffmpeg.clone(), &cache, &art_dir, settings.subscribe())?;
    // Builds its first index in the background: serving does not wait for it.
    let search = chorus_services::search::Search::start(store.clone());
    // One scrobble service for every ingress: "now playing" is shared between them.
    let scrobbles = chorus_services::scrobble::Scrobbles::new(store.clone());
    // LRCLIB: one client for the background sweep and the API's on-demand lookups (G-220).
    let (lrclib_client, public_url) = (lrclib.client()?, oidc.public_url.clone());
    // Stream providers over the supervised extractor sidecar (DISCOVERY.md §2); off, with the
    // reason logged, when no extractor environment is found.
    let discover = sources.with_shops(chorus_server::discover::build(&discover, db, store, settings.subscribe())?)?;
    let (map, measuring) = (sources.map().await, loudness.measuring(store, &ffmpeg, &discover));
    let media = (transcoder.clone(), art.clone(), discover.clone(), map.clone());
    // One scan at a time, whoever asks: the native API and Subsonic share the handle.
    let state =
        Arc::new(SubsonicState::new(store.clone(), search.clone(), auth, media, scrobbles.clone(), scans.clone()));
    // One set of sources for the sweeps and the API's on-demand reads: one rate limit.
    let mb_client = musicbrainz.client()?;
    let metadata = sources.all(store, mb_client.clone(), &musicbrainz.agent(), (&art, &settings), &ears).await?;
    discover.know_names(Arc::new(metadata.clone()));
    let (deployment, idp_device) = deployment(auth_mode, oidc, trusted_proxies, proxy_groups)?;
    let sign_in_again = idp::follow_groups(store, &deployment, idp_device.as_ref()).await?;
    let (uploads, bandcamp) = chorus_server::bandcamp::taking_in(store, &discover, &scans, sealer(&key_file)?, db)?;
    let api = Arc::new(ApiState {
        ahead: chorus_api::ahead::Ahead::default(),
        bandcamp,
        store: store.clone(),
        search,
        uploads,
        scans: scans.clone(),
        transcoder,
        art: art.clone(),
        // The same key file, loaded again: `ServerKey` is deliberately not `Clone`.
        key: ServerKey::load_or_create(&key_file)?,
        deployment,
        connect: chorus_services::connect::Hub::new(),
        secure_cookies: !insecure_cookies,
        public_origin,
        logouts: tokio::sync::watch::Sender::new(0),
        device_login: DeviceLogin::new(Some(public_url.clone()), idp_device),
        scrobbles: scrobbles.clone(),
        forwarded_for,
        ports: chorus_server::api_ports::ports(&sink_config, sealer(&key_file)?, &scrobbles, spool)
            .with_lyrics(chorus_server::lyrics::on_demand(store, lrclib_client.as_ref(), lrclib.last()?, &discover))
            .with_metadata(metadata.clone())
            .with_discs(discs.copier(store, &metadata, &scans, &ffmpeg))
            .with_discogs(sources.discogs_pages(&musicbrainz.agent())?)
            .with_map(map.clone())
            .with_songs(sources.songs().await),
        server_settings: settings.clone(),
        discover: discover.clone(),
        lists: chorus_services::listing::Lists::default(),
        background: chorus_services::background::Background::new(store.clone()),
    });
    chorus_server::found_by::start(found_by.address(&public_url), api.server_id()).await?;
    let lrclib_sweep = lrclib_client.map(|c| (c, secs(lrclib.lrclib_sweep_secs)));
    let discovering =
        chorus_server::discover::background(&api, db, metadata.clone(), &key_file, sources.similar_artists)?;
    let mut sweeps = metadata_sweeps(&scrobbles, mb_client, metadata, musicbrainz, sources, &sink_config, map);
    sweeps.extend(discovering.into_iter().chain(measuring).chain(hearing.sweep(store, &ears)));
    sweeps.extend(sources.beside(store, &musicbrainz.agent(), (&state.tops_asked, settings.subscribe()))?);
    sweeps.extend(sign_in_again.map(|(after, issuer)| idp::signing_in_again(api.clone(), after, issuer)));
    let beside = Beside::start(&api, sealer(&key_file)?, &sink_config, sweeps, lrclib_sweep, watching.watch);
    // Listen imports a restart interrupted continue in the background (G-002).
    chorus_api::imports::resume(&api).await;
    let app = chorus_server::smaller::over(web.over(every_door(state, api))?);
    let served = listen_until_stopped(chorus_server::as_labelled(app), listen).await;
    // Whatever ended the server, stop the background tasks too.
    beside.stop().await;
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
    accounts: &Arc<sinks::SinkConfig>,
    map: Option<chorus_services::radio::Map>,
) -> Vec<Job> {
    let (every, catalogue) = (secs(musicbrainz.musicbrainz_sweep_secs), sources.catalogue.is_some());
    let mut sweeps = Vec::new();
    sweeps.push(chorus_server::log_ring::reporting(scrobbles.store().clone(), chorus_server::log_ring::LOG.clone()));
    sweeps.extend(chorus_server::metadata::naming(scrobbles.store().clone(), map, every));
    if let Some(client) = mb_client {
        // The listen resolver and the release matching, both on MusicBrainz's one client: they
        // send listen texts and album titles out (off with --musicbrainz false).
        sweeps.push(chorus_server::musicbrainz::resolving(scrobbles, MbLookup(client), every));
        sweeps.push(chorus_server::metadata::channels(metadata.clone(), every));
        sweeps.push(chorus_server::metadata::matching(metadata.clone(), every));
        sweeps.push(chorus_server::metadata::relations(metadata.clone(), every));
    }
    sweeps.push(chorus_server::metadata::numbering(metadata.clone(), every));
    sweeps.push(chorus_server::metadata::untagged(metadata.clone(), every));
    if metadata.gathers() {
        sweeps.push(chorus_server::metadata::gathering(metadata.clone(), every));
    }
    if catalogue {
        sweeps.push(chorus_server::metadata::linking(metadata.clone(), every));
    }
    // Always: a Last.fm key can be entered, or go, while the server runs.
    let words = Arc::new(
        chorus_server::lastfm_words::LastFmWords::new(accounts.clone()).remembering(scrobbles.store().clone()),
    );
    let metadata = metadata.with_words(words);
    sweeps.push(chorus_server::metadata::genres(metadata.clone(), every));
    if metadata.on().contains(&chorus_metadata::model::Source::ListenBrainz) {
        sweeps.push(chorus_server::metadata::relating(metadata, every));
    }
    sweeps
}

/// How long the server waits for what it is answering when it stops, then for closing the database, and for what
/// still reads or writes a file. With the 4 s of [`Beside::stop`], less than the 10 s after which a container is killed.
const ANSWERS_WAIT: Duration = Duration::from_secs(2);
const CLOSE_WAIT: Duration = Duration::from_millis(1500);
const FILES_WAIT: Duration = Duration::from_millis(500);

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
        "serving OpenSubsonic on /rest, Jellyfin on /jellyfin, the native API on /api, logins on /auth, ListenBrainz on /1 and Last.fm on /2.0"
    );
    let stop = tokio_util::sync::CancellationToken::new();
    let told = stop.clone();
    tokio::spawn(async move {
        shutdown().await;
        told.cancel();
    });
    chorus_server::serving::until_stopped(app.layer(trace), listener, stop, ANSWERS_WAIT).await?;
    Ok(())
}

/// The server settings in force: the command line's values seed keys never stored; stored
/// values win (docs/design/SETTINGS.md). Logged, so a flag that no longer applies is visible.
async fn seed_settings(
    store: &Store,
    (outbox_interval_secs, playlist_sync_secs): (u64, u64),
    (transcode_cache_mib, art_cache_mib): (u32, u32),
    invidious_sites: Option<String>,
    read_only_library: bool,
) -> anyhow::Result<tokio::sync::watch::Sender<chorus_domain::settings::ServerSettings>> {
    use chorus_domain::settings::{ServerSettingKey, ServerSettings, SettingLock, SettingValue};
    let seed = ServerSettings {
        outbox_interval_secs: u32::try_from(outbox_interval_secs).context("--outbox-interval-secs is too large")?,
        playlist_files: playlist_sync_secs > 0,
        playlist_sync_secs: match u32::try_from(playlist_sync_secs).context("--playlist-sync-secs is too large")? {
            0 => ServerSettings::default().playlist_sync_secs,
            secs => secs,
        },
        // No flag: set over the API or `chorusd settings set playlist_dir`.
        playlist_dir: None,
        transcode_cache_mib,
        art_cache_mib,
        invidious_sites,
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
struct Beside {
    jobs: chorus_services::background::Background,
    forwarding: sinks::Forwarding,
    /// Scans the files as they change; `None` with `--watch false`.
    watcher: Option<chorus_server::watcher::Watcher>,
    scans: chorus_services::scans::Scans,
    /// Which picture each album shows, followed as it changes.
    covers: tokio::task::JoinHandle<()>,
    /// Copies the audio CDs put into a drive; `None`: off.
    discs: Option<tokio::task::JoinHandle<()>>,
}

impl Beside {
    /// The tasks that run beside the server, from what the API holds: one wiring point.
    fn start(
        api: &ApiState,
        sealer: chorus_auth::seal::Sealer,
        sink_config: &Arc<sinks::SinkConfig>,
        sweeps: Vec<Job>,
        // LRCLIB's client (shared with on-demand lookups) and the sweep's period; `None`: off.
        lrclib_sweep: Option<(Arc<chorus_server::lyrics::LrclibLookup>, std::time::Duration)>,
        watch: bool,
    ) -> Self {
        let store = api.store.clone();
        // Expired sessions and the playlist-entry re-match, hourly.
        api.background.start(chorus_server::housekeeping::job(store.clone(), api.art.clone(), api.discover.clone()));
        let (of, art) = (store.clone(), api.art.clone());
        let covers = tokio::spawn(chorus_services::background::kept_alive("covers", move || {
            chorus_services::art::marks::keep(of.clone(), art.clone())
        }));
        let discs = api.ports.discs.clone().map(|copier| {
            tokio::spawn(chorus_services::background::kept_alive("audio CDs", move || copier.clone().run()))
        });
        let settings = api.server_settings.subscribe();
        api.background.start(chorus_server::housekeeping::erasing(store.clone()));
        api.background.start(chorus_server::housekeeping::journals(store.clone()));
        api.background.start(chorus_server::housekeeping::uptime(store.clone()));
        api.background.start(chorus_server::housekeeping::scanning(store.clone(), api.scans.clone(), settings));
        // After the startup scan, so new library files are matched first.
        api.background.start(chorus_server::playlists::mirroring(store.clone(), api.server_settings.subscribe()));
        // Lyrics from LRCLIB for songs the files have none for: on unless --lrclib false.
        let lyrics = lrclib_sweep.map(|(c, every)| chorus_server::lyrics::fetching(store.clone(), c, every));
        for job in sweeps.into_iter().chain(lyrics) {
            api.background.start(job);
        }
        Self {
            jobs: api.background.clone(),
            // Forwarding to each user's ListenBrainz/Last.fm accounts, stopped with the server.
            forwarding: sinks::Forwarding::start(&api.scrobbles, sealer, sink_config, api.server_settings.subscribe()),
            // The files as they change (owner, 2026-12-14): a scan after a quiet moment.
            watcher: watch.then(|| chorus_server::watcher::Watcher::start(store, api.scans.clone())),
            scans: api.scans.clone(),
            covers,
            discs,
        }
    }

    async fn stop(self) {
        self.covers.abort();
        if let Some(d) = self.discs {
            d.abort();
        }
        // All at once: one after another they took longer than a container is given. A scan the watcher still starts
        // ends at once.
        let watcher = async {
            if let Some(w) = self.watcher {
                w.stop().await;
            }
        };
        tokio::join!(watcher, self.scans.stop(), self.forwarding.stop(), self.jobs.stop());
    }
}

/// `chorusd import`'s format, by its wire name.
fn parse_import_source(s: &str) -> Result<ImportFormat, String> {
    ImportFormat::parse(s).ok_or_else(|| {
        let all: Vec<_> = ImportFormat::ALL.iter().map(|m| m.as_str()).collect();
        format!("unknown format `{s}`; use one of {}", all.join(", "))
    })
}

/// `--auth-mode`, by its wire name.
fn parse_auth_mode(s: &str) -> Result<AuthMode, String> {
    AuthMode::parse(s).ok_or_else(|| {
        let all: Vec<_> = AuthMode::ALL.iter().map(|m| m.as_str()).collect();
        format!("unknown auth mode `{s}`; use one of {}", all.join(", "))
    })
}

fn main() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let ended = runtime.block_on(run());
    // Dropped instead, it would wait for as long as the last file takes that is being read.
    runtime.shutdown_timeout(FILES_WAIT);
    ended
}

async fn run() -> anyhow::Result<()> {
    {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
        tracing_subscriber::registry()
            .with(filter)
            // Colours only for somebody watching: in the journal they made every line binary, so that
            // neither grep nor `journalctl -g` found its words.
            .with(tracing_subscriber::fmt::layer().with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout())))
            .with(chorus_server::log_ring::Copy(chorus_server::log_ring::LOG.clone()))
            .init();
        chorus_server::log_ring::log_panics();
    }
    let args = chorus_server::config_file::read(Cli::command(), std::env::args_os())?.get_matches();
    let cli = Cli::from_arg_matches(&args).unwrap_or_else(|e| e.exit());
    let store = Store::open(&cli.db, &StoreOptions::default())
        .await
        .with_context(|| format!("opening the database {}", cli.db.display()))?;
    match cli.cmd {
        Cmd::Scan { root } => {
            let root = LibRoot::new(root).context("the library root must be an absolute path")?;
            scan_and_relink(&store, root).await?;
            print_stats(&store).await?;
        }
        cmd @ (Cmd::Stats | Cmd::Settings { .. } | Cmd::Jobs | Cmd::ShuffleMetrics(_) | Cmd::PlayOrigins(_)) => {
            report_cmd(&store, cmd).await?;
        }
        Cmd::Extract { discover, cmd } => chorus_server::discover::extract_cmd(&discover, &cli.db, &store, cmd).await?,
        Cmd::Dir { cmd } => chorus_server::admin_cmd::dirs(&store, cmd).await?,
        Cmd::User { cmd } => account_cmd::users(&store, cmd).await?,
        Cmd::Device { cmd } => account_cmd::devices(&store, &key_path(&cli.db, cli.server_key.as_deref()), cmd).await?,
        Cmd::Sink { cmd } => {
            let key = ServerKey::load_or_create(&key_path(&cli.db, cli.server_key.as_deref()))?;
            let sinks = cli.sinks.resolve()?;
            sinks.lastfm.load(&store, &chorus_auth::seal::Sealer::for_sinks(&key)).await?;
            chorus_server::sink_cmd::run(&store, &key, &sinks, cmd).await?;
        }
        Cmd::Import { format, user, paths, forward } => import::run(&store, format, &user, &paths, forward).await?,
        Cmd::Listens { cmd } => chorus_server::listens_cmd::run(&store, &cli.musicbrainz, cmd).await?,
        Cmd::Metadata { cmd } => {
            let art = beside_db(&cli.db, "art-cache");
            chorus_server::metadata::run(&store, &cli.musicbrainz, &cli.metadata, &art, cmd).await?;
        }
        Cmd::Tags(args) => chorus_server::tags_cmd::run(&store, &beside_db(&cli.db, "art-cache"), args).await?,
        Cmd::Playlist { root, cmd } => {
            let root = root.context("--root (or CHORUS_LIBRARY) is required")?;
            let root = LibRoot::new(root).context("the library root must be an absolute path")?;
            chorus_server::playlists::run(&store, root.as_path(), cmd).await?;
        }
        Cmd::Serve(args) => {
            let sinks = Arc::new(cli.sinks.resolve()?);
            let key = ServerKey::load_or_create(&key_path(&cli.db, cli.server_key.as_deref()))?;
            sinks.lastfm.load(&store, &chorus_auth::seal::Sealer::for_sinks(&key)).await?;
            let key = cli.server_key.as_deref();
            Box::pin(serve(&store, &cli.db, key, sinks, &cli.musicbrainz, &cli.metadata, *args)).await?;
        }
    }
    if tokio::time::timeout(CLOSE_WAIT, store.close()).await.is_err() {
        tracing::warn!("the database was still being read at the end: left to be closed with the program");
    }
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
        Cmd::PlayOrigins(args) => chorus_server::origins_cmd::run(store, &args).await,
        _ => anyhow::bail!("not a report command"),
    }
}

fn key_path(db: &std::path::Path, explicit: Option<&std::path::Path>) -> PathBuf {
    explicit.map_or_else(|| db.parent().unwrap_or_else(|| std::path::Path::new(".")).join("server.key"), PathBuf::from)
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
