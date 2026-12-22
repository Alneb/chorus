# Performance: the harness, the budgets, and the measurements

PLAN §3.5 promises these budgets at **100k tracks**:

| Budget | Limit |
|---|---|
| Cold start (process start → an authenticated answer) | < 1 s |
| p99 API latency on the LAN | < 30 ms |
| First audio byte, direct file | < 150 ms |
| First audio byte, transcoded | < 400 ms |
| Memory (measured as peak PSS; see "RSS vs PSS") | < 256 MiB (was 200; raised by the owner on 2026-12-08 for the search index) |

(Search has its own target in §3.5: under 10 ms at 100k tracks.)

## The harness (`crates/chorus-perf`)

```sh
bash docs/scripts/perf.sh                 # `perf-release` profile build (release opt, thin LTO) + 100k-track run; exit 1 if a budget is missed
PERF_PROFILE=release bash docs/scripts/perf.sh   # the deploy build (fat LTO, ~2.5 min more to build)
bash docs/scripts/perf.sh --tracks 5000   # a quick shakedown
bash docs/scripts/perf.sh --mode snapshot # a new device's first sync: every page of the five snapshot routes
bash docs/scripts/perf.sh --mode covers   # a grid of 300 thumbnails, made and then kept
./target/perf-release/chorus-perf --help       # --requests, --concurrency, --rebuild, --work-dir, --chorusd
```

**Why not criterion** (which the plan named): criterion benchmarks functions inside one
process. These budgets are about a whole process (cold start, peak RSS) and about HTTP as
clients see it (p99 under concurrent load, the first audio byte). The runner therefore drives
the **real release `chorusd` binary** over real HTTP. criterion stays an option for
micro-benchmarks of hot functions, if a regression ever needs one.

**Stages** (each logged with its name):

1. **Prepare the synthetic library**, cached as `target/perf/synth-<n>-v<GENERATOR_VERSION>.db`
   (100k: about 53 s to build).
   - `synth.rs` is deterministic (a fixed-seed xorshift), so every run and every commit sees the
     same library.
   - The shape is skewed like a real collection:
     - 1–8 albums per artist (most have 1–3), 6–18 tracks per album, some albums with two discs;
     - 1 album in 12 is a "Various Artists" compilation, 1 track in 8 has a `feat.`/`&` credit;
     - names mix in diacritics, and the codecs are mixed.
   - Three real FLAC files (sine tones made with ffmpeg, 60 s each) are appended, so the
     stream budgets measure real I/O and a real transcode.
   - A `perf` user and a `perf-runner` device are created; the throwaway key sits next to the
     cache.
2. **Copy to a fresh run dir** (`target/perf/run/`), so every run starts from identical bytes.
3. **Cold start.** Spawn `chorusd serve`, then poll `/api/me` every 2 ms until it answers 200.
   The time covers migrations, `Store::warm`, the bind and the first authentication. The OS page
   cache is warm (the DB was just copied), and dropping it needs root: this is a "process-cold"
   start, not a "disk-cold" one.
4. **Load.** 17 request kinds × `--requests` (default 200), interleaved, from `--concurrency`
   (default 8) clients:
   - album pages (all four orders) and single albums;
   - artist pages and single artists;
   - what the newer clients ask: pages of albums as works, one of them, an edition, a song, an artist's profile;
   - single tracks, search, sync pages, the queue;
   - Subsonic `getAlbumList2`, `getAlbum`, `getArtists` and `search3`, authenticated with `apiKey`.

   A request is timed until its whole body has arrived. A 404 counts as an answer (ids are
   random); any other failure fails the run.
5. **First audio byte.** A direct stream of one real file, then a **cold** transcode
   (`format=opus&max_kbps=96`) of another, each timed to the first body chunk.
6. **Memory:** sampled every 50 ms through the whole run, from `/proc/<pid>/smaps_rollup` and
   `/proc/<pid>/status`: peak **PSS** (budgeted), peak anonymous RSS and peak RSS (`VmHWM`,
   reported only). Why PSS: see "RSS vs PSS" below.
7. **Report:** per-endpoint p50/p95/p99/max (nearest-rank) and the budget table, printed and
   written to `target/perf/report.json`.

**On GitHub:** pushing a branch named `perf/…` runs `.github/workflows/perf.yml`: the server built and run several ways,
taking turns on one machine, side by side in the run's summary. A shared runner's numbers compare with each other, not with
the budgets.

It isn't in `gate.sh`: a 100k run takes minutes the first time. Run it before a milestone closes
and after any change to queries, the store or the server's start-up.

## Measurements

Machine: the owner's laptop (Fedora 44, Linux 7.3). chorusd release build, loopback HTTP.

### Baseline: 2026-12-08, the commit that added the harness: two budgets MISSED

100,003 tracks, 7,723 releases, 2,951 artists. DB 97 MB.

