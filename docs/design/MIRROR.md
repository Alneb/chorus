# The client mirror, redesigned (after A6)

The mirror is the copy of a user's server data that every first-party client keeps in SQLite (`chorus-client-core`), so that browsing, playlists and marks work offline and the UI never waits on the network. The first mirror (M3, [CLIENT-CORE.md §The mirror](CLIENT-CORE.md)) predates the base schema. It knows the old album/track view, keeps likes and the queue, and drops every other per-user change. This document replaces it.

## Binding decisions (docs/memory/decisions_owner.md, session 007)
- **The full catalogue on every client, the phone included.** Browsing never depends on pins. Pins choose only which *audio* is stored.
- **The mirror stores what the API returns (DTOs), guarded by a parity test.** It has its own schema; there is no shared read crate with the server. A test built from the router calls every mirrored read route on the server and on a synced mirror and requires identical answers. Every `Change` variant must be handled.
- **It covers every read a client shows:** the library model, playlists and their entries, stars, ratings, exclusions, likes, settings and the queue.
- **Safe writes queue offline:** likes, stars, ratings, and playlists: making one, renaming it, adding, removing and moving entries [G-025]. Member changes and deletes stay online-only, and so do folders and a smart playlist's rules.
- **The desktop web UI talks to client-core over Tauri IPC**, so client-core's read interface is the "client backend": it answers from the mirror, and behaves differently from the server where that is the point (offline state, queued writes, local files).
- ~~**`/api/library/albums` and `/api/library/tracks` retire** once client-core no longer reads them~~ **Kept** (owner, session 008): the flat `/api/library/{albums,artists,tracks}` routes stay, at parity like every other route, so a classic album/artist/track UI may be built on them.

## Prior art (what we take, what we avoid)
| Project | What it does | Taken | Avoided |
|---|---|---|---|
| **Symfonium** (Subsonic/Jellyfin client, proprietary) | Copies the whole server library into a local database, then syncs deltas; browsing is fully local | The whole model: full local catalogue, network only for audio and writes | Its periodic full rescans: our change log makes deltas exact |
| **Finamp / Jellyfin offline** | Offline means "downloaded items only" | Nothing | Browsing limited to downloads: the owner rejected it explicitly |
| **Replicache / Rocicorp Zero** (Apache-2.0 / source-available) | Client mutations run locally at once, are queued, and the server's authoritative result replaces them ("rebase") | Optimistic local writes from an outbox; the server's next answer wins | Running the same mutator code on both sides: our server is Rust, the writes are few and simple |
| **Linear's sync engine** (described in talks, proprietary) | Bootstraps an object pool, then applies a delta stream keyed by a sync id | Bootstrap in bulk then deltas; one transaction per delta batch | Its object graph in memory: SQLite queries are enough for a music library |
| **CouchDB / PouchDB** (Apache-2.0) | Replicates documents by revision; a checkpoint per replication | Documents plus a checkpoint (our `cursor`) | Multi-master conflict handling: the server is the only writer of truth |
| **chorus M3 mirror** (ours) | Keyset snapshot, exhaustive `match` on `Change`, cursor and data in one transaction, a generation sweep | All four mechanisms carry over unchanged | The hand-made album/track tables |

All of it is design inspiration; no code is taken.

## The shape: documents plus rows
The rule "store what the API returns" is taken literally, with one split:
- **Documents** are the detail pages, stored as the DTO's JSON, one row per `(kind, id)`:
  - release-group page, edition page, recording page, recording copies, artist page and profile;
  - the playlist detail.
- **Rows** are the list items, stored as the item DTO's JSON **plus the columns a list is sorted, filtered or searched by**:
  - artists, release groups, playlists;
  - likes, stars, ratings, exclusions;
  - settings, the queue.

  Lists are rebuilt locally from rows. Storing list *pages* would break as soon as one item moves.
