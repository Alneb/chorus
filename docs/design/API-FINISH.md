# Finishing the API, the wire and the mirror (A6 close-out)

The owner's order (session 007): **finish the API → check nothing is left unexposed → the wire → the offline mirror redesign.** This file is the audit that decides "finished", and the split of the remaining work.

## How "nothing left to expose" was checked (2026-12-09)
1. **Every store function against its callers.** Of 211 `pub fn`s in `chorus-store`, 11 have no caller outside the store. Each was read:
   - Store-internal or test helpers, fine: `uid_of`, `touch_device` (called by `record_seen`), `link_identity` (by `link_oidc_identity`), `link_like` (by the relink sweep), `pending_changes`, `key_in_use`, `user_job_counts`/`user_outbox_counts` (CLI listing helpers).
   - **Real gaps (nothing runs them):**
     - `unmatched_entries` + `set_entry_match`: **no sweep re-matches unmatched playlist entries after a scan or a merge**, although likes have one (`chorus-services/src/scrobble/resolve.rs`).
     - `purge_sessions`: **expired browser sessions are never deleted.**
2. **The `chorusd` CLI against the routes.** Every command (scan, stats, user, device, sink, listens, playlist, import) has a route. First-run setup and recovery stay CLI-only by design (API-SURFACE.md).
3. **The "Not built" sections of API-CURATION, API-ADMIN, API-PER-USER and API-LIBRARY-MODEL**, and the owner's decisions not yet built:
   - user and device **uuids** in the API;
   - a user **`disabled`** flag;
   - **per-user settings** (`user_setting`, `GET/PATCH /api/me/settings`), first `show_hidden`;
   - **lossless-first copy pick** (Opus live transcoding comes later and must not change which copy is the source);
   - the per-user **copy preference pin** (the `copy_preference` table exists, nothing reads or writes it);
   - `rated_at` in the ratings list.
4. **Device-reachable routes against `chorus-client-core`.** Missing methods: **setting/clearing a like**, **search**, **listen management** (list, delete, unlinked, suspicious, link/unlink, resolve), and the devices list (own devices: list, register, revoke, password).

**Deliberately not in this pass**, with where they go:
- Manual edits (`user_override`), artist merges, the default-edition pin, artist relations, undo of per-user events: **the manual-edits step** (owner's order: after the mirror).
- Roots and server settings in the DB, several roots: **the settings step**.
- Deleting users: designed later (owner).
- Retiring `/api/library/albums` and `/api/library/tracks`: **at the end of the mirror redesign**, once client-core no longer reads them.
- Phase B/D/E routes (discovery, stats, MusicBrainz proposals): their phases.

## The split
- **Accounts agent:** user and device uuids; `disabled`; `user_setting` + `/api/me/settings` (+ a sync change so mirrors follow it) and `show_hidden` honoured by native library reads; a periodic session purge; client-core methods for settings and own devices.
- **Library agent:** lossless-first copy pick; the copy preference pin (routes, honoured by streaming, the recording page and Subsonic); the playlist-entry re-match sweep after scans and merges; `rated_at`; client-core methods for likes, search and listen management.
- **Then the wire (lead):** query-parameter structs and `AlbumSort` move from `chorus-api` into `chorus-wire`, so client-core builds query strings from the same types instead of `format!`; client-core's private login DTOs are replaced by wire types; a test fails if `chorus-api` defines a schema type of its own.
- **Then the mirror redesign:** [design/MIRROR.md](MIRROR.md) (to write).

_Written in [session-007](../memory/sessions/session-007-2026-12-09.md) — 2026-12-09._

## Progress (session 008)
- **Done:** expired sessions purged and unmatched playlist entries re-matched, hourly, by `chorusd`'s housekeeping (`chorus_server::housekeeping`, `chorus_services::playlist_files::sync::rematch_unmatched`). Also per-user settings with `show_hidden` (design/SETTINGS.md).
- **Done:** `rated_at` in the ratings list (ordered by it).
- **Done:** the lossless-first default copy pick: one generated column `copy.pick_rank` (lossless, bit depth, sample rate, bitrate; a missing tag counts 0), ordered by in every "which copy plays" query. The playlist file mirror keeps naming the `Sync/` file on purpose (devices hold that tree).
- **Done:** the copy preference pin, per recording (`/api/copy-pins`), honoured by both streams, play recording and the copy lists; synced. Edition-wide pins (the table's `release_id`) later.
- **Still open:** user and device uuids in the API, the `disabled` flag.

_Updated in [session-008](../memory/sessions/session-008-2026-12-10.md) — 2026-12-10 (progress)._
