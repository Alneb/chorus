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
_(pending: agent B)_

_Updated in [session-005](../memory/sessions/session-005-2026-12-09.md) — 2026-12-09 (new; part C)._