- **Never stored:** signed URLs (`cover_url`, `stream_url`). They expire and name a device generation. The mirror stores the DTO with them set to `null`. The reader fills them in: online, from a fresh signature; offline, with a local file or `null`. The parity test compares DTOs with every `*_url` normalised.
- **Per-user by construction:** a mirror belongs to one server and one user, as today. Answers that depend on the caller are stored as that caller sees them: the editions a user sees, `show_hidden`, which copy plays by default under their pin.

### Keeping embedded data fresh: the reference index
A document embeds other entities: an edition page carries its artists' names, a playlist carries its recordings' titles. A `Change` names only the entity that changed. To find every stored document that shows it, each document's referenced ids are written to `doc_ref(doc, entity_kind, entity_id)` when the document is stored; they are extracted from the DTO by one function per document kind. A change to entity X refetches every document with a `doc_ref` to X.

This is generic, so the server needn't know who embeds what. **It relies on one server guarantee:** every change that alters an embedded field records a `Change` naming the changed entity. The parity test checks that guarantee from the client side: after a rename, the mirror must still answer like the server.

## Bootstrap: bulk snapshot routes (server change)
A first sync must fill every document. Fetching detail pages one by one costs one request per entity: about 3.5k on today's library, and about 130k at the 100k-track perf target. So the server gains **snapshot routes** that return full detail DTOs in keyset pages:

`GET /api/sync/snapshot/{kind}?after=<key>&limit=<n>` → `{ items: [<the same DTO the detail route returns>], next }`

- `kind` is one of `release_group_page`, `edition_page`, `recording_page`, `recording_copies`, `artist_profile` or `playlist`.
- The answers are built by the same functions as the detail routes, so they can't drift.
- The scopes are those of the detail routes.
- Keyset paging, for the same reason as M3: a deletion mid-copy can't shift a page.

The snapshot runs from a recorded `latest`, the changes after it are replayed, and a generation sweep removes rows that weren't seen (all as in M3).

## Deltas: the plan per `Change`
The exhaustive `match` stays, and every variant now has an action:

| Change | Refetch |
|---|---|
| `Artist`, `Release`, `Recording`, `Assets`, release-group and copy changes | The entity's own documents and rows, plus every document with a `doc_ref` to it. A 404 is a delete; a 308 rewrites stored ids to `into` |
| `Playlist` | The playlist's detail document and the playlists list |
| `Like`, `AlbumStar`, `ArtistStar`, `Rating`, `Exclusion` | The matching list (one request per page of changes), and documents that show the mark |
| `Settings` (accounts agent) | The settings, then re-snapshot whatever `show_hidden` changes |
| `Queue` | The queue (the player is told) |
| `Device` | Nothing: devices come live from Connect |
| `Listen`, `Request` | Nothing: listens and curation are online-only (see the question below) |

Fetches are de-duplicated per page of changes and go up to 64 in one request (`POST /api/batch`), at most 8 requests at once; what the batch couldn't give is asked for by itself. Likes come in pages of 10,000 (`offset`) [G-470]. The writes and the new cursor are applied in one transaction, as in M3.

## Reads: one interface, two implementations
- **`trait Reads`** in client-core has one method per mirrored read route, returning the **wire DTO**.
- **`Api`** (online) and **`Mirror`** (offline) both implement it.
- **`Client`** is what UIs and Tauri commands call. It reads the mirror by default (instant, works offline) and uses `Api` only for online-only reads. It reports staleness: whether the last sync was complete, and when it ran.
- **Local-only behaviour** is outside `Reads`: offline state, pending writes, downloaded files.

