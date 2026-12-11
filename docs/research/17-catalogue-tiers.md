# 17 — The catalogue tiers measured: popularity ≥ 1 vs ≥ 10 (G-172)

The question (owner, 2026-12-11): run the one-off catalogue preparation on the home server for
**both** tiers, popularity ≥ 1 and ≥ 10, and compare rows, file size, build time and how many of
the library's ISRCs each tier covers. Then (same day, mid-run): "we want Spotify for metadata and
discovery" — keep the extra metadata too (audio features, track info, artist–album links, images),
"all in different datasets, in the most effective compressed and fast way to access them".

Design: [DISCOVERY §8](../design/DISCOVERY.md) · dataset and remote-query measurement:
[research/13 §6](13-discovery.md) · script: `docs/scripts/catalogue-prepare.py` · tests:
`docs/scripts/test_catalogue_prepare.py`, `crates/chorus-domain/tests/it/name_key_fixture.rs`.

## Contents
1. [Setup](#1-setup)
2. [The two tiers](#2-the-two-tiers)
3. [Library coverage and lookup speed](#3-library-coverage-and-lookup-speed)
4. [The extras](#4-the-extras)
5. [The library songs the ≥ 1 tier missed, and the rescue](#5-the-library-songs-the--1-tier-missed-and-the-rescue)
6. [Schema 2: the smaller encodings, and the rebuild](#6-schema-2-the-smaller-encodings-and-the-rebuild)
7. [Fast text search](#7-fast-text-search)
8. [The name-key port](#8-the-name-key-port)
9. [Recommendation](#9-recommendation)
10. [Failure modes seen and handled](#10-failure-modes-seen-and-handled)
11. [Open questions](#11-open-questions)

## 1. Setup
- **Machine:** the home server (4 cores, 15 GB RAM, NixOS). Work area on its SSD data disk (137 GB
  free at the start; the system disk had 19 GB, too little for both tiers). Nothing installed
  system-wide: a Python venv (duckdb 2.0.1, pyarrow 26, regex 2026.12.10) with `libstdc++` taken
  from the Nix store through `LD_LIBRARY_PATH` (the PyPI wheels expect it at a standard path,
  NixOS has none). Python 3.13, Unicode 15.1.
- **Source:** the Hugging Face mirror `alpha31476/spotify-metadata-parquet`, pinned to revision
  `4c86e30f0be01ded0983887a883dd585df671152`.
- **Politeness and priority:** 3 parts in flight, DuckDB's own HTTP retries plus a per-part retry
  with exponential backoff, `nice -n 19 ionice -c3`, run detached (`setsid nohup`).
- **The two runs were independent** (each its own staging file and full download), one after the
  other, so the times compare fairly. Both used the same script version (1.0.0).
- **What is read:** only the needed column chunks (DuckDB range requests); rows outside the tier
  are dropped in memory, so the disk holds only the staging DuckDB file and the result.

## 2. The two tiers

| | popularity ≥ 10 | popularity ≥ 1 | ratio |
|---|---:|---:|---:|
| tracks | 12,447,764 | 45,216,197 | 3.6× |
| albums | 5,406,892 | 15,413,506 | 2.9× |
| artists (credited on the tier's tracks) | 1,748,325 | 5,142,039 | 2.9× |
| track–artist credits | 17,491,280 | 64,430,343 | 3.7× |
| artist–genre rows | 940,409 | 1,721,209 | 1.8× |
| tracks without an ISRC | 1,236 (0.01 %) | 4,508 (0.01 %) | |
| ranking parts read (boundary part) | 0–47 (47) | 0–172 (172) | |
| **catalogue.db size** | **4.26 GB** | **14.68 GB** | 3.4× |
| staging DuckDB (deletable after the build) | 1.93 GB | 5.83 GB | |
| download (machine-wide receive counter) | ≈ 12.1 GB | ≈ 12.6 GB | ≈ 1× |
| download time (all stages) | 25.0 min | 25.4 min | |
| SQLite build time | 7.1 min | 27.7 min | 3.9× |
| **total wall time** | **32.4 min** | **53.1 min** | 1.6× |

- **Snapshot:** `fetched_at` runs 2025-03-13 → 2025-11-13 in both tiers, hence the file names
  `catalogue-2025-11-pop10.db` and `catalogue-2025-11-pop1.db`.
- **Consistency checks** (stored in each file's `meta`): every ranked track was found in `tracks`,
  no track of the `tracks` table reaches the tier without being ranked (the two tables agree on
  popularity), every track has its album and at least one credited artist. So the ranking is a
  trustworthy definition of the tier.
- **The tier counts equal research/13's** exactly (12,447,764 and 45,216,197).
- **Download per stage** (GB, ≥ 10 / ≥ 1): ranking ≈ 0.2 / ≈ 0.7; tracks 7.05 / 7.14 (all 977
  parts, 10 of 14 columns; the Spotify id column is two thirds of it); albums 2.50 / 2.65 (all 224
  parts hold needed albums); credits 1.89 / 1.60 (all 1,328 parts); artists 0.46 / 0.46; genres
  0.01. Both tiers download about the same because the tier is spread over every tracks,
  albums and credits part: only the ranking head grows with the tier. (Credits differ by 0.3 GB
  in the wrong direction: the counter is machine-wide, so other traffic on the server counts too.)
- **Throughput:** ≈ 9.5 MB/s sustained over 3 streams; ≈ 1.3–1.5 tracks parts per second. Three
  parts in each run stalled ≈ 70–80 s once (a slow CDN response) and then completed; no part
  needed a retry.
- **Where the bytes go** (≥ 10, `dbstat`): `track` 1.26 GB, `album` 0.68, `track_by_sp_id` 0.40,
  `track_artist` 0.28, `track_by_isrc` 0.27, FTS data 0.26 + docsize 0.15, `track_artist_by_artist`
  0.25, `album_by_sp_id` 0.17, `track_by_album` 0.17, `album_by_upc` 0.12, `artist` 0.11, the rest
  < 0.1. ≥ 1: `track` 4.73, `album` 1.93, `track_by_sp_id` 1.45, `track_artist` 1.04,
  `track_by_isrc` 1.00, FTS data 0.95 + docsize 0.55, `track_artist_by_artist` 0.91,
  `track_by_album` 0.62, `album_by_sp_id` 0.49, `album_by_upc` 0.34, `artist` 0.32, the rest < 0.2.
  So ≈ 340 B per track all-in, above research/13's 250 B estimate: the albums, the FTS index
  and the Spotify-id indexes cost more than estimated (hence 14.7 GB for ≥ 1, not 11).

## 3. Library coverage and lookup speed

**ISRC coverage of the owner's library** (the 2,078 distinct ISRCs of the local dev database
scanned from the owner's music folder, read-only):

| | ≥ 10 | ≥ 1 |
|---|---:|---:|
| ISRCs found | **2,020 (97.2 %)** | **2,053 (98.8 %)** |
| not found | 58 | 25 |

Going from ≥ 10 to ≥ 1 adds 33 of the library's recordings (1.6 points) for 3.4× the disk.

**Lookups** (300 random library recordings; the file cold, read on the server while the extras
download ran in parallel, so these are pessimistic):

| Lookup | ≥ 10 p50 / p95 | ≥ 1 p50 / p95 |
|---|---:|---:|
| by ISRC | 2.5 / 15.7 ms | 0.7 / 10.9 ms |
| by Spotify id | 0.14 / 3.2 ms | 2.1 / 4.0 ms |
| by UPC + the album's track list | 2.7 / 6.8 ms | 5.0 / 12.4 ms |
| FTS5 candidates (title AND main artist, ≤ 200, bm25 order) | 28.7 / 221 ms | 94 / 788 ms |

- Index seeks are cold-cache disk reads here (the design's "< 1 ms" is a warm number); fine for a
  background linking pass either way.
- **The FTS candidate step misses the 30 ms p95 budget** (DISCOVERY §8) with `ORDER BY rank` on
  common words ("love", "the"): bm25 ranks every match. The candidates themselves are good: the
  library recording's own track (same ISRC) is among the candidates for 221/227 (≥ 10) and
  224/227 (≥ 1); median 2 candidates; 36 / 32 queries return none (titles with extra decorations
  or a different main artist). Fixing the ranking cost is B6 work in `chorus-catalogue` (ideas:
  drop `ORDER BY rank` and rerank the ≤ 200 in Rust; `LIMIT` before ranking; a phrase or prefix
  query first, the bag of words only as a fallback; measure warm) [G-173].

## 4. The extras
Downloaded once against the ≥ 1 staging (`--extras --extras-tiers 1,10`), each written as its own
SQLite file next to the catalogue, keyed by the catalogue's rowids. SQLite rather than Parquet
because every use is a keyed seek and chorus already links SQLite (Parquet compresses ≈ 2× better
but has the slow single lookups this whole exercise moved away from); DuckDB can attach the files
for bulk scans. Compactness comes from encoding:

| File | Contents | Encoding |
|---|---|---|
| `…-features.db` | the 12 audio features per track (danceability, energy, speechiness, acousticness, instrumentalness, liveness, valence, loudness, tempo, key, mode, time signature) | unit-interval features as integers in billionths, loudness and tempo in millionths: exact for the dataset's 3-significant-digit values (checked per run: `inexact_values` in meta), 1–4 bytes each instead of 8 for a REAL; `track INTEGER PRIMARY KEY` (no separate index) |
| `…-trackinfo.db` | languages of performance (`en`, `en,es`; `zxx` = no words), has-lyrics, original title, version title; credited roles (main / featured …) per track | role names in a dictionary table; artists as catalogue rowids, the Spotify id only for artists outside the catalogue |
| `…-artist-albums.db` | who appears on each of the tier's albums, incl. "appears on" and implicit credits: the artist graph's album edges | `WITHOUT ROWID`, both directions indexed |
| `…-images.db` | album and artist image URLs (Spotify CDN) | a URL is `https://i.scdn.co/image/` + 16 hex "head" (family + size) + 24 hex picture id; a picture is one row: 12-byte id + a bitmask over a learned head dictionary; other hex URLs as 20 raw bytes; anything else verbatim. Every URL is rebuilt and compared at build time |

**Measured** (the first extras run, schema-1 script, 2026-12-11; one download for both tiers):

| Dataset | download (parts / time / GB) | ≥ 1 rows | ≥ 1 file | ≥ 10 rows | ≥ 10 file |
|---|---|---:|---:|---:|---:|
| audio features | 976 / 30 min / 9.59 | 45,059,660 (99.65 % of tracks) | 2.57 GB | 12,382,652 | 0.70 GB |
| track info + roles | 3,906 / 90 min / 7.11 | 44,921,365 + 19,546,309 roles | 1.42 GB | 12,395,011 + 4,323,970 | 0.34 GB |
| artist–album edges | 427 / 2.7 min / 0.70 | 32,761,574 | 1.00 GB | 12,041,762 | 0.37 GB |
| images (album + artist) | 774 / 8.1 min / 1.90 | 57,800,750 URLs = 19,383,478 pictures + 102,069 raw + 18 verbatim | 0.55 GB | 20,544,307 URLs | 0.20 GB |
| **total** | **≈ 19.3 GB, 2.2 h** | | **5.54 GB** | | **1.61 GB** |

- `inexact_values` 0 in both tiers: every feature value sits on the integer grid.
- Images: 57.8M URLs fit in 0.55 GB (≈ 10 B per URL) because the 3 sizes of a picture share one
  12-byte id and a bitmask over 12 learned heads.
- Afterwards the extras are merged into each tier's catalogue (owner: "merge everything into the
  same db"); the schema-2 rebuild (§6) redid this with the rescued tracks included.

## 5. The library songs the ≥ 1 tier missed, and the rescue
The owner asked which library songs the ≥ 1 tier misses, what their popularity is, and why —
answered from the Spotify dataset itself (a scan of the ISRC column of all 977 tracks parts, then
the ranking rows of the hits), not from MusicBrainz.

| Songs | Count | In the dataset? | Why missing |
|---|---:|---|---|
| Wet Leg, *moisturizer* | 9 | yes, popularity 0 | scraped 2025-07-10, released 2025-07-11: no plays yet when fetched (artist popularity 58) |
| Angine de Poitrine | 6 | no | released 2025-11-28 → 2026-04, after the snapshot |
| King Crimson, *In the Court…* (1999 remaster ISRCs `GBCTX99…`) | 5 | no | Spotify only carries the 2014 remix (`GBCTX14…`, popularity 49–58) |
| Jethro Tull, *Thick as a Brick* parts 1–2 (`GBAYK12…`) | 2 | no | part 1 exists as `GBAYK9700043` (popularity 2) on a compilation; part 2 not found |
| Silver Mt. Zion, a 5.5 s interlude | 1 | yes, popularity 0 | old, short, unplayed |
| Camel "Echoes" (French reissue `FR6V…`) | 1 | yes, popularity 0 | the reissue is unplayed; the UK original (`GBF077820290`) has popularity 29 |
| Adriian "Opening Inazuma Eleven" | 1 | yes, popularity 0 | a re-upload; another upload has popularity 37 |

**The rescue** (owner: "keep popularity-0 tracks released during the scrape window (March 2025 on)
by artists with popularity >= 20"). Estimated from 40 sampled ranking parts before building it:

| Rule for popularity-0 tracks | extra tracks (estimate) |
|---|---:|
| artist popularity ≥ 20 | ≈ 61.7M |
| artist popularity ≥ 40 | ≈ 32.1M |
| **released ≥ 2025-03 and artist popularity ≥ 20 (chosen)** | ≈ 2.76M |
| released ≥ 2025-03 and artist popularity ≥ 40 | ≈ 1.25M |

As built (DISCOVERY §8):
- The ranking orders the popularity-0 rows by release date, so the rows inside the window sit in
  the last parts. The script does not rely on that order: it reads each part's **Parquet footer
  statistics** (popularity min/max, release-date max) and reads only the parts that can hold
  matching rows: **68 of the 805** parts past the tier, 0.30 GB in 26 s (the footer scan itself:
  805 parts in 310 s).
- The artist popularity is the highest among the track's credited artists, parsed from the
  ranking's `"Name (pop),Name (pop)"` text (only a `(digits)` that ends an entry counts, since
  names contain commas and brackets).
- **2,185,573 tracks rescued** (the estimate was 2.76M), all found in the tracks table. Fetching
  their rows, albums, credits, artists (33,990 new) and genres re-read every tracks, albums and
  credits part: 22 min, ≈ 17 GB on the machine-wide counter (tracks ≈ 10, albums 3.5, credits 2.6,
  artists 0.5).
- Only the ≥ 1 tier (owner); ≥ 10 stays the light option.
- The extras for the rescued tracks come from a second extras round that covers only what joined
  the tier after the extras were staged (audio features exist for ≈ 99.8 % of 2025 releases:
  123,323 of 123,544 sampled for 2025-03 → 06, so the round is worth its 17 GB).

**The same song under another ISRC.** Linking by ISRC can't find the King Crimson, Jethro Tull,
Camel and Adriian cases. A text fallback (same artist name key, within 5 s, judged by the owner's
remaster rule: different ISRCs merge only with a remaster word in a song or album title,
otherwise review) gives on these 25: **5 linked** (4 King Crimson through "Expanded & Remastered"
album titles; Camel through a "Remastered 1989" copy), **2 to review** (Jethro Tull: 4 s apart on
a compilation without a remaster word; the Adriian re-upload), 18 without a candidate. This rule
is interim: matching belongs to the future metadata-lookup API (owner, 2026-12-11); the cases and
the band-member-credit problem they showed are handed over in [CATALOGUE.md §8](../design/CATALOGUE.md).

## 6. Schema 2: the smaller encodings, and the rebuild
The owner ruled out filesystem compression ("dont do the zsdt on btrfs do the smaller
encodings"), so schema 2 shrinks the values themselves (CATALOGUE.md §3): Spotify ids as 16-byte
blobs, ISRCs as base-36 integers, UPCs and dates as integers, type/label/genre as dictionary
codes, FTS without its per-row size table. Every encoded column keeps odd values verbatim, counted.

| | ≥ 10 v1 | ≥ 10 v2 | ≥ 1 v1 | ≥ 1 v2 (+ rescue) |
|---|---:|---:|---:|---:|
| tracks | 12,447,764 | 12,447,764 | 45,216,197 | **47,401,770** (2,185,573 rescued) |
| catalogue file, before the extras | 4.26 GB | **3.65 GB** (−14 %) | 14.68 GB | **13.24 GB** (−10 % with 4.8 % more tracks) |
| build time | 7.1 min | 9.6 min | 27.7 min | 38.7 min |
| library ISRC coverage | 97.2 % | 97.2 % | 98.8 % | **99.2 %** (2,062 of 2,078: + Wet Leg's 9) |
| **final file, extras merged** | — | **5.20 GB** | — | **18.80 GB** |
| albums / artists / credits | | 5,406,892 / 1,748,325 / 17,491,280 | | 15,753,748 / 5,176,029 / 68,258,825 |
| features / track info / roles | | 12,382,652 / 12,395,011 / 4,323,970 | | 47,223,258 / 46,051,860 / 20,106,731 |
| artist–album edges / pictures | | 12,041,762 / 6,883,569 | | 33,722,318 / 19,741,772 (58,872,557 URLs) |

- Where the ≥ 10 bytes went (`dbstat`, GB, v1 → v2): `track` 1.26 → 1.13, `album` 0.68 → 0.47,
  `track_by_sp_id` 0.40 → 0.32, `track_by_isrc` 0.27 → 0.22, `album_by_sp_id` 0.17 → 0.14,
  `album_by_upc` 0.12 → 0.09, FTS docsize 0.15 → 0 (`columnsize=0`); `album_by_label` +0.07 (new).
  What is left is mostly text the lookups need (`name`, `name_key`) and the indexes.
- Checks (≥ 10): every consistency check 0; `verbatim_track_isrc` = 13,492 (ISRCs with dashes or
  the wrong length, kept as text), `verbatim_album_upc` = 322; no other verbatim values.
- The rescue's extras round (the extras were staged before the rescue): 2,185,573 tracks, 340,242
  albums, 33,990 artists to cover; features 12 min (≈ 9.0 GB), track info 33 min (≈ 6.1 GB),
  artist–album 2 min, images 6 min: 53 min, ≈ 17.8 GB. Features afterwards: 47,223,258 rows
  (99.6 % of the ≥ 1 tracks), 0 values off the integer grid; track info 46,051,860 rows.
- The whole ≥ 1 run (rescue + build + rescue extras + writing and merging both tiers' extras):
  8,892 s (2 h 28 min). The final checks (`PRAGMA quick_check`, every `check_*`, row counts,
  `meta.extras`, `features.inexact_values`) pass on both files.
- Cleanup (owner-approved after the checks and the bench): the schema-1 files (25 GB) and both
  staging DuckDB files (16 + 1.8 GB) were deleted; the SSD went from 71 to 112 GB free. Only the
  two catalogues and the cached manifest remain in the work dir. A rebuild therefore starts from
  the download again (≈ 4 h for ≥ 1 with the extras).

## 7. Fast text search
The design's 30 ms p95 budget for a text lookup was missed by the first FTS query (§3). The
owner's direction: build the dataset and the fast way to search it; matching rules come later.
`docs/scripts/catalogue-bench.py` compares candidate strategies on the final files (300 library
recordings; pass 1 cold-ish, pass 2 warm; p50 / p95):

| Strategy | ≥ 10 pass 1 | ≥ 10 warm | ≥ 1 pass 1 | ≥ 1 warm | recall ≥ 10 / ≥ 1 |
|---|---:|---:|---:|---:|---:|
| ISRC seek | 7.0 / 41 ms | 0.02 / 0.04 ms | 0.69 / 4.9 ms | 0.02 / 0.09 ms | |
| Spotify-id seek | 5.1 / 13 ms | 0.01 / 0.01 ms | 0.27 / 0.70 ms | 0.01 / 0.02 ms | |
| UPC + track list | 11 / 22 ms | 0.02 / 0.03 ms | 0.87 / 1.5 ms | 0.02 / 0.03 ms | |
| `fts_rank` (bm25 over all matches) | 21 / 228 ms (max 4.2 s) | 4.9 / 52 ms | 39 / 299 ms (max 1.0 s) | 18 / 195 ms | 221/222 · 224/225 |
| `fts_plain` (no `ORDER BY rank`) | 0.46 / 5.4 ms | 0.46 / 5.1 ms | 1.0 / 17 ms | 0.99 / 17 ms | same |
| **`artist_first`** | 1.7 / 24 ms | **0.31 / 0.73 ms** | 2.6 / 64 ms | **0.49 / 2.4 ms** | same |
| `combined` (artist first, FTS for unknown/huge artists) | 0.31 / 0.82 ms | 0.31 / 0.75 ms | 0.50 / 2.4 ms | 0.49 / 2.4 ms | same |

- Pass 1 is "cold-ish": the strategies run in order within one process, so later ones find
  pages the earlier ones loaded (`combined` after `artist_first`); the ≥ 10 pass-1 seeks ran
  while the ≥ 1 file's pages filled the cache. The first, truly cold run on ≥ 10 (while the ≥ 1
  build was running) gave `artist_first` 1.3 / 49 ms and `fts_rank` 59 / 850 ms with a 20 s max.
- **Every strategy finds the same candidates** (median 2; the recording's own track for 221/222
  and 224/225); only the cost differs. bm25 over every match is the whole problem: a common
  word makes it score thousands of rows.
- **Recommendation** (CATALOGUE.md §6): artist first through `artist_by_name_key` →
  `track_artist_by_artist`, FTS without rank for unknown or huge artists, ranking of the ≤ 200
  candidates by the caller. Warm p95 is 0.75 ms (≥ 10) and 2.4 ms (≥ 1), an order of magnitude
  inside the budget; no new index is needed.
- The 28 (≥ 1) / 36 (≥ 10) queries with no candidate in any strategy differ in title or artist
  between the tags and Spotify: a matching question for the future metadata-lookup API.

## 8. The name-key port
- The Python port of `chorus_domain::key` matched the Rust keys on the shared 220-string fixture
  (`crates/chorus-domain/tests/fixtures/name-keys.jsonl`: the owner's library tags, Spotify names
  in many scripts, every edge case of `key.rs`'s unit tests incl. Georgian Mtavruli, Cherokee,
  orphan marks, a Devanagari vowel sign starting a word) and on a one-off differential run over
  **67,953 real names** (library tags + a 40k-row Spotify sample), under both Unicode 16 (Python
  3.14, laptop) and Unicode 15.1 (Python 3.13, server).
- How it stays exact: apostrophes deleted first (they never touch the word or dot state in
  `key.rs`), then one tokenizer regex with the same Unicode properties Rust uses
  (`\p{Alphabetic}`/`\p{N}` for `char::is_alphanumeric`, `\p{M}` for `is_combining_mark`, via the
  `regex` module), then the same initial-merging and article rules.
- Speed: ≈ 5 µs per key; the ≥ 1 build computes 65.8M keys in a 4-process pool (tracks 420 s
  including the SQLite inserts).

## 9. Recommendation
**Import popularity ≥ 1 on the home server; keep ≥ 10 as the light option for small machines.**
- For the library's own linking the tiers are nearly equal: ≥ 10 already finds **97.2 %** of the
  library's ISRCs, ≥ 1 adds 1.6 points (33 recordings) for **3.4× the disk** (4.3 → 14.7 GB).
- But the owner's purpose is **metadata and discovery** ("charts are terrible, we need real ways
  of discovering music"). The 32.8M tracks that ≥ 1 adds (popularity 1–9) are exactly the long
  tail that charts never show: obscure scrobbles to match (listened-not-owned), holes in small
  labels' albums, captured links to little-known tracks, and the tail of the artist graph and the
  audio-feature space that "more like this" should reach into. A ≥ 10 catalogue would quietly
  bias discovery towards the already-popular.
- The cost is affordable on the home server (18.8 GB with every extra merged and the new
  releases rescued; 112 GB free on its SSD afterwards) and the build is a one-off. The real cost is the slower text-candidate step (§3), which is B6
  work either way.
- Keep ≥ 10 as a supported option (`--min-popularity 10`) for installs with little disk: it is
  the same schema, 4.3 GB, and fine for library linking.
- Decide with data: DISCOVERY §17's real-data test (listened-not-owned over the owner's
  ListenBrainz history) can run against both files; if ≥ 1 does not find meaningfully more, fall
  back to ≥ 10.

## 10. Failure modes seen and handled
- PyPI wheels on NixOS need `libstdc++.so.6` → taken from the Nix store per run, nothing installed.
- A part stalling for ≈ 75 s (CDN) → the other workers kept going; no retry needed. A failed part
  rolls back its transaction and retries with backoff (2–64 s).
- A tier's staging reused with another `--parts` limit → refused (derived sets would be partial).
- Test data off the integer grid (float artefacts like 0.00030750000000000005) → the features
  writer counts such values in `inexact_values`; the real data's 3-significant-digit values fit.

## 11. Open questions
- Which tier chorus imports by default (recommendation above) [G-172].
- The FTS candidate step's speed (§3) [G-173].
- ~~Whether to delete the staging files~~: deleted with the schema-1 files after the checks
  (owner, 2026-12-11).
- Matching (band-member credits, ISRC fallbacks, title decorations) is the future
  metadata-lookup API's (owner, 2026-12-11); the cases are handed over in CATALOGUE.md §8.

_Written in session-013 — 2026-12-11 (both tiers built and measured on the home server; the extras)._
_Updated in session-013 — 2026-12-11 (schema 2 rebuild, the rescue, final files verified, search strategies benched, cleanup)._