| endpoint | p50 ms | p95 ms | p99 ms | max ms |
|---|---:|---:|---:|---:|
| album | 11.4 | 16.5 | 17.6 | 19.2 |
| albums page | 56.7 | 80.6 | 89.6 | 98.3 |
| artist | 2.7 | 3.8 | 5.4 | 6.0 |
| artists page | 2.7 | 4.5 | 5.7 | 6.0 |
| queue | 0.4 | 1.1 | 2.3 | 3.0 |
| search | 168.5 | 213.2 | 233.8 | 240.9 |
| subsonic album | 11.5 | 16.2 | 17.4 | 19.6 |
| subsonic albumList2 | 64.6 | 80.9 | 89.5 | 102.1 |
| subsonic search3 | 176.9 | 210.5 | 236.8 | 242.7 |
| sync page | 26.5 | 39.6 | 45.2 | 46.3 |
| track | 10.6 | 15.7 | 17.2 | 19.3 |
| **ALL** | 14.5 | 189.9 | **210.4** | 242.7 |

| budget | limit | measured | |
|---|---:|---:|---|
| cold start | 1000 ms | 109.8 ms | ok |
| p99 API latency | 30 ms | 210.4 ms | **MISSED** |
| first byte, direct | 150 ms | 1.1 ms | ok |
| first byte, transcoded | 400 ms | 108.3 ms | ok |
| peak RSS | 200 MiB | 767 MiB | **MISSED** |

At 5k tracks the same harness met every budget (p99 15 ms, RSS 57 MiB): the problems only show
at scale, which is why the harness exists.

**Diagnosis:**

1. **Expensive columns are computed before the `LIMIT`.** The album list and track queries
   compute correlated subqueries for every candidate row (the credit `group_concat`, the track
   count, the duration sum), then sort, then keep 50. A page of 50 albums therefore pays for all
   7,723 releases. A search for a common word ("night") does the same for about 10k tracks, and
   the search route runs three such queries.
2. **`(?1 IS NULL OR t.id = ?1)` defeats the indexes.** One prepared statement served single
   tracks, album tracks and search alike, so its plan can't assume any argument: fetching one
   track scanned all 100k.
3. **Memory** was first blamed on (1): wide sorts held in memory (`temp_store=memory`) across 8
   readers. That was wrong. Fixing (1) moved `VmHWM` only from 767 to 737 MiB; see "RSS vs PSS"
   below for what it really measured.

### The fixes (same session, same commit as this section)

1. **Ids first, then hydrate.** Every list query is now two steps:
   - a *static* id query that an index can answer in order and stop at the `LIMIT`. There is one
     query per album order, so no `CASE` in an `ORDER BY` hides the index:
     - newest: `release_by_created`;
     - by name: `release_alias_primary_by_text`, a partial index on primary aliases;
     - by artist: `release_credit_first_by_name`, a partial index on position-0 credits;
     - random: `ORDER BY random()`, which still scans 7.7k narrow rows, about 2 ms.
   - Then one hydrate query per entity, `WHERE id IN (SELECT value FROM json_each(?1))`, runs
     the expensive columns for those ≤ 50 ids only. `in_order` restores the selection order in
     Rust: an `IN` gives no order, and the sqlx macro won't accept `json_each` in a select list.

   The migration is `0006_browse_indexes.sql`. Single track and single album now go through the
   same hydrate (`track_rows(&[id])`), so the catch-all `?1 IS NULL OR` statement is gone.
2. **Search without bm25.** The FTS subquery picks `ORDER BY rowid LIMIT/OFFSET` and only then
   joins the track table. Ranking with bm25 must score every match before it can keep 50: about
   16 ms for "night" versus under 1 ms. Results now come back in library order, not relevance
   order. Ranking is a later, measured decision, for example a prefix-match first pass.
3. **Sync pages walk the primary key.** `changes_since` and `has_changes_since` filter with
   `(+user_id IS NULL OR +user_id = ?2)`. The unary `+` keeps SQLite off the `change_by_user`
   index, which would collect every later change for the user and sort it. Instead it walks `seq`
   from the cursor and stops after 500 rows: 28 ms → 0.14 ms in sqlite3.
4. **A new store invariant, `StoreError::Uncredited`.** The by-artist order reads only
   position-0 credits, so a release without one would silently drop out of the list.
   `upsert_local_file` now refuses a file with an empty `artists` or `album_artists`. The scanner
   never sends one, because it falls back to "Unknown Artist". Tests:
   `files_crediting_no_artist_are_refused` and `every_album_order_lists_every_album_once`.

### After the fixes: 2026-12-08, all budgets met

Same library, same machine, same harness (`--rebuild`, so the cache carries the new indexes).

| endpoint | p50 ms | p95 ms | p99 ms | max ms |
|---|---:|---:|---:|---:|
| album | 1.2 | 1.9 | 3.6 | 7.0 |
| albums page | 2.4 | 3.5 | 8.2 | 10.4 |
| artist | 0.6 | 1.0 | 2.7 | 6.1 |
| artists page | 2.9 | 4.6 | 9.1 | 9.5 |
| queue | 0.2 | 0.5 | 3.1 | 8.1 |
| search | 9.6 | 14.4 | 17.0 | 17.9 |
| subsonic album | 1.4 | 2.2 | 3.1 | 7.5 |
| subsonic albumList2 | 2.5 | 3.2 | 7.4 | 7.8 |
| subsonic search3 | 10.5 | 14.5 | 15.9 | 18.3 |
| sync page | 3.9 | 4.9 | 9.0 | 10.7 |
| track | 0.4 | 0.6 | 1.5 | 4.2 |
| **ALL** | 2.1 | 10.9 | **14.0** | 18.3 |

