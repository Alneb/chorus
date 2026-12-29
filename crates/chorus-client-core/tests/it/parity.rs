//! API ↔ mirror parity (docs/design/MIRROR.md §The parity test; owner, session 007): every GET
//! operation in the server's OpenAPI document is either **mirrored**, and then answers the same
//! through `Reads` on the server and on a synced mirror for every id the fixture holds, or
//! **online-only** with a stated reason. A new GET route in neither list fails here, so it must
//! choose. Every mirrored kind of `/api/sync` change must also occur in the fixture's mutations.
//!
//! Answers are compared as JSON with signed URLs cut at `?` (`mirror::unsigned`): signatures
//! expire, paths don't.

use crate::support;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

use chorus_client_core::api::{Api, MarkOn, StarOn};
use chorus_client_core::mirror::{DocKey, Mirror, unsigned};
use chorus_client_core::reads::{ReadError, ReadResult, Reads};
use chorus_client_core::sync::SyncEngine;
use chorus_client_core::writes::{Op, StarTarget};
use chorus_domain::audio::Codec;
use chorus_domain::copy_rule::Network;
use chorus_domain::id::{ArtistUid, PlaylistUid, RecordingUid, ReleaseGroupUid, ReleaseUid, TrackUid, Uid};
use chorus_domain::queue::{QueueOp, QueueVersion};
use chorus_domain::rating::{ExclusionScope, Stars};
use chorus_store::testutil::{add_file, file};
use chorus_store::{Actor, Decision, MergeKind};
use chorus_wire::per_user::{CopyRuleIn, PreferDto, RuleTargetDto, TargetRef};
use chorus_wire::settings::UserSettingsPatch;
use chorus_wire::sync::SyncChange;
use serde::Serialize;
use serde_json::{Value, json};

/// GET operations a mirror answers (by OpenAPI operation id). Each is compared below.
const MIRRORED: &[&str] = &[
    "list_release_groups",
    "get_release_group",
    "get_release",
    "get_recording",
    "list_recording_copies",
    "get_artist_profile",
    "list_playlists",
    "get_playlist",
    "list",
    "stars",
    "ratings",
    "exclusions",
    "get",
    "my_settings",
    "copy_rules",
];

