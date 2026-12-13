# Discovery B1, as built: the extractor sidecar, stream providers, provider search, extractor updates

Phase B's first step ([design/DISCOVERY.md](design/DISCOVERY.md) §16, B1 = G-160, G-161, G-162,
G-189) gives chorus its first view of music it doesn't own. The server can now search YouTube
Music and YouTube. It keeps the code that talks to them in a sandboxed Python process that it
updates by itself. Clients see the results and the health of every provider. Nothing plays yet:
playing a hit and keeping it are B3. This file records what was built, why it has this shape,
what changed in the layering, and the traps found on the way.

Built on the `discovery` branch, session 013 (2026-12-11).

## 1. The shape

```text
TUI Discover (key 5) ─┐
client-core discover ─┤ GET /api/discover/search?q=…&wait_ms=…     GET /api/discover/providers
                      │ GET|POST /api/admin/extractor[/hold|/check] (admin)   chorusd extract …
                      ▼
chorus-api::discover ── ApiState.discover: chorus_services::discover::Discover
                      ▼
chorus-services::discover::search   one task per provider; deadline; late answers fill a 10-min cache
                      ▼
chorus-providers::stream            StreamProvider trait ── Guarded<P> (breaker + rate bucket)
      ytmusic::YtMusic, youtube::YouTube, canned::Canned (tests)
                      ▼
chorus-providers::extract           Extractor (supervisor) ── extract::update::Updater
                      ▼  JSON lines on stdin/stdout, request ids
extract/ (Python, uv-locked)        chorus_extract: yt-dlp + yt-dlp-ejs + ytmusicapi, never downloads
                      ▲  inside bwrap (else systemd-run, else none with a loud warning)
```

**Layering change:** `chorus-services` now depends on `chorus-providers`. Before this step
only `chorus-server` joined them. Discovery's use case (search every provider by a deadline,
cache, report) is a service. Its ports (`StreamProvider`, `Extractor`) are defined in
chorus-providers. The services re-export the types the API needs, so chorus-api still never
names the store (the `layers` test still holds).

## 2. The sidecar (`extract/`)

- **Packaging:** `pyproject.toml` and `uv.lock` pin `yt-dlp[default]==2026.12.6`,
  `yt-dlp-ejs==0.9.0` and `ytmusicapi==1.12.4`. Development uses `uv sync` in `extract/`, which
  makes `extract/.venv`; chorusd finds it beside the repository.
- **Protocol** (`protocol.py`, mirrored by `chorus-providers::extract::protocol`): one JSON
  object per line, `{"id", "kind", …}`.
  - The kinds are `search`, `resolve`, `album`, `artist`, `watch`, `health` and `version`.
  - An answer is `{"id", "ok"|"err", "warnings": [...]}`.
  - Errors carry a class: `bad_request`, `not_found`, `unavailable`, `extractor` or `internal`.
  - Ids are shape-checked on both sides: an 11-character video id, a browse id of 2–64 url-safe
    characters.
  - The protocol version is checked in a `version` handshake at every start.
- **One `ydl_options()`** builds every yt-dlp option set:
  - `skip_download` and `simulate`: it never downloads;
  - `remote_components: []`;
  - JS runtimes from `CHORUS_EXTRACT_JS` (default `deno,quickjs` since session 014: the owner chose deno first after the measurement);
  - PO tokens off;
  - socket timeout 8 s, retries 1.
- **Warnings are data.** A thread-local logger collects yt-dlp's warning lines and returns them
  with the answer. The Rust side classifies them by shape (`classify_warning`: "falling back",
  "challenge", "missing formats"… are degrading). Nothing is printed to stdout, which is the
  protocol pipe: `sys.stdout` is pointed at stderr.
- **Concurrency:** a thread pool (`CHORUS_EXTRACT_WORKERS`, 4). Each worker has its own
  `YoutubeDL` and `YTMusic`.
- **Tests:** `uv run python -m unittest discover -s tests`. They run offline: the protocol's
  parsing and the item normalisation.

## 3. The supervisor (`chorus-providers::extract`)