| budget | limit | measured | |
|---|---:|---:|---|
| cold start | 1000 ms | 52.0 ms | ok |
| p99 API latency | 30 ms | 14.0 ms | ok |
| first byte, direct | 150 ms | 0.7 ms | ok |
| first byte, transcoded | 400 ms | 108.2 ms | ok |
| peak memory (PSS) | 200 MiB | 111 MiB | ok |

Also reported: peak anonymous RSS 15 MiB and peak RSS (`VmHWM`) 625 MiB. Throughput went from
165 to 2,375 req/s.

**Still worth watching:**
- **Search** is the slowest route: 9.6 ms at p50, right at the §3.5 search target of 10 ms. The
  route runs three FTS queries (artists, albums, tracks). A common word still has to collect
  every matching album id before it can sort them by name. That cost grows with the size of the
  library.
- **The transcoded first byte**, 108 ms, is almost all ffmpeg start-up plus the Opus encoder's
  look-ahead, which still leaves a comfortable margin.

## In-memory search (2026-12-08, session 003)

Search moved from FTS5 to `chorus-search`, an in-memory index (docs/design/SEARCH.md). It ranks
every match exactly, using text and importance.

### Latency at 100k tracks

The search words include `ar`, which matches a large share of the library.

| endpoint | p50 ms | p95 ms | p99 ms |
|---|---:|---:|---:|
| `/api/search` before (FTS5, *unranked*) | 9.6 | — | — |
| `/api/search` now (ranked) | 4.8 | 7.5 | 873 ¹ |
| Subsonic `search3` now (ranked) | 5.4 | 9.8 | 870 ¹ |

¹ These are the searches that arrived before the first index was built (see below). With the
index built, the slowest search was under 13 ms (run 1, which built the index before serving).

Budgets: cold start 56 ms, p99 of all requests 11.5 ms, peak PSS 190 MiB. All are met.

### Building the index

One build costs about **0.8–0.9 s** at 100k tracks (2,874 artists, 7,723 albums, 100,003
tracks). About 0.7 s of that is reading the library; the rest is building the index.

- **Run 1: the server waited for the first build before serving.** Cold start rose to 1,115 ms
  (MISSED). Fix: `Search::start` returns at once and builds in the background. A search that
  arrives before the build finishes waits for it. Only searches wait, and only once per
  start-up.
- **Reading the library.** The first version used four correlated `group_concat` subqueries per
  track: 805 ms. Flat reads of each table, grouped in Rust: 695–780 ms.
- **Where the read time goes.** Timed per query in a release build, with a warm page cache:

  | read | rows | sqlx | sqlite3 CLI (reads + prints) |
  |---|---:|---:|---:|
  | `recording_alias` | 100k | 179 ms | 20 ms |
  | `recording_credit` | ~110k | 200 ms | 30 ms |
  | `track ⋈ recording` | 100k | 171 ms | 40 ms |

  **sqlx costs about 1.7–1.8 µs per row**, roughly 5–10× SQLite's own cost on bulk reads.
  Per-request queries read tens of rows, so there it is microseconds and invisible. It only
  matters for whole-library reads like this one.
- **Aggregating in SQL to send fewer rows** (CTEs with `GROUP BY` joined to `track`) costs
  0.35 s in SQLite alone, so it doesn't help.
- **Memory.** Peak PSS rose from 111 to 190 MiB (anonymous 42 → 100 MiB). During a rebuild the
  raw rows, the documents and the new index all exist at once, next to the live index. This is
  the closest budget now.

### Packed reads (same session)

- **Change:** the large tables are read as one JSON row each (`json_group_array`) and parsed with
  serde_json. No new dependency, no `unsafe`.
- **Result:** fetching drops from ~550 ms to ~110 ms, plus ~30 ms of parsing.
- **Pitfall found:** an `ORDER BY` *inside* the aggregate makes SQLite sort the whole table
  (0.81 s for `recording_alias`, against 0.03 s unordered). Ordering moved to Rust.
- **What's left in a build:**

  | stage | time |
  |---|---:|
  | Rust grouping and document assembly | ~200 ms |
  | index build | ~120 ms |
  | `library_generation` and connection start | ~50 ms |

- **Perf run:**

  | measure | result |
  |---|---:|
  | cold start | 52 ms |
  | search p50 / p95 | 5.4 / 12.4 ms |
  | first searches after start-up wait | ~0.58 s (was ~0.87 s) |
  | p99 of all requests | 13.3 ms |
  | peak PSS | 220 MiB (anonymous 126 MiB) |

