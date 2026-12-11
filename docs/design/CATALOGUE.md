# The catalogue file: format and search (reference for the lookup layer)

What `docs/scripts/catalogue-prepare.py` writes, how to decode every column, and how to search it
fast, with the measured cost of each lookup. Written for whoever builds the reader on top of it:
`chorus-catalogue` [G-173], and later the general metadata-lookup API (owner, 2026-12-11: one API
over MusicBrainz, the Spotify catalogue and other sources, with its own rules for what counts as a
match). **This file is the dataset and its fast access paths; it decides no matches.**

Design and the why: [DISCOVERY §8](DISCOVERY.md) · measurements and the tier choice:
[research/17](../research/17-catalogue-tiers.md) · the scripts: `docs/scripts/catalogue-prepare.py`
(build), `catalogue-bench.py` (lookup latency), `catalogue-link-cases.py` (fallback fixture).

## Contents
1. [The files](#1-the-files)
2. [Core tables](#2-core-tables)
3. [Encodings and how to decode them](#3-encodings-and-how-to-decode-them)
4. [The merged extras](#4-the-merged-extras)
5. [meta](#5-meta)
6. [Search: the access paths and their cost](#6-search-the-access-paths-and-their-cost)
7. [What the rows mean (caveats for a matcher)](#7-what-the-rows-mean-caveats-for-a-matcher)
8. [Notes for the future metadata-lookup API](#8-notes-for-the-future-metadata-lookup-api)

## 1. The files
- One SQLite file per tier: `catalogue-<snapshot-month>-pop<N>.db` (`2025-11`, tiers 1 and 10).
  Schema version 2 (`meta.schema_version`). Opened **read-only**; nothing in it is ever updated in
  place: a new snapshot or rule means a new file.
- The **≥ 1 tier** also holds the *rescued* tracks: popularity 0, album released from the scrape's
  first month (2025-03) on, a credited artist with popularity ≥ 20 (owner's rule; DISCOVERY §8).
  The ≥ 10 tier does not (owner: rescue in ≥ 1 only).
- The extras (audio features, track info and roles, artist–album edges, images) are merged into
  the same file (§4).
- Keys everywhere are the **dataset's SQLite rowids** (`track.rowid`, `album.rowid`,
  `artist.rowid`): stable inside one snapshot, meaningless across snapshots. Anything stored
  outside the file (chorus's `catalogue_link`) must store the **Spotify id** as the durable key
  and the rowid only as a cache.

## 2. Core tables

| Table | Columns | Indexes |
|---|---|---|
| `track` | `rowid`, `sp_id`, `isrc`, `name`, `name_key`, `duration_ms`, `album`, `disc`, `number`, `popularity`, `explicit` | `track_by_isrc(isrc)`, `track_by_sp_id(sp_id)` unique, `track_by_album(album)` |
| `album` | `rowid`, `sp_id`, `upc`, `name`, `name_key`, `type` → `album_type.code`, `release_date`, `date_precision`, `total_tracks`, `label` → `label.code`, `popularity` | `album_by_upc(upc)`, `album_by_sp_id(sp_id)` unique, `album_by_label(label)` |
| `artist` | `rowid`, `sp_id`, `name`, `name_key`, `popularity`, `followers` | `artist_by_sp_id` unique, `artist_by_name_key(name_key)` |
| `track_artist` | `track`, `artist`, `position` (0 = main; the dataset's order) | PK `(track, position)`, `track_artist_by_artist(artist)` |
| `artist_genre` | `artist`, `genre` → `genre.code` | PK `(artist, genre)`, `artist_genre_by_genre(genre)` |
| `album_type`, `label`, `genre` | `code`, `name` | `name` unique |
| `track_fts` | FTS5, contentless (rowid = track rowid): `title` = `track.name_key`, `artist` = the main artist's `name_key`; `detail=column`, `columnsize=0`, `unicode61 remove_diacritics 2` | — |

- `name`: the ranking table's track name (the dataset's display name, e.g. `Come Together -
  Remastered 2009`); `album.name`, `artist.name` as Spotify shows them.
- `name_key`: `chorus_domain::key::NameKey` (`text` for tracks and albums, `artist` for artists),
  computed by the Python port that is checked against the Rust keys at every build
  (`crates/chorus-domain/tests/fixtures/name-keys.jsonl`). **A reader must compute query keys with
  the same `NameKey`**: that is what makes `artist_by_name_key` an exact lookup.
- `popularity`: Spotify's 0–100 for the track (the ranking's), album and artist; 0 for a rescued
  track.
- `duration_ms`, `disc`, `number`, `total_tracks`, `followers`, `explicit` (0/1): as in the dataset.

## 3. Encodings and how to decode them
Every encoded column keeps values of another shape **verbatim as TEXT** (SQLite column type
`ANY`/no affinity), counted in `meta.check_verbatim_*`. A reader checks the SQLite type first.

| Column | Stored | Decode | Encode a query value |
|---|---|---|---|
| `sp_id` (track, album, artist) | BLOB, 16 bytes | big-endian integer → base62 with alphabet `0-9a-zA-Z`, left-padded with `0` to 22 chars | the reverse; a non-22-char id: query the TEXT as is |
| `track.isrc` | INTEGER | base-36 (`0-9A-Z`), left-padded with `0` to 12 chars | **upper-case** first (the dataset mixes cases), then base-36; not 12 alphanumerics → TEXT (13,492 such values in ≥ 10: ISRCs with dashes or the wrong length) |
| `album.upc` | INTEGER | decimal string without its leading `1` (`10094…` → `0094…`) | `int('1' + digits)` for 1–17 digits, else TEXT |
| `album.release_date` | INTEGER `YYYYMMDD` | `date_precision` 0 → `YYYY`, 1 → `YYYY-MM`, 2 → `YYYY-MM-DD`; month/day `00` when unknown | ranges compare as integers (`≥ 20250300` = March 2025 on) |
| `album.type`, `album.label`, `artist_genre.genre` | INTEGER code | join the dictionary table | look the name up in the dictionary once |

The exact rules are also written into the file (`meta.encoding.*`), and the script's
`sp_id_decode`, `isrc_decode`, `upc_decode`, `date_encode` are the reference implementation
(round-trip tested in `test_catalogue_prepare.py`).

## 4. The merged extras
Written per tier from the ≥ 1 staging, then copied into the catalogue in one transaction
(`meta.extras` lists them; their own meta keys are prefixed, e.g. `features.count_feature`).

| Table | Columns | Notes |
|---|---|---|
| `feature` | `track` PK; `danceability`, `energy`, `speechiness`, `acousticness`, `instrumentalness`, `liveness`, `valence` (÷ 1e9); `loudness` dB, `tempo` BPM (÷ 1e6); `key` 0–11 (−1 none), `mode` 1 major / 0 minor, `time_signature` | exact: `features.inexact_values` = 0; ≈ 99.6 % of tracks have a row |
| `track_info` | `track` PK, `languages` (ISO 639 comma-joined; `zxx` no words; `''` declared-none), `has_lyrics`, `original_title`, `version_title` | |
| `role`, `track_role` | `track_role(track, position, artist, sp_id, role → role.code)`: Spotify's credited roles in order; `artist` = catalogue rowid, or NULL with the text `sp_id` for an artist outside the catalogue | index on `artist` |
| `artist_album` | `(album, artist)` PK, `appears_on`, `implicit`, `idx` | the artist graph's album edges, incl. "appears on" (compilations, features); index `(artist, album)` |
| `image_head`, `image`, `image_raw`, `image_url` | album (`kind` 0) and artist (`kind` 1) images | URL = `https://i.scdn.co/image/` ‖ `image_head.head` ‖ hex(`image.id`) for each bit `n` set in `image.heads` (code `n`), size from the head; `image_raw`: prefix ‖ hex(`hash`); `image_url`: verbatim. Every URL is rebuilt and compared at build time |

## 5. meta
Key–value text. The ones a reader checks: `schema_version` (2), `tier_min_popularity`,
`snapshot_from` / `snapshot_to`, `dataset_revision`, `count_*`, `count_rescued`, `rescue_rule`
(`off` or the rule in words), `check_*` (consistency: expected 0 except
`tracks_without_isrc` and the `verbatim_*` counts), `encoding.*`, `name_key_fixture_sha256`
(the key rules the file was built with: if chorus's fixture hash differs, the keys are stale and
the file must be rebuilt), `extras` and the prefixed extras keys.

## 6. Search: the access paths and their cost
Measured with `docs/scripts/catalogue-bench.py` on the home server, 300 of the owner's library
recordings (title, main artist, ISRC), the file read-only; "cold" = first pass, "warm" = second.
Recall = the recording's own track (same ISRC) among the candidates.

**Exact seeks** (≥ 10, cold → warm, p50 / p95):

| Lookup | SQL | ≥ 10 cold | ≥ 10 warm | ≥ 1 cold | ≥ 1 warm |
|---|---|---:|---:|---:|---:|
| by ISRC | `SELECT … FROM track WHERE isrc = ?` (encoded) | 0.34 / 3.9 ms | 0.19 / 0.76 ms | <!-- pop1 isrc --> | |
| by Spotify id | `WHERE sp_id = ?` (16-byte blob) | 0.19 / 1.2 ms | 0.33 / 0.89 ms | | |
| album by UPC + its tracks | `album a JOIN track t ON t.album = a.rowid WHERE a.upc = ?` | 0.47 / 3.6 ms | 0.79 / 3.2 ms | | |

**Text candidates for (title, artist)** — a candidate step; ranking is the caller's job:

| Strategy | How | ≥ 10 cold p50 / p95 / max | ≥ 10 warm p50 / p95 | recall |
|---|---|---:|---:|---:|
| `fts_rank` | FTS5 `title: (…) AND artist: (…)` `ORDER BY rank LIMIT 200` | 59 / 850 / 20,001 ms | 7.6 / 67 ms | 221/222 |
| `fts_plain` | the same, no `ORDER BY rank` | 18 / 303 / 866 ms | 0.56 / 5.8 ms | 221/222 |
| **`artist_first`** | `artist WHERE name_key = ?` → `track_artist` by artist → `track` rows whose `name_key` holds every title word, by popularity, ≤ 200 | **1.3 / 49 / 354 ms** | **0.37 / 0.98 ms** | 221/222 |
| `combined` | `artist_first`, or `fts_plain` when the artist is unknown or has > 20,000 credited tracks | (warm in that run) | 0.37 / 0.90 ms | 221/222 |

(≥ 1: <!-- pop1 text --> filled after its build.)

**The recommended search API** (what `chorus-catalogue` should expose; all read-only, all
returning catalogue rowids plus the decoded row):
1. `by_isrc(isrc)`, `by_spotify_id(id)`, `album_by_upc(upc)` (+ its track list), `by_rowid`: exact
   seeks, sub-millisecond warm.
2. `candidates(title, artist, limit)`: **artist first** (the artist key is exact through
   `artist_by_name_key`; the artist's tracks come from `track_artist_by_artist`; the title words
   filter them), falling back to **FTS without `ORDER BY rank`** for unknown or huge artists (more
   than ≈ 20,000 credited tracks, e.g. "Various Artists", classical composers). Never `ORDER BY
   rank` on the whole match set: bm25 scores every match, which is what made common words
   ("love", "the") cost seconds. Order the ≤ 200 candidates by popularity, then let the caller's
   ranker score them.
3. `artist_tracks(artist)`, `album_tracks(album)`, `artist_albums(artist)` (via `artist_album`),
   `features(track)`, `images(album|artist)`: index walks for discovery and holes.

Why artist-first works: the library and scrobble questions almost always carry an artist, an
artist key resolves to one or a few rowids, and a typical artist has tens to a few thousand
tracks, so the walk touches little. The 36 queries with no candidates in any strategy are titles
or artist names that differ between the tags and Spotify (decorations, a different main artist):
that is a matching question for the layer above, not a search speed one.

## 7. What the rows mean (caveats for a matcher)
- **The ranking's popularity defines the tier**; the `tracks` table's own popularity agrees
  (checked: `check_tracks_popular_not_ranked` 0 on the real data).
- **One recording, many tracks:** Spotify lists the same recording on the album, compilations and
  re-uploads, often with the same ISRC (`track_by_isrc` returns several rows: pick by album type
  and popularity) and sometimes with different ISRCs.
- **Credits:** `track_artist` is Spotify's credit list; some albums credit every band member
  instead of (or besides) the band (Camel's *Breathless* credits Latimer, Ward, Bardens and
  Camel). `artist_album` and `track_role` carry more of the graph.
- **Snapshot:** fetched 2025-03-13 → 2025-11-13. Not a new-release source; a release after the
  snapshot is simply absent (research/17 §5: 6 of the library's 25 misses).
- **Rescued tracks** have popularity 0 by definition: a ranker must not read 0 as "obscure" for
  them (`rank` = 0 and the album date inside the window identify them).

## 8. Notes for the future metadata-lookup API
Matching rules belong to that API (owner, 2026-12-11), not to this file. What the catalogue work
learned and handed over:
- **ISRC first, then a text fallback.** On the owner's library the ≥ 1 tier finds 2,053 of 2,078
  ISRCs before the rescue; of the 25 misses, 9 are Wet Leg's album released inside the scrape
  window at popularity 0 (what the rescue brings back), 6 are released after the snapshot, 1 is a
  5-second interlude at popularity 0, and 9 are the same recording under another ISRC (King
  Crimson's 1999 remasters vs the 2014 remix, Jethro Tull on a compilation, Camel's French
  reissue, a re-upload; their own ISRCs exist only at popularity 0 or not at all). The interim
  rule (`chorus_domain::identity::best_match`, the owner's remaster rule) is in place and tested on
  those cases (`crates/chorus-domain/tests/catalogue_link_cases.rs`); it may be replaced.
- **Band-member credits** (open, not implemented by decision): a strict "same artists" rule never
  compares a library "Camel" with Spotify's "Latimer, Ward, Bardens, Camel" — the original
  album's copy at 0 ms was skipped for that reason. Options for the API: compare the main artist
  only, or "the library's artists ⊆ the catalogue's", or use `artist_album` / MusicBrainz group
  membership.
- **Title decorations:** "(Pt. I)" vs "(Part 1)" are different title cores under today's rules
  (Jethro Tull); a decoration vocabulary shared by sources is the API's call.
- **Popularity is lagging and per-source**: the rescue exists because of it.

_Written in session-013 — 2026-12-11 (the catalogue's format and search reference for the lookup layer; G-172)._
