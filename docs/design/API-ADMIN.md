# API: accounts, devices, sinks, imports and admin (A6)

The routes that make every `chorusd` account, device, sink and import command reachable over `/api` (the owner's rule: "you need to expose everything; the command line is just testing and one-time events"). Checklist: the table "Every `chorusd` command has a route" in [API-SURFACE.md](../history/API-SURFACE.md). Code: `crates/chorus-api/src/{accounts,sinks,imports,ports,store_call}.rs`, DTOs in `crates/chorus-wire/src/{accounts,sinks,imports}.rs`, the binary's half in `crates/chorus-server/src/api_ports.rs`, client methods in `crates/chorus-client-core/src/api/`. Tests: `crates/chorus-api/tests/{accounts,admin}.rs`.

## Routes

| Method | Path | Who | `chorusd` equivalent |
|---|---|---|---|
| PUT | `/api/me/password` | session (a person) | `user passwd` (own) |
| POST | `/api/me/logout` | session | `user logout` (own) |
| GET | `/api/devices` | session | `device list` (own) |
| POST | `/api/devices` | session | `device add` |
| GET | `/api/devices/{id}/password` | session | `device password` |
| DELETE | `/api/devices/{id}` | session | `device revoke` |
| GET | `/api/admin/users` | `admin` | — (new: the list `user` lacked) |
| POST | `/api/admin/users` | `admin` | `user add` |
| PUT | `/api/admin/users/{name}/password` | `admin` | `user passwd` |
| POST | `/api/admin/users/{name}/logout` | `admin` | `user logout` |
| PUT | `/api/admin/users/{name}/admin` | `admin` | — (new; store method `change_admin`) |
| GET | `/api/admin/devices` | `admin` | `device list` (everyone's) |
| DELETE | `/api/admin/devices/{id}` | `admin` | `device revoke` (anyone's) |
| GET | `/api/sinks` | `scrobble` | `sink list` (own) |
| PUT | `/api/sinks/listenbrainz/token` `{token, url?, backfill_since?}` | `scrobble` | `sink lb set` |
| POST | `/api/sinks/lastfm/start` `{url?, backfill_since?}` | `scrobble` | `sink lastfm link` (first half) |
| POST | `/api/sinks/lastfm/finish` | `scrobble` | `sink lastfm link` (second half) |
| POST | `/api/sinks/{account}/enable` | `scrobble` | `sink enable` |
| POST | `/api/sinks/{account}/disable` | `scrobble` | `sink disable` |
| DELETE | `/api/sinks/{account}` | `scrobble` | `sink remove` |
| POST | `/api/sinks/{account}/retry` | `scrobble` | `sink retry` |
| GET | `/api/admin/sinks` | `admin` | `sink list` (everyone's, with outbox counts) |
| POST | `/api/imports?format=…` | `scrobble` | `import <format> <files>` |
| GET | `/api/imports` | `scrobble` | — (one's imports since the start) |
| GET | `/api/imports/{id}` | `scrobble` | — (progress and per-file reports) |
| POST | `/api/admin/playlists/imports` | `admin` | `playlist import <user> <dir>` (`owner` names the user; oneself when absent) |
| POST | `/api/admin/playlist-files/sync` | `admin` | `playlist sync` |

"session" means the `Person` extractor: a browser session or the trusted proxy's user. Every operation has an explicit, module-prefixed `operation_id` (main's `operation_ids_are_unique` test).

## Decisions and why

### Credentials that mint credentials are a person's
Creating a device, reading an app password, changing one's password and "log out everywhere" refuse a device key (403) and refuse a request the browser marks `Sec-Fetch-Site: cross-site` (403). A stolen API key must not be able to mint more keys, read the Subsonic app passwords, or lock its owner out by changing the password. This is the `Person` extractor in `accounts.rs`; `GET /api/devices` uses it too, since a device listing is only useful next to those actions.

### Own rows only; another user's row is a 404
`/api/devices/{id}` and `/api/sinks/{account}` (the account's uuid) look the row up among the caller's own. Someone else's device id answers exactly like a missing one (404), so ids can't be probed.

### Admin routes name users and devices by uuid
Since session 008 ([REFACTOR-public-ids.md](../history/REFACTOR-public-ids.md), question 2 below), admin routes take a user's `UserUid` and device routes a `DeviceUid`, never a name or an integer id, so a rename can't break a reference. When this was first written they took names and numeric ids.

### Passwords
- `PUT /api/me/password` needs the current password when the user has one (checked through the same login path as signing in, so it is rate-limited the same way: a wrong one is 401, too many tries 429). A user without a password (OIDC, proxy) may set a first one without it. Only in auth modes with password logins; otherwise 404.
- `PUT /api/admin/users/{name}/password` sets anyone's password without the old one. Both go through the password policy (400 with the reason) and hash with argon2id.
- Neither logs the user out; `POST …/logout` does that explicitly (it ends every browser session and the URLs signed for them; devices keep working, as `chorusd user logout`).

### Admin flag
`PUT /api/admin/users/{name}/admin` is new: the store gained `change_admin`, which refuses to demote the last admin (400). With an IdP or proxy admin group configured, the group decides again at the next login/request, as the auth design says.

### Devices
`POST /api/devices` registers through `chorus_auth::register_device` (the same as `chorusd device add`) and shows the API key, plus the app password for Subsonic kinds, once. `GET /api/devices/{id}/password` is the one route that returns a credential after creation: Subsonic apps need the app password retyped, and it is derived (not stored), so showing it again costs nothing; it is session-only. A revoked device, or a kind without an app password, is 409.

### Sinks
- A credential is checked with the service before it is saved (a wrong ListenBrainz token is 400 and nothing is stored), sealed under the server key bound to (user, sink), and **never** sent back: answers carry the account's name at the service and its health (`state`, `last_error`, delivery counts) only. Tests assert the token is absent from every answer.
- Last.fm's web-auth is two calls. `start` returns the approval URL and a request token; `finish` with that token trades it for a session. A token is accepted only from the user who started it, within its 60-minute life (kept in memory in `Ports`); otherwise 404. Not yet approved is 409 ("approve it first"), so a client can poll. Without a Last.fm API account on the server, 409 and `SinkList.lastfm_available = false`.
- The admin's outbox view is `GET /api/admin/sinks`: every account with its per-state counts of listens and jobs. It is read-only; retrying is the owner's call (`/api/sinks/{sink}/retry`).

### The ports seam
The ListenBrainz/Last.fm clients and the listen-import pipeline live in chorus-server (over chorus-providers), which depends on chorus-api. Rather than move them, chorus-api defines two small traits (`SinkLinks`, `ListenImports` in `ports.rs`) and `chorusd` plugs its implementations in (`api_ports.rs`). Tests plug in fakes, and `Ports::none()` answers "not available on this server" (502/409) for tools that build an `ApiState` without them. `Forwarding::start` now takes `Arc<SinkConfig>` so the forwarder and the API share one config.

### Listen-history imports run in the background, status in memory
- `POST /api/imports?format=listenbrainz|lastfm|maloja|spotify` takes `multipart/form-data`, every export file in a part named `file` (Spotify's history is many files). The upload is streamed to disk with **multer** (the parser axum's own `Multipart` wraps) read from the raw body, because axum's extractor applies the router-wide 2 MB body limit; our own limit is 1 GiB for the whole stream (413 beyond). Files are spooled under `import-spool/` next to the database (not `/tmp`, which may be RAM), each under a number (the uploaded name is only a label, never a path), and the spool directory is removed when the import ends.
- The import runs in a `tokio` task through the same pipeline as `chorusd import`, one file at a time, recording each file's report. `GET /api/imports/{id}` shows the state (`running`, `done`, `failed`), the reports so far and the error. 202 on start.
- **Status is kept in memory, not in a table.** An import is idempotent (re-importing stores nothing twice), so one lost to a restart is simply uploaded again; a table would add schema for no durable value. The last 100 finished imports are kept per process. Ids are small integers valid until a restart (documented in the 404). One running import per user (409 for a second).
- Imported listens are forwarded to the sinks only with `forward=true` (`--forward` on the CLI) [G-080].

### Playlist imports and the mirror sync
- `POST /api/admin/playlists/imports {dir, owner?}` imports the playlist files under a folder of the library as `owner`'s playlists (the admin's own when absent; `chorusd playlist import <user> <dir>`). The folder is relative to the library root; `..`, absolute paths and symlinks leading out of the library are refused (400/404); an unknown owner is a 404. It writes nothing to the library. **Admin-only** (owner, session 007): it reads server folders. It was first built as a `playlists` route for oneself.
- `POST /api/admin/playlist-files/sync` runs one mirror sync now. The services crate gained a process-wide lock around `sync_all`, so a sync asked for while the timer's sync runs waits for it instead of racing it. A file that can't be written (a read-only library) is 409 with the path.

### Clients
- client-core (`api.rs`) has a typed method for every route a device key may call: the sinks, the imports (`start_import` uploads `(name, bytes)` pairs as multipart), the playlist-folder import and every admin route; `tests/admin.rs` there calls each once against a real server. Note that a device key holds `admin` only if its device was given that scope, and no route or preset gives it today (an admin's *session* has it; first-party devices don't), so the admin methods are for a future admin-scoped device (the test mints one in the store; question 6). The session-only routes (`/api/me/*`, `/api/devices`) have **no** client-core method on purpose: client-core authenticates with a device key, which those routes refuse by design. The web client (a browser session) gets them from the regenerated `web/src/lib/api/schema.ts`.
- client-core's path helpers: the existing `send`/`send_empty` take a path string; the new `json_at`/`no_content` take path segments and percent-encode each (user names may hold anything but `/`). Both sit on one `call(method, url, body)`.

### Shared helper
`store_call.rs` holds the one `store_err` (NotFound → 404, Forbidden → 403, Refused → 400, else a logged 500) and `write` (one transaction per call). `playlists.rs`, `per_user.rs`, `accounts.rs` and `sinks.rs` use it instead of each keeping a copy (main had `per_user.rs` borrowing them from `playlists.rs`).

## Store and schema changes
- No schema change (`0001_schema.sql` untouched).
- `Store::users()` (`UserSummary`: name, admin, created, has a password, live devices), `Store::devices_of(user)`, `WriteTx::change_admin(user, bool)` (last-admin guard), `Store::user_sink_summaries(user)` (the existing summary query with an optional user filter). Each has a store unit test. `.sqlx/` regenerated.

## Prior art
- ListenBrainz: the user-token model (`/1/validate-token` before saving) — reused through our existing client. Last.fm: the documented desktop/web auth flow (`auth.getToken` → user approval → `auth.getSession`), split across two calls so a browser can do the approval in between.
- Navidrome (GPL-3.0): admin user management under an admin-only API, users by id; we name users by name since ours have no public id. Jellyfin (GPL-2.0-only: inspiration only, nothing copied): per-user device lists with revoke. Neither copied.
- multer (MIT) for streaming multipart, already the engine of axum's `Multipart`; credited in `docs/CREDITS.md`.

## Questions for the owner
1. ~~**Granting `curate`.**~~ **Answered by the curation step (session 007): a per-user `curator` flag an admin sets (`PUT /api/admin/users/{name}/curate`); `curate` needs the scope and the flag (or admin).** Original question: Scopes are per device, not per user: every first-party device already gets `curate` (`presets::FIRST_PARTY`), so there is no per-user grant to expose. Options: (a, default) leave as is; (b) add a per-user `can_curate` flag the admin toggles, which first-party devices then respect; (c) let `POST /api/devices` take a scope list so a person can mint a device without `curate`.
2. ~~**Users and devices by name/integer id.**~~ **Answered (session 007): uuids for both; built in session 008.** Original question: Keep names and integer ids (default; they are what the CLI shows), or give users and devices public uuids before release?
3. ~~**Playlist folder import scope.**~~ **Answered (session 007): admin only**, moved to `/api/admin/playlists/imports` with an optional `owner`.
4. ~~**Import status durability.**~~ **Answered (owner, 2026-12-11): imports are resumable: progress in the DB, continued after a restart** (§Resumable imports, session 013). Original question: In memory (default) or an `import_job` table so progress survives a restart? [G-002]
5. ~~**Admin disabling a user.**~~ **Answered (session 007): a `disabled` flag now (login refused, sessions and devices revoked, data kept); deleting later.** Original question: The store has no "disabled" flag; today an admin can log a user out and revoke their devices. Add a disable flag?

6. ~~**Admin from the TUI/desktop.**~~ **Answered (session 007): browser only.** No device key carries `admin` (enforced in `Principal::allows`), and chorus-client-core's admin methods were removed. Original question: Should an admin be able to mint a device with the `admin` scope (e.g. `POST /api/devices` with `admin: true`, session-only)? Default: no, admin work happens in a browser session; client-core's admin methods wait for that decision.

## Built since this was written
- Disabling a user (question 5): the `disabled` flag, session 008 (`PUT /api/admin/users/{user}/disabled`).
- Deleting a user [G-001] (owner, 2026-12-23): `DELETE /api/admin/users/{user}` switches the account off at once and
  sets `user.erase_at`, 30 days on; `POST …/restore` brings it back as it was until then (so does enabling it). A
  daily job (`deleted accounts`) then erases the user's row and all that hangs on it: playlists nobody else could take
  (their files too), listens, marks, settings, queue, devices, and the scrobble accounts with their sealed keys.
  Nothing is deleted at ListenBrainz or Last.fm. A shared playlist goes to the member who joined first, editors before
  viewers, never to a guest or somebody disabled. What the person changed in the library stays in the history under no
  name. Files they left behind when they deleted playlists themselves stay in the playlist folder, as always.
- A disabled account sends nothing: what waits for its scrobble accounts waits until it is enabled again.
- A per-user curate grant (question 1): the `curator` flag (`PUT /api/admin/users/{user}/curate`).

## Resumable imports (built, session 013) [G-002]
Owner (2026-12-11): an import continues after a restart. The unit of resumption is the **file**:
importing a file is already idempotent (a listen already stored is counted `already_there`, a
deleted one stays deleted), so re-running an interrupted file can't store anything twice, and
row-level checkpoints aren't needed.

- **Tables** (in `0001_schema.sql` while the schema is still mutable): `import_job` (id, `uuid`
  public id, user, format, `state` ∈ running/done/failed, file count, started/finished, error) and
  `import_file` (job, ordinal, uploaded name, `report` JSON once read). A file with a report is
  done.
- **Spool:** the uploads go to `<spool>/import-<job uuid>/<ordinal>` (no longer a `TempDir` dropped
  with the task), so they outlive a restart. The directory goes when the job ends (done or failed).
- **Start-up:** the server resumes every `running` job: the files without a report are imported in
  order, the reports already stored stay. If the spool is gone (a wiped disk), the job fails
  with "the uploaded files are gone: upload them again (nothing is stored twice)".
- **API:** the id becomes the job's public uuid (`ImportJobUid`; the old number was valid only until
  a restart). `GET /api/imports` lists the caller's jobs from the database (newest first, the last
  50), not only those since start-up. One running import per user, checked in the database.
- **Layers:** the store owns the rows (reached through chorus-services' `Imports` area); the run
  loop stays in chorus-api's `imports` module next to the `ListenImports` port it calls, and
  `imports::resume` (called by chorusd's `serve` at start-up) and `POST /api/imports` share it.
- **Test:** a job whose first file is done and whose second isn't, "restarted" (a new state over the
  same database and spool), ends `done` with both reports and the first file not imported twice.

## Not built
- ~~Import progress that survives a restart (question 4) [G-002].~~ Built in session 013 (§Resumable imports; test `accounts::an_interrupted_import_continues_after_a_restart`).

_Written in session-007 — 2026-12-09._