- **Memory: the owner accepted more RAM for speed** ("a bit more of ram is a worthy sacrifice for
  speed, I don't want to overcomplicate this"). The budget is now 256 MiB PSS.
  - Why it's higher: during a rebuild the parsed rows, the grouped names, the documents and the
    new index all coexist next to the live index.
  - About 30 MiB of the peak is glibc's per-thread arenas keeping freed memory.
    `MALLOC_ARENA_MAX=2` cut the peak to 185 MiB but doubled p50 latency (2.4 → 5.0 ms), so it
    was rejected.
  - If memory matters later: move strings into documents instead of cloning them, share album
    and credit names between documents, or switch allocator (a new dependency).

## Build profile (2026-12-08)

Until now there was no `[profile.release]`, so chorusd built with cargo's defaults: opt-level 3,
16 codegen units and no LTO. I tried `lto = "fat"` with `codegen-units = 1` and ran three 100k
runs on each build:

| build | binary | p99 (3 runs) | search p50 | req/s | cold start |
|---|---:|---|---:|---:|---:|
| default release | 22.6 MB | 15.2 / 15.1 / 14.9 ms | ~10.2 ms | ~2,240 | ~56 ms |
| fat LTO, 1 CGU | 15.0 MB | 15.8 / 16.4 ms (+1 disturbed run) | ~11.0 ms | ~2,100 | ~55 ms |

**Result: no latency gain within the noise, and the binary is 34 % smaller.**
- The machine was loaded during the runs (load average around 5, from other work). One LTO run
  was disturbed (p99 25.8 ms; the transcode first byte took 1.9 s), and it is left out of the
  table.
- LTO doesn't help because the hot path is SQLite's C code, the kernel and I/O, and none of
  those are Rust code that LTO can inline.
- **Kept:** the smaller deploy binary is worth the 2.5-minute release build.
- **Unwinding and symbols are kept,** so a panicking request task stays isolated and crash
  backtraces still name their functions.

### The other levers, side by side (2026-12-22) [G-028]

On GitHub (`perf.yml`, a shared 4-core runner), 100k tracks, 400 requests of each of 17 kinds, three rounds of each build
taking turns; medians, and the three rounds of p99:

| build | p50 ms | p95 ms | p99 ms | p99, each round | anonymous memory MiB |
|---|---:|---:|---:|---|---:|
| as released | 9.5 | 103.9 | 129.4 | 132.7 / 129.4 / 127.8 | 154 |
| `target-cpu=x86-64-v3` | 9.8 | 105.6 | 129.3 | 135.7 / 129.3 / 127.8 | 156 |
| mimalloc, preloaded | 9.3 | 101.7 | 127.5 | 127.1 / 127.5 / 128.8 | 162 |
| jemalloc, preloaded | 8.6 | 90.9 | 115.3 | 115.7 / 113.6 / 115.3 | 193 |

- **`x86-64-v3` and mimalloc change nothing** that the rounds' own spread doesn't. Not used.
- **PGO** wasn't measured in that run: its server was never started (a wrong path) and the script copied the v3 report in
  its place. The script now fails when a report is missing. The same day's second run, with it (medians of three rounds):

  | build | p50 ms | p95 ms | p99 ms | anonymous memory MiB |
  |---|---:|---:|---:|---:|
  | as released | 9.1 | 75.6 | 105.3 | 149 |
  | PGO | 9.0 | 76.0 | 103.9 | 159 |
  | jemalloc, preloaded | 8.6 | 75.6 | 104.2 | 188 |

- **PGO changes nothing** beyond the rounds' spread (p99 101.9 to 108.6 ms as released, 103.7 to 105.6 with it), for a
  second build and a training run. Not used.
- **jemalloc's tenth didn't come back:** in the second run only p50 is lower, by half a millisecond, for about 40 MiB
  more. Not used.
- These latencies are the runner's, not the budgets': it is slower than the machines above and the mix has newer, heavier
  requests than their tables. One of them stands out in every build, Subsonic's `getArtists` (p50 119 ms of the released
  build's first round, the next slowest 53 ms), and is the first thing to make cheaper.

## M1 wrap-up rerun (session 004, 2026-12-08)

After the auth work: deployment modes, password login, `last_seen_at` writes, user generations in signed URLs, constant-work `/rest` logins and device logins. Then again on the squashed schema (`0001_schema.sql`, cache `synth-100000-v2.db`). The machine was busy (load average 5–8.5 from other work).

| run | cold start | p99 all | search p99 (start-up wait) | first byte direct / transcoded | peak PSS |
|---|---:|---:|---:|---:|---:|
| 1, old migrations | 74 ms | 13.8 ms | 730 ms | 3 / 390 ms | 200 MiB |
| 2, old migrations | 75 ms | 13.8 ms | 742 ms | 0 / 150 ms | 214 MiB |
| 3, old migrations | 74 ms | 11.3 ms | 809 ms | 0 / 101 ms | 199 MiB |
| 4, **squashed schema** | 69 ms | 8.8 ms | 545 ms | 0 / 106 ms | 194 MiB |

- **Every budget is met in every run.** The auth changes cost nothing visible in API latency.
- **The 390 ms transcoded first byte** (run 1) was load noise: the next runs gave 150 and 101 ms, in line with the 108 ms recorded before.
- **The search tail** is the first searches waiting for the index built after start-up (see "Packed reads"). It moved between 0.55 and 0.81 s with the machine's load. Run 4 matches the 0.58 s recorded before.

## Scrobbles at 100k (M2 hardening, session 004, night of 2026-12-09)

PLAN §3.5 has no budgets for M2's paths, so `chorus-perf` got a second mode that measures them against the same 100k-track synthetic library and the real release `chorusd`:

```sh
bash docs/scripts/perf.sh --mode scrobbles                    # 100k listens imported, 10k submitted
bash docs/scripts/perf.sh --mode scrobbles --tracks 5000 --listens 5000 --pending 500   # shakedown
```

**Stages** (`crates/chorus-perf/src/scrobbles.rs`, each logged):
1. **Import:** a synthetic ListenBrainz export, `--listens` lines (default 100k, 17 MB), 3 minutes apart from 2020. 80 % quote one of 20k library tracks, picked with a skewed popularity (the square of a uniform draw), and 20 % are 5k texts the library doesn't have. That gives ~24k distinct texts. It goes through `chorusd import listenbrainz perf`, and the child's wall time and peak PSS are recorded.
2. **Submit:** `--pending` (10k) `single` listens to `POST /1/submit-listens` from 8 clients. `chorusd serve` has a ListenBrainz account (`chorusd sink lb set`) pointing at a mock inside chorus-perf that answers **503**: the outbox keeps waking and failing, as during an outage, while the submits run.
3. **Paging** at 110k listens: `GET /api/listens?limit=50&before=<random>`, the newest page, and `GET /api/listens/unlinked?limit=50&offset=<0..4000>`, 400 each, 8 clients.
4. **Outbox:** the server is stopped, the mock switched to accepting, `chorusd sink retry` makes every delivery due, and the server is started again. The time runs until the mock has acknowledged all 10k (also reported: first to last accepted request).

Results go to `target/perf/scrobbles-report.json`. Proposed budgets that are missed are printed as **over**, but they don't fail the run; only errors and lost listens do.

### Proposed budgets (for the owner to accept or change)

| path | proposal | why this number |
|---|---|---|
| `submit-listens` single, p99 under 8 clients | < 30 ms | the §3.5 API budget; a scrobbler waits on it |
| listen pages and the unlinked report, p99 | < 30 ms | the §3.5 API budget |
| importing a 100k-listen history | < 60 s | a decade of listening, imported once; a minute is tolerable, ten are not |
| import peak PSS | < 256 MiB | the server's memory budget |
| outbox throughput against a local service | ≥ 1,000 listens/s | an outage's backlog of a few thousand should drain in seconds, not passes |

### Measurements (the owner's laptop, loopback, synthetic library `synth-100000-v2`)

**Before** (commit `27af4d0`, built without the import cache; load average 2–4):

| endpoint | p50 ms | p95 ms | p99 ms | max ms |
|---|---:|---:|---:|---:|
| listens page | 1.1 | 2.1 | 10.2 | 12.9 |
| listens page (newest) | 1.0 | 2.0 | 4.1 | 12.9 |
| submit-listens single | 9.7 | 113.5 | 148.1 | 183.7 |
| unlinked page | 185.0 | 268.5 | 281.4 | 312.1 |

Import 100k: **327 s**, peak PSS 93 MiB. Outbox: 10k in **30.8 s (325/s)**, 10 requests. Serve peak PSS 196 MiB.

**Hot spots found:**
1. **The outbox waited its interval between full passes.** A pass claims at most `PASS_LIMIT` (5,000) deliveries. The delivery task then slept `--outbox-interval-secs` (30 s) before the next pass, even with thousands still due. So after an outage, 10k listens took 30 s and 100k would take 10 minutes. **Fix:** `PassReport.full`; the task passes again at once while a pass was full. Transient failures push `next_at` out (backoff, or the lease), so a full pass can't spin. Test: `a_pass_that_hits_its_limit_asks_for_another`.
2. **The unlinked report did two full aggregates per request, joining each group's newest text before sorting.** At 110k listens and 23.5k unlinked keys (synthetic titles are mostly ambiguous, so 98 % stay unlinked: a worst case), sqlite3 alone took 267 + 42 ms. **Fix:** migration **0006** (`0006_listen_key_time.sql`; not the pre-squash `0006_browse_indexes.sql` named above, which is now part of `0001_schema.sql`) replaces `listen_by_user_key (user_id, messy_key)` with `listen_by_user_key_time (user_id, messy_key, listened_at)`, so the per-key aggregate reads the index alone, in key order. The link is checked once per key (`HAVING NOT EXISTS`) instead of once per listen, and the newest text and the MusicBrainz cache are joined only for the page's 50 keys (the `LIMIT` moved inside). sqlite3: 267 → 83 ms (index) → 40 ms (rewrite); the count went from 42 to 20 ms. A window `COUNT(*) OVER ()` to fold in the count saved nothing (60 ms), so it stays two queries.
3. **Every imported listen ran the library text step** (open question 25): with ~24k distinct texts in 100k listens, three quarters of the lookups were repeats. **Fix:** `resolve::FindCache` (see SCROBBLES.md §Linking).

**After** (all three fixes; load average 2–4):

| endpoint | p50 ms | p95 ms | p99 ms | max ms |
|---|---:|---:|---:|---:|
| listens page | 1.2 | 2.6 | 9.3 | 13.7 |
| listens page (newest) | 1.1 | 2.6 | 10.9 | 16.4 |
| submit-listens single | 9.7 | 95.6 | 124.8 | 189.2 |
| unlinked page | 74.1 | 99.2 | 104.0 | 112.0 |

| measure | before | after | proposal |
|---|---:|---:|---|
| import 100k listens | 327 s | **108 s** | 60 s: over |
| import peak PSS | 93 MiB | 98 MiB | within |
| outbox, 10k pending | 30.8 s (325/s) | **0.71 s from spawn, 0.46 s first to last request (14,000/s)** | within |
| unlinked page p50 / p99 | 185 / 281 ms | **74 / 104 ms** | 30 ms: over |
| submit-listens p50 / p99 | 9.7 / 148 ms | 9.7 / 125 ms | 30 ms: over |
| serve peak PSS | 196 MiB | 192 MiB | 256 MiB (the §3.5 budget): within |

**What is left (not fixed tonight, each a design choice for the owner):**
- **Import, 108 s:** what remains is mostly the library text step for each *distinct* text. Its candidate query is `recording_alias.text LIKE '%word%'`, a full scan of 100k aliases (~12 ms) whenever the word is rare, which is every text the library doesn't have. The cure is an index of normalised titles (in memory for a run, or a maintained column). That changes *which* candidates the step sees: today it truncates at 200 and its `LIKE` folds ASCII case only, so it would find more links, not the same ones. That makes it a matching change, not a speed-up, and it waits for the owner (SCROBBLES.md open question 27).
- **Unlinked page, 74 ms under 8 clients** (40 ms alone): still one aggregate over all of a user's listens per request, O(listens). A real history links most texts, so this synthetic case (98 % unlinked) is the worst. Next step if it matters: a per-key summary table kept by the writer (count, first, last, newest id), which makes the page O(page).
- **`submit-listens` p99 125 ms** (p50 9.7 ms): 8 clients share the one writer with an outbox that wakes on every new listen and settles 503s during the outage, and each submit also runs the text step (the same `LIKE` scan) before its transaction. The tail is queueing; the same normalised-title index would remove most of the per-submit read.

## First sync (session 012, 2026-12-10)

The owner: "in the TUI test it takes a while before the library is visible". The causes and the fixes are in MIRROR.md §"First sync speed and progressive display". The numbers below were taken on the owner's laptop over loopback, with the owner's own library (453 artists, 812 albums, 823 editions, 2,706 recordings, 2,729 tracks): a copy of the demo's index, served by `chorusd` on another port. The TUI ran in a pseudo-terminal with a fresh mirror. Every walk was timed after a warm-up walk.

### Server: one walk of every snapshot route (debug `chorusd`)

| route | before: 200-row page | before: whole walk | after: 200-row page | after: 500-row page | after: whole walk (500) |
|---|---:|---:|---:|---:|---:|
| `release-groups` (812) | 0.29 s | 1.18 s | 0.055 s | 0.083 s | 0.13 s |
| `releases` (823) | 0.28–0.31 s | 1.19 s | 0.07 s | 0.117 s | 0.18 s |
| `artists` (453) | 0.25 s | 0.59 s | 0.05 s | 0.061 s | 0.06 s |
| `recordings` (2,706) | 0.16 s | 2.12 s | 0.02 s | 0.027 s | 0.15 s |
| `recording-copies` (2,706) | 0.36–0.45 s | 5.64 s | 0.03–0.046 s | 0.07 s | 0.38 s |
| **all five** | | **10.7 s** (41 pages) | | | **0.90 s** (17 pages) |

- **Statements per page**, before: 4 to 11 per item (1,203 for 200 albums, 2,203 for 200 copy lists); after: 8 to 12 per page at any size (`crates/chorus-api/tests/snapshot_queries.rs` pins it).
- **Same answers:** the whole snapshot from the old server and from the new one (200- and 500-row pages), with the URLs' signatures cut, hash the same (SHA-256 `aba8b05a…`).
- The target set for this work, "a 200-row page well under 50 ms in debug", is met for recordings and copy lists and nearly met for albums, editions and artists (50–90 ms). Those pages carry the most JSON per item, and in a debug build serialising it costs about as much as the queries do now.

### Server: release `chorusd`

A 200-row page takes 11–24 ms (copy lists 11–16 ms, recordings 5–6 ms), a 500-row page 11–47 ms; all five walks at 500 rows take 0.35–0.41 s. No "before" release build was measured: the old code's per-item queries scale the same way, and /home was too full (10 GB free) for a second release build.

### Client: the whole first sync in the TUI

Timed from the TUI's log: "session starting", the first "library read from the mirror" that holds albums, "snapshot starts" → "snapshot done". The TUI is the debug `chorus` in every row.

| | before (debug server) | batched server (debug) | + `put_many` (debug server) | + `put_many` (release server) |
|---|---:|---:|---:|---:|
| "snapshot starts" → "snapshot done" | 17.2 s | 3.1 s | **2.45 s** | **1.71 s** |
| session start → the first albums on screen | 17.2 s + the library read (nothing until the end) | 0.45 s | **0.50 s** | **0.32 s** |
| a second start: the library read from the kept mirror | (no snapshot) | 0.16 s | **0.12 s** | **0.13 s** |

Per kind (client wall time, server walk included), batched server only → with `put_many`, both debug: albums 0.41 → 0.36 s, editions 0.50 → 0.48 s, artists 0.25 → 0.20 s, recordings 1.08 → 0.56 s, copy lists 0.84 → 0.66 s. With the server's share at 0.9 s, about 2 s had been the mirror's writes at three statements per document; `put_many` writes a page in three statements.

- The target "the whole first sync in about 2 s in debug", is reached with a release server (1.7 s) and missed by about 0.5 s with everything in debug (2.45 s). What remains is the debug client: decoding about 6 MB of JSON and building every document's body and search rows at opt-level 0. The library is on screen after 0.3–0.5 s either way, which was the owner's complaint.
- **Noise:** these runs shared the laptop with three agents' builds (load average 5–18, swap 12 of 14 GB used). One second start took 2.7 s (a 10.8 s stall before the session even began, in code that doesn't touch the server); a rerun took 0.13 s. Read single numbers within ±30 %.
- **How to rerun:** the walks are plain `GET /api/sync/snapshot/{kind}?after=&limit=` timed per page after a warm-up walk; the first sync is `chorus --audio none --no-connect` in a pseudo-terminal with fresh `XDG_*` dirs, then the same again for the second start, with the timings read from `tui.log`.


