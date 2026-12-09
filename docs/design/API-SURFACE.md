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