## Writes: the outbox, generalised
- **`write_outbox(seq, op, created_at)`** holds typed `Op`s: `Like`, `Unlike`, `Star`, `Unstar`, `Rate`, `Unrate`, `Exclude`, `Include`, `AddEntries`, `RemoveEntries`, `CreatePlaylist`, `RenamePlaylist` and `MoveEntries`.
- **Applied optimistically:** an op changes the mirror's rows and documents locally in the same transaction that queues it.
- **Sent in order** by a flusher like the plays outbox. After the server answers, the next sync's refetch replaces the local guess with the truth.
- **Refused ops** go to `write_outbox_refused` with the reason, never silently dropped, and the affected rows are refetched. An op this version can't read (written by a newer one) goes there too.
- **One sender at a time:** a sync and a write of the same moment take turns, so each op is sent once and in order.
- **A server at a new address** [G-472] keeps its mirror: every page of changes says the server's own id (`SyncPage::server`), the mirror
  remembers it, and the first start at an address without a mirror looks for one of the same user and id, one with something
  unsent first, and moves its folder there (`mirror/moved.rs`). One that is open elsewhere stays. A mirror that hasn't synced
  since the server said its id (0.0.14) isn't found.
- **A playlist the server never had** is deleted here alone, with all that waits for it (`Client::delete_playlist`) [G-471].
- **A write the server fails at (500)** waits, and with it only the later ones about the same thing; the others go. After three such failures in a row the server counts as broken, and all wait. A write failed at five times over at least a day is set aside like a refused one; the count is in the outbox, so it holds over restarts [G-473].
- **Online-only writes** (members, deletes of what the server has, curation) go straight to `Api`. They fail fast offline with a typed `Offline` error the UI shows.
- **Playlist entry ops** name entries by uuid. An add made offline gets a client-made uuid, kept by the server (the API accepts client-supplied entry uuids: a small server change); so does a playlist made offline (`NewPlaylist.id`).

## The parity test
1. Seed a server with the shared fixture library (editions, several copies, credits, a merge with a redirect, hidden rows, two users with playlists and marks).
2. Sync a fresh mirror, then mutate the server (rename an artist, merge two recordings, star, add playlist entries, change `show_hidden`), and sync again.
3. For **every GET operation in `openapi.json`**:
   - If it is in the mirrored table, call it on the server and through `Mirror` for every id the fixture holds, and compare the JSON with URLs normalised.
   - If it is in `ONLINE_ONLY`, it must carry a reason there.
   - **An operation in neither list fails the test.** So a new read route must choose.
4. **Every `Change` variant appears in the fixture's mutations at least once.** A new variant without a fixture mutation fails the test.
5. **Exempt from equality, by design:**
   - search, which is local full-text with its own ranking, so the test checks the same hits for exact titles;
   - `order=random`.

**Random edits** (`parity_random.rs`, run by hand with `PARITY_SEED`) go further than the story above: merges, splits, retags and
undos in any order, a sync in between. It still finds rare differences [G-478]: the count of an edition's songs after two of them are
merged, what an undo of an old merge brings back, an old link to a merged album.

## What this removes
- The old `artist`, `album` and `track` mirror tables (a new migration; the mirror is a cache, so it is dropped and re-synced).
- `/api/library/albums`, `/api/library/tracks` and `/api/library/artists?after` in their old shapes, from the server, once nothing reads them. Subsonic keeps its own album view.

## Open questions for the owner
1. ~~**What is online-only?**~~ **Answered: the default, as built (owner, confirmed 2026-12-11).** An earlier answer (2026-12-09, "also recent listens") never reached this file; the owner has now confirmed the default instead, so recent listens stay online-only [G-126, closed]. Was: Default: listens (history and link management), the curation inbox and history, sinks, imports and devices are online-only; everything a player shows is mirrored. Alternative: also mirror your recent listens (say 90 days) for offline stats.
2. ~~**Bootstrap size on the phone:**~~ **Answered: the default, as built (owner, confirmed 2026-12-11): the full catalogue everywhere.** An earlier answer (2026-12-09, "lists first, details on Wi-Fi") is superseded [G-127, closed]; session 012's batched, progressive first sync (below) is what makes the full copy fast. Was: at the 100k-track perf target, every document is about 100–200 MB of JSON in SQLite (estimate; measured once built). Default: mirror everything everywhere (your decision: the full catalogue). Alternative: on metered networks the phone takes rows first and fills documents on Wi-Fi.
3. ~~**Offline search:**~~ **Answered: the default (owner, confirmed 2026-12-11): local full-text**, exempt from parity; what is still missing offline is G-027. Was: default SQLite FTS5 over the rows (titles, artists, aliases), with its own ranking and exempt from parity. Alternative: no offline search.