## A7 rerun at 100k (session 013, 2026-12-11)
The first 100k run since session 004, after the public-ids, lyrics, covers and first-sync work. The
harness had rotted and was repaired first (research/16 finding 8):
- it still asked for integer ids (`/api/library/artists/2183`): 600 of 2,200 requests failed. It now
  samples 2,000 public uuids per kind from the run database (read-only) before the load stage;
- the synthetic rows lived under a made-up root (`/perf-library`) while the real tone files were
  under `target/perf/lib`, so their streams 404ed. Generator v3 seeds the real canonical root;
- it now builds the `perf-release` profile (thin LTO): a 15 s incremental rebuild instead of a
  ~2.5 min fat-LTO link (research/16 B3). The profile isn't called `perf` because `target/perf/` is the
  harness's work directory.

Laptop (Fedora 44), loopback, `perf-release` chorusd, 100,003 tracks / 7,723 releases / 2,951 artists:

| endpoint | p50 ms | p95 ms | p99 ms | max ms |
|---|---:|---:|---:|---:|
| album | 1.4 | 3.6 | 14.4 | 18.2 |
| albums page | 4.0 | 20.8 | 28.1 | 31.4 |
| artist | 0.6 | 1.3 | 6.1 | 15.2 |
| artists page | 6.3 | 17.0 | 22.1 | 26.5 |
| queue | 0.2 | 0.4 | 0.5 | 4.4 |
| search | 4.9 | 16.3 | **787.2** | 803.7 |
| subsonic album | 2.1 | 4.7 | 16.3 | 18.8 |
| subsonic albumList2 | 3.0 | 5.0 | 16.4 | 19.8 |
| subsonic search3 | 6.2 | 17.0 | **780.8** | 792.0 |
| sync page | 4.1 | 11.5 | 19.6 | 21.1 |
| track | 0.5 | 0.8 | 4.9 | 14.8 |
| **all** (2,200 req, 1,184 req/s) | 2.9 | 13.8 | 21.7 | 803.7 |