/// GET operations only the server answers, and why (MIRROR.md, open question 1: the default).
const ONLINE_ONLY: &[(&str, &str)] = &[
    ("alerts", "alerts are what needs the user NOW; a sync change says when to ask again"),
    ("discover_search", "the server makes every provider call; remote hits are stateless (DISCOVERY.md §6)"),
    ("album_people", "thousands of people who are no artists here: on every device they would swell the mirror"),
    ("taste_map", "made by the server once a day from its whole listen history and the map of music"),
    ("discover_home", "another list every day, from the server's whole listen history and artist graph"),
    ("list_recording_versions", "asked of the providers each time; those played become copies, which are mirrored"),
    ("discover_album", "the provider's or a source's list; the mirror holds only what is here"),
    ("discover_artist_songs", "the catalogue's or a provider's list; the mirror holds only what is here"),
    ("discover_concerts", "asked of YouTube each time somebody wants them"),
    ("discover_artist_info", "asked of the sources about somebody the library, and so the mirror, doesn't have"),
    ("discover_album_info", "asked of the sources about an album the library, and so the mirror, doesn't have"),
    ("discover_artist", "the provider's or a source's list; the mirror holds only what is here"),
    ("discover_related_artists", "mostly artists the library, and so the mirror, doesn't have"),
    ("track_waveform", "the server measures the file; offline the bar is plain"),
    ("track_skips", "asked while a stream plays, and streams need the server"),
    ("track_look_up", "asked before a stream is fetched, and YouTube needs the network too"),
    ("streams", "live server state: how the streams playing now are going"),
    ("discover_providers", "live provider and extractor health"),
    ("admin_devices", "admin: the server's live state"),
    ("admin_extractor", "admin: the server's live state"),
    ("admin_sinks", "admin: the server's live state"),
    ("admin_users", "admin: the server's live state"),
    ("admin_settings", "admin: the server's live state"),
    ("admin_library_dirs", "admin: the server's live state"),
    ("admin_libraries", "admin: the server's live state"),
    ("jobs_status", "admin: the server's live state"),
    ("admin_overview", "admin: the running server's state (uptime, disks, problems)"),
    ("admin_storage", "admin: the server's disk right now"),
    ("admin_discs", "admin: the server's own CD drives"),
    ("admin_sources", "admin: what the running server heard from outside services"),
    ("admin_log", "admin: the running server's recent log"),
    ("admin_reports", "admin: what went wrong, for whoever runs the server"),
    ("admin_background", "admin: what the running server does by itself"),
    ("scan_status", "curation: live server state"),
    ("tag_writes", "curation: what the server did to its own files"),
    ("tag_write", "curation: what the server does to its own files"),
    ("song_folders", "curation: the server's own files, by folder"),
    ("moves", "curation: what the server did to its own files"),
    ("file_move", "curation: what the server does to its own files"),
    ("move_rules", "curation: what the server does to its own files"),
    ("methods", "login, before any mirror exists"),
    ("bandcamp_notes", "a shop's page as it stands"),
    ("bandcamp_lists", "a shop's answer as it stands, read there each time"),
    ("bandcamp", "a shop's answers as they stand: what was bought and what is on its way"),
    ("me", "the account, read at login"),
    ("my_devices", "devices come live from Chorus Connect"),
    ("device_stream_quality", "a person's account setting, read live from a browser session"),
    ("account_device_password", "a secret, derived on demand"),
    ("events", "the event socket itself"),
    ("changes", "the change log itself"),
    ("snapshot_release_groups", "the mirror's bootstrap itself"),
    ("snapshot_releases", "the mirror's bootstrap itself"),
    ("snapshot_recordings", "the mirror's bootstrap itself"),
    ("snapshot_recording_copies", "the mirror's bootstrap itself"),
    ("snapshot_artists", "the mirror's bootstrap itself"),
    ("sync_sums", "what the mirror compares itself with"),
    ("list_history", "curation journal: online-only"),
    ("my_journal", "a private journal: online, like the library journal"),
    ("copy_pins", "their effect is mirrored: each copy list says `pinned`"),
    (
        "list_recording_lyrics",
        "lyrics: fetched as a song plays and cached on disk per recording (`lyrics::LyricsStore`)",
    ),
    ("list_credit_rules", "curation: the owner edits rules online; the mirror holds their effect"),
    ("entity_history", "curation journal: online-only"),
    ("list_reviews", "curation inbox: online-only"),
    ("downloads", "live server state; a fetched song reaches the mirror as a file"),
    ("get_review", "curation inbox: online-only"),
    ("library_stats", "curation dashboard: online-only"),
    ("genres", "every source keeps changing them; offline `flat` reads the index the sync last got (GENRES.md)"),
    ("genre_tracks", "see genres"),
    ("genre_albums", "see genres"),
    ("genre_index", "what the sync keeps for the three above"),
    ("recording_genres", "curation: to correct them, online-only"),
    ("release_group_genres", "see recording_genres"),
    ("hidden_genres", "curation: to show one again, online-only"),
    ("composers", "the server's list; offline `flat` derives it"),
    ("composer_tracks", "the server's order of albums; offline `flat` derives it"),
    ("label_albums", "clients with a mirror read the labels of its albums"),
    ("series", "opened from an album's information, which is asked for too"),
    ("album_years", "clients with a mirror count the years of its albums"),
    ("holed_albums", "a tool for tidying the server's files: online-only"),
    ("lossy_albums", "see holed_albums"),
    ("spare_files", "see holed_albums"),
    ("wanted", "what the server looks for on its own; asked when its page is opened"),
    ("artist_appears_on", "for the web's artist page; a client with a mirror can read the credits of its songs"),
    ("artist_info", "long texts read now and then: from the server (ARTIST-INFO.md)"),
    ("release_group_info", "see artist_info"),
    ("recording_info", "see artist_info"),
    ("track_ids", "the library in the server's order, for a long queue: online-only"),
    ("shuffled", "the library in the server's shuffled order: online-only"),
    ("mix_around", "a mix around something is drawn from the whole library by the server: online-only"),
    ("radio", "the server chooses the songs of a radio: online-only"),
    ("taste", "worked out by the server from all the plays: online-only"),
    ("past_queues", "queues left before are the server's to remember: online-only"),
    ("past_queue", "see past_queues"),
    ("random_tracks", "a random mix is drawn from the whole library by the server: online-only"),
    ("entity_sources", "the sources explorer: claim lists are large, online-only (METADATA.md §17 Q7)"),
    ("metadata_sources", "the sources explorer: live server state"),
    ("metadata_record", "a source's record: the server's copy or the source itself, online-only"),
    ("discogs_page", "Discogs lets nobody keep its pages: online-only"),
    ("discogs_list", "see discogs_page"),
    ("discogs_search", "see discogs_page"),
    ("listens", "listens and link management: online-only"),
    ("playing_now", "what another client plays now is only known online"),
    ("heard_albums", "counted from the listens, which aren't mirrored"),
    ("heard_songs", "see heard_albums"),
    ("play_counts", "what the sync keeps for a shuffle made here"),
    ("song_played", "see heard_albums"),
    ("artist_played", "see heard_albums"),
    ("heard_artists", "see heard_albums"),
    ("listen_stats", "see heard_albums"),
    ("listen_recap", "see heard_albums"),
    ("wrapped", "see heard_albums"),
    ("services", "how the outside services answer the server is only known online"),
    ("suspicious", "listens and link management: online-only"),
    ("unlinked", "listens and link management: online-only"),
    ("import_list", "imports are server jobs"),
    ("import_get", "imports are server jobs"),
    ("deleted_playlists", "bringing a playlist back needs the server: online-only"),
    ("deleted_imports", "playlist import bookkeeping: online-only"),
    ("album_archive", "a ZIP for a browser to save; the apps keep songs by themselves"),
    ("playlist_archive", "a ZIP for a browser to save; the apps keep songs by themselves"),
    ("list_recording_playlists", "asked when a song is added to a playlist; only a hint, left out offline"),
    ("playlist_history", "who changed a shared playlist: read live, undo needs the server"),
    ("sink_list", "scrobble sinks: online-only"),
    ("sink_past", "counted by the server when it is asked, from the other service's own number"),
    ("own_data", "a ZIP to keep elsewhere; the server makes it"),
    ("search", "server ranking; offline search is local and exempt (MIRROR.md question 3)"),
    ("albums", "another order than the mirror's lists; offline `flat` derives it"),
    ("album", "offline `flat` derives it (its loudness needs the server)"),
    ("artists", "offline `flat` derives it"),
    ("artist", "offline `flat` derives it"),
    ("tracks", "the old track list, retiring"),
    ("track", "a freshly signed stream URL; offline `flat` names the song without one"),
    ("oidc_login", "browser login"),
    ("oidc_callback", "browser login"),
    ("cover", "media bytes, not data"),
    ("found_cover", "media bytes, not data"),
    ("playlist_cover", "media bytes, not data"),
    ("artist_image", "media bytes, not data"),
    ("stream", "media bytes, not data"),
    ("stream_copy", "media bytes, not data"),
];

