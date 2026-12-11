# 16 — Cold static performance review (server at 100k, client/TUI, scrobbles, imports, build loop)

Part of the debt step (owner, 2026-12-11: "review performance: server at 100k tracks, client/TUI
feel, build + test loop, scrobbles + imports, and a cold static analysis of the code — hot paths,
allocations, query patterns"). **Perf budgets stay measure-only: nothing here proposes a gate.**

**Method.** Read-only. No cargo run (the build slots were busy), no code edited. Every finding was
found by reading the code at commit `27c8d1a`, compared with the measurements already in
[design/PERF.md](../design/PERF.md) (100k synthetic tracks, the scrobbles mode, the first-sync
numbers of session 012) and the schema in `crates/chorus-store/migrations/0001_schema.sql`.

**How to read it.**
- Findings are ranked by **expected impact** on the owner's experience at 100k tracks / 1M listens.
- **Confirmed by reading**: the code does the work described, without doubt. The *magnitude* is
  still an estimate unless a number is quoted from PERF.md.
- **Suspected, measure first**: the shape is real, but whether it matters depends on numbers we
  don't have yet.
- Every magnitude marked "est." is a back-of-the-envelope figure derived from PERF.md's measured
  unit costs: sqlx ≈ 1.7 µs per row on bulk reads, the `recording_alias LIKE '%word%'` scan
  ≈ 12 ms at 100k, a correlated-subquery whole-library read ≈ 0.8 s for four subqueries per track.
- File:line references are to `crates/…` at `27c8d1a`.

## Summary: the top findings

| # | Finding | Kind | Est. impact | Effort |
|---|---|---|---|---|
| 1 | `WriteTx::record` dedups with `Vec::contains`: O(n²) per transaction | confirmed | seconds to minutes of writer time on any big transaction | 15 min |
| 2 | Every scan (even a no-op rescan) re-runs the resolver over up to 50k unlinked keys per user | confirmed | est. minutes of CPU per scan with a large history | 1 h (gate) – 2 d (reverse match) |
| 3 | `identify` reads the whole library with 7 correlated subqueries per recording **inside the write transaction**, every scan | confirmed | est. 1.5–3 s writer hold per scan | 0.5–1 d |
| 4 | Rescan writes one `UPDATE file` per unchanged file (100k statements, the whole `file` table into the WAL), then whole-table settle | confirmed | est. 1–3 s writer + tens of MB WAL per rescan | 2 h |
| 5 | `library_generation` walks back over every non-library change; there is no change-log compaction | confirmed | est. ~100 ms per call after a 1M-listen import, called on every commit | 15 min |
| 6 | Subsonic loads **all** of the user's loves/stars/ratings on every media request | confirmed | est. 10–30 ms per request with 10k loves (the whole p99 budget) | 0.5 d |
| 7 | The TUI reloads the whole library from the mirror after any synced change, including the user's own listens | confirmed | est. seconds of CPU after every played track at 100k | 1 h (gate) |
| 8 | The perf harness doesn't measure the phase-A routes the new clients use; one of them repeats the "compute before LIMIT" pattern | confirmed gap | unknown at 100k: first sync est. ~60 s | 0.5 d |
| 9 | Art cache: every new entry re-stats the whole cache dir; every cover request probes ~20 paths, some with blocking calls on async threads | confirmed | O(N²) to fill; est. tens of ms per new thumbnail at 50k entries | 0.5 d |
| 10 | `find_duplicate` re-normalises and re-hashes the title of every listen within ±1 h, for every inserted listen | confirmed | est. 4–12 s of a 100k import | 0.5 d |

Ranks 11–18 and the build loop follow below.

---

## 1. `WriteTx::record` is quadratic

**Where:** `chorus-store/src/write.rs:44-48` (`record`), `:56-84` (`commit`).

**What it does:** every change a transaction makes is pushed into a `Vec<Change>` after
`if !self.changes.contains(&change)`. `commit` then runs, for each change, one `change_uid` lookup
(1–2 statements) and one `INSERT INTO change`.

**Why it is slow:** `contains` is a linear scan, so a transaction recording *n* distinct changes
costs n²/2 comparisons. Small transactions don't notice (a scan batch of 256 files records a few
hundred). Big ones do, and they are exactly the ones that already hold the single writer:
- `mark_missing` (`scan.rs:112-140`) records one `Assets` per recording that lost a file, and
  `settle_library` (`library.rs:938-1031`) one `Recording`/`Release` change per hidden or deleted
  row, **in the same transaction** (`scanner.rs:224-228`). A moved or renamed top-level folder, or
  a library directory re-pointed by an admin, makes 100k files missing at once: est. n ≈ 200k
  changes → 2·10¹⁰ comparisons → tens of seconds to minutes of CPU while the writer is held.
