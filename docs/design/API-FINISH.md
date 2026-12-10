# Finishing the API, the wire and the mirror (A6 close-out)

The owner's order (session 007): **finish the API → check nothing is left unexposed → the wire → the offline mirror redesign.** This file is the audit that decides "finished", and the split of the remaining work.

## How "nothing left to expose" was checked (2026-12-09)
1. **Every store function against its callers.** Of 211 `pub fn`s in `chorus-store`, 11 have no caller outside the store. Each was read:
   - Store-internal or test helpers, fine: `uid_of`, `touch_device` (called by `record_seen`), `link_identity` (by `link_oidc_identity`), `link_like` (by the relink sweep), `pending_changes`, `key_in_use`, `user_job_counts`/`user_outbox_counts` (CLI listing helpers).
   - **Real gaps (nothing runs them):** [G-005]
     - `unmatched_entries` + `set_entry_match`: **no sweep re-matches unmatched playlist entries after a scan or a merge**, although likes have one (`chorus-services/src/scrobble/resolve.rs`).
     - `purge_sessions`: **expired browser sessions are never deleted.**
2. **The `chorusd` CLI against the routes.** Every command (scan, stats, user, device, sink, listens, playlist, import) has a route. First-run setup and recovery stay CLI-only by design (API-SURFACE.md).
3. **The "Not built" sections of API-CURATION, API-ADMIN, API-PER-USER and API-LIBRARY-MODEL**, and the owner's decisions not yet built: [G-006]
   - user and device **uuids** in the API;
   - a user **`disabled`** flag;
   - **per-user settings** (`user_setting`, `GET/PATCH /api/me/settings`), first `show_hidden`;
   - **lossless-first copy pick** (Opus live transcoding, built since, must not change which copy is the source);
   - the per-user **copy preference pin** (the `copy_preference` table exists, nothing reads or writes it);
   - `rated_at` in the ratings list.
4. **Device-reachable routes against `chorus-client-core`.** Missing methods: **setting/clearing a like**, **search**, **listen management** (list, delete, unlinked, suspicious, link/unlink, resolve), and the devices list (own devices: list, register, revoke, password).