/// Of these, the reads the mirror still answers, with less than the server says (`flat::answer`).
const DERIVED: &[&str] = &[
    "albums",
    "album",
    "artists",
    "artist",
    "track",
    "search",
    "genres",
    "genre_tracks",
    "genre_albums",
    "composers",
    "composer_tracks",
];

/// And the ones answered with what this device was told the last time.
const KEPT: &[&str] = &["list_recording_lyrics"];

/// The flat pages the mirror derives say what the server's do, but for what only it knows.
/// `genres`: also those, which the mirror asks for only now and then.
pub(super) async fn flat_pages_agree(api: &Api, mirror: &Mirror, genres: bool) -> Vec<String> {
    let ids = ids_of(api, &Ids::default()).await;
    let mut paths: Vec<String> = vec![
        "/api/library/albums?order=name&limit=60".into(),
        "/api/library/artists?limit=60".into(),
        "/api/composers".into(),
    ];
    let composers = api.composers().await.unwrap();
    paths.extend(composers.iter().map(|c| format!("/api/composers/{}/tracks?offset=0&limit=50", c.id)));
    let genres = if genres { api.genres().await.unwrap() } else { Vec::new() };
    paths.extend((!genres.is_empty()).then(|| "/api/genres".to_owned()));
    for g in &genres {
        paths.push(format!("/api/genres/{}/tracks?offset=0&limit=50", g.id));
        paths.push(format!("/api/genres/{}/albums?limit=50", g.id));
        paths.push(format!("/api/genres/{}/albums?offset=1&limit=1", g.id));
    }
    paths.extend(ids.artists.iter().map(|id| format!("/api/library/artists/{id}")));
    for id in &ids.releases {
        paths.push(format!("/api/library/albums/{id}"));
        let page = api.release(*id).await.unwrap();
        paths.extend(page.media.iter().flat_map(|m| &m.tracks).map(|t| format!("/api/library/tracks/{}", t.id)));
    }
    let mut d = Vec::new();
    for path in paths {
        let server = api.raw(reqwest::Method::GET, &path, None, Vec::new()).await.unwrap();
        let mut server = unsigned(serde_json::from_slice(&server.body).unwrap());
        // How many songs of an album are files: the server's alone to say in this list.
        for album in server.get_mut("items").and_then(Value::as_array_mut).into_iter().flatten() {
            album.as_object_mut().unwrap().remove("files");
        }
        let local = match chorus_client_core::flat::answer(mirror, &path).await {
            None => json!("not routed"),
            Some(Ok(body)) => unsigned(serde_json::from_slice(&body).unwrap()),
            Some(Err(e)) => json!(format!("error: {e}")),
        };
        // A song whose file is gone still has its page offline: this device may have kept it.
        let kept = server["error"] == "track not found" && local["stream_url"].is_null();
        // Both say it is not there, each in its own words.
        let neither = local == "error: not found" && server["error"].as_str().is_some_and(|e| e.ends_with("not found"));
        if server != local && !kept && !neither {
            d.push(format!("{path}:\n  server: {server}\n  local:  {local}"));
        }
    }
    // Many at once say what one at a time do, in the order asked, without one the mirror lacks.
    let mut tracks: Vec<TrackUid> = Vec::new();
    for id in &ids.releases {
        tracks.extend(api.release(*id).await.unwrap().media.iter().flat_map(|m| &m.tracks).map(|t| t.id));
    }
    tracks.reverse();
    let mut one_by_one = Vec::new();
    for t in &tracks {
        one_by_one.push(chorus_client_core::flat::track(mirror, *t).await.unwrap());
    }
    tracks.insert(1, Uid::from_u128(7));
    let at_once = chorus_client_core::flat::tracks(mirror, &tracks).await.unwrap();
    if at_once != one_by_one || at_once.is_empty() {
        d.push(format!("flat::tracks: {} songs, one by one {}", at_once.len(), one_by_one.len()));
    }
    d
}

/// The `entity` of a change. Exhaustive: a new variant is a compile error here, and then must be
/// put in [`MUST_OCCUR`] (mirrored, so the fixture makes one) or [`NOT_MIRRORED`].
fn entity(c: &SyncChange) -> &'static str {
    match c {
        SyncChange::Artist { .. } => "artist",
        SyncChange::Release { .. } => "release",
        SyncChange::Recording { .. } => "recording",
        SyncChange::Assets { .. } => "assets",
        SyncChange::Playlist { .. } => "playlist",
        SyncChange::Like { .. } => "like",
        SyncChange::AlbumStar { .. } => "album_star",
        SyncChange::ArtistStar { .. } => "artist_star",
        SyncChange::Rating { .. } => "rating",
        SyncChange::Exclusion { .. } => "exclusion",
        SyncChange::Listen { .. } => "listen",
        SyncChange::Queue { .. } => "queue",
        SyncChange::Device { .. } => "device",
        SyncChange::Request { .. } => "request",
        SyncChange::Settings => "settings",
        SyncChange::CopyPin { .. } => "copy_pin",
        SyncChange::CopyRules => "copy_rules",
        SyncChange::Alerts => "alerts",
    }
}
const MUST_OCCUR: &[&str] = &[
    "artist",
    "release",
    "recording",
    "playlist",
    "like",
    "album_star",
    "artist_star",
    "rating",
    "exclusion",
    "queue",
    "settings",
    "copy_pin",
    "copy_rules",
];
/// Online-only data (`assets` rides on recordings in this fixture; it is mirrored like them).
const NOT_MIRRORED: &[&str] = &["listen", "device", "request", "assets", "alerts"];