## As built (session 008)
The owner was asleep, so the three open questions above took their **defaults** (the owner had answered differently the evening before, in a session whose answers never reached this file; the owner-request audit of 2026-12-11 found it, and the owner then confirmed these defaults) (online-only as listed; the full catalogue everywhere; offline search later, exempt from parity). Built in `987e4df`:

- **Server:** `GET /api/sync/snapshot/{release-groups,releases,recordings,recording-copies,artists}?after&limit` (default 100, cap 200), `Page<detail DTO>`. Each item is built by the detail route's own function (`catalog::release_group_page`, `edition_page`, `recording_page`, `copy_list`, `artist_profile_page`), so the two can't drift; an entity gone between the id walk and its build is skipped. The ids come from `Store::catalog_ids_after(CatalogKind, …)`. Playlists have no snapshot route: a user has few, and the client fetches each.
- **Server:** `/api/library/release-groups` breaks title ties by uuid instead of the internal id, so the mirror (which never sees internal ids) orders the same way.
- **Client storage** (`crates/chorus-client-core/migrations/0003_documents.sql`): `doc(kind, id, body, sort, snap)`, `doc_ref(kind, id, ref_kind, ref_id)`, `doc_moved(kind, id, into_id)`. The old album/track/liked/queue tables are dropped; the mirror re-snapshots.
- **Differences from the design above, and why:**
  - *URLs are kept without their signature, not nulled.* Nulling loses "this track is playable" (`stream_url` is absent for a file-less track). The body keeps `/stream/{id}`, cut at `?` (`mirror::unsigned`); the parity test compares the same way. A UI asks the server for a signed URL when it plays (`Api::track`, `Api::recording_copies`). Re-signing for the desktop's web UI over IPC is open.
  - *The user's lists are single documents, not rows.* Likes, stars, ratings, exclusions, the playlists list and the queue are each refetched whole on any change, so one row per item bought nothing. Only the albums list is built from documents (`doc.sort` = the group title).
  - *References are typed* (`Doc::refs`, one exhaustive `match` per kind), not a generic uuid scan: the same function then names the pages a fetched page needs but the mirror lacks, which a further round fetches, until none is missing (each page is asked for once).
  - *Merged ids:* a refetch answered by the survivor (reqwest follows the 308) records `doc_moved`, and reads follow it (up to 8 hops), so an old id answers like on the server. A mirror built after the merge doesn't know the old id (the server still redirects it).
  - *A release change also refetches its album page* after the edition is known: a new edition isn't on its album's page yet, and no change names the album.
- **`reads::Reads`** (13 methods, one per mirrored GET) is implemented by `Api` and `Mirror`; `ReadError::NotFound` stands for the server's 404 and the mirror's missing document.
- **The parity test** (`crates/chorus-client-core/tests/parity.rs`): `MIRRORED` (13 operation ids) and `ONLINE_ONLY` (41, each with a reason) must cover every GET in the OpenAPI document, and name no operation that no longer exists. The fixture: two albums, every mark, two playlists, the queue. It compares after the snapshot, after a set of mutations (a new track, a new artist, a recording merge, every mark changed, a playlist deleted, a retag synced on its own), and on a second, fresh mirror. Every mirrored change kind must occur (`entity()` is an exhaustive match). **Checked by mutation:** with the reference refetch disabled, the retag leaves the playlist page stale and the test fails; with likes unplanned, it fails too.

