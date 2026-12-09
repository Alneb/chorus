# Research 09: prior art for the base schema (identity, copies, playlists)

**Date:** 2026-12-09 (session 005). **Why:** IDENTITY.md §6 asked for this survey before building; the owner holds the deploy until the base schema is right (decisions_owner.md). Three parallel read-only surveys: (A) data models: MusicBrainz, Discogs, AcoustID, ISRC; (B) applications: beets, Picard, Lidarr, Navidrome, Jellyfin, Roon, and playlist formats; (C) the owner's own code, chorus's current code, and Rust crates. Each item says what exists, what we take, what we avoid, and why.

## C. The owner's code, chorus today, crates

### C1. coldstore (`~/Projects/server/coldstore/backend/src/music/`), the owner's own (already credited, CREDITS.md)
- `identify.rs` (2,745 lines, 37 tests):
  - **`key()`** (:262): NFD, accent marks dropped, a fold table for letters with no decomposition (`ø æ œ ß đ ł ı þ ħ ŧ ŋ ə`, :182), lowercase, punctuation to spaces.
  - **`distill()`** (:238), artist/folder identity on top of `key()`:
    - `&` becomes " and ";
    - apostrophes (five kinds) and dots vanish instead of splitting ("Don't" = "dont", "R.E.M." = "rem");
    - a leading "the" or trailing ", the" is dropped;
    - roman numerals and "feat." are deliberately not folded (documented why).
  - **`clean_title`/`clean_artist`** (:117/:122): whole-word noise removal ("(Official Video)", "- Remastered 2011"); "(Live)" and "(Deluxe Edition)" are kept.
  - **`Sim`** (:298): an empty side scores 0, not 1.
  - **`Evidence`** (:536): one object yields both the score and the sentence explaining it; checks are typed (`NotClaimed` is a third state).
  - **Thresholds:**
    - duration equality within 3 s (:432);
    - track-count factors 1.0 / 0.92 / 0.85 / 0.70 / 0.45;
    - `is_strong` (:579): title ≥ 0.85, artist ≥ 0.82 and an exact track count, or one track out with artist ≥ 0.95;
    - bootlegs and pseudo-releases never auto-apply.
- `dedup.rs`:
  - Chromaprint bit-error rate **`FP_MATCH = 0.10`** (:150);
  - `distance()` (:527) slides ±20 frames (~2.5 s) for alignment;
  - `parse_fpcalc()` (:552) reads `fpcalc -raw`;
  - fingerprints only pairs already matched by text, and **a missing fingerprint makes "suspected", never "different"**;
  - measured: of 31 duplicate artist+title keys, 22 were the same song on a different release.
- tuna `src/metadata.rs` is the ancestor of the cleaners.
- **Take:**
  - `distill`'s three rules with their reasoning;
  - `Evidence`/`Check`/`is_strong`;
  - the fingerprint distance, `FP_MATCH` and "absent ≠ different";
  - the whole-word noise rule.
- **Avoid:**
  - accent folding in *identity* keys ("Sé" ≠ "Se"; fine for search scoring);
  - the Latin-only fold table as the only folding;
  - the hand-written Levenshtein (strsim has it);
  - the external `fpcalc` as the only fingerprinter (not installed here).