fn json_of<T: Serialize>(r: &ReadResult<T>) -> serde_json::Value {
    match r {
        Ok(v) => unsigned(serde_json::to_value(v).unwrap()),
        Err(ReadError::NotFound) => json!("not found"),
        Err(e) => json!(format!("error: {e}")),
    }
}

/// Compare one read on both sides; collect a readable difference.
fn same<T: Serialize + Debug>(what: &str, server: &ReadResult<T>, mirror: &ReadResult<T>, diffs: &mut Vec<String>) {
    let (s, m) = (json_of(server), json_of(mirror));
    if s != m {
        diffs.push(format!("{what}:\n  server: {s}\n  mirror: {m}"));
    }
}

/// Every id the server shows, from its snapshot routes and playlist list, plus `extra` (merged-
/// away and unknown ids, which must answer the same too).
#[derive(Debug, Default)]
pub(super) struct Ids {
    pub(super) groups: BTreeSet<ReleaseGroupUid>,
    pub(super) releases: BTreeSet<ReleaseUid>,
    pub(super) recordings: BTreeSet<RecordingUid>,
    pub(super) artists: BTreeSet<ArtistUid>,
    pub(super) playlists: BTreeSet<PlaylistUid>,
}

pub(super) async fn ids_of(api: &Api, extra: &Ids) -> Ids {
    let mut ids = Ids::default();
    ids.groups.extend(api.snapshot_release_groups(0, 200).await.unwrap().items.iter().map(|p| p.group.id));
    ids.releases.extend(api.snapshot_releases(0, 200).await.unwrap().items.iter().map(|p| p.edition.id));
    ids.recordings.extend(api.snapshot_recordings(0, 200).await.unwrap().items.iter().map(|p| p.id));
    ids.artists.extend(api.snapshot_artists(0, 200).await.unwrap().items.iter().map(|p| p.id));
    ids.playlists.extend(Reads::playlists(api).await.unwrap().playlists.iter().map(|p| p.id));
    ids.groups.extend(&extra.groups);
    ids.releases.extend(&extra.releases);
    ids.recordings.extend(&extra.recordings);
    ids.artists.extend(&extra.artists);
    ids.playlists.extend(&extra.playlists);
    ids
}

/// Every mirrored read, on both sides, for every id. Returns the differences.
pub(super) async fn compare(api: &Api, mirror: &Mirror, extra: &Ids) -> Vec<String> {
    let ids = ids_of(api, extra).await;
    let mut d = Vec::new();
    for (offset, limit) in [(0, None), (1, Some(1)), (0, Some(500)), (7, Some(3))] {
        let w = format!("list_release_groups({offset}, {limit:?})");
        same(
            &w,
            &Reads::release_groups(api, offset, limit).await,
            &Reads::release_groups(mirror, offset, limit).await,
            &mut d,
        );
    }
    for &id in &ids.groups {
        same(
            &format!("get_release_group({id})"),
            &Reads::release_group(api, id).await,
            &mirror.release_group(id).await,
            &mut d,
        );
    }
    for &id in &ids.releases {
        same(&format!("get_release({id})"), &Reads::release(api, id).await, &mirror.release(id).await, &mut d);
    }
    for &id in &ids.recordings {
        same(&format!("get_recording({id})"), &Reads::recording(api, id).await, &mirror.recording(id).await, &mut d);
        let (s, m) = (Reads::recording_copies(api, id).await, mirror.recording_copies(id).await);
        same(&format!("list_recording_copies({id})"), &s, &m, &mut d);
    }
    for &id in &ids.artists {
        let (s, m) = (Reads::artist_profile(api, id).await, mirror.artist_profile(id).await);
        same(&format!("get_artist_profile({id})"), &s, &m, &mut d);
    }
    d.extend(own_agree(api, mirror, extra).await);
    d
}

/// What is the person's own: their playlists, marks, queue and settings.
pub(super) async fn own_agree(api: &Api, mirror: &Mirror, extra: &Ids) -> Vec<String> {
    let mut d = Vec::new();
    let mut lists = extra.playlists.clone();
    lists.extend(Reads::playlists(api).await.unwrap().playlists.iter().map(|p| p.id));
    same("list_playlists", &Reads::playlists(api).await, &Reads::playlists(mirror).await, &mut d);
    for &id in &lists {
        same(&format!("get_playlist({id})"), &Reads::playlist(api, id).await, &mirror.playlist(id).await, &mut d);
    }
    for limit in [1, 500] {
        same(&format!("likes({limit})"), &Reads::likes(api, limit).await, &Reads::likes(mirror, limit).await, &mut d);
    }
    same("stars", &Reads::stars(api).await, &Reads::stars(mirror).await, &mut d);
    same("ratings", &Reads::ratings(api).await, &Reads::ratings(mirror).await, &mut d);
    for scope in [None, Some(ExclusionScope::ShuffleRadio)] {
        let (s, m) = (Reads::exclusions(api, scope).await, Reads::exclusions(mirror, scope).await);
        same(&format!("exclusions({scope:?})"), &s, &m, &mut d);
    }
    same("queue", &Reads::queue(api).await, &Reads::queue(mirror).await, &mut d);
    same("my_settings", &Reads::my_settings(api).await, &Reads::my_settings(mirror).await, &mut d);
    same("copy_rules", &Reads::copy_rules(api).await, &Reads::copy_rules(mirror).await, &mut d);
    d
}