- **Launch** is a pure argv/env builder, tested as data.
  - Under **bwrap** (`--unshare-all --share-net`) only these are visible: `/usr` and `/etc`
    read-only, the environment and the code read-only, and one writable cache folder. The
    environment is cleared.
  - bwrap is tried once at start (`auto`): inside a container (podman, Docker) it can't mount
    a fresh `/proc`, since parts of the container's are masked, so it is passed over with a WARN
    and the container is the sandbox (found 2026-12-13 in the published image).
  - Without bwrap it uses `systemd-run --user --scope` with `MemoryMax`.
  - Otherwise there is no sandbox, and a WARN line at every start says so.
- **Deadlines** per kind: search 5 s, resolve and pages 10 s, control 15 s.
- **Restarts:**
  - after a crash (the answer pipe closes);
  - after two hangs in a row (deadlines missed), when it kills the process;
  - after going over the memory cap (512 MiB; the process tree's RSS is read from `/proc` every
    5 s).
  - The backoff runs from 1 s to 60 s. Meanwhile requests fail as `Unavailable`, never as a
    server error.
- **Health:**
  - `Broken` after 3 extractor-class errors in a row, or a failed start;
  - `Degraded` for 10 minutes after a degrading warning;
  - otherwise `Ok`.
  - Counters (answers, failures, degraded, restarts) feed the update watch.
