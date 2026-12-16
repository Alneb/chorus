# The API surface: everything the UIs need, and who may do it (plan for ROADMAP A6)

The owner asked for this in session 006: "for A6 you need to probably add more APIs so that everything is properly available, and with the right permissions to the UI."

**The rule:**
- Every capability the store and services have is reachable over `/api`. The UIs (TUI, web, PWA, later the Android app) never need the database or a shell. The only exceptions are first-run setup and recovery, which stay as `chorusd` commands.
- Every route takes `Authed<S>` (AUTH.md), so the scope it needs is in its type. A route without a scope doesn't compile.

## Scopes and who holds them
The `Scope` wire enum already has seven scopes:

| Scope | Covers | Default holders |
|---|---|---|
| `library` | browse, search, read metadata, history (read) | every user's sessions; Subsonic apps |
| `stream` | audio, covers, lyrics files | every user's sessions; Subsonic apps |
| `playlists` | **the user's own** playlists, likes, ratings, exclusions, queue, preferences | every user's sessions; Subsonic apps |
| `scrobble` | play events, listens, listen links of **the user's own** history | every user's sessions; scrobblers |
| `capture` | acquisition requests (Atlas capture, like-to-own) | the owner's devices |
| `curate` | **library-wide changes:** reviews, merges/splits, overrides, undo of library events, scans | **admins**, and users an admin grants it to (owner, session 006) |
| `admin` | users, devices of others, server settings, sinks setup, roots, playlist folder imports | admins, **from a browser session only**: no device key carries `admin`, whatever its row lists (owner, session 007) |

The ownership rules that hold whatever the scope:
- **Per-user data is always the principal's own.** That covers likes, ratings, exclusions, playlists (unless shared), the queue, listens, and settings such as "show hidden songs". No route takes a user id from the request, except admin routes.
- **Library-wide data is shared,** so changing it needs `curate`. That covers artists, releases, recordings, copies, titles, merges and hidden recordings. Every change is an `event` in the journal, with the actor recorded and undo available.
- **Undo follows the actor's rights:** a user may undo their own per-user changes; undoing a library event needs `curate`.
- **The Subsonic adapter keeps its narrower set.** It never exposes curation, and hidden recordings never reach it (owner decision).

## Every `chorusd` command has a route (owner, session 006)
The owner: "you need to expose everything, the command line is just testing and one-time events." So `chorusd` keeps only first-run setup, recovery and debugging, and **every command below also has a route** that the UIs call:

