//! Layer parity, API ↔ client-core (docs/design/API-FINISH.md §The layer parity check; owner,
//! session 008: "a very important check that we need to mecanize"). Every operation in the
//! server's OpenAPI document is either **reached by a client-core method**, proven here by
//! calling every method once against a real in-process server and mapping each request it made
//! to its operation, or **exempt with a stated reason**. A new route without a client method
//! fails, a client method whose path or verb matches no route fails, and an exemption for a
//! route the client now reaches (or that no longer exists) fails too.
//!
//! Answers don't matter here (a 403 or 404 still reached the route); what each method returns
//! is tested where the feature is.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::collections::{BTreeMap, BTreeSet};

use chorus_client_core::api::{MarkOn, StarOn};
use chorus_client_core::login::Server as LoginServer;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::Uid;
use chorus_domain::queue::QueueOp;
use chorus_wire::curation::LibraryRef;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Operations no client-core method calls, and why. Kept short: each is a decision.
const EXEMPT: &[(&str, &str)] = &[
    // Admin is browser-only (owner, session 007); the server refuses device keys.
    ("admin_devices", "admin is browser-only"),
    ("admin_revoke_device", "admin is browser-only"),
    ("jobs_status", "admin is browser-only"),
    ("admin_sync_playlist_files", "admin is browser-only"),
    ("admin_import_playlist_dir", "admin is browser-only"),
    ("admin_sinks", "admin is browser-only"),
    ("admin_users", "admin is browser-only"),
    ("admin_create_user", "admin is browser-only"),
    ("admin_set_admin", "admin is browser-only"),
    ("set_curator", "admin is browser-only"),
    ("admin_set_disabled", "admin is browser-only"),
    ("admin_logout_user", "admin is browser-only"),
    ("admin_set_password", "admin is browser-only"),
    // A person's own account actions take a browser session, never a device key (a stolen
    // key must not mint keys or lock its owner out: accounts.rs).
    ("my_devices", "a person's action: browser session only"),
    ("account_create_device", "a person's action: browser session only"),
    ("account_revoke_device", "a person's action: browser session only"),
    ("account_device_password", "a person's action: browser session only"),
    ("device_stream_quality", "a person's action: browser session only"),
    ("set_device_stream_quality", "a person's action: browser session only"),
    ("logout_everywhere", "a person's action: browser session only"),
    ("account_change_password", "a person's action: browser session only"),
    // The browser's half of pairing and of sign-in.
    ("device_approve", "the browser approves a pairing"),
    ("device_deny", "the browser denies a pairing"),
    ("device_pending", "the browser shows a pending pairing"),
    ("password_login", "browser sign-in (sets a cookie)"),
    ("logout", "browser sign-out"),
    ("oidc_login", "browser sign-in at the IdP"),
    ("oidc_callback", "the IdP's redirect back to the browser"),
    // Fetched by URL, not called: players get these signed in DTOs.
    ("stream", "a signed media URL the player fetches"),
    ("stream_copy", "a signed media URL the player fetches"),
    ("cover", "a signed image URL the UI fetches"),
    // A WebSocket: chorus_client_core::connect holds it (tests/connect.rs).
    ("events", "the event socket, opened by the Connect client"),
];

/// Any value of a type with only optional fields (or the given JSON): edit bodies and filters.
fn de<T: DeserializeOwned>(v: Value) -> T {
    serde_json::from_value(v).unwrap_or_else(|e| panic!("{}: {e}", std::any::type_name::<T>()))
}