/// The app's offline router (`reads::answer`, APP.md §3) answers every mirrored route, by its
/// URL, as the server does: the same JSON, or a 404 for the same unknown ids.
pub(super) async fn routes_agree(api: &Api, mirror: &Mirror, extra: &Ids) -> Vec<String> {
    let ids = ids_of(api, extra).await;
    let mut paths: Vec<String> = [
        "/api/library/release-groups",
        "/api/library/release-groups?offset=1&limit=1",
        "/api/playlists",
        "/api/likes",
        "/api/likes?limit=1",
        "/api/likes?limit=10000&brief=true",
        "/api/stars",
        "/api/ratings",
        "/api/exclusions",
        "/api/exclusions?scope=shuffle_radio",
        "/api/queue",
        "/api/me/settings",
        "/api/copy-rules",
    ]
    .map(str::to_owned)
    .into();
    paths.extend(ids.groups.iter().map(|id| format!("/api/library/release-groups/{id}")));
    paths.extend(ids.releases.iter().map(|id| format!("/api/library/releases/{id}")));
    for id in &ids.recordings {
        paths.extend([format!("/api/library/recordings/{id}"), format!("/api/library/recordings/{id}/copies")]);
    }
    paths.extend(ids.artists.iter().map(|id| format!("/api/library/artists/{id}/profile")));
    paths.extend(ids.playlists.iter().map(|id| format!("/api/playlists/{id}")));
    let mut d = Vec::new();
    for path in paths {
        let server = api.raw(reqwest::Method::GET, &path, None, Vec::new()).await.unwrap();
        let server = match server.status.as_u16() {
            200 => unsigned(serde_json::from_slice(&server.body).unwrap()),
            404 => json!("not found"),
            other => json!(format!("status {other}")),
        };
        let local = match chorus_client_core::reads::answer(mirror, &path).await {
            None => json!("not routed"),
            Some(Ok(body)) => unsigned(serde_json::from_slice(&body).unwrap()),
            Some(Err(ReadError::NotFound)) => json!("not found"),
            Some(Err(e)) => json!(format!("error: {e}")),
        };
        if server != local {
            d.push(format!("{path}:\n  server: {server}\n  local:  {local}"));
        }
    }
    let sorted = chorus_client_core::reads::answer(mirror, "/api/library/release-groups?order=added").await;
    if sorted.is_some() {
        d.push("a sorted album list is answered locally, but the mirror can't sort".into());
    }
    d
}

