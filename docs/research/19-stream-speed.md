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
the corpus and the zero-confident-wrong rule stay). Measured on the owner's own listening history,
2026-12-11.

**Privacy.** The sample, the captures and the per-song results stay in
`~/Projects/data/music-history/eval/` (outside every repository). Only aggregate numbers are
written here; the tools hold no song names.

**Method.**
1. **Sample** (`docs/scripts/search-eval-sample.py`): the listens archive of 2026-12-11 holds
   11,313 distinct songs (folded artist + title); 3,057 have a duration. 500 were drawn uniformly
   (seed 14) from those, so every answer can be judged on length. Each song keeps its most common
   duration and album.
2. **Capture** (`examples/search_capture.rs`): "artist title" through the native client, the
   songs page (20 rows), paced at 0.6 s (under 2 requests a second); the first 100 also through
   the sidecar (ytmusicapi) to check the native parser. Songs with no sure song row also had
   their videos page captured (51 songs): the fallback chorus applies.
3. **Score** (`examples/search_eval.rs`, offline, re-run after every ranking change): top-1 and
   top-3 in YouTube Music's own order and in chorus's ranker (`chorus_domain::stream_match`).
   - A row is **correct** when the title matches (`same_title`: equal cores, no edit distance),
     the typed version agrees (`Unknown` agrees), the artist matches (`same_artist`, or for a
     video row the uploaders' convention: the wanted artist or album named in the video title),
     and the length is within 3 s. A song with no correct row on its pages is **absent**.
   - **Confident-wrong**: chorus's top row is `sure()` (would be played without asking) and is
     not correct.

**The native parser against ytmusicapi:** 1,692 of 1,693 rows present in both are identical in
id, title, artists, album and duration (99.9 %; the one difference is an album name). The two
requests order rows differently (YouTube varies the order between calls); rows are paired by id.

**Results** (500 songs):

| Order | top-1 | top-3 | top-1 within 10 s | top-1 of songs present | confident-wrong |
|---|---:|---:|---:|---:|---:|
| YouTube Music's own order | 88.4 % | 89.8 % | 89.8 % | 95.7 % | n/a |
| chorus's ranker, first version (v1, songs page only) | 89.0 % | 89.0 % | 90.0 % | 100.0 % | 0 |
| **chorus's ranker, final (v6, + videos fallback)** | **92.2 %** | **92.4 %** | **92.8 %** | **99.8 %** | **0** |

- Of the v6 correct top-1 rows, 12 are videos/uploads: songs that are not on YouTube Music as
  songs at all (mostly game soundtracks).
- **Absent: 38 of 500 (7.6 %)**, counted apart as asked. The nearest row on their pages fails on:

| Nearest row fails on | Songs |
|---|---:|
| duration off only | 8 |
| title only | 4 |
| title + duration | 6 |
| title + artist (± duration) | 9 |
| artist only | 4 |
| artist + duration | 6 |
| version only | 1 |

  Read by hand (privately), the absent songs are: tracks of fan-made or small-label game
  soundtrack albums (the largest group; YouTube Music has other recordings of the same pieces),
  a live recording whose album is not on YouTube Music, a romanised artist whose rows carry
  only the Japanese name (needs aliases), listen durations several seconds away from every version YouTube
  has, and translated titles.
- **Top-1 misses with a correct row on the page:** YouTube Music's order 20 (duration 10,
  artist 5, title 3, version 2); chorus's ranker **1** (duration).

**What moved the numbers** (the examples here are invented with the same shapes; the real cases stay private. each rule is a named, tested function in `stream_match`, shared by
the ranker and the judge's strict comparisons, and each was checked by hand on the cases it
changed):
- Title: classical numbering ("IV." = "4."), a leading "Composer:" when the composer is
  credited, catalogue numbers dropped ("Op. 29 No. 2, H 118"), "Pt. II" = "Part Two" = "part 2",
  middle dots ("A・B" = "A.B"), a "/" lost upstream ("HomeStay" = "Home/Stay"), "A - B" titles
  compared side by side (bilingual titles, style suffixes), "(…)" groups that only list credits
  or name the album, a leading "The", Hepburn long vowels ("Shoujo" = "Shojo"), mojibake
  ("jardÃ­n" = "jardín"); different numbers in titles halve the similarity ("Level 1" is not
  "Level 3").