**Deliberately not in this pass**, with where they go:
- Manual edits (`user_override`), artist merges, the default-edition pin, artist relations, undo of per-user events: **the manual-edits step** (owner's order: after the mirror).
- Roots and server settings in the DB, several roots: **the settings step**.
- Deleting users: designed later (owner). [G-001]
- ~~Retiring `/api/library/albums` and `/api/library/tracks`~~: **kept** (owner, session 008): the flat `/api/library/{albums,artists,tracks}` routes stay, at parity like every other route, so a classic album/artist/track UI may be built on them.
- Phase B/D/E routes (discovery, stats, MusicBrainz proposals): their phases.

## The split
- **Accounts agent:** user and device uuids; `disabled`; `user_setting` + `/api/me/settings` (+ a sync change so mirrors follow it) and `show_hidden` honoured by native library reads; a periodic session purge; client-core methods for settings and own devices.
- **Library agent:** lossless-first copy pick; the copy preference pin (routes, honoured by streaming, the recording page and Subsonic); the playlist-entry re-match sweep after scans and merges; `rated_at`; client-core methods for likes, search and listen management.
- **Then the wire (lead):** query-parameter structs and `AlbumSort` move from `chorus-api` into `chorus-wire`, so client-core builds query strings from the same types instead of `format!`; client-core's private login DTOs are replaced by wire types; a test fails if `chorus-api` defines a schema type of its own.
- **Then the mirror redesign:** [design/MIRROR.md](MIRROR.md) (written in session 008).

_Written in session-007 — 2026-12-09._

## Progress (session 008)
- **Done:** expired sessions purged and unmatched playlist entries re-matched, hourly, by `chorusd`'s housekeeping (`chorus_server::housekeeping`, `chorus_services::playlist_files::sync::rematch_unmatched`). Also per-user settings with `show_hidden` (design/SETTINGS.md).
- **Done:** `rated_at` in the ratings list (ordered by it).
- **Done:** the lossless-first default copy pick: one generated column `copy.pick_rank` (lossless, bit depth, sample rate, bitrate; a missing tag counts 0), ordered by in every "which copy plays" query. The playlist file mirror keeps naming the `Sync/` file on purpose (devices hold that tree).
- **Done:** the copy preference pin, per recording (`/api/copy-pins`), honoured by both streams, play recording and the copy lists; synced. Edition-wide pins (the table's `release_id`) later.
- **Done:** user and device uuids in the API (and the CLI); the `disabled` flag; the layer parity check (below). **A6 is closed.**

## The layer parity check, mechanized (owner, session 008; before A6 closes)
The owner: before closing A6, check that the CLI, the API, the wire, the client and the mirror are at parity, and make that check a test ("a very important check that we need to mecanize"). Today only one edge is mechanized: API ↔ mirror (`chorus-client-core/tests/parity.rs`: every GET is mirrored or online-only with a reason, mirrored answers compared). The plan:

- **One source of truth: the OpenAPI document** (`openapi.json`, already blessed and byte-checked). Every operation id is a capability.
- **API ↔ wire:** utoipa already fails to build a route whose body isn't a `chorus-wire` type with `ToSchema`; the check adds that no schema in the document is defined outside `chorus-wire` (a DTO declared in `chorus-api` would be invisible to clients).
- **API ↔ client-core:** each `Api` method names its operation id in one table (`client-core/src/api/ops.rs`: `(operation_id, method)`), and a test asserts that table equals the set of operations in the document minus a reasoned exemption list (browser-only admin, the signed media URLs a player fetches directly, login internals). A route without a client method, or a method naming a route that is gone, fails. A second test calls each listed method against the in-process server, so a wrong path or verb fails too.
- **API ↔ mirror:** the existing parity test, unchanged; its MIRRORED/ONLINE_ONLY lists become part of the same table so one file shows every operation's status in every layer.
- **API ↔ CLI (`chorusd`):** `chorusd` is the operator's tool and works on the store directly, not over HTTP. The check maps each CLI subcommand (walked from clap's `Command` tree) to the operation ids it matches, and each admin operation to its subcommand or a reason ("browser-only"). A new admin route or a new subcommand without its counterpart fails.
- **The web client:** `npm run gen:api` already regenerates its types from the same document; svelte-check keeps them used correctly. Screens are out of scope until the web UI (M6).

**As built (session 008).** Four tests, each mutation-checked (a removed call, a wrong path, a stale exemption, an unlisted command, a skipped source crate all fail):

| Edge | Test | How |
|---|---|---|
| API ↔ client-core | `chorus-client-core/tests/layers.rs` | calls every client method once against a real server that records each request; maps requests to operations by the document's path templates; `EXEMPT` lists the rest with reasons (browser-only admin and account actions, browser sign-in, signed media URLs, the event socket) |
| API ↔ mirror | `chorus-client-core/tests/parity.rs` | unchanged: every GET is mirrored (answers compared) or online-only with a reason |
| API ↔ wire | `chorus-api/tests/wire_parity.rs` | every schema in the document is declared in `chorus-wire` or `chorus-domain` |
| CLI ↔ API | `chorus-server/src/cli_parity.rs` | walks clap's command tree: each leaf command maps to its operations (or says why none); every admin operation (and the scans) has a command or a reason |

The tables live in those tests (`EXEMPT`, `MIRRORED`/`ONLINE_ONLY`, `COMMANDS`/`NO_COMMAND`); reading them is reading the parity table. The web client is covered by `npm run gen:api` + svelte-check on the same document.

**What the checks found, and what was added:** client methods for search, the listen routes (listens, delete, unlinked, suspicious, link, unlink, resolve) and `password_token`; `chorusd settings show|set|history|undo`, `chorusd jobs`, `chorusd user admin|curate|disable|enable|list`; devices named by uuid in the CLI. **Deliberate exceptions:** playlist members are added by typed user name (owner); listens keep numeric ids (per-user rows, never shared); `chorusd settings set` applies at the next server start (the API applies live).

_Updated in session-008 — 2026-12-10 (layer parity as built; A6 closed)._
_Updated in session-012 — 2026-12-10 (gap registry ids; stale "not built" items corrected)._