- `link_key` (`scrobble.rs:946-993`) records one `Listen` change per listen carrying the key; an
  import batch of 500 listens of a popular text, or a manual relink of a key with thousands of
  listens, stacks thousands of changes in one transaction.
- `commit` is linear but chatty: 2–3 statements per change, so 200k changes are est. 2–4 s more.

**Fix:** keep a `HashSet<Change>` next to the `Vec` (or use an insertion-ordered set). `Change` is
`Copy + Eq`; deriving `Hash` is all it needs. Batch the `change` inserts with `json_each` the way
`put_many` does on the client (one statement for the uid lookups, one for the inserts).
**Effort:** 15 min for the set; 2 h for the batched commit.
**Measure:** a store unit test that records 100k distinct `Assets` changes and times `commit`
(today it would be the regression); in the harness, a new `--mode rescan` step that renames the
synthetic library's root folder and rescans (see §Measurement plan).

## 2. Every scan re-runs the resolver over every unlinked listen text

**Where:** `chorus-services/src/scans.rs:20` (`RELINK_PER_USER = 50_000`), `:35`, `:76`;
`scrobble/resolve.rs:133-160` (`link_unlinked`, `link_unlinked_all`); `chorus-store/src/scrobble.rs:433-471`
(`unlinked_keys`), `:551-581` (`recordings_with_title_word`).

**What it does:** after every scan, finished or no-op, for every user with listens: read up to
50,000 unlinked keys (one aggregate over all the user's listens), then for each key run the whole
resolver: MBID lookup, ISRC lookup, then the text step, whose candidate query is
`recording_alias.text LIKE '%word%'`, a full scan of 100k aliases. When a link is found, one write
transaction per key.

**Why it is slow:** PERF.md measured the `LIKE` scan at ~12 ms at 100k tracks, plus the
hydration of up to 200 candidates and the normalisation of each candidate's titles, artist and
releases in Rust (`resolve.rs:79-91`: est. ~1 ms more). The scrobbles perf run left 23.5k
unlinked keys (synthetic worst case); a real history with years of radio, YouTube and
since-deleted files easily keeps thousands. Est. 23.5k × ~13 ms ≈ **5 minutes of CPU per scan**,
on the read pool, competing with requests, and repeated on every rescan although nothing in the
library changed. The resolver can only find something new if the library gained recordings.

The same pattern runs **hourly** for playlist entries: `housekeeping.rs:29-35` →
`playlist_files/sync.rs:580-603` (`rematch_unmatched`) retries every unresolved entry whether the
library moved or not.

**Fix, in order of effort:**
1. Skip the sweep when `library_generation` hasn't moved since the last sweep (store it in
   `server_setting` or memory). 1 h.
