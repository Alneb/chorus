# Build setup: sccache, mold, 4 jobs, pruning, build slots (session 013)

The owner's first pain is the build/test loop: slow builds, huge `target/` dirs, a full disk that killed
agents mid-build, and a test loop measured in minutes. In session 012 the owner said yes to every item of
this plan (2026-12-11) and installed `sccache` and `mold`. This document records what changed, why, the
measurements before and after, and what to watch out for.

## What changed

### Machine-wide (`~/.cargo/config.toml`, outside the repo)
```toml
[build]
jobs = 4
rustc-wrapper = "sccache"

[target.x86_64-unknown-linux-gnu]
linker = "/usr/bin/clang"          # the clang on PATH is a ccache wrapper
rustflags = ["-C", "link-arg=-fuse-ld=mold"]
```
- **sccache** caches compiled crates by their inputs, shared across every project and worktree on the
  machine. It only caches non-incremental units: in dev builds that means **dependencies** (workspace
  crates stay incremental). That is where it pays: a new worktree, a `cargo clean`, a flag change or a
  second project using the same crates no longer recompiles the ~450 dependency units from scratch.
  Cache cap: 10 GiB (`~/.config/sccache/config`, `[cache.disk] size`), LRU eviction.
- **mold** links far faster than the default linker. Linking dominates chorus's test loop: chorus-api
  alone has ~28 integration-test binaries (~140 MB each), every one relinked when a crate under it changes.
- **jobs = 4** (was 2). With the memory caps below it keeps the desktop usable on this 16-core / 13 GB laptop.
- Changing `rustflags` invalidates every build once (every project rebuilds from scratch the first time).

### `docs/scripts/prune-targets.sh` (new) and a daily systemd user timer
cargo never deletes superseded build output. Checked first: **cargo-sweep does not fit cargo 1.100**. It
reads `target/<profile>/.fingerprint` and `deps/`, while cargo 1.100 lays out build output as
`target/<profile>/build/<pkg>/<hash>/{fingerprint,out}`, **one directory per build unit**. A package has
many units: its lib, its test harness, each integration-test binary, its build script. So the script keys
units by `<pkg>/<fingerprint name>` (e.g. `chorus-api/test-integration-test-playlists`). Per key it keeps
the 2 newest variants whatever their age, and deletes older ones untouched for more than 1 day. A unit
still in use but not rebuilt for weeks is the newest of its key, so it stays. The old layout (`deps/`,
`.fingerprint/`) and `incremental/` sessions are pruned by age. Deleting a unit cargo still wanted is
safe: its outputs go missing and cargo rebuilds it.

**Safety, because a manual prune in session 012 broke a running build:**
- The script does nothing while any `cargo`, `rustc` or `clippy-driver` process runs. The check is
  `pgrep -x`, by exact process name, so its own command line never matches.
- Each target dir is pruned under `flock -n <target>/.build.lock`, and skipped if a build holds it.
- `--lock-held` is for callers already holding that lock (capped.sh).

`prune-targets.sh --install` copies the script to `~/.local/bin/prune-cargo-targets` and enables
`cargo-prune.timer` (daily, `Persistent=true`, 1 h random delay, nice 19, idle I/O). It sweeps every
`target/` under `~/Projects`. `--dry-run` reports without deleting.

First run (dry run, 2026-12-11): ~9 GB reclaimable across the other projects. In chorus, 3.3 GB of
superseded units were older than a day; 7.9 GB counting today's.

### `docs/scripts/capped.sh`
- **Prune:** it used to delete only `target/*/incremental` once all targets went over 40 GB. That missed
  the bulk, `target/debug/build/<pkg>/<hash>`, so `/home` still filled up. It now runs
  `prune-targets.sh --lock-held` on its own checkout's `target/` before every run.
- **Disk floor:** it refuses to start (exit 75) when the filesystem has less than `CAP_DISK_FLOOR_GB`
  (10) free. In session 007 an ENOSPC in the middle of a build killed four agents.
- **2 build slots machine-wide:** at most `CAP_SLOTS` (2) capped builds run at once, from any checkout.
  The slots are flock files in `$XDG_RUNTIME_DIR/capped-build-slots/`. Since each worktree now has its
  own `target/`, the per-target lock alone would let N worktrees build at once and exhaust RAM. A build
  that finds no free slot prints "all 2 build slots busy: waiting…".
- **CPU default 400 %** to match `jobs = 4` (memory default unchanged: 4 GB max, 3 GB high). When the
  owner is away: `CAP_MEM=8G CAP_MEM_HIGH=7G CAP_CPU=800%`.