| `chorusd` command | Route (A6) | Scope |
|---|---|---|
| `scan` | `POST /api/admin/scans` (one root or all), `GET /api/admin/scans` (progress and the last report) | `curate` |
| `stats` | `GET /api/library/stats` | `library` |
| `user add / passwd / logout` | `POST /api/admin/users`, `PUT /api/admin/users/{id}/password`, `POST /api/admin/users/{id}/logout`; `PUT /api/me/password` and `POST /api/me/logout` for one's own | `admin` / session |
| `device add / list / password / revoke` | `GET/POST /api/devices`, `GET /api/devices/{id}/password`, `DELETE /api/devices/{id}` (one's own); `/api/admin/devices` (everyone's) | session / `admin` |
| `sink list / lb set / lastfm link / disable / enable / remove / retry` | `/api/sinks` (one's own accounts: list, set a token, the Last.fm web-auth start and finish, enable, disable, remove, retry) | `scrobble` |
| `listens unlinked / suspicious / link / unlink / resolve` | `/api/listens/unlinked`, `/suspicious`, `/links/{key}`, `/resolve` (already exist) | `scrobble` |
| `import <format> <files>` | `POST /api/imports` (multipart upload of the export files), `GET /api/imports/{id}` (progress and report) | `scrobble` |
| `playlist import <user> <dir>` | `POST /api/admin/playlists/imports` (a folder of the library, imported for `owner` or oneself) | `admin` (owner, session 007) |
| `playlist deleted / restore` | `GET /api/playlists/imports/deleted`, `DELETE /api/playlists/imports/deleted/{source}` | `playlists` |
| `playlist sync` | `POST /api/admin/playlist-files/sync` (the server also runs it every minute) | `admin` |

**Stay CLI only:** `serve` (it is the server), creating the first admin when there is no user yet, and recovery commands run with the server stopped.

## Coverage audit: what is built and where it is reachable (session 006, after A5)
Every public store method was checked against the routes and the `chorusd` commands.

| Built (store/services) | API | `chorusd` | Subsonic |
|---|---|---|---|
| Browse, search, stream, covers | yes | `stats` only | yes |
| Likes (recordings) | yes | no | `star` on songs |
| Album and artist stars | **no** | no | `star` |
| Ratings | **no** | no | `setRating` |
| Shuffle/radio exclusions | **no** | **no** | no |
| Listens: list, delete, link fixing, resolve | yes | yes | `scrobble` |
| Play events, queue, Connect, sync | yes | no | n/a |
| Listen-history import | **no** | yes | no |
| ListenBrainz/Last.fm accounts and the outbox | **no** | yes | no |
| Users, devices, passwords, logout everywhere | login, pairing, `/api/me` only | yes | no |
| Scans and library counts | **no** | yes | no |
| Playlists: CRUD, folders, entries, members, imports, deleted imports, fixing unmatched entries | **no** | import/sync/deleted/restore only | **no** (`getPlaylists` etc.: built since, API-PER-USER.md) |
| Review inbox (`decide_review`) | **no** | **no** | no |
| Merges and undo (`merge`, `undo_event`), the journal | **no** | **no** | no |
| Background jobs (MusicBrainz lookups) | **no** | no | no |

Rows marked **no** in every column were built and tested but can't be used by anyone yet. A6 closes every **no** in the API column. Subsonic gets playlists too (`getPlaylists`, `getPlaylist`, `createPlaylist`, `updatePlaylist`, `deletePlaylist`), because Subsonic apps are the phone players until D1.

## What exists today (session 006)
| Area | Routes | Scope |
|---|---|---|
| Auth | `/api/auth/token`, `/api/auth/methods`, device flow (`/device/start, pending, approve, deny, token`), `/oidc/device-exchange`, `/api/me` | none / session |
| Library | `/api/library/{albums,artists,tracks}` and `/{id}`, `/api/search` | `library` |
| Likes | `/api/likes`, `/api/likes/{recording}` | `playlists` |
| Plays and listens | `/api/plays`, `/api/listens`, `/{id}`, `/links/{key}`, `/resolve`, `/suspicious`, `/unlinked` | `scrobble` |
| Queue / Connect | `/api/queue`, `/api/events` (socket) | `playlists` / session |
| Sync | `/api/sync` | `library` |

## What A6 adds
**Library reads on the new model** (`library`):
- **Release groups and their editions:** the group page, the edition list, and the default edition with why it was picked.
- **A recording's copies:** codec, provenance and service, lossless or not, segment, file, availability. This is the format selector.
- **Credits as printed versus the linked artists;** aliases; artist relations.
- **Redirects:** a request for a merged-away uuid answers with the survivor (`308` plus the new uuid in the body), so old links and client caches keep working.
- **History of one entity:** the events that touched it (`GET /api/library/{kind}/{uuid}/history`).

**Per-user** (`playlists` unless noted):
- **Ratings and exclusions:** shuffle and radio exclusions, per recording, release or artist.
- **Preferences:** copy preference (the format selector's pin), the default edition pin, "show hidden songs".
- **Playlists:** CRUD, ordering and folders (A5 builds the store; A6 the routes).
- **Stars and likes** on the new targets (A4).

**Curation** (`curate`), the "curation API" of ROADMAP A6:
- **The review inbox:**
  - `GET /api/reviews` (filter by kind; open first, oldest first; each with its evidence, confidence and both sides);
  - `POST /api/reviews/{id}` `{verdict: accept|reject}`;
  - `POST /api/reviews/batch` (many at once, all-or-nothing);
  - the open count is pushed over `/api/events` for the status bar.

  The store side exists: `WriteTx::decide_review`.
- **The journal:**
  - `GET /api/history`: global, paged, filterable by actor (scan, auto, user, provider), kind and entity;
  - `POST /api/history/{event}/undo`. The store side exists: `WriteTx::undo_event`.
- **Manual edits**, each one an undoable event, with user-sourced values never overwritten by a rescan:
  - merge two recordings, release groups, releases or artists by hand;
  - split a merge (= undo, or a fresh split when the merge is old);
  - rename: set the primary alias with source `user`;
  - correct a scalar field: a `user_override` row (a date, a type, a country…);
  - move a track to another release or medium;
  - split a credit ("A; B" that the splitter missed) or join one ("Black Country, New Road");
  - hide or unhide a recording; mark a copy's provenance (e.g. "this was a CD rip").
- **Scans:** start a scan of one root or all; progress over `/api/events`; the last scan's report (counts, errors, identify summary).

**Admin** (`admin`):
- users (create, disable, admin flag);
- every device (list, revoke);
- library roots (add, remove, default provenance);
- server settings;
- sink accounts (M6's `/api/sinks`);
- job and outbox state.

**Later phases add their own routes in the same pattern.** B: provider search, stream resolve, cache pins. D: stats. E: MusicBrainz match proposals and tag-write approvals, as new review kinds (`match_mb`, `tag_write` are already in the schema).

## Playlist routes (A6 step 2, session 007)
Scope `playlists`. Ids in paths and bodies are uuids: playlists, folders and entries have their own and are never merged; recordings follow merges silently in bodies. Users are named by their `name`, as `/api/me` does. Access is checked in the store (`Access`). A playlist the caller can't see is a 404, the same as one that doesn't exist, so a probe can't tell them apart. An editor who tries an owner-only change gets a 403.

| Route | Who | Store |
|---|---|---|
| `GET /api/playlists` | anyone, sees their own and shared ones | `playlists`, `playlist_folders` |
| `POST /api/playlists` `{name, folder?}` | anyone | `create_playlist` |
| `GET /api/playlists/{id}` | viewer+ | `playlist_entries` (+ the row, members) |
| `PATCH /api/playlists/{id}` `{name?, folder?}` | owner | `rename_playlist`, `move_playlist` (new) |
| `DELETE /api/playlists/{id}` | owner | `delete_playlist` (an import leaves a tombstone) |
| `POST /api/playlists/{id}/entries` `{recordings: [uuid], before?: entry}` | editor+ | `add_playlist_entries`, hints filled from the recording |
| `POST /api/playlists/{id}/entries/move` `{entry, with?, before?}` (`with`: more entries that go along, in this order) | editor+ | `move_entries` |
| `POST /api/playlists/{id}/entries/remove` `{entries: [uuid]}` | editor+ | `remove_playlist_entries` |
| `POST /api/playlists/{id}/entries/match` `{entry, recording}` | editor+ | `set_entry_match` (the "fix an unmatched entry" action; the access check is the route's) |
| `PUT /api/playlists/{id}/members` `{user, role: editor\|viewer\|null}` | owner | `set_playlist_member` |
| `PUT /api/playlists/{id}/owner` `{user}` | owner, or an admin (browser session) | `transfer_playlist` (session 012; §Handing a playlist over) |
| `GET /api/playlist-folders`, `POST`, `PATCH /{id}` `{name?, parent?}`, `DELETE /{id}` | the folder's owner | `create_playlist_folder`, `rename_playlist_folder`/`move_playlist_folder`/`delete_playlist_folder` (new) |
| `GET /api/playlists/deleted-imports`, `POST /api/playlists/deleted-imports/restore` `{source}` | the owner | `deleted_imports`, `restore_deleted_import` |

**Why moves and removes are `POST …/move` and `…/remove`:** an entry uuid in the path would need a second path parameter that `Found<T>` doesn't take, and a `DELETE` with a body is dropped by some proxies. Batch removal is what UIs do (select, delete).

**Mirror files:** the routes only write to the store. The mirror (`Mirroring`, every `playlist_sync_secs`) compares revisions and rewrites files on its own schedule.

**Decisions made while building (session 007):**
- **Entries carry a playable `track`:** the store's `playable_tracks` picks one per recording: a present local copy, a `Sync/` one first, then the higher bitrate. The mirror files (`entry_facts`) use the same choice, so the app and the files agree. An unmatched entry has `track: null` and shows its `hints`.
- **New entries get hints from the recording** (title, artist, album, duration, MBID, ISRC), so files and other players can still find the song if the library loses it.
- **Deleting a folder is the caller's choice (owner, session 007: "both? give a choice"):** `DELETE /api/playlist-folders/{id}?contents=keep|delete`.
  - `keep` (the default, so a client that forgets loses nothing): its playlists and subfolders move up to its parent. A subfolder whose name the parent already has is refused (400) and nothing changes.
  - `delete` (Spotify's behaviour): every playlist below is deleted as `DELETE /api/playlists/{id}` would (members lose it, imported ones leave a tombstone so a re-import skips them), and the subfolders go by `ON DELETE CASCADE`.
  - The enum is `FolderContents` in chorus-domain, shared by the store and the query string.
- **Folder names are unique among siblings, at the top level too.** A plain `UNIQUE (owner_id, parent_id, name)` let two top-level folders share a name, because NULLs are distinct in SQLite. The schema now has an index on `ifnull(parent_id, 0)`.
- **Patches tell an absent field from `null`:** `{"folder": null}` moves a playlist to the top, and leaving `folder` out keeps it where it is (`Within::{Top, Folder}` in chorus-wire; no `Option<Option<_>>`).
- **A member sees the owner's folder id but not the folder.** `GET /api/playlists` lists only the caller's own folders. UIs put shared playlists in their own section.
- **Members are named by user name.** Only the owner learns whether a name exists: the access check runs before the user lookup, so a stranger gets the playlist's 404.
- **A role refusal is `ApiError::NotAllowed` (403 with the reason).** `ApiError::Forbidden` stays for a missing scope.

**Handing a playlist over (owner decision, session 012).** Playlists found by a scan are the oldest enabled admin's (SETTINGS.md question 1; `chorus-services` `scans::oldest_admin`, tested by `scanned_playlists_go_to_the_oldest_enabled_admin`), and the owner of any playlist can hand it to another user: `PUT /api/playlists/{id}/owner` `{user}`. **An admin may hand over any user's playlist too** (owner, 2026-12-11; built in session 013: store `TransferBy::{Owner, Admin}`, admin power only with a browser session like every admin route; the previous owner, not the admin, stays on as an editor; tests `an_admin_hands_any_playlist_over` in the API and store).
- **Who:** the owner only. A stranger gets the playlist's 404 and a member a 403 *before* the user name is looked up, so only the owner learns whether a name exists (the same check as `…/members`, now one helper, `require_owner`).
- **To whom:** an existing, enabled user other than the owner (unknown: 404; disabled or oneself: 400).
- **The old owner stays on as an editor** (the default taken; question for the owner below). The new owner stops being a member if they were one; the other members keep their roles.
- **Folders are per owner,** so the playlist goes to the top level of the new owner's list (as the hand-over on user delete does).
- **Sync and files:** `touched(Upsert)` bumps the revision and records a playlist change for the new owner, the old owner and every member, so mirrors and clients pick it up on their next sync; the file mirror rewrites it under `Playlists/<new owner>/`. A scan-imported playlist keeps refreshing from its file after a transfer (a known file is found by its path, not its owner).
- **Refused for a generated playlist** (Release Radar and the like are made for their owner; "save a copy" and hand that over).
- **Not journaled**, like member changes ([G-023]); no undo (hand it back instead).
- **Subsonic** is unchanged: `updatePlaylist` has no owner parameter (OpenSubsonic neither), and `getPlaylists` already shows the owner's name.
- **Offline:** `transfer_playlist` is online-only in client-core (CLIENT-CORE.md §The offline plan).
- **Web:** the "Transfer ownership…" control waits for the web playlist page ([G-131]).
- **Tests:** chorus-store `an_owner_transfers_a_playlist_and_stays_an_editor` (refusals, the change log reaches all three users, folder cleared, roles after, handing back, generated refused); chorus-api `the_owner_hands_a_playlist_over_and_stays_an_editor` (404/403/404/400, the answer as the caller now sees it, the old owner edits entries but can't delete); client-core `playlists.rs` and the route sweep in `layers.rs`.
- **Prior art (no code copied):** Google Drive's ownership transfer leaves the previous owner as an editor, which is the shape taken here. Navidrome (GPL-3.0) lets an admin change a playlist's owner in its edit form; chorus lets the owner do it instead, as the owner decided. Nextcloud's `occ files:transfer-ownership` moves files into a "transferred from …" folder of the receiver; we take the simpler "top level" since playlists are not files. Jellyfin playlists have an owner plus shares, no transfer.
- **Answered (owner, 2026-12-11):** the old owner stays on as an *editor* ("you choose": kept as built), and admins may hand over any user's playlist (Navidrome's rule): built in session 013.

**Not routes:** importing a directory of files (`chorusd playlist import`) reads the server's disk. It becomes an admin route with the scan routes (a root plus a relative directory), not here.

**Subsonic:** `getPlaylists`, `getPlaylist`, `createPlaylist` (also replaces entries when given `playlistId`), `updatePlaylist` (name, `songIdToAdd`, `songIndexToRemove`), `deletePlaylist`. Entries that aren't matched are left out of Subsonic answers, since Subsonic songs need a file.

- **Chorus-made playlists** (`kind = generated`: Release Radar, Captured, daily mixes; owner, session 009, audit answer 7): their entries are read-only for everyone, owner included: add, move, remove and match answer 403. The owner can still rename, file, share and delete one. `POST /api/playlists/{id}/copy` (`CopyPlaylist { name?, folder? }`) is "save a copy": any playlist the caller can see becomes a new static one of theirs, with the same entries in order, unmatched ones included (201 `PlaylistDto`; 404 if they can't see it). client-core: `Api::copy_playlist`. The store has `create_generated_playlist` and `refresh_generated_playlist` for the generators.
- **Deleting a user** (audit answer 3): the schema trigger `user_hands_over_playlists` hands each shared playlist to the member who joined first (`playlist_member.added_at`), editors before viewers. It takes the playlist out of the old owner's folders and bumps its revision. Private playlists go with the user.

## How A6 checks the rule
Built in session 007. Both sweeps read the OpenAPI document, so a route is covered the moment it is described, and `every route declares security` is itself asserted.
- **Scope test** (`crates/chorus-api/tests/scopes.rs`): every guarded operation is called with no credential (→ 401) and with a device key holding every scope but the route's (→ 403). Admin routes are also called with an admin's key holding `admin` (→ not refused: a device may manage the server when granted, session-017) and with a plain user's session (→ 403); curate routes with a plain user's session (→ 403); session-only routes with a device key (→ 403). The refusal must come before the route reads its ids or body. A second test checks every refusal is the JSON `ErrorBody`.
  - It found three pairing routes (`/api/auth/device/{pending,approve,deny}`) that parsed the body before refusing a device key (422 instead of 403). They now take the shared `Person` extractor.
- **Ownership test** (`crates/chorus-api/tests/ownership.rs`): alice makes a playlist (with an entry), a folder, a listen, a like, a star, a rating, an exclusion and a device. bob, with every non-admin scope, calls every route that names one of alice's ids with a body that would work for alice: each answers 404 (not 403, which would confirm the thing exists). Every list bob reads is checked for alice's private names, and alice's views are compared before and after. A new write route on a private id fails the test until it is given a valid body.
- **OpenAPI:** each operation's `security` names its scope (`device_key: ["playlists"]`), or `session` alone for browser-only routes. The TS client can read it to hide what the principal can't do; the principal's scopes come from `/api/me`. A test now also checks that every `in: path` parameter is a `{name}` of its path: eight query filters (history, reviews, likes, listens, links, exclusions) had been described as path parameters.
- **Errors:** malformed bodies, query strings and paths answer the JSON `ErrorBody` with axum's status (400, 415, 422), through `crate::extract::{Json, Query, Path}`. A merged-away id's 308 says `{"error": "merged", "into": "<survivor uuid>"}`.
- **Coverage list:** this document's tables are the checklist, and A6 is done when every row is a route with tests or is marked "internal" with a reason.

## Open questions for the owner
1. ~~**Who curates?**~~ **Answered (session 006): admins, and an admin can grant `curate` to another user.**
2. **Shared playlists:** answered (session 006): invite-only, a member is a viewer or an editor; a public no-account link is far-future. Routes: members are managed by the playlist's owner, readable by members, and an editor's writes go through the same per-user checks with the membership as the grant.

_Written in session-006 — 2026-12-09._
_Updated in session-006 — 2026-12-09 (shared playlists answered)._
_Updated in session-006 — 2026-12-09 (every `chorusd` command gets a route)._
_Updated in session-006 — 2026-12-09 (coverage audit)._
_Updated in session-007 — 2026-12-09 (playlist routes)._
_Updated in session-007 — 2026-12-09 (folder delete: keep or delete contents)._
_Updated in session-007 — 2026-12-09 (cross-cutting checks built; admin browser-only; playlist folder import is admin)._
_Updated in session-009 — 2026-12-10 (generated playlists read-only, save a copy, the hand-over on user delete)._
_Updated in session-012 — 2026-12-10 (gap registry ids; stale "not built" items corrected)._
_Updated in session-012 — 2026-12-10 (handing a playlist over: `PUT /api/playlists/{id}/owner`)._
_Updated in session-013 — 2026-12-11 (admins may hand over any playlist)._
_Updated after session-017 — 2026-12-13 (admin keys pass the admin check)._