| budget | limit | measured | |
|---|---:|---:|---|
| cold start | 1000 ms | 219 ms | ok |
| p99 API latency (all) | 30 ms | 21.7 ms | ok |
| first audio byte, direct | 150 ms | 1.3 ms | ok |
| first audio byte, transcoded | 400 ms | 108 ms | ok |
| peak memory (PSS) | 256 MiB | **282 MiB** | missed |

Owner (2026-12-11): **perf budgets are measured only, not a gate.** Two things to look at:
- **Search tail (~790 ms p99, both APIs):** the p50 is 5–6 ms, so this is a few requests waiting
  on something. The likely cause is the in-memory index being (re)built while the load runs:
  the cold start answers before the index is ready, and the first searches wait for the build
  (SEARCH.md "Building the index": ~0.7 s at 100k). **Confirmed by reading the code:**
  `chorus-services/src/search.rs` serves at once and builds the first index in the background,
  and a search before that build ends *waits for it* (`snapshot()`: `wait_for(Option::is_some)`).
  The load stage starts right after the cold start, so its first searches wait for the build. It's
  a start-up cost, not steady state; the steady-state p95 is 16–17 ms. A user searching in the
  first second after a restart waits up to ~0.8 s. Acceptable; noted.
- **Memory 282 MiB PSS (was under 256 in session 004):** grew with the art cache, lyrics and the
  search index's packed reads. To profile with `heaptrack` before deciding: raise the budget, or cut.

