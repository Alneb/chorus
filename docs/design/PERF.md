# Performance

The limits chorus should stay within, how to measure them, and the choices that came out of measuring. This page is for
developers who change queries, the store, the start of the server or what a client asks for.

## Budgets

The library has 100,000 tracks.

| Budget | Limit |
|---|---|
| Cold start, until the first authenticated answer | 1 s |
| API latency, 99th percentile of all requests | 30 ms |
| First byte of sound, file as it is | 150 ms |
| First byte of sound, converted | 400 ms |
| Memory, as peak PSS ([why PSS](#rss-vs-pss)) | 256 MiB |

They are constants in `crates/chorus-perf/src/main.rs`. The run isn't part of the checks that every change passes,
because it takes minutes.

## Running it

```sh
bash docs/scripts/perf.sh                   # 100,000 tracks; exit status 1 when a budget is missed
bash docs/scripts/perf.sh --tracks 5000     # a quick try
bash docs/scripts/perf.sh --mode snapshot   # a new device's first sync
bash docs/scripts/perf.sh --mode covers     # a grid of 300 covers, made and then kept
bash docs/scripts/perf.sh --mode scrobbles  # importing, submitting and forwarding listens
```

| Option | Default | Meaning |
|---|---|---|
| `--tracks` | 100000 | the size of the library |
| `--requests` | 200 | requests of each kind |
| `--concurrency` | 8 | clients at a time |
| `--rebuild` | off | make the library again although one is cached |
| `--work-dir` | `target/perf` | where the library and the report go |
| `--chorusd` | set by the script | the server to measure |
| `--listens` | 100000 | scrobbles: listens to import |
| `--pending` | 10000 | scrobbles: listens to submit |

`PERF_PROFILE=release` measures the build that is released. The default, `perf-release`, builds much faster. The script
needs ffmpeg.

Run it after a change to queries, the store or the start of the server. Compare runs of the same machine only, with
nothing else running.

### On GitHub

Pushing a branch named `perf/…` runs `.github/workflows/perf.yml`. It builds the server in several ways and measures
them in turns on one machine. The numbers compare with each other, not with the budgets: a shared runner is slower.

## What it does

The harness starts the real `chorusd` and speaks HTTP to it. **Why not a benchmark library:** the budgets are about a
whole process and about what a client sees, not about single functions.

1. **Library.** It makes a synthetic library, the same one every time, and keeps it in `target/perf/`. It has
   compilations, credits with several artists, albums of two discs, accents and several codecs. Three real FLAC files
   are added for the budgets on sound.
2. **Cold start.** It starts the server on a fresh copy and asks `/api/me` until it answers. The file cache of the
   system is warm.
3. **Load.** 17 kinds of requests, mixed: lists, single albums, artists and songs, search, sync, the queue, and
   Subsonic calls. A request counts until its whole body has arrived.
4. **First byte of sound,** for a file as it is and for one that must be converted.
5. **Memory,** sampled every 50 ms through the whole run.
6. **Report:** the percentiles of each kind and the budgets, printed and written to `target/perf/report.json`.

## Scrobbles at 100k

`--mode scrobbles` measures the listen paths with the same library and a service that first fails and then recovers. A
target that is missed is printed, but only errors and lost listens fail the run.

| Path | Target |
|---|---|
| Submitting one listen, 99th percentile with 8 clients | 30 ms |
| A page of listens or of unlinked texts, 99th percentile | 30 ms |
| Importing 100,000 listens | 60 s, within 256 MiB |
| Forwarding after an outage | 1,000 listens a second |

Three rules keep these paths fast:

- **The outbox goes on while there is work.** A pass that reached its limit starts the next one at once, instead of
  waiting for the interval.
- **An import looks each text up once.** Listening histories repeat the same songs.
- **The report of unlinked texts** reads one index in the order of its key, and joins details only for the page shown.

## In-memory search

Search runs on an index in memory ([SEARCH](SEARCH.md)). At 100,000 tracks building it takes between half a second and
a second.

- **The server doesn't wait for it.** It serves at once, and builds the index in the background. A search that arrives
  before the index is ready waits. This explains a high 99th percentile for search right after a start.
- **Large tables are read as one JSON value.** Fetching a row through the database library costs more than SQLite needs
  to read it. That matters only when a whole table is read.
- **Don't sort inside the aggregate.** An `ORDER BY` in `json_group_array` makes SQLite sort the whole table; sorting in
  Rust is far cheaper.
- **Memory peaks during a rebuild,** when the old index, the new one and the rows are all in memory.

## Build profile

| Profile | Settings | Use |
|---|---|---|
| `release` | fat LTO, one codegen unit | what is released |
| `perf-release` | thin LTO, 16 codegen units, incremental | measuring while developing |
| `dev` | no optimisation, except for the crates that decode pictures, tags and SQLite | tests and demos |

- **Fat LTO** makes the binary about a third smaller. It doesn't change latency, because the time goes to SQLite, the
  system and I/O.
- **Unwinding and symbol names stay,** so a request that panics doesn't take the server down, and a backtrace is
  readable.
- **Not used:** `target-cpu=x86-64-v3`, profile-guided optimisation, mimalloc and jemalloc. None changed latency by more
  than the difference between two runs, and the allocators need more memory.

## First sync

A new device copies the whole library ([MIRROR](MIRROR.md#first-sync)). `--mode snapshot` times it from the server's
side.

- **A page costs a fixed number of statements,** whatever its size. The queries take a list of ids instead of running
  once for each item. `snapshot_queries.rs` in `chorus-api` fails when a full page runs more statements than a page of
  one.
- **The client writes a page in three statements,** and fetches the next page meanwhile.

## The first scan

The time of a scan goes to the processor, not to the disk.

- **Covers inside Ogg files** are base64 text in the header. Reading them needs a buffer, and optimised code also in a
  development build.
- **A file's tags are read once,** for the library and for the raw copy.
- **Attaching lyrics** uses an index by file, so the time doesn't grow with the square of the library.

## RSS vs PSS

The memory budget is checked against PSS, not RSS.

SQLite maps the database into memory, and each of the store's connections (13 at most) has a mapping of its own. RSS counts
a page once for every mapping that touched it, so the same page can count 13 times. These pages are the system's file
cache, which it can drop at any time. PSS divides a shared page between its mappings, so the sum is right.

The report also shows peak RSS and the memory that is chorus's own (anonymous), so a change in either is visible.

## A phone's connection

On a phone each round trip costs far more than the server's work. Measured over a link of 80 ms there and back at
10 Mbit/s, these rules more than halved the time until a page shows:

- **One HTTP/2 connection** for everything, where the proxy speaks it, instead of a connection and a TLS handshake for
  each request under way.
- **Compressed JSON.** It shrinks to about a fifth. Sound and pictures are never compressed again.
- **Nothing large among the first requests.** They travel as one bundle, so its largest answer decides when the page
  shows. The loved songs, for example, come without their details.
- **Covers keep their picture** when only the signature of their address changes.

What remains is mostly the covers' own bytes.

## Limitations

- At 100,000 tracks the peak memory was measured above its budget, at 282 MiB [G-029].
- In the app with the web interface, the album grid asks the server each time it opens, and covers appear a few frames
  after their page [G-449].