### The write outbox and the client (`ebb9134`, `24e959d`)
- **`writes::Op`**: `Like`, `Star` (`StarTarget`: album or artist), `Rate`, `Exclude`, `AddEntries` (ids chosen by the client, `Op::add_entries`), `RemoveEntries`. Stored in `write_outbox` (migration `0004`); refused ones in `write_outbox_refused` with the server's reason.
- **Optimistic:** `Writes::queue` applies the op to the mirrored documents in the queuing transaction (a like is filled from the mirrored recording page: title, credit, first edition). Applying is idempotent.
- **Rebase:** `writes::reapply` runs after every sync page and after a snapshot, so a refetch never hides an unsent change (the Replicache idea, without shared mutator code).
- **Flush:** in order; `Refused` → set aside, the rest continues; `Retry`/`HoldForCredentials` → stop, the rest kept. Every op is idempotent on the server: values are *set*, and playlist adds carry client ids.
- **Server change:** `AddEntries.ids` (`Store::add_playlist_entries_as`). An id already in this playlist is skipped (a replay adds nothing); an id used by another playlist is a 400.
- **`client::Client`:** `reads()` (the mirror), `api()` (online-only), `write(op)` (queue + try to flush), `sync()` (flush first, then pull; stops before the pull on a credentials problem), `freshness()` (`synced_at` from migration `0005`, `incomplete`, pending and refused writes).
- Tests: `tests/writes.rs` (offline queueing, a sync from another device in between, flush, replay, refusal, id reuse) and `tests/client.rs`.

**Still open:** [G-026, G-027]
- Re-signing mirrored URLs for the desktop web UI over IPC. [G-026]
- ~~Offline search~~ **built** (session 008, default of question 3): `Mirror::search(query, limit)` → `Vec<DocKey>`, best first. Migration `0006_search.sql` adds an FTS5 table `doc_search(kind, id, title, names)` (tokenizer `unicode61 remove_diacritics 2`), filled by triggers on `doc` from each album's, recording's and artist's title and its credited names or aliases (the view `doc_search_text`). Every write path keeps it right without Rust code, and existing mirrors are backfilled. A query's words are each quoted (no FTS syntax leaks through) and taken as prefixes, all required; bm25 ranks with the title weighted 5×. Exempt from parity: the server's search ranks differently (`chorus-services` `search`). Checked in the parity story (accents, prefixes, artists, all-words, punctuation-only input); the insert trigger is mutation-checked. **Built (2026-12-22) [G-027]:** when nothing has the words as typed, the known words a letter or two away count (`matching::typed_for` over the index's own words, `doc_search_words`); playlists are found the same way (`Library::playlists_named`, `playlists_nearly_named`); and the desktop app's search page, which had no answer without the server, gets one from the mirror (`flat::search`).
- ~~Retiring `/api/library/{albums,artists,tracks}`~~ **Not retiring** (owner, session 008: keep the flat routes, at parity like every other route). `GET /api/library/tracks/{id}` is also the player's signed stream URL, and `TrackDto` lives on inside playlist entries.

## First sync speed and progressive display (session 012)
**The report:** "in the TUI test it takes a while before the library is visible". On the owner's library (453 artists, 812 albums, 823 editions, 2,706 recordings; debug builds through `tui-demo.sh --library`) the first sync took **17.2 s** from "snapshot starts" to "snapshot done", and the TUI showed nothing until the end: it reloads the library only when a pass ends, and the mirror is empty before.

**What caused it: N+1 queries in the snapshot routes.** Each item of a snapshot page was built by its detail route's own function, one item at a time, so a 200-row page ran 4 to 11 statements *per item*: 1,203 statements for a page of artists or albums, 1,003 for editions, 803 for recordings, 2,203 for copy lists (`recording_detail` for the existence check, then copies, the served copy per track, the user's pins). Each statement costs ~0.2 ms of round trip to SQLite's worker thread in a debug build, so a 200-row page took 0.16–0.45 s and the 41 pages of a first sync 10.7 s (warm). The client's share (three statements per document and one per reference, each page's fetch waiting for the previous page's write) was the rest.

