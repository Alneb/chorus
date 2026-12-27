//! Layer parity, CLI ↔ API (owner, session
//! 008: chorusd covers every admin and operator action, and the check is a test). Every leaf
//! command of `chorusd` (walked from clap's tree) is listed here with the API operations it does,
//! or with why it has none; every admin operation (OpenAPI tag `admin`, plus the scans) is done
//! by some command or exempt with a reason. A new command or admin route without its
//! counterpart fails, and so does a listed command or operation that no longer exists.

use std::collections::{BTreeMap, BTreeSet};

use clap::CommandFactory;

use crate::Cli;

/// Each leaf command: the operations it does, or (none) why it is CLI-only.
const COMMANDS: &[(&str, &[&str], &str)] = &[
    ("scan", &["start_scan"], ""),
    ("stats", &["library_stats"], ""),
    ("serve", &[], "runs the server itself"),
    ("settings show", &["admin_settings"], ""),
    ("settings set", &["set_admin_settings"], ""),
    ("settings history", &["admin_settings"], ""),
    ("settings undo", &["undo_admin_setting"], ""),
    ("jobs", &["jobs_status"], ""),
    ("dir list", &["admin_library_dirs"], ""),
    ("dir add", &["admin_add_library_dir"], ""),
    ("dir set", &["admin_set_library_dir"], ""),
    ("dir remove", &["admin_remove_library_dir"], ""),
    ("user add", &["admin_create_user"], ""),
    ("user passwd", &["admin_set_password"], ""),
    ("user logout", &["admin_logout_user"], ""),
    ("user disable", &["admin_set_disabled"], ""),
    ("user enable", &["admin_set_disabled"], ""),
    ("user delete", &["admin_delete_user"], ""),
    ("user restore", &["admin_restore_user"], ""),
    ("user list", &["admin_users"], ""),
    ("user admin", &["admin_set_admin"], ""),
    ("user curate", &["set_curator"], ""),
    ("user guest", &["admin_set_guest"], ""),
    ("device add", &["account_create_device"], ""),
    ("device list", &["admin_devices"], ""),
    ("device password", &["account_device_password"], ""),
    ("device revoke", &["admin_revoke_device"], ""),
    ("sink list", &["admin_sinks"], ""),
    ("sink lb set", &["sink_set_listenbrainz"], ""),
    ("sink lastfm link", &["sink_lastfm_start", "sink_lastfm_finish"], ""),
    ("sink disable", &["sink_disable"], ""),
    ("sink enable", &["sink_enable"], ""),
    ("sink remove", &["sink_remove"], ""),
    ("sink retry", &["sink_retry"], ""),
    ("listens unlinked", &["unlinked"], ""),
    ("listens suspicious", &["suspicious"], ""),
    ("listens link", &["link"], ""),
    ("listens unlink", &["unlink"], ""),
    ("listens resolve", &["resolve"], ""),
    (
        "metadata match",
        &[],
        "runs the server's own background sweep once; on demand over the API one release at a time",
    ),
    ("metadata link-catalogue", &[], "runs the server's own background pass once; the file is on the server"),
    ("metadata gather", &[], "runs the server's own background pass once"),
    ("metadata stats", &[], "the API's counterpart comes with the sources routes (MD1.8)"),
    ("tags show", &["file_tags"], ""),
    ("tags preview", &["preview_tag_write"], ""),
    ("tags apply", &["apply_tag_write"], ""),
    ("tags undo", &["undo_tag_write", "undo_tag_write_files"], ""),
    ("tags list", &["tag_writes"], ""),
    ("tags log", &["tag_write"], ""),
    ("shuffle-metrics", &[], "a developer's measurement over a real database (SHUFFLE.md §Measured)"),
    ("play-origins", &[], "a developer's measurement over a real database (SCROBBLES.md §Where a play came from)"),
    ("playlist import", &["admin_import_playlist_dir"], ""),
    ("playlist sync", &["admin_sync_playlist_files"], ""),
    ("playlist deleted", &["deleted_imports"], ""),
    ("playlist restore", &["restore_import"], ""),
    ("import", &["import_start"], ""),
    ("extract status", &["admin_extractor"], ""),
    ("extract hold", &["admin_extractor_hold"], ""),
    ("extract release", &["admin_extractor_hold"], ""),
    ("extract update", &["admin_extractor_check"], ""),
];