2. Only retry against what is new: the recordings created since the last sweep. The natural
   shape is the reverse match: for each new recording's normalised title, find the unlinked keys
   with that title. That needs a normalised-title column or index, which is exactly SCROBBLES.md
   open question 27 (the owner's decision: it changes which candidates the step sees). 1–2 d.
3. Batch the found links into one write transaction per page instead of one per key. 1 h.

**Measure:** `perf.sh --mode scrobbles` then a rescan of the unchanged synthetic library; time
the "listens linked after the scan" stage (`scans.rs:36`, add `ms` to its log line).

## 3. `identify` reads the whole library inside the write transaction, every scan

**Where:** `chorus-services/src/scanner.rs:200-212` (begins a write transaction, calls
`tx.identify()`); `chorus-store/src/identify.rs:232-246` (recordings: 7 correlated subqueries per
row: primary alias, credit parts, ISRCs, MBIDs, releases, release titles), `:288-300` (groups),
`:155-163` (tagless releases), `:400-414` (review items).

**What it does:** on every scan, including a rescan that changed nothing, it reads all 100k
recordings and all groups with per-row subqueries, parses JSON arrays, builds string bucket keys
with `format!("{:?}", artists)` per recording, judges each bucket, and applies merges. All of it
runs between `BEGIN IMMEDIATE` and `COMMIT`.

**Why it is slow:** PERF.md measured a whole-library read with four correlated subqueries per
track at ~0.8 s, and the packed-JSON rewrite of the search read brought it to ~0.14 s. Seven
subqueries plus the group pass is est. **1.5–3 s with the single writer held**: every scrobble
submit, like, queue write and play event waits behind it. The writer pool has one connection,
so they queue on `acquire` (sqlx's default timeout is 30 s); nothing fails, but the latency shows
on the very routes the owner feels (a scrobbler's `submit-listens`, the TUI's love key).

**Also:** the review insert's `NOT EXISTS (SELECT 1 FROM review_item WHERE kind = ? AND subjects = ?)`
(`identify.rs:400-404`) has **no index**: `review_item_open` is `(kind, created_at) WHERE state = 'open'`.
Each candidate scans every review item of its kind, and every scan re-judges the same pairs, so
the cost is O(reviews²) per scan. With a few thousand reviews: est. tens to hundreds of ms.

**Fix:**
- Read the candidates on the **read pool** before taking the writer (the same packed
  `json_group_array` reads that made the search build fast), judge in Rust, then take the writer
  only to apply merges, re-checking that each pair still exists.
- Later: incremental identify, judging only recordings and groups touched since the last scan
  plus the buckets they fall into.
- Add `CREATE INDEX review_item_by_subjects ON review_item(kind, subjects)` (the schema is still
  mutable until the first deploy).

**Effort:** index 10 min; read-before-write 0.5–1 d; incremental 2 d.
**Measure:** `--mode rescan` (below); log the identify stage's `ms` (the scanner logs counts
today, not time). Watch the `submit-listens` p99 while a rescan runs.

## 4. A rescan rewrites every `file` row, then settles the whole library

**Where:** `chorus-store/src/scan.rs:94-107` (`touch_files`: one `UPDATE` per path, each with a
`(SELECT dir_id FROM scan WHERE id = ?1)` subquery), `chorus-services/src/scanner.rs:137-142`;
`chorus-store/src/library.rs:938-1130` (`settle_library`, `settle_groups`, `settle_artists`).

**What it does:** the scanner's fast path ("unchanged → only marked as seen") still issues one
`UPDATE file SET seen_scan = ?` per unchanged file: 100k statements per rescan, in transactions of
2,048. Then `settle_library` runs whole-table anti-joins: every track against `copy`, every
recording against ten tables, every release, every group (with per-group correlated `COUNT`s in
the default-edition `UPDATE`), every credit and every artist.

**Why it is slow:**
- 100k single-row updates est. 1–2 s of writer time, and they touch **every page** of the `file`
  table, so each rescan appends the whole table (est. 10–20 MB at 100k) to the WAL and makes the
  next checkpoint rewrite it.
- `settle_*`: est. 0.3–1 s at 100k, in the same writer transaction as `mark_missing`.

**Fix:**
- Don't write unchanged files at all. The scanner already holds both the walk and the
  fingerprints in memory (`scanner.rs:133-135`): it knows the missing set without the database's
  help. Mark only those, with one `UPDATE … WHERE id IN (SELECT value FROM json_each(?))`. If
  `seen_scan` must stay (it is also evidence of "last seen"), set it with one statement per chunk
  via `json_each`.
- Scope the settle to the ids the scan touched (the recordings and releases of read, moved and
  missing files), with a full settle only on demand or after a merge.

**Effort:** 2 h for the touch; 0.5 d for a scoped settle.
**Measure:** `--mode rescan`; the WAL file size before and after a rescan.

## 5. `library_generation` walks back over every listen; the change log is never compacted

**Where:** `chorus-store/src/search.rs:249-260`; callers `chorus-services/src/search.rs:110-120`
(on every commit wake, after a 500 ms settle, and every 5 s poll). Compaction: none
(`grep "DELETE FROM change"` finds only tests).

**What it does:** `SELECT seq FROM change WHERE entity IN ('artist','release','recording','assets')
ORDER BY seq DESC LIMIT 1`, walking the primary key backwards until it meets a library change.

**Why it is slow:** every listen, every like, every queue write and every relinked listen is a
`change` row. After importing 1M listens (or simply years of use without a rescan), the walk
crosses up to 1M rows to find the last library change: est. ~100 ms per call, and it runs after
every commit burst and every 5 s, forever, on the read pool. The change log itself grows by at
least one row per listen and never shrinks (the DB grows; `sync_window`'s floor never moves).

Related: `changes_since` / `has_changes_since` (`chorus-store/src/sync.rs:66-121`) deliberately
walk the primary key (`+user_id`). That is right for one user, but user B's sync then walks over
every private change of user A (an import of A's 1M listens) to find 500 visible rows, and each
of B's WebSocket pushes repeats an `EXISTS` walk (`chorus-api/src/sync.rs:242`). Multi-user only;
suspected, measure first.

**Fix:** a partial index that holds only library changes:
`CREATE INDEX change_library ON change(seq) WHERE entity IN ('artist','release','recording','assets')`.
The query then reads one index entry. Separately, decide a compaction policy for the change log
(clients behind the floor already take a new snapshot; SYNC.md). For the multi-user walk, the
index `change_by_user` plus a shared-rows index, merged in Rust, bounds the walk by the reader's
own rows.
**Effort:** index 15 min; compaction 0.5 d plus an owner decision on retention.
**Measure:** after `perf.sh --mode scrobbles`, time `library_generation` (sqlite3 `EXPLAIN QUERY
PLAN` and `.timer on`), before and after the index.

## 6. Subsonic loads all of the user's personal marks on every media request

**Where:** `chorus-subsonic/src/lib.rs:330-334` (`personal()` for every method where
`lists_media()` is true: getArtists, getArtist, getAlbum, getSong, getAlbumList2, search3,
getStarred(2), getPlaylist, createPlaylist); `chorus-store/src/like.rs:163-218`.

**What it does:** four queries per request: every loved recording joined to **all its tracks**,
every starred group joined to all its releases, every starred artist, and every rating (three
unions with joins). The results become four `HashMap`s, of which a `getAlbum` uses a dozen
entries.

**Why it is slow:** the synthetic `perf` user has no likes, so the harness never sees it. A
Last.fm import with 10k loves, or Symfonium's "star everything I play", gives est. 10k–25k rows
per request: est. **10–30 ms** of the 30 ms p99 budget on every browse, and Subsonic apps browse a
lot (Symfonium syncs with `search3` pages of up to 5,000 songs).

**Fix:** look up marks only for the ids in the response: collect the page's track, album and
artist ids, then one `json_each` query per kind. Or cache `Personal` per user, keyed by the last
per-user change seq (`change_by_user`), invalidated on the user's like/star/rating writes.
**Effort:** 0.5 d.
**Measure:** give the synthetic `perf` user 10k loves and 500 stars in `synth.rs` (bump
`GENERATOR_VERSION`), rerun the default mode, compare the subsonic rows.

## 7. Any synced change reloads the whole library in the TUI

**Where:** `chorus-client-core/src/session.rs:296-314` (`changed = pass.snapshot || pass.changes > 0`),
`chorus-client-core/src/sync.rs:327` (`report.changes` counts every entry, including the
`Listen`/`Device` changes the plan skips at `:199`); `chorus-tui/src/app.rs:324-329` (a new
generation → `load_library`); `chorus-client-core/src/library.rs:91-93`, `:303-315` (`all()`).

**What it does:** the user plays a track → the server stores a listen → a private `Listen` change
→ the WebSocket wakes the sync loop → the pass pulls one change → generation + 1 → the TUI reads
**every** group, edition and artist document from the mirror and decodes their JSON again. `all()`
pages with `LIMIT 500 OFFSET n`.

**Why it is slow:** at the owner's 2.7k tracks the read is 0.12–0.16 s (PERF.md, first sync), so
nobody notices. Edition documents carry their tracks, so the read scales with tracks: est.
~4–5 s of CPU at 100k (linear scaling of the measured 0.12 s), **after every listen** (every ~3
minutes while music plays) and after every like. The JSON decode runs on a tokio worker inside
`Library::load`, not on the blocking pool. The OFFSET paging adds a quadratic walk: 200 pages,
est. 10M index steps at 100k. Two loads can also overlap (nothing de-duplicates `load_library`).

**Fix:**
1. Count only changes the plan acted on (`plan.docs`, `plan.shown`, catalogue kinds) towards
   `generation`; listens, devices and requests never touch the library. 1 h.
2. Keyset paging in `all()` (`WHERE (sort, id) > (?, ?)` on `doc_by_sort`). 1 h.
3. Later: apply the changed documents to the in-memory `Library` instead of rebuilding it; run
   the decode in `spawn_blocking`; drop a load superseded by a newer generation. 1–2 d.

**Measure:** the TUI already logs "library read from the mirror … ms" (`services.rs:68-74`). Count
those lines over a session of playing ten tracks; then measure one at 100k (needs a mirror of
the synthetic library: see §8).

## 8. The perf harness doesn't measure the routes the new clients use

**Where:** `chorus-perf/src/main.rs:334-346` requests `/api/library/{albums,artists,tracks}`,
`/api/search`, `/api/sync`, `/api/queue` and three Subsonic methods. Not measured at 100k: the
phase-A catalogue (`/api/library/release-groups`, `/release-groups/{id}`, `/releases/{id}`,
`/recordings/{id}`, `/recordings/{id}/copies`, `/artists/{id}/profile`), the five
`/api/sync/snapshot/*` walks, `/cover/{id}`, and the client's first sync.

**Confirmed pattern in an unmeasured route:** `release_groups_page`
(`chorus-store/src/catalog.rs:310-325`) joins every group to its default (or `MIN`) release via a
correlated subquery, filters with a correlated `EXISTS`, then sorts all groups by
`ra.text COLLATE NOCASE, g.uuid` before `LIMIT/OFFSET`. That is the "expensive columns before the
LIMIT" shape that missed the budget on 2026-12-08 (albums page p99 89.6 ms at 7.7k releases);
the `g.uuid` tie-break also keeps `release_alias_primary_by_text` from serving the order.

**Suspected magnitudes (measure first):** the first-sync numbers in PERF.md are for 2.7k tracks.
Linear scaling (×37) gives est. 13–15 s for the server's five snapshot walks (release build) and
~60 s for the TUI's whole first sync at 100k, against "about 2 s" at the owner's size. The
library is on screen after the first kind finishes, so the felt delay is smaller, but the mirror
is incomplete for a minute.

**Fix:** add the catalogue routes to the default mode's request mix, and a `--mode snapshot` that
walks the five snapshot routes and runs a headless client-core first sync into a scratch mirror
(timing "snapshot starts → done" and "first albums readable"). For `release_groups_page`: a
stored sort title on `release_group` (kept by `settle_groups`) with an index `(sort_title, id)`,
and keyset paging.
**Effort:** harness 0.5 d; the index and query 0.5 d.

## 9. Art cache: O(N) trim per new entry, and ~20 path probes per cover request

**Where:** `chorus-services/src/disk_cache.rs:38-65` (`trim`), called after **every** new entry
(`art.rs:167`, `transcode.rs:235`); `art.rs:113-131` (`sidecar`, `sources`), `:134-145` (`cover`),
`:163-167` (`find`), `:239-257` (`alias`); `disk_cache.rs:23-35` (`touch`, `write_entry`).

**What it does:**
- After each put, `trim` lists the whole cache directory and stats every entry, then sorts them,
  even when the cache is far under budget.
- Each `/cover/{id}` request, even a cache hit: one query for the release's art files (with a
  `json_extract` of the latest raw tags per file), then **always** the sidecar probe (up to 12
  `tokio::fs::metadata` calls, each a blocking-pool hop) because `sources()` collects every source
  before trying the first; then `find()` tries up to 6 extensions with a synchronous `is_file()`
  and `touch()` opens the hit for writing to bump its mtime, both on the async worker thread;
  then the same again for the thumbnail size. `put` and `alias` write files synchronously on the
  async thread too.

**Why it is slow:** 7.7k albums × up to five thumbnail edges is ~40k entries. Each new thumbnail
then costs ~40k `stat` calls (est. 20–50 ms on the blocking pool), so filling the cache is
O(N²): the first scroll through a large grid in the web UI does a lot of directory work. Per
request, the ~20 probes are cheap on an SSD, but blocking calls on async threads stall every
request sharing that worker when the library sits on a spun-down disk or a network mount.

**Fix:** keep the cache's byte total in memory (an `AtomicU64` seeded by one walk at start) and
trim only when over budget, in the background; try sources lazily (an embedded hit never needs
the sidecar probe); remember each release's resolved original per library generation in a small
map; move the synchronous calls into `spawn_blocking` (or `tokio::fs`).
**Effort:** 0.5 d.
**Measure:** a `--mode covers` step: request `/cover/{id}?size=256` for 500 albums cold, then
warm; time per request and the total.

## 10. Duplicate detection re-normalises every nearby listen

**Where:** `chorus-store/src/scrobble.rs:888-944` (`find_duplicate`), `:855-886` (`tombstoned`),
`:32` (`DEDUP_HORIZON_MS` = 1 h); `chorus-domain/src/listen.rs:316-326` (`MessyKey::of`),
`:341-343` (`normalise`), `chorus-domain/src/key.rs:95` (NFKC → case fold → NFKC, each a new
`String`); `chorus-services/src/scrobble/mod.rs:164-196` (`submit_with`).

**What it does:** for every listen inserted, read every listen of the user within ±1 hour (up to
1,000), sort them by `abs(listened_at - ?)`, and for each one compute
`MessyKey::of(artist, title, None)`: two full normalisations and a blake3 hash, to compare title
keys. Separately, one listen's own `text.key()` is computed 3–4 times on its way in
(`submit_with`'s `link_of`, `FindCache::find`, `insert_listen`, `clear_now_playing_if`), plus
`title_key()` twice.

**Why it is slow:** a dense history (one listen every 3 minutes, like the synthetic import) has
~40 listens in the window, so a 100k import computes est. ~4M title keys (each a few
allocations): est. **4–12 s of the measured 108 s import**, and a few hundred µs per live
`submit-listens`.

**Fix:** store `title_key` as a column on `listen` (as `listen_tombstone` already does), compare
it directly (in SQL, or read it instead of `artist`/`title`); drop the `ORDER BY abs(…)` (the
loop returns the first match; scan order only matters for which duplicate is reported). Compute
`key()` once per listen and pass it down.
**Effort:** 0.5 d with the column (schema still mutable).
**Measure:** `perf.sh --mode scrobbles`: import wall time and the `submit-listens` p50.

## 11. The outbox claims row by row and sorts the whole backlog each pass

**Where:** `chorus-store/src/scrobble.rs:1018-1078` (`claim_due`), the same per-row lease update in
`chorus-store/src/jobs.rs:193`.

**What it does:** select up to 5,000 due deliveries `ORDER BY l.listened_at, l.id` (a join to
`listen`), then one `UPDATE outbox SET next_at = ?` per claimed row, in the writer.

**Why it is slow:** 5,000 single-row updates per pass, est. 50–100 ms of writer time; and the
order isn't served by `outbox_due (next_at, account_id)`, so each pass sorts every due row. After
a long outage with a 100k backlog, est. 100–200 ms of sort per pass × 20 passes. The measured
14,000/s at 10k pending (PERF.md) shows it is fine at today's sizes; it degrades with the backlog.

**Fix:** one `UPDATE … WHERE (listen_id, account_id) IN (SELECT … FROM json_each(?))`; order by
`next_at` (the index), or keep the listen time in `outbox` with an index on
`(account_id, listened_at) WHERE state = 'pending'`.
**Effort:** 1–2 h.
**Measure:** `perf.sh --mode scrobbles --pending 100000`, outbox stage.

## 12. The WebSocket push loop sleeps inside its `select!` arm

**Where:** `chorus-api/src/sync.rs:236-252` (`sleep(PUSH_COALESCE).await`, 200 ms, then a
re-authentication, `has_changes_since` and the curation count).

**What it does:** on any committed change, the per-connection loop sleeps 200 ms to coalesce.
While it sleeps it doesn't forward Connect messages (`outbox.recv()`), doesn't read the socket,
and doesn't see logouts.

**Why it matters:** during steady writes (a scan, an import, another device playing) every
Connect remote command to this device waits up to 200 ms plus three queries. Connect is remote
control, where 200 ms is felt.

**Fix:** coalesce with a deadline: on a change, arm a `sleep_until` branch in the same `select!`
and push when it fires; the other branches keep running.
**Effort:** 1 h.
**Measure:** the Connect hand-off test with a timestamp per hop, while a background task commits
a change every 50 ms.

## 13. TUI: every frame builds a row for every queue entry and every tree row

**Where:** `chorus-tui/src/ui/views.rs:154-179` (`queue`: a `ListItem` with `format!` and a
`track_line` lookup per entry), `:243` (library tree: every row); `chorus-tui/src/run.rs:40`
(a full draw per event, including each mouse-move event while mouse capture is on, and 4×/s while
anything animates).

**Why it is slow:** ratatui only paints the visible rows, but the rows are built in full first.
A collapsed tree at 100k is ~3k artist rows (cheap). A queue built from "play this artist" or a
shuffled library (the SHUFFLE.md work makes large queues normal) holds 10k–100k entries: est.
30–100 ms per frame in release, many times that in the debug build the owner runs, so the
progress bar and the mouse lag.

**Fix:** build only the window `[offset, offset + area height)` from `ListState::offset()`, the
way the cover column already limits work to what a frame shows.
**Effort:** 2–3 h.
**Measure:** time `ui::draw` (log the slowest frame per second) with a 10k and a 100k queue.

## 14. Playlist mirror files: one query per entry, for every playlist, after every scan

**Where:** `chorus-store/src/playlist_mirror.rs:120-140` (`entry_facts`: a query with three
correlated subqueries per recording); `chorus-services/src/playlist_files/sync.rs:87-101`
(`sync_all`, every playlist after each scan and at start-up).

**Why it is slow:** N+1: ten playlists of 2,000 entries are 20k queries per scan (est. 1–2 s on
the read pool), most for files that come out unchanged.
**Fix:** one `json_each` query returning all facts; skip playlists whose revision and library
generation haven't moved since their file was written.
**Effort:** 1–2 h.
**Measure:** the `playlist files synced` log line with a time, after a scan with large synthetic
playlists.

## 15. Client incremental sync fetches one document per request

**Where:** `chorus-client-core/src/sync.rs:360-367` (`all_copies` lists every mirrored copy list,
with `u32::MAX` as the limit), `:415-427` (`fetch_all`: one GET per key, 8 in flight).

**Why it is slow:** a change of the user's copy rules refetches every copy list: 100k GETs at
100k tracks (est. minutes). A server rescan that retags 10k recordings means 10k+ GETs. Measured
at 2.7k it is invisible.
**Fix:** above a threshold (say 1,000 keys), refetch through the bulk snapshot routes (or a
batch-by-ids route) instead of one GET per document.
**Effort:** 0.5 d.
**Measure:** count the GETs in the client log after `PUT` of a copy rule, at 100k.

## 16–18. Smaller items (confirmed, low impact today)

- **16. LB `get-feedback` loads up to 100k likes to return one page** (`chorus-lb/src/listenbrainz.rs:532-554`),
  and recomputes a `MessyKey` per row on the page. Push `score`, `offset` and `count` into SQL.
  1 h.
- **17. Subsonic `getArtists` is unbounded** (`chorus-subsonic/src/lib.rs:349` →
  `chorus-store/src/browse.rs:175-216`): every visible artist, each with a correlated
  `COUNT(DISTINCT …)` over its credits. Est. tens of ms at ~3k artists, more on larger libraries;
  not in the harness. Add it to the request mix first.
- **18. Search queries score on the async worker** (`chorus-services/src/search.rs:150-158`): a
  one-letter prefix scores tens of thousands of documents (est. a few ms) on a tokio thread. Fine
  today; move to `spawn_blocking` if the p99 ever shows it. The rebuild itself runs on the
  blocking pool already.

## Already known and measured (not repeated as findings)

These are in PERF.md with numbers, and each waits on a decision rather than on discovery:
- `GET /api/listens/unlinked`: 74 ms p50 under 8 clients, O(listens) per request; the fix sketched
  there (a per-key summary table kept by the writer) still stands.
- Import 108 s for 100k listens; `submit-listens` p99 125 ms: both dominated by the `LIKE '%word%'`
  text step (SCROBBLES.md Q27). Finding 10 is the next-largest share of the import.
- The search index: a full rebuild (0.8 s, peak PSS up to ~220 MiB) after any library change.
  Incremental updates are the next step if the memory budget gets tight.
- The transcoded first byte (~108 ms) is ffmpeg's start-up.
- Two concurrent requests for the same uncached transcode each start ffmpeg
  (`transcode.rs:158-245`, no single-flight). Rare (a client prefetching while playing).

## Build and test loop

Measured fact (REFACTOR-build-setup.md): an edit to chorus-api rebuilds its lib plus 28
integration-test crates of 16–28 s each (457 s of CPU, ~137 s wall at 4 jobs).

- **B1. Integration-test crate count (confirmed, already planned).** chorus-api has 27 test files
  plus `tests/common`; chorus-client-core 15; chorus-server 4; chorus-providers 4; chorus-lb,
  chorus-subsonic 2 each. Each file is a crate that recompiles `tests/common` and monomorphises
  the axum router, the services and sqlx again, then links a ~140 MB binary. **Fix:** one
  `tests/it/main.rs` per crate with a `mod` per file (planned after the lyrics merge). Expected:
  chorus-api's 457 s of test-crate CPU → one compile about the size of the largest (est. 30–40 s),
  and 27 fewer links. Do client-core in the same change (15 → 1). **Measure:** the existing
  `measure.sh` "edit chorus-api" step and `cargo build --timings`.
- **B2. chorus-store's 535 `sqlx::query!` macros (suspected, measure first).** Proc-macro output
  is not cached by incremental compilation: every rebuild of chorus-store re-runs all 535
  expansions, each reading and parsing its `.sqlx/*.json` (496 files) and generating a row
  struct. chorus-store sits under services, api, subsonic, lb and server, so any store edit also
  rebuilds all of those. **Measure first:** `cargo build --timings -p chorus-store` after touching
  one file, and a nightly `-Z self-profile` / `-Z time-passes` to see the share of macro
  expansion. **Fix if it dominates:** split the store along its existing modules (library/scan,
  scrobble/outbox, playlists, auth) into crates, so an edit recompiles a fraction of the macros;
  keep the compile-time checking.
- **B3. Every perf iteration pays a fat-LTO release build (confirmed).** `Cargo.toml:54-56`
  (`lto = "fat"`, `codegen-units = 1`, ~2.5 min) is required by `perf.sh`, though PERF.md measured
  no latency gain from LTO (it was kept for the smaller binary). **Fix:** a
  `[profile.perf]` inheriting `release` with `lto = "thin"` (or off) and `codegen-units = 16`,
  used by `perf.sh`; keep fat LTO for the deploy build. 10 min. **Measure:** build time, and
  three harness runs on each profile to confirm the numbers stay within noise.
- **B4. The router is rebuilt per test crate (part of B1).** `chorus-api/src/lib.rs:137-…`
  registers every route through `utoipa_axum::routes!` and the `OpenApi` derive; each test crate
  instantiates it. B1 removes the repetition; nothing separate to do.

## Measurement plan (new harness modes, so each finding is checked, not assumed)

All of these extend `crates/chorus-perf` and `docs/scripts/perf.sh`; none becomes a gate.

| Mode / change | Covers | What it times |
|---|---|---|
| `--mode rescan` | 1, 2, 3, 4, 14 | rescan of the unchanged 100k library (after `--mode scrobbles` so there are unlinked keys and listens): stage times (walk, diff/touch, identify, sweep/settle, relink, playlist sync), WAL bytes written; then the same after renaming the root folder (100k missing); `submit-listens` p99 measured while it runs |
| default mode, wider request mix | 6, 8, 17 | add `/api/library/release-groups` pages, group/release/recording pages, artist profile, Subsonic `getArtists`; give the `perf` user 10k loves and 500 stars in `synth.rs` |
| `--mode snapshot` | 7, 8, 15 | the five snapshot walks at 100k, then a headless client-core first sync into a scratch mirror ("snapshot starts → done", "first albums readable"), then `Library::load` time from that mirror |
| `--mode covers` | 9 | `/cover/{id}?size=256` for 500 albums, cold then warm |
| `--mode scrobbles --pending 100000` | 10, 11 | import time, outbox drain at a 100k backlog |
| sqlite3 one-off after the scrobbles mode | 5 | `library_generation` with `.timer on` before and after the partial index |
| TUI draw timing (log the slowest frame per second) | 13 | frames with 10k / 100k queues |

## Status (session 013)
- **Done:** 1 (`WriteTx::record` dedups with a `HashSet`); 2, fix 1 (a scan that didn't move
  `library_generation` skips the relink sweep; the sweep logs its `ms`); 3, the review index
  (`review_item_by_subjects`); 5, the index (`change_library`, checked with `EXPLAIN QUERY PLAN`: `SCAN
  change USING INDEX change_library`); 7, fix 1 (only a pass that refetched mirrored documents moves
  `SyncView::generation`); B1 (one test binary per crate); B3 (`[profile.perf-release]`, thin LTO, used by
  `perf.sh`; `PERF_PROFILE=release` measures the deploy build); 9, the trim (`disk_cache::Budget` keeps
  the size in memory, walks only when over budget; the lazy sources and the blocking probes remain);
  6, by a cache (`per_user::PersonalCache`, keyed by the user's newest private change and the library
  generation) rather than a per-page lookup: same effect on a browse, simpler, and a scan or a mark
  invalidates it. 7, fix 2: the client mirror reads a whole kind in one ordered query (`Mirror::list_all`)
  instead of OFFSET pages.
- **Open:** the rest, in the order below; the hourly playlist rematch of finding 2 still retries
  every unresolved entry.

## Suggested order

1. The cheap, certain wins: finding 1 (the `HashSet`), 5 (one index), 3's review index, 7's
   generation gate, 2's "skip when the library didn't move", B3's perf profile. Each under an hour.
2. Extend the harness (`--mode rescan`, the wider request mix, `--mode snapshot`), so the larger
   items are measured before they are paid.
3. Then by measured size: 3 (identify off the writer), 4 (no-write rescan), 6 (Subsonic marks),
   10 (`title_key` column), 9 (art cache), 13 (TUI window), with B1 whenever the lyrics branch has
   merged.

Open question for the owner: is a full rescan of an unchanged library expected to be routine
(a timer, an inotify-less NAS), or rare? Findings 2–4 matter in proportion to how often scans
run; if scans are triggered by every Syncthing change, they move to the top.

_Written in session-013 — 2026-12-11 (cold static performance review)._
_Updated in session-013 — 2026-12-11 (status: the cheap wins done)._