## The first scan
A real library of 2,739 files (16 GB, mostly Ogg/Opus with ~650 KB covers inside, 2,345 lyrics files).
The work is the processor's, not the disk's. Development build, as the demo runs it:

| | Before | After |
|---|---|---|
| Whole scan | 53 s | 23 s, then 15 s (two runs, other builds running beside them) |
| Again, nothing changed | 3 s | 0.5 s |

What cost the time:
- **Covers inside Ogg files** are base64 text in the header. Each file's raw tags were read without a
  buffer and decoded by unoptimised code: 48 ms a file, against 1.4 ms in a release build and
  0.9 ms with a 64 KB buffer. The crates that do that work (lofty, data-encoding, blake3, SQLite)
  are now optimised in the development build too, and the read is buffered.
- **Lyrics** had no index by file, so attaching each one walked the whole table: quadratic in the size
  of the library. `lyrics_by_file` ends that.
- A release build needed 25 s before both fixes.

A file's tags were read twice, once for the library and once for the raw copy; now both come from one
read [G-360].

## RSS vs PSS (why the memory budget is measured as PSS)

The 767 MiB baseline was not chorusd's own memory:
- **Anonymous memory**, which is chorusd's heap, stacks and SQLite page caches, peaked at only
  8–39 MiB.
- **File-backed pages** (`RssFile`) reached 475 MiB. Each of the 9 SQLite connections (1 writer
  and 8 readers) maps the 97 MB database with `mmap_size = 256 MiB`. RSS counts a shared page
  once for each mapping that touches it, so the same database pages were counted up to nine
  times.