#[test]
fn every_get_operation_is_mirrored_or_online_only_with_a_reason() {
    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    let mut unclassified = Vec::new();
    let mut seen = BTreeSet::new();
    for (path, item) in spec["paths"].as_object().unwrap() {
        if let Some(op) = item.get("get") {
            let id = op["operationId"].as_str().unwrap_or(path).to_owned();
            let online = ONLINE_ONLY.iter().find(|(o, _)| *o == id);
            match (MIRRORED.contains(&id.as_str()), online) {
                (true, None) => {}
                (false, Some((_, why))) => assert!(!why.is_empty(), "{id}: give the reason"),
                (true, Some(_)) => panic!("{id} is both mirrored and online-only"),
                (false, None) => unclassified.push(format!("{id} ({path})")),
            }
            seen.insert(id);
        }
    }
    assert!(unclassified.is_empty(), "GET routes neither mirrored nor online-only (MIRROR.md): {unclassified:?}");
    let stale: Vec<_> =
        MIRRORED.iter().copied().chain(ONLINE_ONLY.iter().map(|(o, _)| *o)).filter(|o| !seen.contains(*o)).collect();
    assert!(stale.is_empty(), "listed operations the server no longer has: {stale:?}");
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // one story: seed, sync, compare, mutate, sync, compare
async fn the_mirror_answers_like_the_server() {
    let server = support::start().await;
    let api = server.api();
    let (rec_a, rec_b) = (server.tracks[0].1, server.tracks[1].1);

    // Seed: a second album by another artist, and the user's marks, a playlist and a queue.
    for (n, title) in [(1, "Hands"), (2, "Two Thousand and Seventeen")] {
        let mut f = file(&format!("Sync/Four Tet/Rounds/0{n}.flac"), title, n, Codec::Flac);
        f.tags.album = "Rounds".into();
        f.tags.artists = vec![chorus_store::testutil::artist("Four Tet")];
        f.tags.album_artists = f.tags.artists.clone();
        f.tags.people =
            vec![(chorus_domain::catalog::CreditRole::Composer, chorus_store::testutil::artist("Kieran Hebden"))];
        f.tags.genres =
            if n == 1 { vec!["Folktronica".into(), "Electronic".into()] } else { vec!["Electronic".into()] };
        add_file(&server.store, &f).await;
    }
    let groups = api.release_groups(0, 50).await.unwrap().items;
    let burial = groups.iter().find(|g| g.title == "Untrue").unwrap();
    let artist = burial.credit[0].artist;
    let rounds_artist = groups.iter().find(|g| g.title == "Rounds").unwrap().credit[0].artist;
    server.call("PUT", &format!("/api/likes/{rec_a}"), Some(json!({"feeling": "love"}))).await;
    api.set_star(StarOn::ReleaseGroup(burial.id), true).await.unwrap();
    api.set_star(StarOn::Artist(artist), true).await.unwrap();
    api.set_rating(MarkOn::Recording(rec_b), Some(Stars::new(4).unwrap())).await.unwrap();
    api.set_exclusion(MarkOn::Artist(artist), ExclusionScope::ShuffleRadio, true).await.unwrap();
    let pl = api.create_playlist("night bus", None).await.unwrap().id;
    api.add_entries(pl, vec![rec_a, rec_b], None).await.unwrap();
    let doomed = api.create_playlist("doomed", None).await.unwrap().id;
    api.edit_queue(QueueVersion(0), &QueueOp::Append { tracks: vec![server.tracks[0].0] }).await.unwrap();

    // 1. A fresh mirror answers like the server.
    let dir = tempfile::tempdir().unwrap();
    let mirror = server.mirror(dir.path()).await;
    let engine = SyncEngine::new(api.clone(), mirror.clone());
    let cursor0 = api.sync(i64::MAX, 1).await.unwrap().cursor;
    assert!(engine.pass().await.unwrap().snapshot);
    let none = Ids {
        recordings: BTreeSet::from([Uid::from_u128(77)]),
        playlists: BTreeSet::from([Uid::from_u128(78)]),
        ..Ids::default()
    };
    let diffs = compare(&api, &mirror, &none).await;
    assert!(diffs.is_empty(), "after the snapshot:\n{}", diffs.join("\n"));
    let diffs = routes_agree(&api, &mirror, &none).await;
    assert!(diffs.is_empty(), "the offline router after the snapshot:\n{}", diffs.join("\n"));
    assert!(api.genres().await.unwrap().len() > 1 && !api.composers().await.unwrap().is_empty(), "the fixture's");
    let diffs = flat_pages_agree(&api, &mirror, true).await;
    assert!(diffs.is_empty(), "the flat pages after the snapshot:\n{}", diffs.join("\n"));
    assert_eq!(read_otherwise_than_planned(&mirror).await, [""; 0], "the bridge ≠ the offline plan");

    // Offline search (its own ranking, so no parity): titles, credited names, accents ignored,
    // each word a prefix, every word required.
    let found = |q: &'static str| {
        let m = mirror.clone();
        async move { m.search(q, 20).await.unwrap() }
    };
    assert_eq!(found("untrué").await.first(), Some(&DocKey::Group(burial.id)), "title first, accents ignored");
    assert!(found("bur arch").await.contains(&DocKey::Recording(rec_a)), "prefixes, a credit and a title");
    assert!(found("four tet").await.contains(&DocKey::Artist(rounds_artist)), "an artist by name");
    assert!(found("untrue hands").await.is_empty(), "every word must match");
    assert!(found("  -:\"  ").await.is_empty(), "no words, no query (and no FTS syntax error)");
    // The page's search, answered by the mirror: a mistyped title still finds the album, and a song its page.
    let answer = async |path: &str| {
        let body = chorus_client_core::flat::answer(&mirror, path).await.expect("routed").expect("answered");
        serde_json::from_slice::<chorus_wire::library::SearchResult>(&body).unwrap()
    };
    let album = answer("/api/search?q=Unture%20burial&limit=30").await;
    assert_eq!(album.albums.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Untrue"]);
    let song = answer("/api/search?q=hands&limit=30").await;
    assert_eq!(
        song.tracks.iter().map(|t| (t.title.as_str(), t.album.as_str())).collect::<Vec<_>>(),
        [("Hands", "Rounds")]
    );

    // 2. Mutate: a track joins an album, two recordings merge, a new artist appears, every mark
    // changes, playlists gain, lose and vanish, the queue moves.
    add_file(&server.store, &file("Sync/Burial/Untrue/03.opus", "Ghost Hardware", 3, Codec::Opus)).await;
    let mut lone = file("Sync/Kode9/Black Sun/01.flac", "Black Sun", 1, Codec::Flac);
    lone.tags.album = "Black Sun".into();
    lone.tags.artists = vec![chorus_store::testutil::artist("Kode9")];
    lone.tags.album_artists = lone.tags.artists.clone();
    add_file(&server.store, &lone).await;
    let raw = |u: RecordingUid| {
        let store = server.store.clone();
        async move { store.resolve_uid(u).await.unwrap().id().unwrap().raw() }
    };
    let why = Decision { actor: Actor::Scan, evidence: vec![], confidence: None, scorer: None, features: None };
    let mut tx = server.store.write().await.unwrap();
    tx.merge(MergeKind::Recording, raw(rec_b).await, raw(rec_a).await, &why).await.unwrap();
    tx.commit().await.unwrap();
    server.call("PUT", &format!("/api/likes/{rec_a}"), Some(json!({"feeling": "hate"}))).await;
    api.set_star(StarOn::ReleaseGroup(burial.id), false).await.unwrap();
    api.set_star(StarOn::Artist(artist), false).await.unwrap();
    api.set_rating(MarkOn::ReleaseGroup(burial.id), Some(Stars::new(5).unwrap())).await.unwrap();
    api.set_exclusion(MarkOn::Recording(rec_a), ExclusionScope::ShuffleRadio, true).await.unwrap();
    let rounds = groups.iter().find(|g| g.title == "Rounds").unwrap();
    let hands = api.release(api.release_group(rounds.id).await.unwrap().default.rule_pick).await.unwrap();
    api.add_entries(pl, vec![hands.media[0].tracks[0].recording], None).await.unwrap();
    api.delete_playlist(doomed).await.unwrap();
    // Show hidden rows: from here on the mirror must hold them too (a new snapshot, SETTINGS.md).
    api.set_my_settings(&UserSettingsPatch { show_hidden: Some(true), ..Default::default() }).await.unwrap();
    assert!(engine.pass().await.unwrap().snapshot, "a flip of \"show hidden\" re-snapshots");
    // Synced here, so what follows arrives alone: a retag makes a new recording for the
    // playlist's song and leaves the old one without a file. No change names the playlist; only
    // the reference index brings its page back (it shows the old recording).
    let mut retag = file("Sync/Four Tet/Rounds/01.flac", "Hands (Edit)", 1, Codec::Flac);
    retag.tags.album = "Rounds".into();
    retag.tags.artists = vec![chorus_store::testutil::artist("Four Tet")];
    retag.tags.album_artists = retag.tags.artists.clone();
    retag.mtime = chorus_domain::time::UnixMs(9);
    add_file(&server.store, &retag).await;
    api.edit_queue(QueueVersion(1), &QueueOp::Append { tracks: vec![server.tracks[1].0] }).await.unwrap();
    // Pin the only copy of a song, in a batch where nothing else touches it: only the
    // `copy_pin` change brings its copy list (now `pinned`) back.
    let only = api.recording_copies(rec_a).await.unwrap().copies[0].id;
    assert!(api.set_copy_pin(rec_a, None, Some(only)).await.unwrap().copies[0].pinned);
    // A copy rule for everything: the rules list, and every copy list, come back.
    let rule = CopyRuleIn { target: RuleTargetDto::All, network: Network::Mobile, prefer: PreferDto::Smallest };
    api.set_copy_rule(&rule).await.unwrap();

    let r = engine.pass().await.unwrap();
    assert!(!r.snapshot && r.changes > 0, "{r:?}");
    let gone = Ids {
        recordings: BTreeSet::from([rec_b, Uid::from_u128(77)]),
        playlists: BTreeSet::from([doomed]),
        ..Ids::default()
    };
    let diffs = compare(&api, &mirror, &gone).await;
    assert!(diffs.is_empty(), "after the changes:\n{}", diffs.join("\n"));

    // 3. Every mirrored kind of change occurred (so each `plan` arm was exercised above).
    let mut kinds: BTreeMap<&str, u32> = BTreeMap::new();
    let mut since = cursor0;
    loop {
        let page = api.sync(since, 500).await.unwrap();
        for c in &page.changes {
            *kinds.entry(entity(&c.change)).or_default() += 1;
        }
        since = page.cursor;
        if !page.more {
            break;
        }
    }
    let missing: Vec<_> = MUST_OCCUR.iter().filter(|k| !kinds.contains_key(*k)).collect();
    assert!(missing.is_empty(), "the fixture never made these changes: {missing:?} (made: {kinds:?})");
    for k in kinds.keys() {
        assert!(MUST_OCCUR.contains(k) || NOT_MIRRORED.contains(k), "classify change kind {k}");
    }

    // 4. A fresh mirror built now (a second device) answers the same too.
    let dir2 = tempfile::tempdir().unwrap();
    let fresh =
        chorus_client_core::mirror::Mirror::open(&dir2.path().join("m.db"), &server.url, "owner").await.unwrap();
    SyncEngine::new(api.clone(), fresh.clone()).pass().await.unwrap();
    let only_live = Ids { recordings: BTreeSet::from([Uid::from_u128(77)]), ..Ids::default() };
    let diffs = compare(&api, &fresh, &only_live).await;
    assert!(diffs.is_empty(), "a fresh mirror:\n{}", diffs.join("\n"));

    // 5. A curator hides the old "Hands" (the retag left it without a file; a playlist still holds
    // it): an ordinary change while the user shows hidden rows, so the mirror keeps it, flagged.
    // Hiding hidden rows again takes it out of the mirror as well.
    let old_hands = hands.media[0].tracks[0].recording;
    server.call("PATCH", &format!("/api/library/recordings/{old_hands}"), Some(json!({"hidden": true}))).await;
    assert!(!engine.pass().await.unwrap().snapshot);
    assert!(mirror.recording(old_hands).await.unwrap().hidden, "mirrored, flagged hidden");
    let diffs = compare(&api, &mirror, &gone).await;
    assert!(diffs.is_empty(), "after hiding a song:\n{}", diffs.join("\n"));
    api.set_my_settings(&UserSettingsPatch { show_hidden: Some(false), ..Default::default() }).await.unwrap();
    assert!(engine.pass().await.unwrap().snapshot);
    assert!(matches!(mirror.recording(old_hands).await, Err(ReadError::NotFound)), "gone with the setting");
    let hidden_gone = Ids { recordings: BTreeSet::from([old_hands, rec_b]), ..Ids::default() };
    let diffs = compare(&api, &mirror, &hidden_gone).await;
    assert!(diffs.is_empty(), "after hiding hidden rows again:\n{}", diffs.join("\n"));
}

/// The operations a queued write sends (PUT to set, DELETE to clear, whichever the op holds).
/// Exhaustive: a new `Op` variant is a compile error here until the offline plan places it.
const fn queued_operations(op: &Op) -> &'static [&'static str] {
    match op {
        Op::Like { .. } => &["put", "delete"],
        Op::Star { .. } => &["star", "unstar"],
        Op::Rate { .. } => &["rate", "unrate"],
        Op::Exclude { .. } => &["exclude", "include"],
        Op::AddEntries { .. } => &["add_entries"],
        Op::RemoveEntries { .. } => &["remove_entries"],
        Op::CreatePlaylist { .. } => &["create_playlist"],
        Op::RenamePlaylist { .. } | Op::PinPlaylist { .. } => &["patch_playlist"],
        Op::MoveEntries { .. } => &["move_entry"],
    }
}

