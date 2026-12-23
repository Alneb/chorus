//! The bulk snapshot routes cost a fixed number of SQL statements per page, whatever its size
//! (session 012: they built every item with its detail route's per-item queries, 4 to 11 each,
//! and a first sync of a 2,700-track library spent 14 s in them). Counted from sqlx's own
//! statement events: a page of one item and a page of every item must run the same number.
//!
//! Its own test binary: the counter is the process-wide tracing subscriber (sqlx's SQLite
//! statements run on its worker threads, out of reach of a thread-local one), so no other test
//! may run beside it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "it/common/mod.rs"]
mod common;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::http::StatusCode;
use chorus_api::mode::Deployment;
use chorus_api::router;
use chorus_auth::register_device;
use chorus_domain::audio::Codec;
use chorus_domain::device::DeviceKind;
use chorus_store::testutil::{artist, file, store_with_lib as store};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Event, Metadata, Subscriber};

/// Counts sqlx's statement events (target `sqlx::query`); ignores everything else.
struct Statements(Arc<AtomicUsize>);

impl Subscriber for Statements {
    fn register_callsite(&self, meta: &'static Metadata<'static>) -> Interest {
        if self.enabled(meta) { Interest::always() } else { Interest::never() }
    }
    fn enabled(&self, meta: &Metadata<'_>) -> bool {
        meta.target() == "sqlx::query"
    }
    fn max_level_hint(&self) -> Option<tracing::level_filters::LevelFilter> {
        Some(tracing::level_filters::LevelFilter::TRACE)
    }
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn event(&self, _: &Event<'_>) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}
}

#[tokio::test]
async fn a_snapshot_page_runs_the_same_statements_for_one_item_as_for_all() {
    let count = Arc::new(AtomicUsize::new(0));
    tracing::subscriber::set_global_default(Statements(count.clone())).unwrap();

    // Six albums by three artists (two featuring another), three tracks each.
    let (store, dir) = store().await;
    let scan = store.begin_scan(chorus_store::testutil::DIR).await.unwrap();
    let mut tx = store.write().await.unwrap();
    for a in 0..6_u32 {
        for t in 1..=3 {
            let mut f = file(&format!("Sync/A{}/Album {a}/{t}.opus", a % 3), &format!("Song {a}.{t}"), t, Codec::Opus);
            f.tags.album = format!("Album {a}");
            f.tags.artists = vec![artist(&format!("Artist {}", a % 3))];
            if t == 2 {
                f.tags.artists.push(artist("Guest"));
            }
            f.tags.album_artists = vec![artist(&format!("Artist {}", a % 3))];
            tx.upsert_local_file(&f, scan).await.unwrap();
        }
    }
    tx.mark_missing(scan).await.unwrap();
    tx.settle_library().await.unwrap();
    let owner = tx.create_user(&chorus_domain::user::UserName::parse("owner").unwrap(), true).await.unwrap();
    tx.commit().await.unwrap();
    let key = register_device(&store, owner, "phone", DeviceKind::ChorusApp).await.unwrap().api_key.expose().to_owned();
    let app = router(Arc::new(common::state(store.clone(), dir.path(), Deployment::local(), false)));

    let statements = async |uri: &str| {
        let before = count.load(Ordering::SeqCst);
        let (status, body) = common::call(&app, common::req("GET", uri, &key, None)).await;
        assert_eq!(status, StatusCode::OK, "{uri}: {body}");
        let items = common::json_of(&body)["items"].as_array().unwrap().len();
        (count.load(Ordering::SeqCst) - before, items)
    };
    // Warm up: the pool's connections, the key's first-use bookkeeping.
    for _ in 0..3 {
        statements("/api/sync/snapshot/artists?limit=1").await;
    }
    for kind in ["release-groups", "releases", "artists", "recordings", "recording-copies"] {
        let (one, n1) = statements(&format!("/api/sync/snapshot/{kind}?limit=1")).await;
        let (all, n) = statements(&format!("/api/sync/snapshot/{kind}?limit=500")).await;
        assert_eq!(n1, 1, "{kind}");
        assert!(n >= 3, "{kind}: the page holds several items ({n})");
        assert!(one > 0, "{kind}: the counter sees sqlx's statements");
        assert_eq!(all, one, "{kind}: {n} items ran {all} statements, one item {one}: a per-item query is back");
        // Their sums are the same pages, read by the same statements.
        let (sums, summed) = statements(&format!("/api/sync/sums/{kind}?limit=500")).await;
        assert_eq!((sums, summed), (all, n), "{kind}: the sums");
    }
}