- Those pages are the kernel's page cache. They are shared and clean, and the kernel can drop them
  under pressure. They are not memory that chorusd holds.

**PSS** (proportional set size) divides each shared page among its mappings, so it is the
footprint that sums correctly across the system. That is the number the budget checks. Peak RSS
and peak anonymous memory are still printed next to it, so a change in either stays visible.

**The owner can overrule this.** The other options are to lower `mmap_size`, or to set it to 0,
which brings RSS down at some cost to read speed, or to keep budgeting raw RSS and treat 200 MiB
as unreachable at 100k with mmap on. The decision is recorded here and in session-002.

## Idle, with many playlist files (2026-12-22)

A real library's database (14,405 songs, 109 playlists with 8,678 entries, 218 playlist files), nothing being asked of it:

| | processor |
|---|---:|
| 0.0.13, in use: each pass read every playlist's entries again | about 17 % of a core |
| the version after it, on a copy, all processes of the container | 23 ms in 40 s, 0.06 % of a core |

The two weren't measured side by side: the first is a live server, which also had its clients.

## A phone's connection

Measured 2026-12-17 [G-449]: the requests each page of the phone's layout makes (recorded in a browser),
replayed with the app's HTTP client through a TLS proxy and a simulated link of 80 ms there and back
and 10 Mbit/s. The library had 4,800 songs in 400 albums with covers, 900 loved songs and 12,000
listens. Development build of chorusd; the middle of three runs, starting without a connection.

| Page | First answers, before | after | Everything with covers, before | after | Connections | Data |
|---|---|---|---|---|---|---|
| Home | 972 ms | 540 ms | 2.5 s | 1.5 s | 30 → 1 | 2.2 → 1.2 MB |
| Albums | 1231 ms | 439 ms | 2.1 s | 1.2 s | 34 → 1 | 1.8 → 0.8 MB |
| Songs | 1248 ms | 474 ms | 1.6 s | 0.7 s | 21 → 1 | 1.1 → 0.2 MB |
| An album | 1220 ms | 433 ms | 2.0 s | 1.0 s | 10 → 1 | 1.2 → 0.3 MB |
| An artist | 1263 ms | 452 ms | 1.7 s | 0.7 s | 5 → 2 | 1.0 → 0.2 MB |

What cost the time, and what each step gave (first answers of an album, then everything on Home):
- **The loved songs.** Every start read them all with their whole songs, 893 kB here, only to colour the
  hearts, in the same bundle as the page itself. Without the songs: 214 kB. 1220 → 565 ms; 2.5 → 2.0 s.
- **No compression** between the app and the server. JSON gzips to about a fifth (the first copy of
  the library too: one page of each kind, 1.1 MB → 0.24 MB). 565 → 524 ms; 2.0 → 1.7 s.
- **A connection for each request under way**, each with its TLS handshake: thirty for a page of
  covers. One HTTP/2 connection: 524 → 433 ms; 1.7 → 1.5 s.
- **Covers loaded twice** when a page was drawn from what the device kept and then from the server's
  answer, whose addresses are signed differently: 54 covers on Home changed under the eye, now none.

What is left is mostly the covers' own bytes (about 20 kB each, 1 MB on Home).

In the app's own web view (the emulator, build 0.0.9, a page opened again with every cover kept on the
device), two smaller waits remain:
- **The album grid takes about 300 ms to appear**, since it asks the server each time and keeps no last
  answer, unlike Home (about 120 ms).
- **Covers come 50 to 80 ms after their page**, 3 to 5 frames: the web view asks the core for every one
  again, whatever the response says about keeping it. Holding the old pictures in memory changed
  nothing; the same elements would have to be put back into the page.
