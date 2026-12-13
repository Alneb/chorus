# Refactor: public ids are uuids (ROADMAP A6, step 1)

**Status:** built (sessions 006–008): every public id is a uuid, including users, devices and listens (session 008).

## Why
Every API and Subsonic response used to name things by their SQLite row id (`/api/library/tracks/1234`, `tr-1234`). That has three problems:
1. **Merges break links.** When the identity engine merges two recordings, the merged-away id stops existing. A client's cache, a playlist made offline, a shared link and a Subsonic app's starred list then point at nothing.
2. **Row ids aren't stable.** A rebuilt or restored database numbers rows differently, so every client cache becomes wrong without anyone noticing.
3. **Clients can't make ids offline.** A playlist created on a phone with no network needs an id before the server has seen it.

Every library row already has a `uuid` column (UUIDv7, never reused), and the `redirect` table already keeps `old_uuid → new_id` for merges. So the fix is to put those on the wire.

## The owner's decisions
- **The API uses uuids.** A merged-away uuid answers `308 Permanent Redirect` with the survivor's URL, and the body names the new uuid.
- **Subsonic apps get the same uuids** (answered in session 006: "Uuids there too"). Subsonic ids are strings, so this is `tr-<uuid>`, `al-<uuid>`, `ar-<uuid>`. The prefix stays so one parameter can name any kind of entity without a database lookup. An id that redirects is followed silently, because Subsonic has no 308.
- **No deployment yet, so there is no compatibility layer.** Old integer ids are simply gone from the wire.

## What changes
| Layer | Before | After |
|---|---|---|
| chorus-domain | `Id<T>` (row id) | `Id<T>` stays internal. New `Uid<T>`: a uuid tagged by kind, a different type, so passing one where the other belongs fails to compile. Aliases `TrackUid`, `RecordingUid`, `ReleaseUid`, `ReleaseGroupUid`, `ArtistUid`, `PlaylistUid`, `PlaylistFolderUid`, `PlaylistEntryUid`, `EventUid`. |
| chorus-store | rows carry `Id<T>` | browse and playlist rows carry the `Uid<T>` next to the `Id<T>`. `Store::resolve_uid::<T>(uid) -> Resolved<T>` is `Live(Id<T>)`, `Moved(Uid<T>)` (followed through `redirect`, chains included) or `Unknown`. |
| change log | body = `Change` with row ids | unchanged, plus a `uid` column filled at commit (the entity's uuid, looked up live, then in `redirect`, then in `retired_uid`). The sync route serves `ChangeDto`, which names entities by uid only. |
| deletes | the uuid of a deleted row was lost | triggers copy it into `retired_uid(entity, id, uuid)` when a uuid-bearing row is deleted, so a `delete` change still names the uuid the client knows. |
| chorus-wire | `TrackId`… | `TrackUid`… everywhere a library entity is named. Per-user rows that never merge and have no uuid column (users, devices, listens, play events, requests) keep integers. |
| chorus-api | `Path<i64>` | `Path<Uid<T>>` plus one helper, `resolve(state, uid)`, which turns `Moved` into `ApiError::Moved { location }` (→ 308) and `Unknown` into 404. |
| signed URLs | `track/1234` | `track/<uuid>` |
| Queue | `TrackId` | `TrackUid`: the stored queue keeps the uuids the client sent, and an old one keeps resolving after a merge. |
| client-core mirror | keyed by `i64` | keyed by the uuid text |
| Subsonic | `tr-1234` | `tr-<uuid>` |

**Keyset paging** keeps its `after`/`next` integers. They are cursors, not ids, and are documented as opaque.

## Kept integer, and why
- **Users and devices:** private rows that never merge. The API never takes a user id from the request (API-SURFACE.md), and device ids are only shown to their owner.
- **Listens and play events:** per-user history, never merged. Their ids also already appear in clients' outboxes.
- **Review items and outbox rows:** internal work items. Their routes are admin or curation only.

## How it is checked
- A domain unit test: a `Uid<Track>` is not a `Uid<Recording>` (types), and both parse and print canonically.
- A store test: merge two recordings, then `resolve_uid(old)` gives `Moved(survivor)`, a two-step chain resolves to the last survivor, and `resolve_uid(unknown)` gives `Unknown`. Deleting a playlist logs a `delete` change that carries its uuid.
- An API test: `GET /api/library/tracks/<merged uuid>` answers 308 with `Location` set to the survivor's URL.
- A Subsonic test: `getSong?id=tr-<merged uuid>` returns the survivor.
- The OpenAPI test is re-blessed, and the TS client is regenerated.
- The client-core tests pass against the new server.

_Written in session-006 — 2026-12-09 (A6 step 1)._

_Updated in session-010 — 2026-12-10 (status: built)._