- Artist: every part of a credit ("A; B & C feat. D"), a name contained word-aligned ("Ana
  Ruiz" in "The Ana Ruiz Quartet"), uploads naming the artist or album.
- Version: typed on both sides; the wanted version is Live when the title or album says
  "live at/in" or ends in "Live" (not an album titled "Live Wire …").
- Length weighs more than the album (0.25 vs 0.05), within 3 s is full marks, nothing at 10 s;
  `sure()` needs the length to agree within 3 s.
- The fallback: when no song row is sure, the videos page is asked too.

**The 95 % target is not reached overall (92.2 %).** On songs that YouTube Music has, the ranker
is at 99.8 % top-1 with no confident-wrong pick. What is left is coverage, not ranking:
- **B2's Bandcamp and SoundCloud** are where many of the absent soundtrack albums live;
- **artist aliases** (MusicBrainz `artist_alias`, romanised names) for the alias misses;
- **a second query** without the album-less artist (e.g. "title album") for soundtrack tracks.
These are recorded in GAPS (G-170, G-171).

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
2. **Is a fan upload ever "sure"?** Today a video row whose title names the artist or album, with
   the same title and length, can be played without asking (12 of the 500 songs were found only
   that way). Recommended: keep it sure, since the audio is the same recording, but show "upload" on the row.
   Alternative: never auto-accept a video row; ask.
3. **Pre-resolve more than the top hit?** The design said the top 3. Recommended: keep 1 until
   the quality work shows how often the top hit is the one played (each resolve is three requests
   to YouTube, and bot checks are the risk).

_Written in session-014 — 2026-12-11._
_Updated in session-014 — 2026-12-11 (search-quality results)._

<a id="owner-feedback"></a>
## Owner feedback on the misses (2026-12-11, session 014): what changed

1. **Length tolerance proportional to length** (`MatchProfile::length_tolerance_ms`): owning
   max(3 s, 1 %), streaming max(6 s, 2.5 %). Why these: of the 470 sampled songs with a row right
   on title, artist and version, 461 are within 3 s (rounding); the next ones sit at 0.9–3.1 %
   of their length (remasters, edits), then a gap to 6 % and over 20 % (other versions). The
   length share is full within the tolerance and falls to 0 at three tolerances (at least 10 s);
   a conflict is beyond max(30 s, 5 %).
2. **Two profiles, typed:** `MatchProfile::{Stream, Own}`; `StreamScore::sure(profile)` and
   `total_for(profile)`. Ranking uses the owning curve; downloads and library matches keep
   `Own`. A fan upload passes the same strict rule in each profile.
3. **One alias evidence book** (`stream_match::Aliases`): pairs of names with a relation (`Same`,
   or `BandMember`, capped at 0.9) and the source that vouches for them (`AliasSource`:
   MusicBrainz, Catalogue, Library, Listens, ListenBrainz; YouTube was removed in session 016,
   see below). The scorer weighs the
   relation, never the source; `sources()` explains a pick. Offline: the library's tags and MB
   data, the listen history, the ListenBrainz mapping once fetched, the catalogue once imported.
   Online: the MusicBrainz API (channel names: never, owner, session 016). Feeding it
   from the store and the catalogue in chorusd is B5 work (G-170). The eval fills it from the
   history's MBIDs through `docs/scripts/search-eval-aliases.py` (MusicBrainz at ≤ 1 req/s).
4. **A different album is weak negative evidence only** (5 % weight, never a veto); test
   `a_different_album_never_vetoes_a_sure_match`.
5. **Eval labels:** 19 songs the owner first heard as YouTube videos (two compilations, a fan
   album, a sessions video) are labelled (private `labels.json`); for them a video row with the
   right title and length is correct whoever uploaded it.

**Re-measured** (500 songs, labels applied, before the alias book; `search_eval --profile`):

| Profile | chorus top-1 | top-3 | top-1 where a right row exists | sure and right | confident-wrong | YouTube Music's order top-1 |
|---|---:|---:|---:|---:|---:|---:|
| Stream | **93.4 %** | 93.6 % | 99.8 % | 93.2 % | **0** | 89.4 % |
| Own | **92.2 %** | 92.6 % | 99.6 % | 92.2 % | **0** | 88.6 % |

Of the 19 labelled songs, 13 still have no right row: most video titles carry the game and a
track number around the title ("Dual Destinies OST: 1-11 <title>", "<title> - <game> OST"), or
the upload is a different length (an extended or live take). Left: strip a leading "OST:"
numbering and a trailing game name as decorations, and the alias run's numbers (the MusicBrainz
gathering was still running at the checkpoint, slowed by 503s).

