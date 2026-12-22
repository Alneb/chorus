# Sync: one state on every device

M1, session 001. Code: `chorus-domain::change` (the vocabulary), `chorus-store::sync` (reading the
log), `chorus-api::sync` (`/api/sync`, `/api/events`). Tests: `crates/chorus-store/src/sync.rs`,
`crates/chorus-api/src/sync.rs`, `crates/chorus-api/tests/sync.rs`.

## The model

Every write that changes synced data records a `Change` in its `WriteTx`. On commit, the changes are
appended to the `change` table **in the same transaction** (STORE.md), and the newest seq is
announced on a `watch` channel. So the log can never disagree with the data.

A `Change` is a **notification, not a copy**: `{"entity":"release","id":12,"op":"upsert"}`. The
client refetches whatever it shows. Why:
- a change can never carry stale data (the row may have changed again since);
- the log stays tiny (6,919 rows for a full scan of the real library);
- a client decides what it caches (the TUI may mirror everything, the phone only its pins).

Three exhaustive functions on `Change` force every new kind of synced data to decide, at compile
time, everything sync needs:

| Function | Question | Example |
|---|---|---|
| `visibility()` | whose is it? | `Like` → private to its user; `Release` → shared |
| `read_scope()` | which credentials of that user may read it? | `Queue` → `playlists`; `Listen` → `scrobble` |
| `entity()` | the stable wire name | `"release"` |

`Device` changes need `library` (not `admin`): the device list feeds the Chorus Connect picker,
which every first-party app shows.

## Pull: `GET /api/sync?since=<seq>&limit=<n>`

Requires the `library` scope. `limit` defaults to 500, max 5000.

```json
{ "reset": false,
  "changes": [{"seq": 41, "at": 1796728392422, "entity": "release", "id": 12, "op": "upsert"}],
  "cursor": 500, "latest": 6919, "more": true }
```

- Changes come oldest first. They are the user's own private changes plus the shared ones,
  filtered by the credential's scopes (`read_scope`).
- **`cursor`** is where to ask from next. It advances past invisible changes too: other users'
  rows, and rows outside the scopes. When the page is short, it jumps to `latest`. That is safe
  because the window (`latest`) is read *before* the page query: every seq ≤ `latest` was committed
  before the page was read, so the page saw it.
- **`more`**: the page was full; ask again right away.
- **`reset`**: the cursor can't be continued. The client then:
  1. records the returned `cursor`;
  2. re-snapshots (refetches the lists it mirrors);
  3. syncs from that `cursor`.

  Changes landing during the snapshot are replayed afterwards; upserts are idempotent, so the
  overlap is harmless.

### When a cursor needs a reset (`SyncWindow::admits`)

- **Compacted:** `since < floor`, where every seq ≤ `floor` was deleted. Housekeeping deletes changes older than 60
  days, from the old end only, and always keeps the newest 50,000; the floor follows (`MIN(seq) - 1`).
- **Foreign:** `since > latest`: the cursor came from another database history (a restored backup, a replaced server).
  Once the restored log has grown past it, the number says nothing: the page's **`mark`** (when the change at `cursor`
  was committed) does. A client sends it back with the cursor, and one that doesn't fit is a `reset`.
- **Outgrown:** the page's **`shapes`** (`MIRROR_SHAPES`: for each kind of document, a fingerprint of its schema) aren't
  those the client copied with, or the client itself was upgraded: old documents lack the new fields. The client
  decides this by itself and copies the kinds that differ once more, in place, while the library stays usable; the log
  goes on from where it was. `shape`, one number for all kinds, is for clients of 0.0.14. A guest, and a key that may
  not read playlists, is given another `sees` than everyone else, and that one asks for a fresh snapshot: who becomes a guest loses the library from their devices with the next pull, and who becomes a member
  again gets it, though no change in the log names it all.
- `latest` is read from `sqlite_sequence`, not `MAX(seq)`, so it never goes backwards even if the
  newest rows were deleted. `AUTOINCREMENT` guarantees a seq is never reused.

### Changes that name nothing of their own

- **Marks after a merge:** a merge, and its undo, move people's likes, stars, ratings, exclusions, pins and copy rules to
  another row. Each of those people gets a change of theirs for it (`merge_marks.rs`).
- **Playlist folders:** making, renaming, moving or deleting one is told as a `playlist` change with the nil id
  (`00000000-…`): no playlist has it, and every client reads the list again, folders included.