- **Relaunch** (an update's swap): new requests go to the new process. The old one gets
  end-of-input, its in-flight answers still arrive, and it is killed after a 10 s drain.

## 4. Stream providers (`chorus-providers::stream`)

- **`StreamProvider`** (object-safe): `id`, `search`, `resolve`, `album`, `artist`, `health`.
- **`YtMusic`:** a search asks the songs, albums and artists pages in parallel and merges
  whatever answered, so a partial answer still has rows.
- **`YouTube`:** video search only; it has no album or artist (`Unsupported`).
- **`Guarded<P>`** wraps each provider in a breaker and a rate bucket.
  - The breaker opens after 3 failures in 60 s, for 5 minutes, then lets one half-open probe
    through. Health shows `Paused { until }` while it is open.
  - The rate bucket allows YTM 5/s and the others 2/s. Background jobs leave one token for
    people.
- **Domain types** (`chorus-domain::stream`):
  - `ProviderId`, a wire enum ordered by the owner's preference (Q3);
  - `StreamRef`, the design's "ProviderRef" for streams. The name `provider::ProviderRef` was
    already taken by the wider outside-entity type, and `to_provider_ref` maps one to the other;
  - validated ids: `VideoId`, `BrowseId`, `SoundCloudTrackId`, `BandcampItemUrl`;
  - `RemoteRef`, `ExtractorHealth` and `UpdateStage`.
- **The design's `Version` word enum** is the library's existing `title::RecordingVersion`,
  reused so one vocabulary covers owned and remote titles. It has no `Cover`/`Unknown`; see the
  open questions.

## 5. Provider search (`chorus-services::discover`, `/api/discover/search`)

- Each provider runs in its own task, and the call waits until `wait_ms` (default 1500,
  100–10000).
  - A provider still running at the deadline is reported `late`. Its answer lands in the cache
    (10 minutes, 512 entries, keyed by provider, folded text, kinds and limit) when it arrives,
    so asking again a moment later shows it.
  - A paused breaker is `paused` with `retry_at`.
  - A failure is `failed` with its reason.
- The answer lists every row in the owner's provider order (YouTube Music, then YouTube), with a
  status per provider.
- client-core's `discover::search` asks with `wait_ms=4000` and turns the answer into `Row`s
  (badge, kind, title, artists, album, clock duration, version word) plus a providers line. The
  TUI re-asks once 3 s later when the answer was incomplete.
- **TUI** (key 5):
  - It opens ready to type and shows the providers' health line.
  - `Enter` searches (not on every keystroke: each search asks the providers). `/` types again,
    and `Esc`/`↓` leave the input.
  - Each row shows a source badge (`YTM`, `YT`), the kind, the title with a `[live]`-style
    version, the artists, the album and the length.
  - `Enter` on a row says playing comes with B3.

## 6. Extractor updates (`chorus-providers::extract::update`, G-161)

This is DISCOVERY.md §5, step by step. Every step is logged as a named stage and kept in the
history.

| Step | Code | Notes |
|---|---|---|
| check | `pypi::Pypi::latest` | PyPI JSON `info.version` (no pre-releases); the pure-Python wheel chosen by filename shape (`-py3-none-any.whl`) |
| download + verify | `Pypi::download` | SHA-256 against `digests.sha256`; **no published digest = failed install** |
| install | `install::Uv` | `uv venv --python <the running env's interpreter>`, then `uv pip install --require-hashes --no-deps -r extract/requirements-deps.txt`, then the three wheels `--no-deps`; built as `envs/<name>.partial`, renamed in |
| canary | `canary::run` | a second sidecar on the new set: a YTM songs search must find the configured title/artist/album/duration ±3 s; a YouTube resolve must give Opus whose first 64 KiB answer 206 (after `available_at`, below); no degrading warnings. Targets from `<data>/extract/canary.json`, else built-in |
| excuse | `Updater::canary` | a probe that failed on the new set is re-run on the active one; failing there too = the target's fault, logged `excused`, not blocking |
| swap | `layout::Layout::swap_to` | `current` and `previous` are symlinks renamed atomically; the live sidecar is relaunched (drained) |
| watch | `Updater::watch_tick` | 30 min; `Broken`, or a failure or degraded rate above max(2× the old set's, 10 %) after ≥10 answers, rolls back |
| rollback | `Updater::roll_back` | to `previous` (or, with none, the environment the server started with); the set is marked failed and is not retried until a newer one exists |
| prune | `Layout::prune` | keeps current, previous and a held set |
| hold | `set_hold` | `chorusd extract hold` or `POST /api/admin/extractor/hold`; checked at the start of every run |

**Where:** `<data>/extract/`, where `<data>` is the database's folder:
- `envs/<yt-dlp>-<ytmusicapi>-<yt-dlp-ejs>/`;
- `current`, `previous`;
- ~~`update.json`~~ (superseded in session 014: the hold, the failed sets and the history are in
  the database, see §9);
- `cache/` (the sidecar's only writable folder), `uv-cache/` and `downloads/`.

**Why a JSON file, not a table (as first built; the owner chose the table, §9):**
- The state describes those folders, so it travels with them.
- `chorusd extract …` changes it without a running server, and the server follows it:
  `follow_disk` relaunches on a `current` that changed underneath it and watches it like its own
  swap.
- The `discovery` branch adds no migration to the shared schema while `main` keeps changing.

The design names the table `extractor_env`. This is an open question below.

**The background task** (`Updater::run`, spawned by `chorusd serve`):
- the first check runs 10 minutes after start, then one a day;
- an early check runs when the health turns `Broken` (at most hourly);
- an admin's `POST /api/admin/extractor/check` runs one now;
- no check runs while a watch is on.

**Alerts:** `UpdateAlert` (a failed canary, a rollback, a hold) becomes
`AlertDto::ExtractorUpdate` in `/api/alerts`, for admins only. A later successful swap clears
the failure alerts.

**Server flags:** `--discover`, `--extract-env`, `--extract-source`, `--extract-js`,
`--extract-sandbox auto|bwrap|systemd-run|none`, `--extract-memory-mib`, `--extract-updates`,
`--extract-index`, `--extract-uv`. Each one has a `CHORUS_…` environment variable. Without an
environment, discovery is off and the server still starts. Without `uv`, updates are off, and
both are logged with the reason.

## 7. Found on the way (real runs, a handful of queries)

- **YouTube stream URLs answer 403 until `available_at`.** yt-dlp's downloader sleeps for it
  ("Sleeping 5.00 seconds as required by the site"). A plain GET straight after the resolve is
  refused, which the first real canary showed. Now:
  - the sidecar returns `available_at`;
  - `stream::Resolved` carries it as `available_at: Option<UnixMs>`;
  - the canary waits for it (at most 15 s).
  - **B3's streaming must wait for it too**, or the first seconds of every play fail.
- **The canary needs a warm cache.** A canary on a fresh cache folder made yt-dlp fetch and
  solve the player JS cold (deno), and the resolve went past its 10 s deadline. The canary now
  shares the live sidecar's cache, which yt-dlp writes atomically.
- **QuickJS isn't installed on the development machine.** deno (`/usr/bin/deno`) answers the
  challenges, and the preference list falls through to it. The container image should ship
  `qjs` (smaller and faster to start); it is listed below.
- A real `chorusd extract update` against PyPI took about 16 s end to end:
  - check, verify and install (uv, hash-pinned): about 2 s;
  - canary: YTM search 1.2–1.5 s, YouTube resolve 4–10 s including the `available_at` wait;
  - swap.

## 8. Tests (none touches the network)

- `chorus-providers`:
  - unit tests for the protocol fixtures (real answers, recorded and sanitised, in
    `tests/data/extract/`), the launch argv, the breaker and bucket, the PyPI shapes, and the
    layout's swap, rollback and prune;
  - `tests/it/extract_sidecar.rs`: the supervisor against a fake sidecar
    (`tests/data/extract/fake`) driven by the query: hang, crash, warn, broken, garbage;
  - `tests/it/extract_update.rs`: the updater against a fake PyPI (axum), a fake installer and
    the fake sidecar (`FAKE_MODE_FILE`, `FAKE_STREAM_URL`). It covers swap, watch, rollback, the
    known-bad memory, a failed canary, the excused probe, a wrong or missing digest, and hold.
- `chorus-services`: search with late, failed and cached providers.
- `chorus-api`: `tests/it/discover.rs`, the routes with a canned provider; the admin routes are
  admin-only, and return 409 without an updater.
- `chorus-client-core`: layers, parity and capabilities rows.
- `chorus-tui`: `tests/render.rs` drives the Discover view end to end through a real in-process
  server with a canned provider.
- `chorus-server`: `cli_parity` maps `chorusd extract …` to the admin operations.

## 9. Left, and open questions

Left for B1:
- the container image: a baseline environment at `/usr/lib/chorus/extract/env`, the code at
  `/usr/share/chorus/extract/src`, `uv`, `bwrap`, `qjs`;
- the canary's latency-against-baseline check;
- a web admin panel (G-187).

Later phases:
- B2: SoundCloud and Bandcamp, with their canary probes;
- B3: playing a hit (signed hit ids, `available_at`);
- B5: merged search and Server-Sent Events;
- B6: YTM explore.

Open questions for the owner, **answered 2026-12-11** and applied in session 014 (the
`discovery` branch, after B1):
1. **The update state moved into the database.** `extractor_env` (each set: versions, state
   `candidate | active | previous | failed | retired`, the canary's summary; one `active` row by
   a partial unique index), `extractor_hold` (one row at most) and `extractor_step` (the
   history, trimmed to 200), folded into `0001_schema.sql` (pre-deploy rule). The updater talks
   to them through a port, `extract::update::state::StateStore`; chorus-services adapts
   chorus-store to it (`discover::DbState`), and tests use `MemoryState`. `chorusd extract …`
   opens the database and works with no server running; the `current`/`previous` links stay
   what runs, and the rows mirror them. `update.json` is gone.
2. **`RecordingVersion` gained `Cover` and `Unknown`.** "(Cover)" and "… Cover" decorations parse
   to `Cover` (the first version word wins, so a live cover is a cover). `Unknown` is never
   parsed: a YouTube video or upload row whose title has no version word is `Unknown` (it may be
   a live set or a cover), while song rows default to `Original`. Clients don't print it.
3. **Extractor alerts go to every user.** `/api/alerts` lists them for everyone, and a new event,
   `broken`, says when the extractor can't answer ("YouTube Music and YouTube are not working
   right now").
4. **QuickJS ships in the image** (`qjs` from quickjs-ng v0.18.0, checked against the release's
   SHA-256), with python3, bubblewrap, uv and a baseline environment built from the
   hash-pinned lock (`/usr/lib/chorus/extract/env`, code in `/usr/share/chorus/extract/src`).
   deno stays the fallback. The runtime stage was built and checked with podman (`qjs` runs,
   yt-dlp, ytmusicapi and yt-dlp-ejs import). **But see the speed study** ([research/19-stream-speed.md](research/19-stream-speed.md)):
   measured, QuickJS solves YouTube's challenges several seconds slower than deno.
5. `ProviderRef` → `StreamRef`: approved (already the code's name).

_Written in session-013 — 2026-12-11 (discovery B1 as built)._
_Updated in session-014 — 2026-12-11 (the owner's answers applied)._
_Updated after session-017 — 2026-12-13 (the extractor's sandbox inside a container)._
