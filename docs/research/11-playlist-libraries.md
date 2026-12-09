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

_Updated in [session-006](../memory/sessions/session-006-2026-12-09.md) — 2026-12-09._