**The fix, server side:** the detail builders take **many ids** (`catalog::release_group_pages(&[id])`, `edition_pages`, `recording_pages`, `copy_lists`, `artist_profile_pages`), backed by store reads that answer a whole id list in a fixed number of statements (`Store::release_groups`, `groups_editions`, `editions`, `editions_media`, `recording_details`, `recordings_shown`, `recordings_copies`, `artist_profiles`; `served_copies` for the copy rules, with `served_copy` its one-track case). A detail route passes one id, a snapshot page passes the page: still one code path, so the two can't drift (the reason the original design built items with the detail functions), and a page now runs **8–12 statements whatever its size**. `tests/snapshot_queries.rs` (chorus-api) counts sqlx's statement events and fails if a page of every item runs more statements than a page of one. The answers are byte-identical to before (the whole snapshot of the owner's library, URLs' signatures stripped, hashed the same before and after); two orders were made explicit where SQLite was free to pick (an edition's appearances tie-break by track id, copy candidates and rules by id).

**Other changes:**
- Snapshot pages are their own type, `SnapshotPage<T> { items, next, total }`: `total` (on the first page only, one `COUNT` per walk) is how many of that kind the caller sees, for a progress line. The page cap went from 200 to 500 (a page costs the same statements at any size; 500 edition pages are ~1 MB of JSON), and the client asks for 500.
- The client fetches the next page while it writes the current one (`future::join`), and writes a whole page in three statements (`MirrorTx::put_many`: documents, old references out, new references in, each through `json_each`) instead of three per document plus one per reference. `put` is `put_many` of one document, so the two can't drift; a document given twice in a batch is stored as its last occurrence.
- **Order:** albums, editions, artists, recordings, copy lists (`SnapshotKind::ALL`). Albums and editions are all the library tree needs (it groups albums by their credit until artist profiles land), so they come first.
- **Progressive display:** `SyncEngine::progress()` publishes a `SnapshotProgress` per page (done and total per kind, kinds finished). The session's sync loop copies it into `SyncView::progress` and bumps `SyncView::generation` after each finished kind, so a UI reloads the library as it arrives. Because the generation now moves mid-snapshot, "the first sync is done" is `SyncView::synced()` (a finished pass that changed the mirror), not `generation >= 1`. The TUI's Library header says `syncing library… albums 812 · editions 120/823`, and an empty tree says the copy is under way instead of looking empty.

**Prior art** (from their public APIs and behaviour as documented; nothing copied): Jellyfin's `/Items` (GPL-2.0, inspiration only) and Navidrome's native API (GPL-3.0, `X-Total-Count`) both send a total with every page, which is what lets Finamp (MPL-2.0) and Feishin (GPL-3.0) size a list before it is filled; our `total` is the same idea, on the first page only. Symfonium (proprietary, behaviour only) copies the whole library on first sync and shows per-category counts while it does; that is the progress line. The batching is the classic N+1 cure, the "DataLoader" pattern (graphql/dataloader, MIT) and Rails' `preload`: collect a page's ids, load each relation once with `IN (…)`, then assemble.

- **A second start** is instant: the mirror is kept (per server URL and user, under the data dir), so the TUI shows the library from it at once and the pass that follows only pulls changes. `tui-demo.sh --work DIR` keeps it in `DIR/data`.

Measurements are in docs/design/PERF.md §First sync: the five snapshot walks 10.7 s → 0.9 s on the server (debug), the whole first sync 17.2 s → 2.45 s (debug; 1.7 s with a release server), the first albums on screen 0.3–0.5 s after start instead of at the end, and a second start reads the library from the kept mirror in about 0.13 s.

_Written in session-007 — 2026-12-09._
## Flat pages (session 020)
The app's player bar and its album and artist pages read the flat routes (`/api/library/tracks/{id}`, `albums`,
`albums/{id}`, `artists`, `artists/{id}`). Without the server `crates/chorus-client-core/src/flat.rs` puts those answers
together from the mirror's documents. They are derived, not mirrored, and say less: no loudness, and URLs without a
signature. `flat_pages_agree` in the parity test holds them to the server's answers. Sorted or filtered lists still need
the server.
