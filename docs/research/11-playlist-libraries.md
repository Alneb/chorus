# 11. Playlist files and ordering: what to reuse (A5)

The base-schema refactor stores playlists in the DB and mirrors each one to `Playlists/<user>/<folders>/<name>.m3u8` and `.xspf`, two-way (REFACTOR-base-schema.md §10; research/09 §B7 has the formats and failure modes). This page records which libraries A5 builds on. Sources were fetched from crates.io and read on 2026-12-09.

| Need | Candidate | Verdict | Why |
|---|---|---|---|
| M3U8 read/write | `m3u` 1.0.0 (MIT/Apache-2.0, 630 lines) | **Avoid: write our own small reader/writer** | Rust 2015 era (`try!`), and depends on `url` 1.x, which drags in an old `idna`. Its reader **skips every comment line**, so our `#EXTCHORUS:` line (research/09 B7) and any other player's directives would be lost on a round trip. Extended M3U is a line format: `#EXTM3U`, `#EXTINF:<secs>,<Artist - Title>`, then a path or URL. A reader that keeps unknown `#` lines is a few dozen lines. |
| M3U8 (HLS) | `m3u8-rs` 6.0.1 (MIT) | Avoid | It's for HLS streaming manifests, not music playlists. |
| XSPF read/write | `xspf` 0.4.2 (MIT, edition 2021, 965 lines) | **Take, behind an adapter** | It covers the whole spec, including `identifier`, `meta`, `link` and `extension` on both playlist and track, which is what research/09 B7 asks for (MBID URL in `identifier`, ISRC in `meta`, a chorus `extension` with entry and recording ids). It costs one dependency, `xml` (xml-rs) 0.8. The workspace already has quick-xml and roxmltree transitively, but a second XML crate is cheaper than writing XSPF by hand. |
| JSPF read (ListenBrainz exports: 27 files in `Sync/ListenBrainz_recommendations`) | none needed | Our own serde structs | JSPF is XSPF as JSON. The one trap (research/09: a field that is a string in some files and an array in others) needs an `untagged` serde enum, which no crate handles for us. |
| Entry order | `fractional_index` 2.0.2 (MIT, jamsocket, 1,152 lines, optional serde only) | **Take** | `playlist_entry.sort_key` is TEXT, and a reorder must write one row. `FractionalIndex::to_string()` is hex whose text order equals the byte order the crate compares by, so SQLite's default BINARY collation sorts entries correctly. It offers `new_before`, `new_after` and `new_between`. |

From research/09 §B4: Navidrome imports M3U as read-only (the file is the truth), never writes it back, ignores `#EXTINF`, and drops unmatched entries and URLs with a log line. chorus keeps unresolved entries with their hints, and writes the files back. Navidrome's NFC/NFD and case-folded path matching is taken over.

All three crates are compatible with chorus's AGPL-3.0-or-later. Each reuse goes into `docs/CREDITS.md` when its code lands.

## Measured on the owner's files (session 006)

The readers were run over every file in `Sync/ListenBrainz_recommendations`: one folder per year, 2019–2026; the weekly lists are in `2026/W26…W31`.
The check is the test `playlist_files::real_files`, which runs only when `CHORUS_PLAYLIST_SAMPLES` is set.

| Files | Count | Entries | What they carry |
|---|---|---|---|
| `.jspf` | 27 | 50 each | Recording MBID (all 50), title, artist. No location. |
| `.m3u8` | 27 | 48–50 | `#PLAYLIST` title, `#EXTINF` "Artist - Title (Album)". The location is a **YouTube URL**, not a library path. |
| `.lbtui.json` | 27 | — | The exporter's own sidecar; not a playlist. |

All 54 playlist files read, and none came back empty.

**What the import takes from this:**
- The JSPF is the playlist: its MBIDs are what the import matches on.
- The M3U8 beside it is the same list rendered with play links. It is not imported as a second playlist. Its URL is kept as the entry's `location` hint where the titles line up.
- The 1–2 entries missing from some M3U8s are tracks the exporter found no link for.

## The import, measured (session 006)

`chorusd playlist import --root ~/Music alneb ~/Music` on the laptop's mirror of `Sync/` (2,739 files, scanned first into a scratch DB). The import writes nothing to the library.

| | Playlists | Entries | Matched |
|---|---|---|---|
| ListenBrainz JSPF → `external` (with `source_uri` = the LB playlist URL) | 27 | 1,350 | 423 (31 %) |
| `Spotify/M3U/*.m3u8` → `static` (lines `../Tracks/…`) | 12 | 1,462 | 1,462 (100 %) |

- 66 files found. The 27 YouTube `.m3u8` beside the JSPFs were set aside as same-name siblings, as planned above. Folders follow the library: `ListenBrainz_recommendations/2026/W26`, and `Spotify` (a folder named for a format, `M3U`, is dropped).
- A second run: 27 unchanged, nothing created (the JSPFs' blake3 hashes match `playlist_file`).
- `playlist sync` into a scratch root wrote 78 files (39 × M3U8 + XSPF) in 0.36 s, and nothing on the second run. Names like `Daft Punk 😔🤘🏼` and `¿Dónde está la hoguera?` came out FAT-safe (`?` dropped).
- **Two fixes found by the real files:**
  - One Spotify line named `…A la Sombra de la Sierra.ogg`, but the file is `…A la sombra de la sierra.ogg`: the list was made on a case-insensitive card. `recording_at_path` now retries without (ASCII) case when the exact path names nothing, and only takes a single file.
  - Spotify exporters number their lines (`#EXTINF:241, 40. La Raíz - …`), so the artist read as `40. La Raíz`. A leading `N. ` is stripped.
- **The 927 unmatched LB entries:** these are recommendations, mostly of songs not in the library. 45 share a title with a library recording. Most are covers (Ghost's "Enter Sandman", Turisas' "Rasputin" vs Boney M.) and are rightly apart. About 4 are real misses, and they belong to the scrobble resolver's text matching, not to the import: three credits with `feat.` (`ALI feat. AKLO`, `Avantasia feat. Hansi Kürsch & Jørn Lande`, `Ladilla Rusa feat. Joan Colomo & Los Ganglios`) against the library's main artist, and Ghost's "Hunter’s Moon". Follow-up: compare the resolver's text step on the primary artist of a split credit. [G-085]

_Updated in session-006 — 2026-12-09._
_Updated in session-006 — 2026-12-09 (the import measured)._
_Updated in session-012 — 2026-12-10 (gap registry ids; stale "not built" items corrected)._