### A newer server, an older client

A change of a kind the client doesn't know is skipped, and so is a page of the library it can't read: what it holds of
that page stays. Once the client is upgraded its own shapes differ, and it copies those kinds again.

### A brand-new client

`since=0` replays the whole log (6,919 changes on the real library: 14 pages of 500, about 5 ms
each). That works, but a client that mirrors data should rather:
1. read `latest` (a sync call with `since` = anything, or the `hello` on the socket);
2. take a snapshot through the library routes;
3. continue from `latest`.

## Push: `GET /api/events` (WebSocket)

Requires the `library` scope at upgrade time: a bearer key header for apps, the cookie for the
web. For the sync the server sends two messages:

```json
{"type":"hello","latest":6919}      // once, on connect
{"type":"changed","latest":6921}    // something this user may see was committed
```

- **No synced data on the socket.** The client pulls `/api/sync` when told. A missed push only delays
  the pull, so reconnect logic stays trivial: reconnect, read `hello`, pull.
- **Privacy:** before pushing, the server checks `has_changes_since(user, last_pushed)`, so one
  user's private activity never wakes another user's clients. Scope filtering is not applied to
  the *push*: a library-only key may be woken by a queue change and then pull nothing. That is
  harmless and keeps the push check to one indexed query.
- **Coalescing:** after a commit the server waits 200 ms before pushing, so a scan's burst of
  batch commits makes one push. `watch` also coalesces by nature.
- **In the web UI** (`live.svelte.ts`, `staleness.ts`): only the kept answers that show a changed id are asked again; lists too, unless only files changed. A hidden tab asks nothing until it is looked at, then once per kind. Marks are read per kind (a heart elsewhere reads the likes, not all four lists). Reads go eight at a time, and one refused with 429 waits and goes again (`api/patient.ts`).
- **Files in the background:** when only `assets` changes wait (a loudness run commits one every
  second or so for hours), the first is pushed at once and then at most one every 10 s. Any other
  change still goes at once and takes the waiting ones along.
- **Re-authentication:** the upgrade request's credentials are re-checked on every push and at
  least every 60 s. A revoked device, a logged-out or expired session, a different user or a lost
  scope closes the socket with **close code 4401** ("credentials no longer valid"). The test
  revokes the socket's own device and sees 4401 immediately: the revocation is itself a `Device`
  change, which triggers the re-check.
- **What moves by itself** is sent whole: `downloads` (the download being made, and whether the list
  changed) to curators, `streams` (the user's own loading streams) to the listener
  ([REFACTOR-downloads-live](../history/REFACTOR-downloads-live.md)).
- **Keep-alive:** a ping every 10 s (nginx drops idle WebSockets after 60 s by default). A page can't see pings, so a browser
  also gets `{"type":"alive"}` with each: 30 s without a word and it connects again (`web/src/lib/pulse.ts`).
- **An upgrade:** a page that connects again looks whether the start page names another script than its own, and if so loads
  itself again once it is hidden, silent and nobody is writing in it (`web/src/lib/upgrade.ts`).
- Client messages are ignored for now. Chorus Connect adds its messages on this same socket.

## Measured on the real library (2026-12-08, release build)

- 6,919 changes from the initial scan, with devices.
- `GET /api/sync` with 500 changes: 4.7 ms, 35 KB. With 5,000: 22 ms, 358 KB. A reset answer:
  1.1 ms.

## Watch out for

- A new `Change` variant must pick `visibility` and `read_scope` (compile error otherwise). Pick the
  *narrowest* scope that a client showing the data has.
- The scanner records `Assets` for every recording a scan touches, so a rescan with real changes
  can add thousands of rows. Compaction keeps the log bounded.
- Writing to the `change` table outside `WriteTx::commit` breaks the "seq order = commit order"
  assumption the cursor jump relies on. Don't.


## Found while building the first client (M3)

- A track joining or leaving a release that survives (a rescan adds or removes one file of an album) used to log only `Recording` changes, so a client showing that album never learned its track list changed. The store now logs `Release{upsert}` for it (`upsert_local_file` when the track row is new, `prune_orphans` for every surviving release that lost a track); test `a_surviving_release_whose_track_list_changes_is_logged`.
- The client's algorithm (planner, page transactions, resumable snapshot, the change→action table) is in [CLIENT-CORE.md](CLIENT-CORE.md).