### C2. chorus as of `fd62831`
- **`normalise`** (`chorus-domain/src/listen.rs:339`): NFKC, then character-by-character lowercase, then non-alphanumerics become separators. Faults:
  - "&" ≠ "and" (King Gizzard's split, research/08);
  - "Don't" becomes "don t";
  - no real case folding (final sigma, ß);
  - combining marks/viramas that NFKC can't merge break Indic words.
- `fold` (`matching.rs:138`): the same plus accent stripping, for scoring. `detune` (:146): scrobble-only splitting.
- Tag keys: `chorus-store/src/library.rs:107-125`.
- **Artist resolution ignores `normalise`** (`library.rs:237-256`): it uses `artist_alias.text COLLATE NOCASE`, which folds ASCII only, so "BEYONCÉ" ≠ "Beyoncé".
- **Why "A; B" stays one artist:** the scanner (`scanner.rs:408-410`) splits only when an `ARTISTS` tag exists; otherwise `credit()` keeps the whole display string.
- `text()` uses lofty's `get_string`, i.e. only the first value: a second Vorbis `ARTIST=` or the second half of an ID3v2.4 `TPE1` is lost. `ALBUMARTISTS` and the release-artist MBIDs are never read.
- **Already good:**
  - `joins_from_display` (:380) recovers join phrases;
  - MBIDs are trusted only one per credited name;
  - `credited_as` + `join_phrase` exist in the schema.

### C3. Crates (crates.io, 2026-12-09)
| Crate | Version, licence | Verdict |
|---|---|---|
| unicode-normalization | 0.1.26, MIT/Apache | keep (in use) |
| caseless | 0.2.2, MIT (2024-12) | full Unicode case folding, small; candidate |
| icu_casemap | 2.4.0, Unicode-3.0 (2026-10) | best-maintained folding; `icu_*` deps already in the lock via `idna`; candidate |
| deunicode | 1.6.2, BSD-3 | **avoid for keys**: transliteration makes distinct non-Latin names collide (the research/08 `norm()` caveat) |
| strsim | 0.11.1, MIT | keep (in use) |
| rapidfuzz (rs) | 0.5.0, MIT, no release in 3 years | skip |
| rusty-chromaprint | 0.3.0, MIT (last commit 2026-03) | pure-Rust Chromaprint over decoded PCM (rubato, rustfft); identity with `fpcalc` output unverified |
| lofty | 0.26.0, MIT/Apache | keep; **multi-value already supported**: ID3v2 text and TXXX frames split on `\0` (`id3/v2/tag.rs:870`), Vorbis gives one item per field, `ARTISTS`/`TXXX:ARTISTS`/MP4 `----:…:ARTISTS` map to `ItemKey::TrackArtists`. Use `get_strings`. ID3v2.3's "/" is ours to split |

### C4. Splitting artist credits
- **MusicBrainz/Picard** (GPL-2.0+, design only): a credit is a list of (artist, credited-as, join phrase). Picard writes the joined `ARTIST`, the separate `ARTISTS`, and one `MUSICBRAINZ_ARTISTID` per artist.
- **beets** (MIT): multi-valued `artists`, `albumartists`, `mb_artistids`, `artists_credit`; `ftintitle` moves "feat." into the title (version not verified).
- **Navidrome** (GPL-3.0, v0.65.0, `resources/mappings.yaml`): splits a single-valued ARTIST only on `" / "`, `" feat. "`, `" feat "`, `" ft. "`, `" ft "`, `"; "`, and never when `ARTISTS` exists. It **deliberately does not split on "," or " & "**.
- **Our shape-based design:**
  - Strong separators (`;`, ` / `, feat./ft./featuring, `\0`) always split, outside brackets.
  - Weak separators (`, `, ` & `, ` and `, ` x `, ` with `) split only when:
    - the whole string is not a known artist (alias key, or a MusicBrainz name/alias hit);
    - every piece is known, or the file's MBID count equals the piece count;
    - a split learned from another file's `ARTISTS` tag counts as known.
  - Otherwise keep the whole string and flag it for review.
  - The original string survives as `credited_as` + `join_phrase`, so a split is reversible.
  - This never breaks "Black Country, New Road" or "Earth, Wind & Fire".

### C5. Recommendations from part C
- **One `name_key()` in chorus-domain**, used everywhere `normalise` is:
  1. NFKC;
  2. full case fold;
  3. `&` becomes " and ", apostrophes and dots deleted;
  4. separators = anything that is not a letter, number or mark;
  5. collapse spaces;
  6. artist keys only: drop a leading "the" / trailing ", the".

  Accents stay in the key. `fold` (accentless) stays for scoring and search. Nothing transliterates.
- **Schema:** `artist_alias.key` (indexed), and resolve artists on it, not `COLLATE NOCASE`.
- **Fingerprints:** a `Fingerprinter` trait; `fpcalc` adapter first (coldstore's parser), rusty-chromaprint second once symphonia runs on the server.
- **Regression tests from research/08's real strings:**
  - "Al Di Meola; John McLaughlin; Paco de Lucía";
  - "Black Country, New Road";
  - King Gizzard's six spellings;
  - a Greek final-sigma pair.
- **Not verified** (nothing compiled):
  - the sigma/virama behaviour (from the Unicode documentation);
  - rusty-chromaprint vs fpcalc identity;
  - MP4 multi-atom splitting in lofty;
  - the Picard/beets details;
  - whether the library's "A; B" strings are one field or several.

## A. Data models
_(pending: agent A)_

## B. Applications and playlist formats

### B1. beets (MIT)
- **Import duplicate check:** `duplicate_keys` defaults to `album: albumartist album` and `item: artist title`. Adding `mb_albumid` separates editions, but then an un-MBID'd album never matches its MBID'd twin.
- **Actions:** `skip | keep | remove | merge | upgrade | ask`; "upgrade" goes by bitrate only.
- **duplicates plugin** ([docs](https://beets.readthedocs.io/en/latest/plugins/duplicates.html)): keys `[mb_trackid, mb_albumid]`; optional audio-stream `checksum` (`ffmpeg -i {file} -f crc -`, so tags are ignored); a `tiebreak` rule; merge.
- `artists`/`albumartists` are multi-valued since **2.0.0** (2024-05), not 1.6.x. `albumtypes` is multi-valued since 1.6.0.
- No release-group grouping: `%aunique{}` disambiguates editions with `albumtype year label catalognum albumdisambig releasegroupdisambig`.
- The playlist plugin matches M3U paths against the library and **loses the order**.
- **Take:**
  - a tag-independent audio checksum as the "exact same copy" key;
  - the `aunique` field list as the edition picker's label;
  - an explicit tiebreak order for the default copy.
- **Avoid:**
  - text-only keys (`artist title`), which merge real versions and split punctuation variants (measured in research/08);
  - playlists as order-losing queries.

### B2. Picard (GPL-2.0+; design only)
- **Clustering** ([cluster.py](https://github.com/metabrainz/picard/blob/master/picard/cluster.py)):
  - key = `tokenize(album)` (lowercase, Unicode-aware `\W` stripped, every script survives);
  - artist = `albumartist or artist`;
  - no album tag → `Artist/Album/` or `Artist - Album/` from the path, dropping `CD1`/`Disc 2` folders;
  - cluster tags by **quorum**: a value is kept if more than half the files carry it.
- **Multi-artist:** `ARTIST` = display string with join phrases; `ARTISTS` multi-valued; `MUSICBRAINZ_ARTISTID` multi-valued and parallel to `ARTISTS` by position. Picard never splits free text: splits come from MusicBrainz credits.
- **Take:** the Unicode-aware token rule, the path fallback, the album-level majority vote, and `ARTISTS` + artist MBIDs as parallel arrays.

### B3. Lidarr (GPL-3.0)
- "Album" = a MusicBrainz release group with **exactly one monitored release** ([RefreshAlbumService.cs](https://github.com/Lidarr/Lidarr/blob/develop/src/NzbDrone.Core/Music/Services/RefreshAlbumService.cs)).
- The default is **most files on disk, then most tracks**. `AnyReleaseOk` auto-switches to the best-matching release. Changing the monitored release unlinks the track files and rescans.
- Metadata comes from its own SkyHook proxy (`api.lidarr.audio`; repo unlicensed: inspiration only).
- **Take:**
  - the default-edition rule (combined with ours: owned lossless first);
  - a per-album "auto-switch edition" flag.
- **Avoid:**
  - unlinking files on an edition change: chorus attaches copies to recordings, so an edition change touches no copy;
  - depending on a third-party metadata proxy.

### B4. Navidrome (GPL-3.0) and Jellyfin (GPL-2.0, inspiration only)
- **Persistent ids** (0.55+, [docs](https://navidrome.org/docs/usage/configuration/persistent-ids/)): configurable formulas over tags.
  - `PID.Album = musicbrainz_albumid|albumartistid,album,albumversion`; `releasedate` was in it until **0.65** and was removed because M4A/WMA and MP3/FLAC copies carried different dates and split albums.
  - Changing a PID means a full rescan that migrates stars.
  - Documented: **a retag and a move must not happen in the same scan**; artist ids depend only on the name, so artists get duplicated.
- **Split bugs** ([#4926](https://github.com/navidrome/navidrome/issues/4926), [#4594](https://github.com/navidrome/navidrome/issues/4594), [#2728](https://github.com/navidrome/navidrome/issues/2728)): one file with a stray `DATE`, a hidden MB tag, or a `version`/`remixer` tag splits the album. **Root cause: the album id is computed per file.** chorus's `release.tag_key UNIQUE` is the same design.
- **Multi-artist** ([mappings.yaml](https://github.com/navidrome/navidrome/blob/master/resources/mappings.yaml)):
  - multi-value `ARTISTS`/`ALBUMARTISTS` win;
  - otherwise split on `" / ", " feat. ", " feat ", " ft. ", " ft ", "; "`, never on a comma;
  - `albumversion` is read from `albumversion`/`musicbrainz_albumcomment`.
- **Playlists** ([parse_m3u.go](https://github.com/navidrome/navidrome/blob/master/core/playlists/parse_m3u.go)):
  - scanned M3U and `.nsp` files are imported as `Sync: true`: the file is the truth, and the playlist is read-only in the UI;
  - Navidrome never writes the file back;
  - relative paths resolve against the playlist's folder;
  - matching tries NFC/NFD and raw/lowercased, because `NOCASE` is ASCII-only ([#4884](https://github.com/navidrome/navidrome/issues/4884));
  - **`#EXTINF` is ignored, and unmatched entries and URLs are dropped with a log line**, so they are lost on re-import.
- **Jellyfin:** albums are folders (disc subfolders allowed). Users report duplicate artists from multi-artist tracks and albums split by disc or region. No multi-version support for music found.
- **Take:**
  - Navidrome's separator list and "multi-value first" rule;
  - NFC/NFD path matching;
  - `albumversion`/`musicbrainz_albumcomment` as edition evidence;
  - migrating stars on a re-key.
- **Avoid:**
  - tag-derived database ids;
  - per-file album keys;
  - read-only synced playlists;
  - silently dropped entries.

### B5. Roon (proprietary; inspiration only)
- Similar artist + title + length → grouped under a **Versions** tab ([FAQ](https://help.roonlabs.com/portal/en/kb/articles/faq-how-does-roon-handle-multiple-versions-of-the-same-album)), including streamed editions with a source icon.
- Each version shows format, bitrate, dynamic range and location.
- The primary version defaults to the best quality. Manual controls: Make Primary Version, Remove from duplicates, Group Alternate Versions.
- Users report misses when the track counts differ.
- **Take:** that UI: one album, a versions list with quality and source badges, manual grouping, a primary version pinned per album.

### B6. Playlist formats
- **M3U8:**
  - de facto directives only: `#EXTM3U`, `#EXTINF:<secs>,<Artist> - <Title>`, `#PLAYLIST`, and optional `#EXTALB`/`#EXTART`/`#EXTIMG`;
  - entries are relative or absolute paths, or URLs (the owner's ListenBrainz exports already hold **YouTube watch URLs**);
  - no identity field; unknown `#` lines are comments, so a `#EXTCHORUS:` line is safe.
- **XSPF** ([spec](https://www.xspf.org/spec)):
  - `location` 0–n (render at most one) and `identifier` 0–n (a canonical URI, e.g. an MBID URL);
  - `title`/`creator`/`album`/`duration` (ms) "for fuzzy lookup";
  - `meta`/`link` keyed by a `rel` URI, and `<extension application=URI>`;
  - relative locations follow XML Base, percent-encoded;
  - an unplayable track is skipped, not fatal;
  - one track can carry a local path *and* a remote URL, plus MBID/ISRC identifiers.
- **JSPF** ([doc](https://musicbrainz.org/doc/jspf)):
  - `identifier` = `https://musicbrainz.org/recording/<MBID>`;
  - the track extension `https://musicbrainz.org/doc/jspf#track` holds `added_by`, `added_at`, `artist_identifiers`, `release_identifier`, `additional_metadata`;
  - **in the owner's real files `identifier` is an array** (the doc shows a string), and `additional_metadata.artists[]` holds `{artist_credit_name, artist_mbid, join_phrase}`.
- **Crates:**
  - `m3u` 1.0.0 (MIT/Apache, 2017): unmaintained, its `ExtInf` is only duration + name. Hand-write M3U (~100 lines) and keep unknown `#` lines.
  - `xspf` 0.4.2 (MIT, 2025-08, one author): full model, read + write; usable behind an adapter, or own code on `quick-xml`.
  - JSPF: no crate; own serde structs accepting a string or an array for `identifier`.

### B7. Implications from part B
1. **Playlists:** the DB is the source of truth and the files are a two-way mirror.
   - Every change rewrites `<name>.m3u8` and `<name>.xspf` atomically (temp file + rename) and stores each file's content hash.
   - A scan that sees a different hash treats it as an external edit and applies it as a new revision. XSPF/JSPF wins over M3U8 (richer).
   - If the DB also changed since the last write, the DB wins and the file is imported as a conflict copy.
2. **Entries reference the recording, never the file**, so the same entry plays the FLAC, a cached Opus or a YouTube stream. An optional pinned copy covers "this exact version".
   - **Recordings must be able to exist without local files** (remote-only, with a remote copy): the scanner can't be the only thing that creates recordings.
3. **Every entry keeps hints** (title, credit, album, duration, MBID, ISRC, provider URL). An unresolved entry is kept and shown, and re-resolved when new files or merges arrive.
4. **Merges redirect references** (MusicBrainz-style redirects written by the merge journal); undoing restores them.
5. **Exports:**
   - XSPF: `location` = relative path to the default local copy, then the remote URL; `identifier` = MBID URL (an ISRC URN namespace is unverified: use `meta`); a chorus `extension` with recording/entry ids and `added_at`.
   - M3U8: `#EXTINF` with the real duration and `Artist - Title`; the entry line is a relative path or the provider URL; plus a `#EXTCHORUS:recording=…;mbid=…;isrc=…` line.
6. **Albums:** surrogate ids; `tag_key` becomes evidence, not identity.
   - Group per folder by majority vote, never per file.
   - Never put date or version in the grouping key; `albumversion` only labels the edition.
   - Default edition: owned lossless, then most owned files, then most tracks.
7. **Failure modes to design against:**
   - a stray tag splitting an album; mixed-format dates;
   - a retag + move in one scan (match by audio checksum/fingerprint);
   - dropped playlist URLs and unmatched paths;
   - NFC/NFD paths; ASCII-only `NOCASE`;
   - stale references after a merge;
   - JSPF string-or-array;
   - name-only artist ids; `Album/CD1` folders;
   - dead remote URLs (keep the hints, fall back to search).
- **Not verified:**
  - `mb_artistids` in beets;
  - Roon's per-track versions;
  - an ISRC URN namespace;
  - whether the `m3u` crate keeps unknown directives.

_Updated in [session-005](../memory/sessions/session-005-2026-12-09.md) — 2026-12-09 (new; parts C and B)._