<a id="answers"></a>
## The owner's answers (2026-12-11, session 015 on main)

1. **deno first, QuickJS as the fallback.** `CHORUS_EXTRACT_JS` defaults to `deno,quickjs`; the
   image ships deno 2.9.9 (from its release zip, digest-checked) beside `qjs`.
2. **Fan uploads may play without asking, marked "upload", with no false positives.**
   `StreamScore::sure()` holds a video row to the strict match: `exact` (same title and artist by
   the strict rules, no edit distance) and a known length within 3 s; `fan_upload` marks a match
   whose artist is only named in the video title. Re-measured: top-1 still 92.2 %, all 461
   correct top-1 picks sure, 0 confident-wrong. Tests: `an_exact_fan_upload_is_sure_and_marked`,
   `a_fan_upload_is_never_sure_on_a_weak_match`,
   `an_official_video_by_the_credited_artist_is_not_a_fan_upload`.
3. Pre-resolve stays on, top hit only. 4. The DB holds the update state only. 5. DNS: the owner's.

_Updated in session-014 — 2026-12-11 (the owner's answers applied)._
_Updated in session-014 — 2026-12-11 (owner feedback on the misses: profiles, proportional length, aliases, labels)._

<a id="session-016"></a>
## Session 016 (2026-12-11): the owner's three answers, wrappers, MusicBrainz aliases

**The answers** (asked in §Owner feedback's follow-up): (1) a video-sourced song from any
uploader plays without asking, and is kept as a file only when the user confirms that one match;
(2) the length tolerances stay; (3) YouTube channel names never feed the alias book. Built as
`SongOrigin`, `ArtistBasis`, `Pick::{Take, Confirm, Ask}`, `OwnPermit` + `UserConfirmation`, and
the removal of `AliasSource::YouTube` (DISCOVERY.md §10, §21).

**Wrappers.** Read by hand, the labelled misses had three shapes (names changed in the tests):
"<work> OST: 1-11 <title>", "<work> OST - 2-18 - <title>", a bare "30 <title>", and on the wanted
side "<title> (<game title>)". Each is a shape rule in `stream_match` (`without_wrapper`:
a head ending in a soundtrack marker word, then a disc-track or track number with its separator;
`without_source_group`: a trailing group of two or more words with no number). They add forms to
compare, never remove one, and the numbers rule still holds ("99 Balloons" keeps its number, a
year or "(Part 2)" keeps its group). Test: `soundtrack_wrappers_and_source_groups_are_decorations`.

**MusicBrainz aliases.** `search-eval-aliases.py` re-run with Retry-After and backoff (MusicBrainz
answered 503 from its *global* zone, the whole server busy, not our rate) and a generic client
name: 277 artists, 263 with aliases or relations; 198 ids fetched, 187 cached, 96 retries, none
given up.

**Re-measured** (500 songs, the 19 labels; the eval passes the labels to the ranker as
`SongOrigin::Video` through the `MatchKnowledge` port):

| Profile | aliases | chorus top-1 | top-3 | sure and right | confirm first (right) | confident-wrong | absent |
|---|---|---:|---:|---:|---:|---:|---:|
| Stream | none | 94.4 % | 94.4 % | 94.4 % | – | 0 | 28 |
| Stream | MusicBrainz | **94.6 %** | 94.6 % | 94.6 % | – | 0 | 27 |
| Own | none | 93.0 % | 93.4 % | 92.2 % | 4 | 0 | 33 |
| Own | MusicBrainz | **93.2 %** | 93.6 % | 92.4 % | 4 | 0 | 32 |

Before (same captures, same labels): Stream 93.4 / 93.6 %, Own 92.2 / 92.4 %. Five songs moved
from absent or wrong to right (three soundtrack rips, one bare track number, one video-origin
pick); every change was checked by hand against the captured rows. The aliases add 0.2 points:
the sample's alias-only misses are few. **The target (> 95 %) is still missed by 0.4 points
(stream)**; what is left is coverage: 27 songs with no right row on YouTube Music's pages (fan
arrangements of game music, lengths several seconds off every row, translated titles). The next
measurement should capture B2's SoundCloud and Bandcamp rows too.

_Updated in session-016 — 2026-12-11 (the owner's three answers, wrappers, MusicBrainz aliases, re-measured)._
