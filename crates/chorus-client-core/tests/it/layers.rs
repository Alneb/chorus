//! Layer parity, API ↔ client-core (owner,
//! session 008: "a very important check that we need to mecanize"). Every operation in the
//! server's OpenAPI document is either **reached by a client-core method**, proven here by
//! calling every method once against a real in-process server and mapping each request it made
//! to its operation, or **exempt with a stated reason**. A new route without a client method
//! fails, a client method whose path or verb matches no route fails, and an exemption for a
//! route the client now reaches (or that no longer exists) fails too.
//!
//! Answers don't matter here (a 403 or 404 still reached the route); what each method returns
//! is tested where the feature is.

use crate::support;
use std::collections::{BTreeMap, BTreeSet};

use chorus_client_core::api::{Failure, MarkOn, QueueEditError, StarOn};
use chorus_client_core::login::{LoginError, Poll, Server as LoginServer};
use chorus_domain::audio::Codec;
use chorus_domain::change::SumKind;
use chorus_domain::curation::Verdict;
use chorus_domain::device::DeviceKind;
use chorus_domain::id::{ArtistUid, CopyUid, RecordingUid, ReleaseGroupUid, ReleaseUid, TrackUid, Uid};
use chorus_domain::listen::{ListenOrigin, ListenText, NewListen};
use chorus_domain::lyrics::{LyricsKind, LyricsSource, Version};
use chorus_domain::outbox::Sink;
use chorus_domain::playlist::{EntryHints, EntryMatch};
use chorus_domain::queue::QueueOp;
use chorus_domain::smart::SmartRules;
use chorus_domain::time::{DurationMs, UnixMs};
use chorus_store::sink_test_support::add_account;
use chorus_store::testutil::{add_file, artist, file, newest_album_in_series};
use chorus_store::{NewEntry, Place};
use chorus_wire::curation::LibraryRef;
use chorus_wire::lyrics::{LyricsOwnIn, LyricsSayIn};
use chorus_wire::sinks::AccountTarget;
use chorus_wire::sync::KeptIn;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Operations no client-core method calls, and why. Kept short: each is a decision.
const EXEMPT: &[(&str, &str)] = &[
    ("mix_around", "the radio took its place; apps of 0.0.17 and before still ask it"),
    // Admin is browser-only (owner, session 007); the server refuses device keys.
    ("admin_devices", "admin is browser-only"),
    ("admin_revoke_device", "admin is browser-only"),
    ("jobs_status", "admin is browser-only"),
    ("admin_sync_playlist_files", "admin is browser-only"),
    ("admin_import_playlist_dir", "admin is browser-only"),
    ("admin_sinks", "admin is browser-only"),
    ("set_lastfm_app", "admin is browser-only"),
    ("admin_users", "admin is browser-only"),
    ("admin_create_user", "admin is browser-only"),
    ("admin_set_admin", "admin is browser-only"),
    ("admin_set_guest", "admin is browser-only"),
    ("set_curator", "admin is browser-only"),
    ("admin_set_disabled", "admin is browser-only"),
    ("admin_delete_user", "admin is browser-only"),
    ("admin_restore_user", "admin is browser-only"),
    ("admin_logout_user", "admin is browser-only"),
    ("admin_set_password", "admin is browser-only"),
    // A person's own account actions take a browser session, never a device key (a stolen
    // key must not mint keys or lock its owner out: accounts.rs).
    ("my_devices", "a person's action: browser session only"),
    ("account_create_device", "a person's action: browser session only"),
    ("account_revoke_device", "a person's action: browser session only"),
    ("account_device_admin", "a person's action: browser session only (no key may raise itself)"),
    ("account_device_password", "a person's action: browser session only"),
    ("logout_everywhere", "a person's action: browser session only"),
    ("account_change_password", "a person's action: browser session only"),
    // The browser's half of pairing and of sign-in.
    ("device_approve", "the browser approves a pairing"),
    ("device_deny", "the browser denies a pairing"),
    ("device_pending", "the browser shows a pending pairing"),
    ("password_login", "browser sign-in (sets a cookie)"),
    ("logout", "browser sign-out"),
    ("device_sign_out", "revokes the key the sweep calls with; the app's own sign-out uses `Api::sign_out`"),
    ("oidc_login", "browser sign-in at the IdP"),
    ("oidc_callback", "the IdP's redirect back to the browser"),
    // Fetched by URL, not called: players get these signed in DTOs.
    ("stream", "a signed media URL the player fetches"),
    ("stream_copy", "a signed media URL the player fetches"),
    ("cover", "a signed image URL the UI fetches"),
    ("found_cover", "a signed image URL the UI fetches"),
    ("playlist_cover", "a signed image URL the UI fetches"),
    ("artist_image", "a signed image URL the UI fetches"),
    ("album_archive", "a ZIP the browser downloads by its link"),
    ("playlist_archive", "a ZIP the browser downloads by its link"),
    ("choose_artist_picture", "a picture file sent by the web's edit page; the apps have no picture picker yet"),
    ("unchoose_artist_picture", "goes with `choose_artist_picture`"),
    ("choose_album_cover", "like `choose_artist_picture`: the web's edit page sends the file"),
    ("unchoose_album_cover", "goes with `choose_album_cover`"),
    // The page's reads, bundled by the page itself (web/src/lib/api/patient.ts) and passed on as they are.
    ("batch", "the web UI bundles its own reads; the app's bridge passes them through"),
    // Where the files go is decided on the web page alone (Tidy up).
    ("moves", "moving files is browser-only"),
    ("file_move", "moving files is browser-only"),
    ("move_rules", "moving files is browser-only"),
    ("check_move_rules", "moving files is browser-only"),
    ("preview_move", "moving files is browser-only"),
    ("apply_move", "moving files is browser-only"),
    ("undo_move", "moving files is browser-only"),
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

/// What the sweep's calls failed with, as far as decoding goes: a 2xx answer whose body the
/// client could not read is a [`Decoded::Failed`]; any other outcome (a value, a 404) is fine here.
#[derive(Debug, Default)]
struct Seen {
    calls: usize,
    undecodable: Vec<String>,
}

impl Seen {
    fn note<T, E: DecodeFailure>(&mut self, r: &Result<T, E>) {
        self.calls += 1;
        if let Err(e) = r
            && let Some(why) = e.decode_failure()
        {
            self.undecodable.push(why);
        }
    }
}

/// The client error types, asked one question: did a body fail to decode? Each impl matches
/// its type's own decode variant, so a new error type has to say how it reports one.
trait DecodeFailure {
    fn decode_failure(&self) -> Option<String>;
}

impl DecodeFailure for Failure {
    fn decode_failure(&self) -> Option<String> {
        match self {
            Self::Decode(why) | Self::Unknown(why) => Some(why.clone()),
            Self::BadUrl(_) | Self::Unreachable(_) | Self::Away(_) | Self::Status { .. } => None,
        }
    }
}

impl DecodeFailure for QueueEditError {
    fn decode_failure(&self) -> Option<String> {
        match self {
            Self::Failed(f) => f.decode_failure(),
            Self::Conflict(_) => None,
        }
    }
}

impl DecodeFailure for LoginError {
    fn decode_failure(&self) -> Option<String> {
        match self {
            // reqwest's `.json()` reports an unreadable body as a decode error.
            Self::Http(e) if e.is_decode() => Some(e.to_string()),
            Self::BadUrl(_)
            | Self::Http(_)
            | Self::Refused { .. }
            | Self::Denied
            | Self::Expired
            | Self::Grant(_)
            | Self::Unsupported(_)
            | Self::Gated => None,
        }
    }
}

/// What a person parts again.
async fn call_splits(
    api: &chorus_client_core::api::Api,
    seen: &mut Seen,
    (track, rec, copy): (TrackUid, RecordingUid, CopyUid),
    (release, group, artist): (ReleaseUid, ReleaseGroupUid, ArtistUid),
) {
    seen.note(&api.split_recording(rec, &de(json!({"tracks": [track]}))).await);
    seen.note(&api.split_copies(rec, &de(json!({"copies": [copy], "title": "Another"}))).await);
    seen.note(&api.split_release(release, &de(json!({"tracks": [track]}))).await);
    seen.note(&api.split_release_group(group, &de(json!({"editions": [release]}))).await);
    seen.note(&api.split_artist(artist, &de(json!({"albums": [group], "disambiguation": "UK band"}))).await);
}

async fn call_scans(api: &chorus_client_core::api::Api, seen: &mut Seen) {
    // The library is so small that a scan may be over before it is cancelled.
    for _ in 0..200 {
        seen.note(&api.start_scan().await);
        let cancelled = api.cancel_scan().await;
        seen.note(&cancelled);
        if cancelled.is_ok() {
            break;
        }
    }
    seen.note(&api.scan_status().await);
}

/// What the listens add up to; apart, as one function making every call outgrows a test's stack.
async fn call_what_was_heard(api: &chorus_client_core::api::Api, seen: &mut Seen, rec: RecordingUid) {
    seen.note(&api.heard_albums(true, Some(30), 5).await);
    seen.note(&api.heard_songs(false, None, 5).await);
    seen.note(&api.skipped_songs(None, 5).await);
    seen.note(&api.heard_songs_of(ArtistUid::from_u128(77), 5).await);
    seen.note(&api.play_counts().await);
    seen.note(&api.song_played(rec).await);
    seen.note(&api.heard_artists(true, None, 5, false).await);
    seen.note(&api.heard_artists(true, None, 5, true).await);
    seen.note(&api.listen_stats(Some(30), 60).await);
    seen.note(&api.listen_recap(2026, Some(12), 60, true).await);
}

/// The library's lists; apart for the same reason.
async fn call_lists(api: &chorus_client_core::api::Api, seen: &mut Seen, artist: ArtistUid) {
    let fake: Uid<()> = Uid::from_u128(0x7e57_1001);
    seen.note(&api.genres().await);
    seen.note(&api.genre_index(None).await);
    seen.note(&api.genre_tracks(fake.cast(), 0, 10).await);
    seen.note(&api.genre_albums(fake.cast(), 0, 10).await);
    seen.note(&api.hidden_genres().await);
    seen.note(&api.recording_genres(fake.cast()).await);
    seen.note(&api.release_group_genres(fake.cast()).await);
    seen.note(&api.edit_genre(fake.cast(), &de(json!({}))).await);
    seen.note(&api.composers().await);
    seen.note(&api.composer_tracks(artist, 0, 10).await);
    seen.note(&api.label_albums("Quay & Sons", 0, 10).await);
    seen.note(&api.series("b1a9c0e9-d987-4042-ae91-78d6a3267d69").await);
    seen.note(&api.album_years().await);
    seen.note(&api.holed_albums().await);
    seen.note(&api.lossy_albums(5).await);
    seen.note(&api.spare_files(5).await);
    seen.note(&api.wanted().await);
    seen.note(&api.want_album("musicbrainz:b1a9c0e9-d987-4042-ae91-78d6a3267d69").await);
    seen.note(&api.forget_wanted(1).await);
    seen.note(&api.follow_artist("name:Quay", "Quay").await);
    seen.note(&api.unfollow_artist(1).await);
}

/// The radio and what it learned; apart for the same reason.
async fn call_the_radio(
    api: &chorus_client_core::api::Api,
    seen: &mut Seen,
    item: uuid::Uuid,
    artist: chorus_domain::id::ArtistUid,
) {
    seen.note(&api.start_radio(Some(item)).await);
    seen.note(&api.radio().await);
    seen.note(&api.turn_radio(chorus_domain::radio::Controls::default()).await);
    seen.note(&api.taste().await);
    seen.note(&api.say_artist(artist, 1).await);
    seen.note(&api.forget_artist(artist).await);
    seen.note(&api.say_genre("rock", 0).await);
    seen.note(&api.stop_radio().await);
}

/// The queue, plays, listens and their links.
async fn call_the_queue(
    server: &support::Server,
    api: &chorus_client_core::api::Api,
    seen: &mut Seen,
    (track, rec): (TrackUid, RecordingUid),
) {
    let fake: Uid<()> = Uid::from_u128(0x7e57_1001);
    seen.note(&api.queue().await);
    // Two songs, then nothing: that queue can be gone back to.
    let two = server.tracks.iter().map(|t| t.0).collect();
    let q = api.edit_queue(de(json!(0)), &QueueOp::Replace { tracks: two, start: 0 }).await.unwrap();
    let q = api.edit_queue(q.version, &QueueOp::Clear).await.unwrap();
    let past = api.past_queues().await.unwrap();
    seen.note(&api.past_queue(past[0].id).await);
    seen.note(&api.edit_queue(q.version, &QueueOp::Append { tracks: vec![track] }).await);
    seen.note(&api.post_plays(&[]).await);
    seen.note(&api.listens(None, Some(5)).await);
    seen.note(&api.playing_now().await);
    seen.note(&api.steer_app(fake.cast(), de(json!({"kind": "pause"}))).await);
    seen.note(&api.hand_app(fake.cast()).await);
    seen.note(&api.take_app(fake.cast()).await);
    Box::pin(call_what_was_heard(api, seen, rec)).await;
    seen.note(&api.delete_listen(fake.cast()).await);
    seen.note(&api.unlinked(Some(5), None).await);
    seen.note(&api.suspicious(None, Some(5)).await);
    let key = "0".repeat(32);
    seen.note(&api.link_text(&key, rec).await);
    seen.note(&api.unlink_text(&key, Some(true)).await);
    seen.note(&api.romanise(vec!["覚醒".into()]).await);
    seen.note(&api.find_listen(&key).await);
    seen.note(&api.resolve_listens().await);
}

/// Scrobble services and imports.
async fn call_services(api: &chorus_client_core::api::Api, seen: &mut Seen) {
    let fake: Uid<()> = Uid::from_u128(0x7e57_1001);
    seen.note(&api.sinks().await);
    seen.note(&api.set_listenbrainz_token("not a token", AccountTarget::default()).await);
    seen.note(&api.lastfm_start(AccountTarget::default()).await);
    seen.note(&api.lastfm_finish("not a token").await);
    seen.note(&api.set_sink_enabled(fake.cast(), true).await);
    seen.note(&api.set_sink_enabled(fake.cast(), false).await);
    seen.note(&api.retry_sink(fake.cast()).await);
    seen.note(&api.remove_sink(fake.cast()).await);
    let started = api.start_import(de(json!("listenbrainz")), vec![("x.json".into(), b"[]".to_vec())]).await;
    seen.note(&started);
    if let Ok(s) = &started {
        seen.note(&api.import(s.id).await);
    }
    seen.note(&api.imports().await);
    seen.note(&api.import(fake.cast()).await);
}

/// Logins (no key yet).
async fn call_logins(server: &support::Server, seen: &mut Seen) {
    let login = LoginServer::new(&server.url).unwrap();
    seen.note(&login.methods().await);
    seen.note(&login.offers().await);
    seen.note(&login.whoami(&server.key).await);
    seen.note(&login.pair_start("layers", DeviceKind::ChorusApp, false).await);
    seen.note(&login.pair_poll("no-such-code").await);
    let tokens = chorus_client_core::login::IdpTokens { id: "not.a.token".into(), access: None };
    seen.note(&login.idp_exchange(&tokens, "layers", DeviceKind::ChorusApp, false).await);
    seen.note(&login.password_token("owner", "not the password", "layers", DeviceKind::ChorusApp, false).await);
}

/// By a key that may not; and a guest's albums.
async fn call_libraries(api: &chorus_client_core::api::Api, seen: &mut Seen) {
    let fake: Uid<()> = Uid::from_u128(0x7e57_1001);
    seen.note(&api.admin_libraries().await);
    seen.note(&api.admin_add_library(&de(json!({"name": "Ben's", "path": "/nonexistent-chorus-dir/ben"}))).await);
    seen.note(&api.admin_set_library(fake.cast(), &de(json!({}))).await);
    seen.note(&api.admin_remove_library(fake.cast()).await);
    seen.note(&api.admin_use_library(fake.cast(), &de(json!({"library": fake}))).await);
    let far = "musicbrainz:5b11f4ce-a62d-471e-81fc-a69a8278c7da";
    seen.note(&api.add_guest_album(far).await);
    seen.note(&api.guest_albums().await);
    seen.note(&api.remove_guest_album(far).await);
}

/// A disc and a file, sent in pieces.
async fn call_what_is_sent(api: &chorus_client_core::api::Api, seen: &mut Seen) {
    let songs = json!([{"start": 0, "audio": true}, {"start": 9000, "audio": true}]);
    let disc = de(json!({"first": 1, "tracks": songs, "end": 20_000}));
    seen.note(&api.look_at_disc(&disc).await);
    let copy = api.copy_disc(&chorus_wire::discs::DiscCopyIn { disc, drive: String::new() }).await;
    seen.note(&copy);
    seen.note(&api.copy_disc_song(copy.unwrap().id, 1, 0, 0, vec![0; chorus_wire::discs::SECTOR]).await);
    let song = chorus_wire::uploads::NewUpload { name: "a.flac".into(), size: 9, beside: None };
    let begun = api.begin_upload(&song).await;
    seen.note(&begun);
    let upload = begun.unwrap().id;
    seen.note(&api.send_upload(upload, 0, vec![0; 4]).await);
    seen.note(&api.give_up_upload(upload).await);
}

/// A library beside the first, renamed and taken away: the files of a folder stay.
async fn call_a_library(server: &support::Server, granted: &chorus_client_core::api::Api, seen: &mut Seen) {
    let bens = server.dir.path().join("bens");
    let libraries = granted.admin_add_library(&de(json!({"name": "Ben's", "path": bens}))).await;
    seen.note(&libraries);
    let id = libraries.unwrap().libraries.pop().unwrap().id;
    seen.note(&granted.admin_libraries().await);
    let named = granted.admin_set_library(id, &de(json!({"name": "Ben's music"}))).await;
    seen.note(&named);
    assert_eq!(named.unwrap().libraries[1].name, "Ben's music");
    let left = granted.admin_remove_library(id).await;
    seen.note(&left);
    assert_eq!(left.unwrap().libraries.len(), 1);
    assert!(bens.is_dir());
}

/// Call every client-core method once against `server` (answers mostly don't matter: a 403 or
/// 404 still reached the route); what each call failed with is kept, to find decode failures.
#[allow(clippy::too_many_lines)] // one call per client method, in one place on purpose
async fn call_every_method(server: &support::Server) -> Seen {
    let api = server.api();
    let mut seen = Seen::default();
    let (track, rec) = server.tracks[0];
    let fake: Uid<()> = Uid::from_u128(0x7e57_1001);

    // Library reads, old and new, and the snapshots.
    let groups = api.release_groups(0, 10).await.unwrap();
    let group = groups.items[0].id;
    seen.note(&api.release_groups_after(0, 10).await);
    let page = api.release_group(group).await.unwrap();
    let release = page.default.rule_pick;
    seen.note(&api.release(release).await);
    seen.note(&api.recording(rec).await);
    seen.note(&api.recording_versions(rec).await);
    let copies = api.recording_copies(rec).await.unwrap();
    let copy = copies.copies[0].id;
    seen.note(&api.recording_lyrics(rec).await);
    seen.note(&api.fetch_recording_lyrics(rec).await);
    let of_none = LyricsSayIn { version: "none".into(), offset_ms: 0, first: false };
    seen.note(&api.say_recording_lyrics(rec, &of_none).await);
    seen.note(&api.write_own_lyrics(rec, &LyricsOwnIn { text: None }).await);
    let rec_id = rec.to_string();
    seen.note(&api.entity_sources(chorus_domain::rating::TargetKind::Recording, &rec_id).await);
    seen.note(&api.metadata_sources().await);
    let mb = chorus_wire::metadata::RecordRefDto {
        source: chorus_domain::source::Source::MusicBrainz,
        kind: "release".into(),
        external_id: "5b11f4ce-a62d-471e-81fc-a69a8278c7da".into(),
    };
    seen.note(&api.metadata_record(&mb).await);
    seen.note(&api.discogs_page("master/7").await);
    seen.note(&api.discogs_list("master/7", 1).await);
    seen.note(&api.discogs_search("Low Water", 1).await);
    let ask = chorus_wire::metadata::LookupIn {
        source: chorus_domain::source::Source::MusicBrainz,
        release: Some(release),
        recording: None,
        query: None,
        limit: None,
    };
    seen.note(&api.metadata_lookup(&ask).await);
    let record = chorus_wire::metadata::RecordRefDto {
        source: chorus_domain::source::Source::MusicBrainz,
        kind: "recording".into(),
        external_id: "5b11f4ce-a62d-471e-81fc-a69a8278c7da".into(),
    };
    let kind = chorus_domain::rating::TargetKind::Recording;
    seen.note(&api.link_entity_source(kind, &rec_id, record).await);
    seen.note(&api.unlink_entity_source(kind, &rec_id, chorus_domain::source::Source::MusicBrainz).await);
    let artist = api.snapshot_artists(0, 10).await.unwrap().items[0].id;
    seen.note(&api.artist_profile(artist).await);
    seen.note(&api.snapshot_release_groups(0, 10).await);
    seen.note(&api.snapshot_releases(0, 10).await);
    // "Use this value" on an edition's title, as its file states it.
    let edition = api.snapshot_releases(0, 10).await.unwrap().items[0].edition.id.to_string();
    let on_release = chorus_domain::rating::TargetKind::Release;
    let explored = api.entity_sources(on_release, &edition).await.unwrap();
    let title = explored.fields.iter().find(|f| f.field == "title").expect("a file states the title");
    let claim =
        chorus_wire::metadata::UseClaimIn { source: title.claims[0].source, value: title.claims[0].value.clone() };
    seen.note(&api.use_entity_claim(on_release, &edition, "title", &claim).await);
    seen.note(&api.snapshot_recordings(0, 10).await);
    seen.note(&api.snapshot_recording_copies(0, 10).await);
    seen.note(&api.artists_after(0, 10).await);
    seen.note(&api.artist(artist).await);
    seen.note(&api.artist_info(artist).await);
    seen.note(&api.artist_appears_on(artist).await);
    seen.note(&api.artist_played(artist).await);
    let group = api.snapshot_release_groups(0, 10).await.unwrap().items[0].group.id;
    seen.note(&api.release_group_info(group).await);
    seen.note(&api.albums_after(0, 10).await);
    seen.note(&api.album(release).await);
    seen.note(&api.tracks_after(0, 10).await);
    seen.note(&api.track(track).await);
    seen.note(&api.track_skips(track).await);
    seen.note(&api.track_look_up(track, false).await);
    seen.note(&api.track_waveform(track).await);
    seen.note(&api.library_stats().await);
    seen.note(&api.random_tracks(5, None, Some(1)).await);
    Box::pin(call_the_radio(&api, &mut seen, track.uuid(), artist)).await;
    seen.note(&api.shuffled(None).await);
    seen.note(&api.track_ids("name", 0).await);
    Box::pin(call_lists(&api, &mut seen, artist)).await;
    seen.note(&api.artist_info(fake.cast()).await);
    seen.note(&api.release_group_info(fake.cast()).await);
    seen.note(&api.search("archangel", Some(5)).await);
    seen.note(&api.sync(0, 10).await);
    seen.note(&api.sync_sums(SumKind::Artists, 0, 10).await);
    seen.note(&api.tell_kept(&KeptIn::default()).await);

    // Curation.
    seen.note(&api.edit_artist(artist, &de(json!({}))).await);
    seen.note(&api.edit_release(release, &de(json!({}))).await);
    seen.note(&api.edit_release_group(group, &de(json!({}))).await);
    seen.note(&api.edit_recording(rec, &de(json!({}))).await);
    seen.note(&api.edit_copy(copy, &de(json!({}))).await);
    seen.note(&api.move_track(track, &de(json!({"release": release}))).await);
    // Boxed, as `call_scans` below.
    Box::pin(call_splits(&api, &mut seen, (track, rec, copy), (release, group, artist))).await;
    seen.note(&api.credit_rules().await);
    seen.note(
        &api.put_credit_rule(&de(
            json!({"text": "A & B", "parts": [{"name": "A", "join": " & "}, {"name": "B", "join": ""}]}),
        ))
        .await,
    );
    seen.note(&api.reviews(None, None, 10, 0).await);
    seen.note(&api.streams().await);
    seen.note(&api.downloads().await);
    seen.note(&api.ask_downloads(vec![rec], None).await);
    seen.note(&api.forget_download(rec).await);
    seen.note(&api.clear_downloads(de(json!("failed"))).await);
    seen.note(&api.review(fake.cast()).await);
    seen.note(&api.decide_review(fake.cast(), de(json!("reject"))).await);
    seen.note(&api.decide_reviews(Vec::new()).await);
    seen.note(&api.history(None, None, None, 10).await);
    seen.note(&api.entity_history(de(json!("recording")), &rec.to_string(), 10).await);
    seen.note(&api.undo_event(fake.cast()).await);
    seen.note(&api.merge(LibraryRef::Recording(rec), LibraryRef::Recording(rec)).await);
    // Boxed: this function's calls fill a test thread's stack in a debug build.
    Box::pin(call_scans(&api, &mut seen)).await;

    // Personal marks and settings.
    seen.note(&api.set_like(rec, Some(de(json!("love")))).await);
    seen.note(&api.set_like(rec, None).await);
    seen.note(&api.likes(10).await);
    seen.note(&api.set_star(StarOn::ReleaseGroup(group), true).await);
    seen.note(&api.set_star(StarOn::ReleaseGroup(group), false).await);
    seen.note(&api.stars().await);
    seen.note(&api.set_rating(MarkOn::Recording(rec), Some(de(json!(4)))).await);
    seen.note(&api.set_rating(MarkOn::Recording(rec), None).await);
    seen.note(&api.ratings().await);
    seen.note(&api.set_exclusion(MarkOn::Recording(rec), de(json!("shuffle_radio")), true).await);
    seen.note(&api.set_exclusion(MarkOn::Recording(rec), de(json!("shuffle_radio")), false).await);
    seen.note(&api.exclusions(None).await);
    seen.note(&api.my_journal(None, Some(5)).await);
    seen.note(&api.undo_my_change(fake.cast()).await);
    seen.note(&api.copy_pins().await);
    seen.note(&api.set_copy_pin(rec, None, Some(copy)).await);
    seen.note(&api.set_copy_pin(rec, None, None).await);
    Box::pin(call_libraries(&api, &mut seen)).await;
    seen.note(&api.admin_library_dirs().await);
    seen.note(&api.admin_add_library_dir(&de(json!({"path": "/nonexistent-chorus-dir"}))).await);
    seen.note(&api.admin_set_library_dir(fake.cast(), &de(json!({}))).await);
    seen.note(&api.admin_remove_library_dir(fake.cast(), false).await);
    seen.note(&api.tag_writes().await);
    seen.note(&api.file_tags(&de(json!({"of": {"kind": "recording", "id": rec}, "fields": ["title"]}))).await);
    let write = api.preview_tag_write(&de(json!({"of": {"kind": "recording", "id": rec}}))).await;
    seen.note(&write);
    let (write, plan) = write.map_or_else(|_| ("none".to_owned(), String::new()), |w| (w.id, w.plan_hash));
    seen.note(&api.tag_write(&write, None).await);
    seen.note(&api.apply_tag_write(&write, &de(json!({"plan_hash": plan}))).await);
    seen.note(&api.undo_tag_write(&write).await);
    seen.note(&api.undo_tag_write_files(&write, &de(json!({"files": [0]}))).await);
    seen.note(&api.copy_rules().await);
    let rule = api.set_copy_rule(&de(json!({"target": {"level": "all"}, "prefer": "lossless"}))).await;
    seen.note(&rule);
    seen.note(&api.delete_copy_rule(rule.map_or(fake.cast(), |r| r.id)).await);
    seen.note(&api.my_settings().await);
    seen.note(&api.set_my_settings(&de(json!({}))).await);
    seen.note(&api.alerts().await);
    let found = api.discover_search("karma police", 5, 200).await;
    seen.note(&found);
    let hit = found.unwrap().hits.remove(0).hit.unwrap();
    seen.note(&api.materialise(&hit).await);
    Box::pin(call_what_is_sent(&api, &mut seen)).await;
    seen.note(&api.discover_providers().await);
    seen.note(&api.discover_home().await);
    seen.note(&api.related_artists(artist).await);
    seen.note(&api.artist_songs(&format!("chorus:{artist}")).await);
    seen.note(&api.found_artist_info(&format!("chorus:{artist}")).await);
    seen.note(&api.found_album_info("musicbrainz:5b11f4ce-a62d-471e-81fc-a69a8278c7da").await);
    seen.note(&api.dismiss_artist(de(json!("8f6bd1e4-fbe1-4f50-aa9b-94c450ec0f11")), true).await);
    // The fixed source lists a song that isn't here, so it has to be found.
    let full = api.full_album("musicbrainz:5b11f4ce-a62d-471e-81fc-a69a8278c7da").await;
    seen.note(&full);
    let song = full.unwrap().tracks.pop().unwrap().play;
    let chorus_wire::whole::PlayWithDto::Find { id } = song else { panic!("{song:?}") };
    seen.note(&api.find_song(&id).await);
    seen.note(&api.full_artist(&format!("chorus:{artist}")).await);
    seen.note(&api.save_album("musicbrainz:5b11f4ce-a62d-471e-81fc-a69a8278c7da").await);
    // A device key reads and sets its OWN device's stream-quality override (session 013).
    seen.note(&api.set_device_stream_quality(server.device, None).await);
    seen.note(&api.device_stream_quality(server.device).await);
    seen.note(&api.admin_settings().await);
    // The admin routes again as an admin's browser session: their 2xx bodies decode too.
    let admin = server.admin_api();
    seen.note(&admin.admin_settings().await);
    seen.note(&admin.set_admin_settings(&de(json!({}))).await);
    seen.note(&admin.admin_library_dirs().await);
    seen.note(&admin.admin_extractor().await);
    // And as a device granted `admin` (the owner, 2026-12-13: "admin in apps too"): a real
    // folder added, changed and removed; a real setting changed and taken back.
    let granted = chorus_client_core::api::Api::new(&server.url, server.admin_listed_key().await).unwrap();
    let extra = server.dir.path().join("lib").join("extra");
    std::fs::create_dir_all(&extra).unwrap();
    let dirs = granted.admin_add_library_dir(&de(json!({"path": extra}))).await;
    seen.note(&dirs);
    let added = dirs.ok().and_then(|ds| ds.into_iter().find(|d| d.path.ends_with("extra")));
    let added = added.expect("the granted key added a library folder");
    seen.note(&granted.admin_set_library_dir(added.id, &de(json!({"label": "Extra"}))).await);
    seen.note(&granted.admin_remove_library_dir(added.id, false).await);
    Box::pin(call_a_library(server, &granted, &mut seen)).await;
    seen.note(&granted.admin_overview().await);
    seen.note(&granted.admin_storage().await);
    seen.note(&granted.admin_empty_cache(chorus_wire::status::CacheName::Art).await);
    seen.note(&granted.admin_discs().await);
    seen.note(&granted.admin_copy_disc_again(1).await);
    seen.note(&granted.admin_sources().await);
    seen.note(&granted.admin_log(Some(chorus_wire::status::LogLevel::Error)).await);
    seen.note(&granted.admin_background().await);
    seen.note(&granted.admin_run_background("housekeeping").await);
    seen.note(&granted.admin_stop_background("housekeeping").await);
    seen.note(&granted.preview_download_pattern(&de(json!({"pattern": "{artist}/{title}"}))).await);
    let changed = granted.set_admin_settings(&de(json!({"stream_cache_gb": 7}))).await;
    let change = changed.ok().and_then(|p| p.history.into_iter().next()).expect("the granted key changed a setting");
    seen.note(&granted.undo_admin_setting(&change.id.to_string()).await);
    seen.note(&api.set_extractor_hold(false, None).await);
    seen.note(&api.check_extractor().await);
    seen.note(&api.upload_youtube_cookies("none".into()).await);
    seen.note(&api.remove_youtube_cookies().await);
    seen.note(&api.set_admin_settings(&de(json!({}))).await);
    seen.note(&api.undo_admin_setting(&fake.to_string()).await);

    // Playlists.
    let made = api.create_playlist("Layers", None).await.unwrap();
    let pl = made.id;
    let loved: SmartRules = de(json!({"rules": [{"about": "loved", "yes": true}]}));
    seen.note(&api.playlists().await);
    seen.note(&api.playlist(pl).await);
    seen.note(&api.patch_playlist(pl, &de(json!({}))).await);
    seen.note(&api.preview_smart_playlist(&loved).await);
    seen.note(&api.create_smart_playlist("Loved", loved).await);
    seen.note(&api.copy_playlist(pl, &de(json!({}))).await);
    let added = api.add_entries(pl, vec![rec], None).await.unwrap();
    let entry = added.entries[0];
    seen.note(&api.move_entry(pl, entry, None).await);
    seen.note(&api.playlists_holding(rec).await);
    seen.note(&api.like_all(pl, false).await);
    seen.note(&api.match_entry(pl, entry, rec).await);
    seen.note(&api.find_entry(pl, entry).await);
    seen.note(&api.remove_entries(pl, vec![entry]).await);
    seen.note(&api.playlist_history(pl, None, Some(5)).await);
    seen.note(&api.undo_playlist_edit(pl, fake.cast()).await);
    seen.note(&api.set_member(pl, "nobody", None).await);
    seen.note(&api.transfer_playlist(pl, "nobody").await);
    // Without an account there, and with no address at all: nobody outside is asked.
    seen.note(&api.put_on_listenbrainz(pl, false).await);
    seen.note(&api.take_off_listenbrainz(pl, false).await);
    seen.note(&api.follow_playlist("nowhere").await);
    let folder = api.create_folder("Folder", None).await.unwrap().id;
    seen.note(&api.patch_folder(folder, &de(json!({}))).await);
    seen.note(&api.delete_folder(folder, de(json!("keep"))).await);
    seen.note(&api.deleted_imports().await);
    seen.note(&api.restore_import("nowhere.m3u8").await);
    seen.note(&api.delete_playlist(pl).await);
    seen.note(&api.deleted_playlists().await);
    seen.note(&api.restore_playlist(pl).await);
    seen.note(&api.delete_playlist(pl).await);

    // Boxed, as `call_scans` above.
    Box::pin(call_the_queue(server, &api, &mut seen, (track, rec))).await;
    Box::pin(call_services(&api, &mut seen)).await;
    Box::pin(call_logins(server, &mut seen)).await;
    seen
}

#[tokio::test]
async fn every_operation_is_reached_by_a_client_method_or_exempt_with_a_reason() {
    let server = support::start().await;
    Box::pin(call_every_method(&server)).await;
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

/// The sweep's edits carry nothing (`{}` answers 400), so the edit routes and their undos get
/// one real change each here: their 2xx bodies are then decoded too. Each must succeed.
async fn call_with_real_changes(server: &support::Server, seen: &mut Seen) {
    let api = server.api();
    let (_, rec) = server.tracks[0];
    let group = api.release_groups(0, 10).await.unwrap().items[0].id;
    let release = api.release_group(group).await.unwrap().default.rule_pick;
    let artist = api.snapshot_artists(0, 10).await.unwrap().items[0].id;
    let copy = api.recording_copies(rec).await.unwrap().copies[0].id;
    let mut ok = |what: &str, failed: Option<String>| {
        assert!(failed.is_none(), "{what}: {failed:?}");
        seen.calls += 1;
    };
    ok(
        "edit_artist",
        api.edit_artist(artist, &de(json!({"name": "Burial (edited)"}))).await.err().map(|e| e.to_string()),
    );
    ok(
        "edit_release",
        api.edit_release(release, &de(json!({"title": "Untrue (edited)"}))).await.err().map(|e| e.to_string()),
    );
    ok(
        "edit_release_group",
        api.edit_release_group(group, &de(json!({"primary_type": "ep"}))).await.err().map(|e| e.to_string()),
    );
    ok(
        "edit_recording",
        api.edit_recording(rec, &de(json!({"title": "Archangel (edited)"}))).await.err().map(|e| e.to_string()),
    );
    ok("edit_copy", api.edit_copy(copy, &de(json!({"provenance": "purchase"}))).await.err().map(|e| e.to_string()));
    let last = api.history(None, None, None, 1).await.unwrap().items[0].id;
    ok("undo_event", api.undo_event(last).await.err().map(|e| e.to_string()));
    api.set_like(rec, Some(de(json!("love")))).await.unwrap();
    let mine = api.my_journal(None, Some(1)).await.unwrap().items[0].id;
    ok("undo_my_change", api.undo_my_change(mine).await.err().map(|e| e.to_string()));
    let row = server.store.tracks_page(10, 0).await.unwrap().into_iter().find(|t| t.recording_uid == rec).unwrap();
    let words = Version::from_text("[00:01.00] Tell me", LyricsKind::Original, None).unwrap();
    let mut tx = server.store.write().await.unwrap();
    tx.replace_fetched_lyrics(row.recording, LyricsSource::Lrclib, &[words]).await.unwrap();
    tx.commit().await.unwrap();
    let version = api.recording_lyrics(rec).await.unwrap().versions[0].id.clone();
    let say = LyricsSayIn { version, offset_ms: 500, first: true };
    ok("say_recording_lyrics", api.say_recording_lyrics(rec, &say).await.err().map(|e| e.to_string()));
    ok("set_copy_pin", api.set_copy_pin(rec, None, Some(copy)).await.err().map(|e| e.to_string()));
    ok("clear_copy_pin", api.set_copy_pin(rec, None, None).await.err().map(|e| e.to_string()));
}

/// What takes a genre, a second person, two songs that are one, or a listen the library doesn't know:
/// each is made here, so these answer 2xx too.
async fn call_with_more_in_the_library(server: &support::Server) {
    let api = server.api();
    let mut added = Vec::new();
    // On two albums: on one, a merge makes their two tracks one, and there is nothing to split.
    for (n, title, album) in [(3, "Raver", "Untrue"), (4, "Raver (Live)", "On Stage")] {
        let mut f = file(&format!("Sync/Burial/{album}/0{n}.opus"), title, n, Codec::Opus);
        f.tags.album = album.into();
        f.tags.genres = vec!["Dubstep".into()];
        let (rec, track) = add_file(&server.store, &f).await;
        added.push((
            server.store.uid_of(rec).await.unwrap().unwrap(),
            server.store.uid_of(track).await.unwrap().unwrap(),
        ));
    }
    let [(rec, track), (live, _)] = added[..] else { unreachable!("two were added") };
    let client = server.store.devices().await.unwrap()[0].id;
    let mut tx = server.store.write().await.unwrap();
    tx.create_user(&chorus_domain::user::UserName::parse("friend").unwrap(), false).await.unwrap();
    let mut text = ListenText::new("Radiohead", "Karma Police", None).unwrap();
    text.duration = Some(DurationMs(264_000));
    let at = UnixMs(1_700_000_000_000);
    let listen = NewListen { user: server.user, at, text, origin: ListenOrigin::External { client }, recording: None };
    tx.insert_listen(&listen, None, None).await.unwrap();
    tx.commit().await.unwrap();

    api.edit_recording(rec, &de(json!({"genres": ["Ambient"]}))).await.unwrap();
    let own = api.recording_genres(rec).await.unwrap();
    assert!(own.by_hand && own.genres == ["Ambient"], "{own:?}");
    api.edit_recording(rec, &de(json!({"genres": null}))).await.unwrap();
    let album = api.release_groups(0, 5).await.unwrap().items[0].id;
    api.release_group_genres(album).await.unwrap();

    let at = format!("chorus:{}", api.release_group(album).await.unwrap().default.rule_pick);
    let wanted = api.want_album(&at).await.unwrap();
    assert_eq!(api.wanted().await.unwrap().albums, std::slice::from_ref(&wanted));
    api.forget_wanted(wanted.id).await.unwrap();
    let followed = api.follow_artist("name:Burial", "Burial").await.unwrap();
    api.unfollow_artist(followed.id).await.unwrap();

    let genre = api.genres().await.unwrap()[0].id;
    api.genre_tracks(genre, 0, 10).await.unwrap();
    api.genre_albums(genre, 0, 10).await.unwrap();
    let renamed = api.edit_genre(genre, &de(json!({"name": "Bass Music", "hidden": true}))).await.unwrap();
    assert_eq!(api.hidden_genres().await.unwrap()[0].name, "Bass Music");
    for event in renamed.iter().rev() {
        api.undo_event(event.id).await.unwrap();
    }

    let key = api.unlinked(None, None).await.unwrap().items.remove(0).key;
    api.find_listen(&key).await.unwrap();
    api.link_text(&key, rec).await.unwrap();
    api.unlink_text(&key, Some(true)).await.unwrap();
    let heard = api.listens(None, Some(50)).await.unwrap();
    api.delete_listen(heard.iter().find(|l| l.key == key).unwrap().id).await.unwrap();

    api.merge(LibraryRef::Recording(live), LibraryRef::Recording(rec)).await.unwrap();
    api.split_recording(rec, &de(json!({"tracks": [track]}))).await.unwrap();
    // Two files of one song: the first can leave.
    let mut twin = file("Sync/Burial/Untrue/03.flac", "Raver", 3, Codec::Flac);
    twin.tags.genres = vec!["Dubstep".into()];
    let (twin, _) = add_file(&server.store, &twin).await;
    let twin = server.store.uid_of(twin).await.unwrap().unwrap();
    let copies = api.recording_copies(twin).await.unwrap().copies;
    if copies.len() < 2 {
        api.merge(LibraryRef::Recording(rec), LibraryRef::Recording(twin)).await.unwrap();
    }
    api.split_copies(twin, &de(json!({"copies": [copies[0].id], "title": "Another"}))).await.unwrap();

    let list = api.create_playlist("For two", None).await.unwrap().id;
    api.add_entries(list, vec![rec], None).await.unwrap();
    let edit = api.playlist_history(list, None, Some(5)).await.unwrap().items[0].id;
    api.undo_playlist_edit(list, edit).await.unwrap();
    api.set_member(list, "friend", Some(de(json!("editor")))).await.unwrap();
    api.transfer_playlist(list, "friend").await.unwrap();
}

/// A playlist kept at ListenBrainz and one followed there, with the server's stand-in for it.
async fn call_with_playlists_at_listenbrainz(server: &support::Server) {
    let api = server.api();
    api.set_listenbrainz_token("good", AccountTarget::default()).await.unwrap();
    let list = api.create_playlist("For everybody", None).await.unwrap().id;
    let id = server.store.playlists(server.user).await.unwrap().into_iter().find(|p| p.uid == list).unwrap().id;
    // ListenBrainz takes only songs MusicBrainz knows.
    let hints = EntryHints {
        title: Some("Closer".into()),
        recording_mbid: Some("13dd61c7-ce73-4e97-9f0c-9f0e53144411".into()),
        ..EntryHints::default()
    };
    let song = NewEntry { matched: EntryMatch::Unresolved, hints };
    let mut tx = server.store.write().await.unwrap();
    tx.add_playlist_entries(server.user, id, Place::End, &[song]).await.unwrap();
    tx.commit().await.unwrap();
    let on = api.put_on_listenbrainz(list, true).await.unwrap();
    assert!(on.public && on.songs == 1);
    api.take_off_listenbrainz(list, true).await.unwrap();
    let address = "https://listenbrainz.org/playlist/32eb8dad-da2e-4f70-bddf-be573556ae6c";
    assert_eq!(api.follow_playlist(address).await.unwrap().name, "Rain");
}

/// What takes an open question in the inbox, or a scrobble account.
async fn call_with_a_question_and_an_account(server: &support::Server) {
    let api = server.api();
    // One song on two albums, a little apart in length: identify isn't sure, so it asks.
    for (n, album, ms) in [(5, "Hounds of Love", 309_000), (6, "The Whole Story", 313_500)] {
        let mut f = file(&format!("Sync/Kate Bush/{album}/0{n}.opus"), "Cloudbusting", n, Codec::Opus);
        f.tags.album = album.into();
        f.tags.artists = vec![artist("Kate Bush")];
        f.tags.album_artists = vec![artist("Kate Bush")];
        f.duration = Some(DurationMs(ms));
        add_file(&server.store, &f).await;
    }
    let mut tx = server.store.write().await.unwrap();
    assert!(tx.identify().await.unwrap().reviews_opened > 0, "the pair is a question");
    add_account(&mut tx, server.user, Sink::ListenBrainz).await;
    tx.commit().await.unwrap();

    let question = api.reviews(None, None, 5, 0).await.unwrap().items[0].id;
    api.review(question).await.unwrap();
    api.decide_review(question, Verdict::Reject).await.unwrap();

    let series = "b1a9c0e9-d987-4042-ae91-78d6a3267d69";
    newest_album_in_series(&server.store, series, "The Bootleg Series").await;
    assert_eq!(api.series(series).await.unwrap().albums.len(), 1);

    let account = api.sinks().await.unwrap().accounts[0].id;
    api.set_sink_enabled(account, false).await.unwrap();
    api.set_sink_enabled(account, true).await.unwrap();
    api.retry_sink(account).await.unwrap();

    api.set_listenbrainz_token("good", AccountTarget::default()).await.unwrap();
    let started = api.lastfm_start(AccountTarget::default()).await.unwrap();
    api.lastfm_finish(&started.token).await.unwrap();
}

/// Both sign-ins of a server without an identity provider, up to the new device's key.
async fn sign_in_to_the_end(server: &support::Server) {
    let login = LoginServer::new(&server.url).unwrap();
    let password = "correct horse battery";
    let phc = chorus_auth::password::hash_password(password).unwrap();
    let mut tx = server.store.write().await.unwrap();
    assert!(tx.set_password_hash(server.user, Some(&phc)).await.unwrap());
    tx.commit().await.unwrap();
    let new = login.password_token("owner", password, "by password", DeviceKind::ChorusApp, false).await.unwrap();
    assert_eq!(login.whoami(&new.api_key).await.unwrap(), "owner");

    let started = login.pair_start("by code", DeviceKind::ChorusApp, false).await.unwrap();
    let browser = reqwest::Client::new()
        .post(format!("{}/api/auth/device/approve", server.url))
        .bearer_auth(&server.admin_session)
        .json(&json!({"user_code": started.user_code}));
    let approved = browser.send().await.unwrap();
    assert!(approved.status().is_success(), "{}", approved.text().await.unwrap());
    let Poll::Done(new) = login.pair_poll(&started.device_code).await.unwrap() else {
        panic!("the browser approved the pairing");
    };
    assert_eq!(login.whoami(&new.api_key).await.unwrap(), "owner");
}

/// Operations the sweep can't get a 2xx from, each with one it does get: both answer with the same type
/// (checked against the document), so the body is decoded there. A stale entry (the sweep now gets
/// a 2xx, or the operation is gone) fails, as in [`EXEMPT`].
const SAME_ANSWER: &[(&str, &str)] = &[
    // The test server runs no extractor updater (409).
    ("admin_extractor_hold", "admin_extractor"),
    // Nor an extractor (409).
    ("admin_extractor_set_cookies", "admin_extractor"),
    ("admin_extractor_remove_cookies", "admin_extractor"),
    // The only disc is still being sent (404).
    ("admin_copy_disc_again", "admin_discs"),
    // Needs an identity provider.
    ("oidc_device_exchange", "token"),
    // The fixture's songs are only rows: nothing is written, so nothing is taken back.
    ("undo_tag_write", "apply_tag_write"),
    // No app of another API plays here (409): `plays::a_queue_moves_between_an_app_and_chorus` takes one's.
    ("take_app", "past_queue"),
    ("undo_tag_write_files", "apply_tag_write"),
];

/// The type an operation answers with when it succeeds, as the document names it.
fn answer_type(spec: &Value, op: &str) -> Option<String> {
    let of = spec["paths"].as_object()?.values().flat_map(|item| item.as_object().into_iter().flatten());
    let (_, found) = of.into_iter().find(|(_, o)| o["operationId"] == op)?;
    let (_, answer) = found["responses"].as_object()?.iter().find(|(code, _)| code.starts_with('2'))?;
    Some(answer["content"]["application/json"]["schema"]["$ref"].as_str()?.to_owned())
}

/// API ↔ client decoding (G-077): every 2xx body the server sends
/// to a client-core method decodes. Driven by the OpenAPI document, not a list: each operation
/// that declares a JSON success body is either answered 2xx somewhere in the sweep (and then
/// no call may have failed to decode), exempt from the client (layer parity's [`EXEMPT`]), or
/// in [`SAME_ANSWER`] beside one with the same body.
#[tokio::test]
async fn every_2xx_answer_decodes_in_client_core() {
    let server = support::start_linked().await;
    // The real changes first, on the fresh fixture (the sweep's splits and merges reshape it).
    let mut changes = Seen::default();
    Box::pin(call_with_real_changes(&server, &mut changes)).await;
    let mut seen = Box::pin(call_every_method(&server)).await;
    seen.calls += changes.calls;
    Box::pin(call_with_more_in_the_library(&server)).await;
    Box::pin(call_with_playlists_at_listenbrainz(&server)).await;
    Box::pin(call_with_a_question_and_an_account(&server)).await;
    Box::pin(sign_in_to_the_end(&server)).await;
    assert!(seen.calls > 100, "the sweep ran ({} calls)", seen.calls);
    assert!(seen.undecodable.is_empty(), "2xx answers client-core could not decode: {:#?}", seen.undecodable);

    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    // Each operation's answers in the sweep, by status.
    let mut statuses: BTreeMap<String, BTreeSet<u16>> = BTreeMap::new();
    for (method, path, status) in server.answers.lock().unwrap().iter() {
        if let Some(op) = operation(&spec, method, path) {
            statuses.entry(op).or_default().insert(*status);
        }
    }
    let answered_2xx: BTreeSet<&str> =
        statuses.iter().filter(|(_, s)| s.iter().any(|s| (200..300).contains(s))).map(|(op, _)| op.as_str()).collect();
    // Every operation whose document declares a JSON body on a 2xx answer.
    let mut with_body = BTreeSet::new();
    for item in spec["paths"].as_object().unwrap().values() {
        for op in item.as_object().unwrap().values() {
            let Some(id) = op.get("operationId").and_then(Value::as_str) else { continue };
            let json_2xx = op["responses"].as_object().into_iter().flatten().any(|(code, r)| {
                code.starts_with('2') && r["content"].as_object().is_some_and(|c| c.keys().any(|k| k.contains("json")))
            });
            if json_2xx {
                with_body.insert(id.to_owned());
            }
        }
    }
    assert!(with_body.len() > 50, "the document's operations were read ({})", with_body.len());
    let exempt: BTreeSet<&str> = EXEMPT.iter().map(|(op, _)| *op).collect();
    let no_2xx: BTreeMap<&str, &str> = SAME_ANSWER.iter().copied().collect();
    let untested: Vec<_> = with_body
        .iter()
        .filter(|op| {
            !answered_2xx.contains(op.as_str()) && !exempt.contains(op.as_str()) && !no_2xx.contains_key(op.as_str())
        })
        .map(|op| (op, statuses.get(op)))
        .collect();
    assert!(
        untested.is_empty(),
        "operations whose 2xx body the sweep never decoded (with the statuses it got): {untested:?}"
    );
    let stale: Vec<_> =
        no_2xx.keys().filter(|op| answered_2xx.contains(**op) || !with_body.contains(**op)).copied().collect();
    assert!(stale.is_empty(), "SAME_ANSWER entries that are answered 2xx now, or gone: {stale:?}");
    for (op, twin) in no_2xx {
        assert!(answered_2xx.contains(twin), "{twin}, which stands for {op}, is answered 2xx");
        let of = answer_type(&spec, op);
        assert!(of.is_some() && of == answer_type(&spec, twin), "{op} answers as {twin} does: {of:?}");
    }
}