/// Admin operations with no command, and why.
const NO_COMMAND: &[(&str, &str)] = &[
    ("scan_status", "`chorusd scan` reports its own progress as it runs"),
    // The Server page's reads describe the running server's memory (its uptime, the services it
    // asked, its log): a separate `chorusd` process has none of it. The shell has `df`, `du` and the log.
    ("admin_overview", "the running server's state; a new process has none"),
    ("admin_sources", "what the running server heard from outside services"),
    ("admin_log", "the running server's log: the shell reads the log itself"),
    ("admin_reports", "read on the Server page, beside the log"),
    ("admin_finish_report", "goes with `admin_reports`"),
    ("admin_background", "what the running server does by itself, and how it went"),
    ("admin_discs", "what the running server's CD drives do now"),
    ("admin_copy_disc_again", "putting the disc in again, and the running server's drives"),
    ("admin_run_background", "a job of the running server"),
    ("admin_stop_background", "a job of the running server"),
    ("admin_storage", "`du` on the data directory"),
    ("admin_empty_cache", "`rm` in the cache directory (caches may be deleted at any time)"),
    (
        "preview_download_pattern",
        "the Server page's live preview while typing; `chorusd settings set download_pattern` checks the pattern",
    ),
    ("set_lastfm_app", "admin is browser-only"),
    // A running server keeps people apart from the moment it makes the second library: one made beside it, by another
    // process, would show everybody everything until the next start.
    ("admin_libraries", "the running server makes them"),
    ("admin_add_library", "the running server keeps people apart from then on"),
    ("admin_set_library", "goes with `admin_add_library`"),
    ("admin_remove_library", "goes with `admin_add_library`"),
    ("admin_use_library", "goes with `admin_add_library`"),
    ("admin_extractor_set_cookies", "the file comes from the browser it was exported in"),
    ("admin_extractor_remove_cookies", "goes with `admin_extractor_set_cookies`"),
];

/// Leaf command paths ("user add"), without clap's generated `help`.
fn leaves(cmd: &clap::Command, prefix: &str, out: &mut BTreeSet<String>) {
    let subs: Vec<_> = cmd.get_subcommands().filter(|c| c.get_name() != "help").collect();
    if subs.is_empty() {
        out.insert(prefix.trim().to_owned());
    }
    for c in subs {
        leaves(c, &format!("{prefix} {}", c.get_name()), out);
    }
}

#[test]
fn every_command_maps_to_operations_and_every_admin_operation_has_a_command() {
    let mut cli = BTreeSet::new();
    leaves(&Cli::command(), "", &mut cli);
    let listed: BTreeSet<String> = COMMANDS.iter().map(|(c, _, _)| (*c).to_owned()).collect();
    let unlisted: Vec<_> = cli.difference(&listed).collect();
    assert!(unlisted.is_empty(), "chorusd commands missing from COMMANDS (map them to operations): {unlisted:?}");
    let gone: Vec<_> = listed.difference(&cli).collect();
    assert!(gone.is_empty(), "COMMANDS lists commands chorusd no longer has: {gone:?}");
    for (c, ops, why) in COMMANDS {
        assert!(ops.is_empty() != why.is_empty(), "`{c}`: give its operations, or (none) a reason");
    }

    let spec = serde_json::to_value(chorus_api::openapi_spec()).unwrap();
    let mut ops: BTreeMap<String, String> = BTreeMap::new();
    for item in spec["paths"].as_object().unwrap().values() {
        for op in item.as_object().unwrap().values() {
            let (Some(id), tag) = (op["operationId"].as_str(), op["tags"][0].as_str().unwrap_or("")) else { continue };
            ops.insert(id.to_owned(), tag.to_owned());
        }
    }
    let named: BTreeSet<&str> = COMMANDS.iter().flat_map(|(_, o, _)| o.iter().copied()).collect();
    let unknown: Vec<_> = named.iter().filter(|o| !ops.contains_key(**o)).collect();
    assert!(unknown.is_empty(), "COMMANDS names operations the API doesn't have: {unknown:?}");
    let exempt: BTreeMap<&str, &str> = NO_COMMAND.iter().copied().collect();
    let admin =
        ops.iter().filter(|(id, tag)| *tag == "admin" || id.as_str() == "start_scan" || id.as_str() == "scan_status");
    let missing: Vec<_> = admin
        .filter(|(id, _)| !named.contains(id.as_str()) && !exempt.contains_key(id.as_str()))
        .map(|(id, _)| id)
        .collect();
    assert!(missing.is_empty(), "admin operations with no chorusd command and no reason: {missing:?}");
    let stale: Vec<_> = exempt.keys().filter(|o| named.contains(*o) || !ops.contains_key(**o)).collect();
    assert!(stale.is_empty(), "NO_COMMAND lists operations a command does, or that are gone: {stale:?}");
}