/// Queued outside `writes::Op`: the play-event outbox and the queue's replayed intents.
const QUEUED_ELSEWHERE: &[&str] = &["post_events", "edit"];

/// The table of CLIENT-CORE.md §The offline plan: each operation's class.
fn offline_plan() -> BTreeMap<String, String> {
    let doc =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/design/CLIENT-CORE.md")).unwrap();
    let section = doc.split("## The offline plan").nth(1).expect("CLIENT-CORE.md has §The offline plan");
    let section = section.split("\n## ").next().unwrap();
    let mut plan: BTreeMap<String, String> = BTreeMap::new();
    for line in section.lines().filter(|l| l.starts_with("| `")) {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        let (op, class) = (cells[1].trim_matches('`').to_owned(), cells[3].to_owned());
        assert!(["mirror", "derived", "kept", "queued", "online"].contains(&class.as_str()), "{op}: class {class:?}");
        assert!(plan.insert(op.clone(), class).is_none(), "{op} is listed twice");
    }
    plan
}

/// Every read of the API asked as the apps' bridge asks it without the server (`bridge.rs`): those answered in
/// another way than the offline plan says [G-337].
async fn read_otherwise_than_planned(mirror: &Mirror) -> Vec<String> {
    let plan = offline_plan();
    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    let mut wrong = Vec::new();
    for (path, item) in spec["paths"].as_object().unwrap() {
        let Some(op) = item.get("get").and_then(|op| op["operationId"].as_str()) else { continue };
        // Any id will do: "not found" is an answer too.
        let id = Uid::<chorus_domain::entity::Recording>::from_u128(77).to_string();
        let parts: Vec<&str> = path.split('/').map(|p| if p.starts_with('{') { id.as_str() } else { p }).collect();
        let asked = parts.join("/") + if op == "search" { "?q=hands" } else { "" };
        let class = if chorus_client_core::lyrics::is_asked(&asked) {
            "kept"
        } else if chorus_client_core::reads::answer(mirror, &asked).await.is_some() {
            "mirror"
        } else if chorus_client_core::flat::answer(mirror, &asked).await.is_some() {
            "derived"
        } else {
            "online"
        };
        if plan.get(op).map(String::as_str) != Some(class) {
            wrong.push(format!("{op}: {class}, planned {:?}", plan.get(op)));
        }
    }
    wrong
}