/// The operation a request reached: its method and path matched against the document's
/// templates (`{x}` stands for one segment).
fn operation(spec: &Value, method: &str, path: &str) -> Option<String> {
    let segs: Vec<&str> = path.trim_matches('/').split('/').collect();
    let mut best: Option<(usize, String)> = None;
    for (template, item) in spec["paths"].as_object()? {
        let t: Vec<&str> = template.trim_matches('/').split('/').collect();
        if t.len() != segs.len() {
            continue;
        }
        let fits = t.iter().zip(&segs).all(|(a, b)| a.starts_with('{') || a == b);
        let Some(op) = item.get(method.to_ascii_lowercase()) else { continue };
        if fits {
            // A literal segment beats a parameter (`/api/listens/resolve` over `/api/listens/{id}`).
            let literal = t.iter().filter(|a| !a.starts_with('{')).count();
            if best.as_ref().is_none_or(|(n, _)| literal > *n) {
                best = Some((literal, op["operationId"].as_str()?.to_owned()));
            }
        }
    }
    best.map(|(_, id)| id)
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one call per client method, in one place on purpose
async fn every_operation_is_reached_by_a_client_method_or_exempt_with_a_reason() {
    let server = support::start().await;
    let api = server.api();
    let (track, rec) = server.tracks[0];
    let fake: Uid<()> = Uid::from_u128(0x7e57_1001);

    // Library reads, old and new, and the snapshots.
    let groups = api.release_groups(0, 10).await.unwrap();
    let group = groups.items[0].id;
    let _ = api.release_groups_after(0, 10).await;
    let page = api.release_group(group).await.unwrap();
    let release = page.default.rule_pick;
    let _ = api.release(release).await;
    let _ = api.recording(rec).await;
    let copies = api.recording_copies(rec).await.unwrap();
    let copy = copies.copies[0].id;
    let artist = api.snapshot_artists(0, 10).await.unwrap().items[0].id;
    let _ = api.artist_profile(artist).await;
    let _ = api.snapshot_release_groups(0, 10).await;
    let _ = api.snapshot_releases(0, 10).await;
    let _ = api.snapshot_recordings(0, 10).await;
    let _ = api.snapshot_recording_copies(0, 10).await;
    let _ = api.artists_after(0, 10).await;
    let _ = api.artist(artist).await;
    let _ = api.albums_after(0, 10).await;
    let _ = api.album(release).await;
    let _ = api.tracks_after(0, 10).await;
    let _ = api.track(track).await;
    let _ = api.library_stats().await;
    let _ = api.search("archangel", Some(5)).await;
    let _ = api.sync(0, 10).await;

    // Curation.
    let _ = api.edit_artist(artist, &de(json!({}))).await;
    let _ = api.edit_release(release, &de(json!({}))).await;
    let _ = api.edit_release_group(group, &de(json!({}))).await;
    let _ = api.edit_recording(rec, &de(json!({}))).await;
    let _ = api.edit_copy(copy, &de(json!({}))).await;
    let _ = api.move_track(track, &de(json!({"release": release}))).await;
    let _ = api.split_recording(rec, &de(json!({"tracks": [track]}))).await;
    let _ = api.split_release(release, &de(json!({"tracks": [track]}))).await;
    let _ = api.split_release_group(group, &de(json!({"editions": [release]}))).await;
    let _ = api.credit_rules().await;
    let _ = api.put_credit_rule(&de(json!({"text": "A & B", "parts": []}))).await;
    let _ = api.reviews(None, None, 10, 0).await;
    let _ = api.review(fake.cast()).await;
    let _ = api.decide_review(fake.cast(), de(json!("reject"))).await;
    let _ = api.decide_reviews(Vec::new()).await;
    let _ = api.history(None, None, None, 10).await;
    let _ = api.entity_history(de(json!("recording")), &rec.to_string(), 10).await;
    let _ = api.undo_event(fake.cast()).await;
    let _ = api.merge(LibraryRef::Recording(rec), LibraryRef::Recording(rec)).await;
    let _ = api.start_scan().await;
    let _ = api.scan_status().await;

    // Personal marks and settings.
    let _ = api.set_like(rec, Some(de(json!("love")))).await;
    let _ = api.set_like(rec, None).await;
    let _ = api.likes(10).await;
    let _ = api.set_star(StarOn::ReleaseGroup(group), true).await;
    let _ = api.set_star(StarOn::ReleaseGroup(group), false).await;
    let _ = api.stars().await;
    let _ = api.set_rating(MarkOn::Recording(rec), Some(de(json!(4)))).await;
    let _ = api.set_rating(MarkOn::Recording(rec), None).await;
    let _ = api.ratings().await;
    let _ = api.set_exclusion(MarkOn::Recording(rec), de(json!("shuffle_radio")), true).await;
    let _ = api.set_exclusion(MarkOn::Recording(rec), de(json!("shuffle_radio")), false).await;
    let _ = api.exclusions(None).await;
    let _ = api.my_journal(None, Some(5)).await;
    let _ = api.undo_my_change(fake.cast()).await;
    let _ = api.copy_pins().await;
    let _ = api.set_copy_pin(rec, None, Some(copy)).await;
    let _ = api.set_copy_pin(rec, None, None).await;
    let _ = api.admin_library_dirs().await;
    let _ = api.admin_add_library_dir(&de(json!({"path": "/nonexistent-chorus-dir"}))).await;
    let _ = api.admin_set_library_dir(fake.cast(), &de(json!({}))).await;
    let _ = api.admin_remove_library_dir(fake.cast(), false).await;
    let _ = api.copy_rules().await;
    let rule = api.set_copy_rule(&de(json!({"target": {"level": "all"}, "prefer": "lossless"}))).await;
    let _ = api.delete_copy_rule(rule.map_or(fake.cast(), |r| r.id)).await;
    let _ = api.my_settings().await;
    let _ = api.set_my_settings(&de(json!({}))).await;
    let _ = api.admin_settings().await;
    let _ = api.set_admin_settings(&de(json!({}))).await;
    let _ = api.undo_admin_setting(&fake.to_string()).await;

    // Playlists.
    let made = api.create_playlist("Layers", None).await.unwrap();
    let pl = made.id;
    let _ = api.playlists().await;
    let _ = api.playlist(pl).await;
    let _ = api.patch_playlist(pl, &de(json!({}))).await;
    let _ = api.copy_playlist(pl, &de(json!({}))).await;
    let added = api.add_entries(pl, vec![rec], None).await.unwrap();
    let entry = added.entries[0];
    let _ = api.move_entry(pl, entry, None).await;
    let _ = api.match_entry(pl, entry, rec).await;
    let _ = api.remove_entries(pl, vec![entry]).await;
    let _ = api.playlist_history(pl, None, Some(5)).await;
    let _ = api.undo_playlist_edit(pl, fake.cast()).await;
    let _ = api.set_member(pl, "nobody", None).await;
    let folder = api.create_folder("Folder", None).await.unwrap().id;
    let _ = api.patch_folder(folder, &de(json!({}))).await;
    let _ = api.delete_folder(folder, de(json!("keep"))).await;
    let _ = api.deleted_imports().await;
    let _ = api.restore_import("nowhere.m3u8").await;
    let _ = api.delete_playlist(pl).await;

    // Queue, plays, listens and their links.
    let _ = api.queue().await;
    let _ = api.edit_queue(de(json!(0)), &QueueOp::Append { tracks: vec![track] }).await;
    let _ = api.post_plays(&[]).await;
    let _ = api.listens(None, Some(5)).await;
    let _ = api.delete_listen(fake.cast()).await;
    let _ = api.unlinked(Some(5), None).await;
    let _ = api.suspicious(None, Some(5)).await;
    let key = "0".repeat(32);
    let _ = api.link_text(&key, rec).await;
    let _ = api.unlink_text(&key, Some(true)).await;
    let _ = api.resolve_listens().await;

    // Scrobble services and imports.
    let _ = api.sinks().await;
    let _ = api.set_listenbrainz_token("not a token", chorus_wire::sinks::AccountTarget::default()).await;
    let _ = api.lastfm_start(chorus_wire::sinks::AccountTarget::default()).await;
    let _ = api.lastfm_finish("not a token").await;
    let _ = api.set_sink_enabled(fake.cast(), true).await;
    let _ = api.set_sink_enabled(fake.cast(), false).await;
    let _ = api.retry_sink(fake.cast()).await;
    let _ = api.remove_sink(fake.cast()).await;
    let _ = api.start_import(de(json!("listenbrainz")), vec![("x.json".into(), b"[]".to_vec())]).await;
    let _ = api.imports().await;
    let _ = api.import(de(json!(1))).await;

    // Logins (no key yet).
    let login = LoginServer::new(&server.url).unwrap();
    let _ = login.methods().await;
    let _ = login.whoami(&server.key).await;
    let _ = login.pair_start("layers", DeviceKind::ChorusApp).await;
    let _ = login.pair_poll("no-such-code").await;
    let _ = login.idp_exchange("not.a.token", "layers", DeviceKind::ChorusApp).await;
    let _ = login.password_token("owner", "not the password", "layers", DeviceKind::ChorusApp).await;

    // Map what the server saw to operations.
    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    let hits = server.hits.lock().unwrap().clone();
    let mut reached = BTreeSet::new();
    let mut unmatched = Vec::new();
    for (method, path) in &hits {
        match operation(&spec, method, path) {
            Some(op) => {
                reached.insert(op);
            }
            None => unmatched.push(format!("{method} {path}")),
        }
    }
    assert!(unmatched.is_empty(), "client requests that match no operation (a wrong path or verb): {unmatched:?}");

    let mut all = BTreeMap::new();
    for (path, item) in spec["paths"].as_object().unwrap() {
        for (method, op) in item.as_object().unwrap() {
            if let Some(id) = op.get("operationId").and_then(Value::as_str) {
                all.insert(id.to_owned(), format!("{} {path}", method.to_ascii_uppercase()));
            }
        }
    }
    let exempt: BTreeMap<_, _> = EXEMPT.iter().copied().collect();
    let missing: Vec<_> = all
        .iter()
        .filter(|(op, _)| !reached.contains(*op) && !exempt.contains_key(op.as_str()))
        .map(|(op, route)| format!("{op} ({route})"))
        .collect();
    assert!(missing.is_empty(), "operations with no client-core method and no exemption: {missing:#?}");
    let stale: Vec<_> = exempt.keys().filter(|op| reached.contains(**op) || !all.contains_key(**op)).copied().collect();
    assert!(stale.is_empty(), "exemptions for operations the client reaches, or that are gone: {stale:?}");
    assert!(exempt.values().all(|why| !why.is_empty()));
}
