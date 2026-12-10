# Refactor: adapters go through services

**Status:** built in session 012 (§As built at the end).

## Why
The architecture says adapters never touch the store; they call services, so a feature built once
reaches every client ([ARCHITECTURE.md](ARCHITECTURE.md)). In practice the rule had worn away:
chorus-api and chorus-subsonic called the store's methods from their route handlers, opened write
transactions themselves and mapped store errors in six slightly different ways. The owner's
decision (session 010): **"Adapters go through services (ideally 2)"**: per-area service modules,
every read and write through chorus-services, and a test that forbids `chorus_store` in the
adapters. Order: after split/undo, before Phase B.

This is a pure refactor. Nothing a client sees changes: the OpenAPI document stays byte-identical
and every adapter test passes unchanged.

## Baseline (measured on main `2fbf0a8`, 2026-12-10)
Earlier counts disagreed because they counted different things (session 010: 110 in chorus-api
and 26 in chorus-subsonic; session 011: 112 `.store.` sites in chorus-api and 3 in
chorus-subsonic). Both were partly right. Counted precisely, by kind (`src/` only; tests may keep
using the store for fixtures):

| | chorus-api | chorus-subsonic |
|---|---:|---:|
| direct store method calls (`state.store.x(…)`, incl. multi-line) | 112 | 4 |
| calls on a store passed down as a variable (`store.x(…)`) | 0 | 24 |
| the store passed as an argument (`&state.store` to chorus-auth or a service) | 14 | 7 |
| calls on a write transaction (`tx.x(…)`, incl. `commit`) | 62 | 12 |
| lines naming `chorus_store::` (imports, types) | 31 | 5 |

By file (chorus-api, direct calls): library 14, playlists 14, curation 13, catalog 11, accounts
10, per_user 8, sync 6, copy_pins 5, settings 4, edits 4, copy_rules 4, sinks 4, lib 3, queue 3,
login 2, likes 2, plays 2, found 2, snapshot 1, library_dirs 1, store_call 1. Session 011's "3 in
chorus-subsonic" missed that the Subsonic adapter passes `&Store` down into its helpers
(`store.track(…)`), which session 010's 26 counted.

## Prior art
- **Jellyfin** (GPL-2.0-only: design only, no code taken): controllers call per-area managers
  (`ILibraryManager`, `IUserManager`, `IPlaylistManager`), which own the repositories. We take the
  shape: one service per area, the adapter holds only the services. We avoid the interface per
  manager and the DI container: chorus tests run against a real SQLite store, so there is nothing
  to mock, and one concrete handle is simpler.
- **Navidrome** (GPL-3.0): a `model` package of plain data types shared by every layer, and a
  `core` package of use cases; its Subsonic handlers still reach the `DataStore` directly for most
  reads. We take the shared model types (our `chorus_services::model`) and avoid handlers reaching
  persistence.
- **Gonic** (GPL-3.0): Subsonic handlers query the database (gorm) directly. That is the state
  this refactor removes.
- **Hexagonal architecture** (ports and adapters, A. Cockburn): adapters translate a protocol to
  use cases and back; they hold no business rules. The enforcing test is the practical part: a
  layer rule nobody checks wears away (it did here).
- **axum applications** commonly pass `State<AppState>` holding a pool straight to handlers
  (the axum examples, the sqlx "realworld" examples). Fine for small services, but it is exactly
  how two adapters end up with two copies of the same logic. We keep axum's `State`, and put the
  service handle behind one accessor.

Nothing is copied from these projects; nothing goes into CREDITS.md.

## Design

### One handle, one module per area
`chorus_services::Services<'a>` wraps a borrowed `&Store` (private field). An adapter builds it in
one accessor, `ApiState::svc()` / `SubsonicState::svc()`, and reaches each area through it:

```rust
let album = state.svc().library().album(id).await.map_err(store_err)?;
state.svc().playlists().rename(user, id, &name).await.map_err(service_err)?;
```

Each area is a module of chorus-services with a small struct (`Library<'a>`, `Playlists<'a>`…),
declared with the `area!` macro, which also adds its accessor to `Services` (so adding an area
touches one file). The handle is two pointers wide; building it per request costs nothing.

| Area (module) | What | Adapter files it serves |
|---|---|---|
| `library` | browse (artists, albums, tracks), stream/copy/cover delivery | api library; subsonic browse, stream, cover |
| `catalog` | release groups, editions, recordings, copies, profiles, snapshot id walk | api catalog, snapshot |
| `ids` | uuid → row (`resolve`, `live`), row → uuid | api found and every body that names ids; subsonic ids |
| `accounts` | users, devices, sessions, and chorus-auth's store-reading checks (API keys, password logins, OIDC users, device registration) | api lib (principal), accounts, login, pairing, library (signed URLs); subsonic auth |
| `settings` | user and server settings, library directories | api settings, library_dirs, catalog (hidden rows) |
| `curation` | reviews (batch decide in one transaction), journal, undo, merges, scan/stats/jobs numbers | api curation |
| `edits` | manual edits (several in one transaction), splits, credit rules | api edits |
| `playlists` | playlists, entries, folders, members, history, imports' tombstones, the file mirror | api playlists, imports; subsonic playlists |
| `per_user` | stars, ratings, exclusions, marks and their undo | api per_user, likes; subsonic star, setRating, getStarred |
| `copies` | copy pins and copy rules | api copy_pins, copy_rules |
| `sinks` | scrobble accounts | api sinks |
| `listens` | listens and their link management reads | api plays, likes, links |
| `sync` | change log window, pages, subscriptions | api sync |
| `queue` | the shared play queue (Connect) | api queue |