/// The offline plan (CLIENT-CORE.md §The offline plan, G-078) against the code: the doc's table
/// lists every operation once, its `mirror` rows are [`MIRRORED`], every other read is [`DERIVED`],
/// [`KEPT`] or `online`, and its `queued` rows are what `writes::Op` and the outboxes send.
#[test]
fn the_offline_plan_in_client_core_md_matches_the_code() {
    let plan = offline_plan();
    let class_of =
        |want: &str| -> BTreeSet<&str> { plan.iter().filter(|(_, c)| *c == want).map(|(op, _)| op.as_str()).collect() };

    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    let all: BTreeSet<String> = spec["paths"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|item| item.as_object().unwrap().values())
        .filter_map(|op| op.get("operationId").and_then(serde_json::Value::as_str).map(str::to_owned))
        .collect();
    let listed: BTreeSet<String> = plan.keys().cloned().collect();
    assert!(all.len() > 100, "the document's operations were read ({})", all.len());
    assert_eq!(
        all.difference(&listed).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "operations missing from the offline plan"
    );
    assert_eq!(listed.difference(&all).collect::<Vec<_>>(), Vec::<&String>::new(), "plan rows for no operation");

    assert_eq!(class_of("mirror"), MIRRORED.iter().copied().collect(), "mirror rows ≠ the parity test's MIRRORED");
    assert_eq!(class_of("derived"), DERIVED.iter().copied().collect(), "derived rows ≠ DERIVED");
    assert_eq!(class_of("kept"), KEPT.iter().copied().collect(), "kept rows ≠ KEPT");
    let answered = |op: &str| DERIVED.contains(&op) || KEPT.contains(&op);
    let online = ONLINE_ONLY.iter().map(|(op, _)| *op).filter(|op| !answered(op));
    let not_online: Vec<_> = online.filter(|op| plan[*op] != "online").collect();
    assert!(not_online.is_empty(), "online-only reads the plan doesn't call online: {not_online:?}");

    let (rec, group, artist): (RecordingUid, ReleaseGroupUid, ArtistUid) =
        (Uid::from_u128(1), Uid::from_u128(2), Uid::from_u128(3));
    let playlist: PlaylistUid = Uid::from_u128(4);
    let ops = [
        Op::Like { recording: rec, feeling: None },
        Op::Star { target: StarTarget::Artist(artist), on: true },
        Op::Rate { target: TargetRef::ReleaseGroup(group), stars: None },
        Op::Exclude { target: TargetRef::Recording(rec), scope: ExclusionScope::ShuffleRadio, on: true },
        Op::add_entries(playlist, vec![rec]),
        Op::RemoveEntries { playlist, entries: Vec::new() },
        Op::create_playlist("new".to_owned()).1,
        Op::RenamePlaylist { playlist, name: "other".to_owned() },
        Op::PinPlaylist { playlist, on: true },
        Op::MoveEntries { playlist, entries: Vec::new(), before: None },
    ];
    let mut queued: BTreeSet<&str> = ops.iter().flat_map(queued_operations).copied().collect();
    queued.extend(QUEUED_ELSEWHERE);
    assert_eq!(class_of("queued"), queued, "queued rows ≠ what the write and play outboxes send");
}
