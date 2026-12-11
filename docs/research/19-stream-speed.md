# Stream providers: how fast, and Rust or Python

The owner, 2026-12-11: "the external program must be QUICK", and "could we do a Rust instead of a
Python wrapper for the Python libraries?". Later the same day: keep yt-dlp ("there are Rust
wrappers for it"), and measure today's Rust wrappers rather than cite them. This file records what
was measured, what each candidate costs, and what was built. The search-quality half
(the owner's 95 % target) is §5.

Measured on the development machine (Fedora 44, home fibre in France), 2026-12-11, against
yt-dlp 2026.12.6, yt-dlp-ejs 0.9.0, ytmusicapi 1.12.4, deno 2.x, QuickJS-ng 0.18.0. Percentiles
are nearest-rank over the samples listed. Every request was paced (≤ 2 a second).

## Contents
1. [Where the time goes](#where)
2. [The benchmark](#bench)
3. [Results](#results)
4. [Rust or Python: the options and the decision](#decision)
5. [Search quality](#quality)
6. [Found on the way](#found)
7. [Questions for the owner](#questions)

<a id="where"></a>
## 1. Where the time goes

**A search** (one filtered YouTube Music page) is one POST to `music.youtube.com/youtubei/v1/search`:
- traced inside ytmusicapi: 320–640 ms of network, **1–2 ms** of parsing;
- the same POST from curl: ~350 ms between the connection and the first byte (YouTube's own
  time), ~13 KiB gzipped (~200 KiB raw);
- the sidecar's cold start adds **~3.3 s** of Python imports (yt-dlp, ytmusicapi) before the
  first answer (on a cold page cache; 1.25 s when the files are cached, §3).

So per request, Rust can't be faster: the time is YouTube's. What Rust can remove is everything
around the request: the cold start, the IPC hop, and above all the **queue**: the sidecar has four
worker threads, shared by searches and by 2–12 s resolves.

**A resolve** (yt-dlp, warm player cache), traced phase by phase:

| Phase | ms |
|---|---:|
| the watch page | 700–1000 |
| the `tv` client config | ~100 |
| the `tv` player API | ~350 |
| the `visionos` player API | ~60 |
| the JS challenge (`n`, signature): deno | ~1100 (4200 on a cold player) |
| the HLS manifest | 100–300 |

The JS challenge and the page are most of it. They are also exactly what churns: in this one
afternoon, yt-dlp's alternative player clients and `player_skip` options failed in three ways
("Sign in to confirm you're not a bot" for `android_vr` and for a skipped page, "The page needs to
be reloaded" for `tv` alone, a crash in `player_skip=configs`). Only yt-dlp's defaults worked.
That is the reason resolve stays in yt-dlp, kept current by the updater.

<a id="bench"></a>
## 2. The benchmark

`crates/chorus-providers/examples/stream_bench.rs`: a tool run by hand (it talks to YouTube),
never a test.

```text
cargo run --release -p chorus-providers --example stream_bench -- \
    --env extract/.venv --source extract/src --queries q.txt --ids ids.txt [--fresh-cache] [--json]
```

It measures, each as p50/p95:
- **cold**: a new sidecar's first search (spawn, imports, handshake) and first resolve (with
  `--fresh-cache`, yt-dlp's player cache empty too), and the native client's first connection;
- **warm search**: one songs page through the sidecar, and through the native client;
- **burst**: 8 whole searches at once (three pages each, as `YtMusic::search` asks);
- **warm resolve** through the sidecar, then **the same ids again** through `Guarded` (the URL
  cache).

The queries were 20 well-known songs across languages; the resolves were their 13 top hits. The
JS runtimes were compared in one process the way the sidecar runs yt-dlp
(`YoutubeDL.extract_info`, one warm-up, then 12 ids). The Rust wrappers ran from a scratch crate
(not in the repository) on the same 12 ids with the same yt-dlp (the venv's `yt-dlp` script) and
a warm cache.

<a id="results"></a>
## 3. Results

**Search and resolve through chorus** (`stream_bench`, run 2, fresh caches):

| Measure | n | p50 ms | p95 ms |
|---|---:|---:|---:|
| cold: sidecar's first search (spawn + imports + handshake) | 1 | 1250 | 1250 |
| cold: sidecar's first resolve (empty player cache) | 1 | 4172 | 4172 |
| cold: native client's first connection | 1 | 421 | 421 |
| warm search, one songs page: sidecar | 20 | 421 | 513 |
| warm search, one songs page: **native** | 20 | 390 | 510 |
| burst, 8 searches × 3 pages at once: sidecar | 8 | 2717 | 2957 |
| burst, 8 searches × 3 pages at once: **native** | 8 | **960** | **963** |
| warm resolve: sidecar (yt-dlp, deno) | 12 | 2602 | 3330 |
| the same resolves again: **URL cache** | 12 | **0** | **0** |

**Resolve: the sidecar against today's Rust wrappers** (same 12 ids, same yt-dlp, warm caches):

| Path | p50 ms | p95 ms | Notes |
|---|---:|---:|---|
| the sidecar (one `YoutubeDL` per worker, kept) | 2602 | 3330 | through chorus's supervisor |
| `youtube_dl` 0.10.0 (MIT; spawns `yt-dlp -J` per call) | 3629 | 4155 | last release 2024-04 |
| `yt-dlp` 2.11.0 (boul2gom, GPL-3.0-only; spawns the binary per call) | 4165 | 4526 | released 2026-12-07 |

Both crates are process-per-call wrappers around the same yt-dlp: each call pays a Python start
and yt-dlp's imports (~1–1.5 s) on top of the same network and JS work. Neither holds ytmusicapi.
They are not faster, and cannot be.

**The JS runtime** (in-process yt-dlp, 12 resolves after one warm-up):

| Runtime | p50 ms | p95 ms |
|---|---:|---:|
| deno | 2241 | 2921 |
| QuickJS-ng 0.18.0 (`qjs`) | **7640** | **9391** |

QuickJS is an interpreter with no JIT; yt-dlp-ejs's solver is a large script, run per video.
It costs **~5.4 s per resolve**. This contradicts the choice of QuickJS for speed (owner,
2026-12-11, which this measurement predates): see the questions.

**Search from Rust:**

| Client | p50 ms | Notes |
|---|---:|---|
| ytmusicapi (in the sidecar) | 421 | network-bound |
| ytmapi-rs 0.4.0 (MIT, released 2026-12-11) | 370 | **fails out of the box in the EU**: its unauthenticated client reads `ytcfg` from the home page, which redirects to the consent page; works once a client with the `SOCS=CAI` cookie is injected (its `reqwest` feature) |
| chorus `stream::innertube` | 390 | the POST and a shape-based parser, ~400 lines with tests |

<a id="decision"></a>
## 4. Rust or Python: the options and the decision

| Option | What it would gain | What it costs | Verdict |
|---|---|---|---|
| **A. Embed Python (PyO3)** | no IPC hop (~1 ms) | loses the sandbox (bwrap) and crash isolation: a yt-dlp crash or leak takes chorusd down; the GIL serialises the CPU part; the updater's venv swap becomes a server restart | **no**: the cost is network and JS, not the hop |
| **B. Per-call Rust wrappers** (`yt-dlp` crate, `youtube_dl`) | nothing | +1.0–1.6 s per resolve (measured), no ytmusicapi, no rollback | **no** (idea taken earlier: the PyPI check; crate not) |
| **C. Native Rust resolve** (rustypipe-style deobfuscation) | no Python at all | re-implementing what yt-dlp and yt-dlp-ejs fix every few weeks; three client variants broke in one afternoon | **no** |
| **D. Native Rust search, yt-dlp sidecar for resolve** | no cold start for search (421 ms vs 1.25–3.3 s); no queue behind resolves (burst 0.96 s vs 2.7 s); search keeps working while the extractor is broken or updating | a parser chorus maintains; it only changes with a chorus release | **yes**, with the sidecar as the fallback |
| **E. Speedups around resolve** | the second play of anything is instant; the top hit is often resolved before it is clicked | memory for URLs (a few KiB each) | **yes** |

**Built (session 014):**
- `stream::innertube::Innertube`: the InnerTube search POST from Rust (the request shape and
  the parser's rules taken from ytmusicapi, MIT; ytmapi-rs measured, not taken: its EU failure
  and its reqwest 0.13 beside our 0.12). Rows are parsed **by shape** (an album link is the album,
  `4:25` is a duration, four digits a year), so a moved column doesn't break it. It also reads
  the play count ("265M plays"), a popularity hint for ranking.
- `YtMusic::with_native`: native first; any native failure (an unknown shape, a refusal) is
  answered by the sidecar for that page, logged. `--ytm-native-search` (default on) turns it off.
- `stream::resolve_cache`: a resolved URL is reused until 10 minutes before its `expire` (6 h),
  in `Guarded`, so every provider has it; two resolves of one id at once share one call.
- **Pre-resolve:** each search resolves its top song in the background
  (`--discover-pre-resolve`, default on); a play that comes meanwhile joins it. Only the top
  one: each resolve costs YouTube three requests and a challenge.
- **Warm-up at boot:** the sidecar starts with the server (its imports and handshake) and the
  native client opens its connection, so the first user doesn't pay either.
- `http::CachingResolver` (§6) for the native client.

**What a user sees now** (from the numbers above): a search answers in ~0.4–1 s whatever the
sidecar is doing; a play of the top hit starts at once if the user takes more than ~2.6 s to
click it (else it waits for the rest of that resolve); any second play of a song within 6 h is
instant. A cold resolve of something else is 2.2–3.3 s with deno, 7.6–9.4 s with QuickJS.

<a id="quality"></a>
## 5. Search quality

The owner's target: **top-1 above 95 %** (raised from DISCOVERY.md §10's 90 %; the §10 metrics,
the corpus and the zero-confident-wrong rule stay). The measurement: [§5 results are added by
the evaluation, below](#quality-results).

<a id="quality-results"></a>
_(Filled in by the search-quality run; see the next commit.)_

<a id="found"></a>
## 6. Found on the way

- **A dead DNS server costs 5 s per lookup.** During the first benchmark run the machine's
  first resolver (`10.100.0.1`) stopped answering; every lookup waited glibc's 5 s timeout
  before the next server. The native client's 4 s connect timeout failed every request; the
  sidecar's first search missed its 5 s deadline. Now the native client caches lookups for
  10 minutes (`http::CachingResolver`), allows 10 s to connect, and warms its connection at
  boot. The owner may want to remove that server from the machine's resolver list.
- **The EU consent page.** Without the `SOCS=CAI` cookie, `music.youtube.com` answers 302 to
  `consent.youtube.com`. ytmusicapi sends it; ytmapi-rs doesn't. The native client sends it.
- **The empty run.** In a song row's second column, YouTube Music puts the play count after an
  empty text run, with no " • ": the parser splits groups at both.
- **yt-dlp's alternative clients are not a speedup.** Every non-default client or skip tried
  failed (§1).

<a id="questions"></a>
## 7. Questions for the owner

1. **The JS engine: deno or QuickJS?** Measured, QuickJS adds ~5.4 s to every resolve (p50
   7.6 s against deno's 2.2 s). Options:
   - **(recommended) deno first, QuickJS as the fallback** (`CHORUS_EXTRACT_JS=deno,quickjs`),
     and the image ships deno (~100 MB more) beside `qjs`. Fastest; deno is yt-dlp's own default.
   - QuickJS first, as decided: smaller image, no network-capable runtime, ~3.4× slower resolves;
     the URL cache and the pre-resolve hide part of it.
   - Bun or Node: not measured; similar to deno in size.
2. **Pre-resolve more than the top hit?** The design said the top 3. Recommended: keep 1 until
   the quality work shows how often the top hit is the one played (each resolve is three requests
   to YouTube, and bot checks are the risk).

_Written in session-014 — 2026-12-11._
