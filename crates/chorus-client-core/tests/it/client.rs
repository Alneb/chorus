//! `Client`: freshness before and after the first sync, a write made offline waits and is
//! shown, and the next online sync sends it first.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;
use chorus_client_core::api::{Admission, Api};
use chorus_client_core::client::Client;
use chorus_client_core::reads::Reads;
use chorus_client_core::writes::Op;
use chorus_domain::like::Feeling;

#[tokio::test]
async fn freshness_offline_writes_and_sync_order() {
    let server = support::start().await;
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let live = Client::new(server.api(), mirror.clone());

    let f = live.freshness().await.unwrap();
    assert!(f.incomplete && f.synced_at.is_none(), "{f:?}");
    live.sync().await.unwrap();
    let f = live.freshness().await.unwrap();
    assert!(!f.incomplete && f.synced_at.is_some(), "{f:?}");

    // Offline: the write is shown and waits; a sync fails as retryable.
    let offline = Client::new(Api::new("http://127.0.0.1:1", server.key.clone()).unwrap(), mirror.clone());
    let rec = server.tracks[0].1;
    let r = offline.write(Op::Like { recording: rec, feeling: Some(Feeling::Love) }).await.unwrap();
    assert_eq!((r.sent, r.left), (0, 1));
    assert_eq!(offline.freshness().await.unwrap().pending_writes, 1);
    assert_eq!(offline.reads().likes(5).await.unwrap()[0].recording, Some(rec));
    assert_eq!(offline.sync().await.unwrap_err().admission(), Admission::Retry);

    // Online again: the sync sends the write first, then pulls the server's view of it.
    let r = live.sync().await.unwrap();
    assert_eq!(r.flush.sent, 1);
    assert!(r.pass.unwrap().changes >= 1);
    assert_eq!(live.freshness().await.unwrap().pending_writes, 0);
    assert_eq!(Reads::likes(live.api(), 5).await.unwrap()[0].recording, Some(rec));
}
