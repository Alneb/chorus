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
| `admin` | users, devices of others, server settings, sinks setup, roots | admins |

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
| `playlist import <user> <dir>` | `POST /api/playlists/imports` (a folder of the library, imported for oneself) | `playlists` |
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
| Playlists: CRUD, folders, entries, members, imports, deleted imports, fixing unmatched entries | **no** | import/sync/deleted/restore only | **no** (`getPlaylists` etc. not yet) |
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
- **A recording's copies:** codec, provenance, lossless or not, segment, file, availability. This is the format selector.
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
| `POST /api/playlists/{id}/entries/move` `{entry, before?}` | editor+ | `move_playlist_entry` |
| `POST /api/playlists/{id}/entries/remove` `{entries: [uuid]}` | editor+ | `remove_playlist_entries` |
| `POST /api/playlists/{id}/entries/match` `{entry, recording}` | editor+ | `set_entry_match` (the "fix an unmatched entry" action; the access check is the route's) |
| `PUT /api/playlists/{id}/members` `{user, role: editor\|viewer\|null}` | owner | `set_playlist_member` |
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

**Not routes:** importing a directory of files (`chorusd playlist import`) reads the server's disk. It becomes an admin route with the scan routes (a root plus a relative directory), not here.

**Subsonic:** `getPlaylists`, `getPlaylist`, `createPlaylist` (also replaces entries when given `playlistId`), `updatePlaylist` (name, `songIdToAdd`, `songIndexToRemove`), `deletePlaylist`. Entries that aren't matched are left out of Subsonic answers, since Subsonic songs need a file.

## How A6 checks the rule
- **Scope test:** a table-driven test calls every route with a device that lacks the route's scope (→ 403) and with none (→ 401). The table is built from the router, so a new route can't skip it.
- **Ownership test:** user B never sees or changes user A's per-user rows, and every per-user route is checked with two users.
- **OpenAPI:** each operation carries its scope (`x-chorus-scope`) and the generated TS client exposes it, so the UI can hide what the principal can't do instead of showing a button that answers 403. The principal's scopes come from `/api/me`.
- **Coverage list:** this document's tables are the checklist, and A6 is done when every row is a route with tests or is marked "internal" with a reason.

## Open questions for the owner
1. ~~**Who curates?**~~ **Answered (session 006): admins, and an admin can grant `curate` to another user.**
2. **Shared playlists:** answered (session 006): invite-only, a member is a viewer or an editor; a public no-account link is far-future. Routes: members are managed by the playlist's owner, readable by members, and an editor's writes go through the same per-user checks with the membership as the grant.

_Written in [session-006](../memory/sessions/session-006-2026-12-09.md) — 2026-12-09._
_Updated in [session-006](../memory/sessions/session-006-2026-12-09.md) — 2026-12-09 (shared playlists answered)._
_Updated in [session-006](../memory/sessions/session-006-2026-12-09.md) — 2026-12-09 (every `chorusd` command gets a route)._
_Updated in [session-006](../memory/sessions/session-006-2026-12-09.md) — 2026-12-09 (coverage audit)._
_Updated in [session-007](../memory/sessions/session-007-2026-12-09.md) — 2026-12-09 (playlist routes)._
_Updated in [session-007](../memory/sessions/session-007-2026-12-09.md) — 2026-12-09 (folder delete: keep or delete contents)._