Existing service types stay as they were (`Scrobbles`, `Search`, `Scans`, `connect::Hub`,
`playback`, `playlist_files`): they already were services. Where an adapter called a free function
of theirs with `&state.store`, the area wraps it (`library().plan_stream`, `playlists()`'s file
mirror calls), so the adapter still never holds the store.

### Service methods
- **Reads and single writes are passed on as is** (`pass!` / `pass_write!` macros: same name and
  arguments as the store method, errors converted). Most of the surface is this; the point is the
  boundary, not new logic. A single write runs in its own transaction, exactly as the handlers'
  `write(&state, |tx| tx.x(…))` did.
- **Multi-step logic moved, not rewritten.** Where a handler opened a transaction and ran several
  steps (create a user and set its password; apply several edits; decide a batch of reviews;
  add entries and record who added them), the steps moved into one service method with the same
  transaction boundary.
- **Duplicated logic merged** (one service function replaces both adapters' copies): listed in
  §As built.

### Data types: `chorus_services::model`
Adapters still build their wire types from rows (`AlbumRow` → `AlbumDto`). Rows, filters and small
enums are re-exported by name from chorus-store in `chorus_services::model`. Plain data only: no
handle, no method an adapter would call to read or write. Listed by name, never a glob, so a new
store type reaches the adapters only when someone decides it should. `chorus_services::Store` is
re-exported too, only so the adapter state can name its field's type (see §Constraints).

### Errors
`chorus_services::ServiceError`: `NotFound(what)`, `Forbidden(why)`, `Refused(why)` (the three
refusals the store already distinguished) and `Store(_)` for anything unexpected (logged, never
shown). `From<StoreError>` classifies. `is_unique_violation()` stays available (creating a user
with a taken name is a 409).

Each adapter has **one** mapping module:
- chorus-api `service_call.rs`: `service_err` (NotFound → 404, Forbidden → 403 `NotAllowed`,
  Refused → 400 `Invalid`, else logged + 500) and `internal(context)` (logged with the route's
  context + 500, whatever the failure). Before, chorus-api had five copies (`store_call::store_err`,
  `curation::store_err`, `library::store_err`, `queue::internal`, sync's closure, found's two
  closures). **Both policies are kept where they were**: the reads that answered 500 for every
  store failure still do (a store `NotFound` there would be a bug, not a 404), so no status changes.
  One log line changes: curation's "curation store error" is now the shared "store error".
- chorus-subsonic: `refused` (NotFound → code 70, Forbidden → 50, Refused → 0) and `internal`
  (code 0 "internal error; see the server log"), as before.

### Authorisation stays in the adapters
Scopes are a protocol matter: `Authed<S>`, `Person` (browser-only), Subsonic's device
authentication. They stay exactly where they are, as do the ownership checks that are about who
asks (`own_device`: another user's device is a 404). Ownership the store enforces (a playlist
another user can't see is `NotFound`, a viewer editing is `Forbidden`) is unchanged and comes
back through `ServiceError`. The scopes and ownership tests pass unchanged.

### Transactions
One transaction per service method, opened and committed inside the service (`services::write`).
Adapters can no longer open one: `WriteTx` is not in `model`. Batch operations that must be all or
nothing (decide many reviews, apply several edits, add entries) are single service methods.

### How Subsonic shares the services
`SubsonicState::svc()` is the same handle. Subsonic browse uses `library()`, its ids `ids()`,
stars and ratings `per_user()`, playlists `playlists()` (the same calls as `/api/playlists`), auth
`accounts()`. Format conversion (XML/JSON, `tr-`/`al-` ids) stays in the adapter.

### Constraints
- **The adapters' state structs keep their fields.** chorus-client-core's tests build an
  `ApiState { store, … }` literal, and those tests are another agent's and must not change. So
  `ApiState::store` stays, typed `chorus_services::Store` (the same type), and only `svc()` reads
  it.
- **No SQL changes**, so `.sqlx/` is untouched.

### The enforcing test
Two layers:
1. **Compile error.** chorus-store is gone from chorus-api's and chorus-subsonic's
   `[dependencies]` (it stays a dev-dependency: tests seed fixtures). A `use chorus_store::…` in
   adapter source no longer compiles.
2. **`tests/layers.rs` in each adapter** reads every file under `src/` and fails, naming
   `file:line`, on: the text `chorus_store`; any use of a `store` field or variable other than the
   one accessor (`.store` followed by anything but the accessor line); a write transaction
   (`.write()`/`tx.`). Inherent methods of `Store` stay callable on the field without naming the
   crate, which is why the compile error alone isn't enough. The test was shown failing on a
   planted `state.store.track(…)` before the plant was removed.

_Updated in session-012 — 2026-12-10 (design)._