- Callers still wrap it in the per-target lock: `flock -o target/.build.lock docs/scripts/capped.sh cargo …`.
- **capped.sh is git-ignored** (machine-specific), so worktrees don't have it: call the main checkout's copy
  by absolute path from inside the worktree. It builds, prunes and locks the caller's checkout (`git
  rev-parse --show-toplevel` of the cwd).

- **`-o`, since 2026-12-13:** whatever a build leaves running can't hold the lock. A failed end-to-end
  test had left its `chorusd` behind with the lock and a build slot, and two builds waited on it.
  For the same reason `capped.sh` stays alive and keeps the slot itself.

### A `target/` per worktree
Agent worktrees used to build into the main checkout's `target/` (`CARGO_TARGET_DIR`). That caused the
"stale build of another worktree" hazard of session 012: tests passing against old code, and errors
naming items the sources had. Now **every worktree builds into its own `target/`**, cargo's default:
never set `CARGO_TARGET_DIR` to a shared directory. sccache makes the cost of a fresh worktree small,
because its dependencies come from the cache. The 2-slot semaphore bounds RAM. Disk is bounded by the
per-run prune, the daily timer and the floor.

### sccache runs as its own systemd user service (found the hard way)
A build that starts sccache's server (the first `rustc` through the wrapper) leaves a daemon in its
process tree, and the daemon **inherits the `flock target/.build.lock` file descriptor**. The lock then
stays held as long as the server lives, and the next `flock`ed build waits forever. Session 013 found it
when the 100k perf run sat waiting on a lock held by `/usr/bin/sccache`. The fix:
`~/.config/systemd/user/sccache.service` (`Type=forking`, `SCCACHE_IDLE_TIMEOUT=0`, enabled at login),
and capped.sh starts that service when nothing listens on port 4226. The probe uses bash's
`/dev/tcp`, because `sccache --show-stats` would start a server itself. To see who holds a lock:
`for p in /proc/[0-9]*; do ls -l $p/fd 2>/dev/null | grep -q build.lock && cat $p/cmdline; done`.

## Measurements
The edit→test loop: time `cargo test -p chorus-api --no-run` after touching a source file (the
scratchpad's `measure.sh`). "before" = jobs 2, CPU 200 %, default linker, no sccache.

| Step | before | sccache + mold + 4 jobs | + one test binary per crate |
|---|---|---|---|
| warm rebuild after main moved / after the flag change (full, sccache cold) | 182 s | 313 s (cargo 301 s) | – |
| no-op | ~1 s | 1.0 s (13 s while capped.sh pruned on every run: now hourly) | 0 s |
| edit chorus-services → chorus-api + its tests | 162 s | 159 s (cargo 147 s) | **26 s** |
| edit chorus-api | 163 s | 147 s (cargo 137 s) | **32 s** |
| edit one test file | 7 s | 13 s (12 s of it the unthrottled prune) | **4 s** |
| `target/debug/build` size | 16 GB | 19 GB (before the next prune) | **7.7 GB** |
| whole workspace `cargo test` (overnight caps, after clippy) | – | – | 60 s |

All at the daytime caps (4 GB, 400 %) except the last row. The edit→test loop is **~5–6× faster**.

**What the numbers say:** jobs 4 and mold barely moved the edit loop. `cargo build --timings` on the
"edit chorus-api" step shows why: the 29 units built are chorus-api's lib and its **28 integration-test
crates, each 16–28 s of compile** (sum 457 s over 4 jobs ≈ 137 s wall). Each test file is its own crate:
it recompiles `tests/common` and monomorphises the whole axum/router/service stack again. Linking is
not the bottleneck; the crate count is. sccache helps fresh worktrees and flag changes (dependencies),
not this loop. **The fix is one integration-test binary per crate** (below), expected to turn 28 × ~20 s
into one compile of roughly the size of the largest.

## One integration-test binary per crate (done, session 013)
chorus-api (27 files), client-core (16), providers (5), server (4), subsonic (2) and lb (2) now each have
`tests/it/main.rs`: the helpers (`common`, `support`, `mock`) are declared once there and every former test
file is a module (`mod likes;`). Converted by a one-off script: `git mv` into `tests/it/`, `mod common;` in a
file → `use crate::common;`, `#[path]` includes one level deeper, `include_str!` paths prefixed `../`.
- Run one former file: `cargo test -p chorus-api --test it likes::`. The OpenAPI bless is now
  `CHORUS_BLESS=1 cargo test -p chorus-api --test it openapi::`; the e2e run `cargo test -p chorus-server --test it e2e::`.
- **Exception:** `chorus-api/tests/snapshot_queries.rs` stays its own binary: it installs a process-wide
  tracing subscriber to count SQL statements, and other tests in the same process would disturb the count.
- **Watch out:** tests now share one process. Anything process-global (env vars, a global subscriber, a
  static) needs its own binary or a lock. clippy's `duplicate_mod` and `module_inception` fire on
  includes made twice or nested (subsonic and lb include chorus-api's `layers.rs` from `main.rs`).
- The per-file `#![allow(clippy::unwrap_used, clippy::expect_used)]` lines went (47 of them): the
  crate root allows both once.
- New test files go in `tests/it/` with a `mod` line in `main.rs`; the debt ratchet counts test binaries
  (55 → 8), so a stray `tests/foo.rs` fails the gate.

## Still to do
- A separate perf profile so `perf.sh` doesn't wait on a fat-LTO release build (research/16).
- sccache's hit rate across worktrees, once agents use per-worktree targets again.

_Written in session-013 — 2026-12-11._
_Updated in session-013 — 2026-12-11 (one test binary per crate: measured)._
