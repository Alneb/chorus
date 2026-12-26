//! The API's state as a test needs it, for every crate that starts a server in its tests. A test that needs
//! another part names only that one: `ApiState { discover, ..testutil::state(store, dir) }`.
#![allow(clippy::unwrap_used, clippy::missing_panics_doc)]

use std::path::Path;

use chorus_auth::ServerKey;
use chorus_services::Store;
use chorus_services::transcode::Transcoder;

use crate::ApiState;
use crate::mode::Deployment;

/// A local server over `db`, its library, caches and key in `dir`. No sinks, no metadata and no stream
/// providers; the search index is empty.
pub fn state(db: Store, dir: &Path) -> ApiState {
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    let scans = chorus_services::scans::Scans::new(db.clone());
    let uploads = chorus_services::uploads::Uploads::new(db.clone(), scans.clone());
    let key = ServerKey::load_or_create(&dir.join("server.key")).unwrap();
    ApiState {
        bandcamp: purchases(&db, &uploads, &key, dir, "http://127.0.0.1:1"),
        search: chorus_services::search::Search::empty(db.clone()),
        scrobbles: chorus_services::scrobble::Scrobbles::new(db.clone()),
        uploads,
        scans,
        lists: chorus_services::listing::Lists::default(),
        background: chorus_services::background::Background::new(db.clone()),
        ahead: crate::ahead::Ahead::default(),
        store: db,
        transcoder: Transcoder::new("ffmpeg", dir.join("cache"), 1 << 20).unwrap(),
        art: chorus_services::art::ArtCache::new(dir.join("art-cache"), 1 << 20).unwrap(),
        key,
        deployment: Deployment::local(),
        connect: chorus_services::connect::Hub::new(),
        secure_cookies: false,
        public_origin: "http://127.0.0.1:4533".into(),
        logouts: tokio::sync::watch::Sender::new(0),
        device_login: crate::pairing::DeviceLogin::new(None, None),
        forwarded_for: crate::client_addr::ForwardedFor::none(),
        ports: crate::ports::Ports::none(),
        server_settings: tokio::sync::watch::Sender::new(chorus_domain::settings::ServerSettings::default()),
        discover: chorus_services::discover::Discover::none(),
    }
}

/// Bandcamp purchases as a test needs them: `shop` answers as Bandcamp.
pub fn purchases(
    db: &Store,
    uploads: &chorus_services::uploads::Uploads,
    key: &ServerKey,
    dir: &Path,
    shop: &str,
) -> chorus_services::bandcamp::Purchases {
    let shop = chorus_services::bandcamp::BandcampBuys::new(shop, std::time::Duration::ZERO).unwrap();
    let sealer = chorus_auth::seal::Sealer::for_sinks(key);
    chorus_services::bandcamp::Purchases::new(db.clone(), uploads.clone(), shop, sealer, dir.join("purchases"))
}
