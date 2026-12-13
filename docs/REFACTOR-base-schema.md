# Refactor: the base schema (identity, copies, playlists)

**Status:** built (A1–A6, sessions 005–008; §14 records each step as built). Written as the design for the owner's review (session 005, 2026-12-09).
**Replaces:** migrations `0001`–`0006` of `chorus-store`, folded into one new `0001` (owner's decision: nothing is deployed, dev databases are rebuilt by a rescan).
**Inputs:**
- [design/IDENTITY.md](design/IDENTITY.md): the proposal (corrected in §11 below);
- research/08: the real library, measured;
- [research/09](research/09-identity-prior-art.md): prior art;
- memory/decisions_owner.md: every answer, in the sections "Base schema form" and "Base schema scope".

## 1. What the owner wants, in priority order
1. **Clean and complete:** no duplicates, whole albums, the right names.
2. **Owned and streamed seamlessly**, "so that it feels like Spotify".
3. **Stats** ("very important").
4. **Speed** like any normal app.

The schema decides 1 and 2. Everything below is weighed in that order.

## 2. Principles
1. **Identity never comes from tags.** Every entity has a surrogate integer id (fast joins) and a **public UUIDv7** (sync, exports, ids created offline on a client). Tag-derived keys (`tag_key`) become *evidence* for grouping, never a UNIQUE identity.
   - This is the root cause of Navidrome's album splits (research/09 B4), and chorus's current `release.tag_key UNIQUE` repeats it.
2. **Listens, likes, ratings, playlists and stats attach to the recording, never to a file.** A copy can be replaced, upgraded or lost without touching history.
3. **Every merge, split or correction is an event** in one journal, with typed evidence, confidence, actor and undo.
   - Merged ids **redirect**, so nothing that points at them breaks: listens, likes, playlists, queues, client mirrors, exported files.
   - Rows that reference library entities move to the surviving entity on a merge. They are never deleted by a cascade.
4. **Facts carry their source:** `user`, `file_tag`, `musicbrainz`, `provider`, `scrobble`, `inferred`.
   - A `user` fact is never overwritten by a scan or a provider.
   - Scalar fields the user corrects are kept in `user_override`, so a rescan recomputes everything else freely.
5. **Invalid states can't be stored.**
   - Enums are `CHECK`-constrained text, mirrored by Rust enums with exhaustive `match`.
   - "Exactly one of" references are columns with a CHECK, not a polymorphic `(kind, id)` pair, so foreign keys and cascades still work.
6. **Nothing disappears silently.** A recording whose last copy is gone is **hidden**, not deleted. Its listens, likes and playlist entries stay, and a settings toggle shows hidden songs.

## 3. Files and library roots
| Table | Purpose |
|---|---|
| `library_root(id, path, label, default_provenance, scan_rules JSON)` | Replaces the hardcoded `tree` CHECK (`ORIGINALS`/`Sync`/…). Each root, or a sub-path rule, gives a default provenance (`Originals` → rip; `Sync/Spotify` → Spotify download; `Sync/YTMusic` → YouTube download). Matching is case-insensitive (research/08: `Originals` ≠ `ORIGINALS` left 368 files without a tree). |
| `file(id, root_id, path, kind, size, mtime_ms, content_hash, audio_hash, seen_scan, missing_since)` | Every file chorus knows. `kind` is `audio`, `video`, `playlist`, `lyrics` or `image`. `audio_hash` is a checksum of the decoded audio stream, so a retag doesn't change it (beets' `checksum`). Together with the fingerprint, it re-links a file that was **moved and retagged in one scan**, which Navidrome can't do. |
| `file_tags(file_id, seen_at, tags_hash, tags JSON)` | **Every version of the raw tags ever seen** (owner). A new row only when `tags_hash` changes, whether chorus or another program changed it. See §3.1 for the JSON shape. |
| `image(hash PK, mime, width, height, accent JSON)` | Covers and artist pictures stored once by content hash (embedded pictures included). Links: `release_image`, `artist_image` (kind: front, back, booklet, medium, artist photo; source). |

### 3.1 Raw tags, structured (owner: "all tags … in a good structured way")
`tags` is a JSON object, the same for every container format:
```json
{"format": "vorbis|id3v2.3|id3v2.4|mp4|ape|riff",
 "items": [{"key": "ARTISTS", "values": ["Al Di Meola", "John McLaughlin"], "native": "ARTISTS"},
           {"key": "TXXX:CUSTOM", "values": ["…"], "native": "TXXX", "desc": "CUSTOM"}],
 "pictures": [{"kind": "front", "hash": "…", "mime": "image/jpeg"}]}
```
- **As built (A2 slice 3c, `chorus-services/src/rawtags.rs`):** one file can carry several tags (an MP3 with ID3v2 and APE), so the object is `{"tags": [{"format", "items": [{"key", "values", "desc"?, "lang"?, "opaque"?}]}], "pictures": [{"kind", "mime", "hash", "size"}]}`. `key` is the native name (Vorbis field, ID3v2 frame id, MP4 fourcc or `----:mean:name`, APE key); `desc` carries TXXX/WXXX/COMM descriptions and TIPL/TMCL roles; `opaque` marks a frame whose payload isn't text (named only, for now). Pictures are hashed with blake3. Measured on the owner's files: 1.7–3 KB per file (Opus, Spotify Ogg), so about 7 MB for today's 2,747 files and 200–300 MB at 100k (compression is a later option).
- Order is kept, and **multi-value fields keep every value** (today only the first one is read: research/09 C2).
- `native` keeps the frame or atom id, so a value can be written back exactly.
- Binary data other than pictures is stored by hash.
- Unknown keys are kept as they are. Later stages (M5's tagger, genres, credits) read them from here without a rescan.

## 4. Copies of a recording
`copy(id, uuid, recording_id, media, kind, file_id, segment_start_ms, segment_end_ms, provider, provider_ref, provenance, provenance_of, codec, lossless, bitrate_kbps, sample_rate, bit_depth, channels, duration_ms, loudness JSON, fingerprint BLOB, quality JSON, status, added_at)`

| Column | Values and rules |
|---|---|
| `media` | `audio` or `video`. |
| `kind` | `local` (a library file), `cached` (a stream cached by chorus: size-capped, evictable), `remote` (stream only), `cd` (a disc in a drive, M13). CHECK: `local`/`cached` ⇒ `file_id` set; `remote` ⇒ `provider` + `provider_ref` set. |
| `segment_start_ms`, `segment_end_ms` | **Segments (owner: yes).** A time range within the file, for CUE-sheet albums, DJ mixes, live sets and **Blu-ray chapters**. Both NULL means the whole file. |
| `provenance` | `rip{verified}`, `transcode`, `download`, `purchase`, `stream_cache`, `capture`, `unknown`. `provenance_of` points at the source copy of a transcode. A transcode of a lossy copy is flagged. |
| `lossless` | Derived from `codec` by a generated column, never set by hand. |
| `loudness` | ReplayGain/R128 track and album gain and peak. Stored **per copy**, because a FLAC and its Opus differ. |
| `fingerprint` | Raw Chromaprint data (~3.8 KB per copy, research/09 A3). |
| `quality` | Measured "true quality", e.g. the spectral cutoff of a fake FLAC (later). |
| `status` | `present`, `missing` (file gone or stream dead) or `retired` (replaced by a better copy, kept until cleanup). |

- **Video (owner: full playback, lowest priority, "just prepare the schema"):** a Blu-ray concert is one `file` (kind `video`). A `release_video(release_id, file_id)` row ties it to its live release. Each chapter becomes a `copy` with `media = video`, a segment, and the recording of the song played. An audio-only client plays the audio track of that segment; a client with a screen plays the video. Nothing beyond the tables is built now.
- **YouTube music videos** are not copies: they are an `external_id` of the recording (namespace `youtube_video`, owner: "just as a link").
- **Copy choice:** `copy_preference(user_id, recording_id | release_id, copy_id)` remembers a manual pick. Per-device automatic rules (`device_profile`) come with the M3/M6 clients; their table is added then (additive).

## 5. Identity: artists, credits, works, recordings, releases
### 5.1 Artists
| Table | Notes |
|---|---|
| `artist(id, uuid, kind, disambiguation, sort_override, created_at)` | `kind`: `person`, `group`, `orchestra`, `choir`, `character`, `other`. Two "Nirvana"s are told apart by `disambiguation`, never merged on the name alone. |
| `artist_alias(artist_id, text, key, sort_key, kind, locale, is_primary, begin, end, source)` | `kind`: `name`, `legal`, `search_hint`, `credited_as`, `romanised`. `key` = `name_key(text)` (§7), indexed; artist lookup matches on it, not on `COLLATE NOCASE`. `sort_key` is computed from the romanised alias when one exists (**owner: sort and search by the romanised name too**). Periods are optional (MusicBrainz has none for A Silver Mt. Zion). |
| `artist_relation(id, from_artist, to_artist, kind, begin, end, attributes JSON, source)` | `kind`: `member_of` (attributes: instruments, original, …), `subgroup_of`, `renamed_to`, `founder_of`, `supporting_musician_of`, `tribute_to`, `collaboration`, `is_person` (a stage name → the person), `spin_off` (user-asserted only). **Families are computed** from shared members (GY!BE ↔ A Silver Mt. Zion exists only that way). |

**Display (owner):**
- Album and track pages show the name **printed on that release** (`credited_as`).
- Artist pages and lists show **one main name**: the primary alias, which is MusicBrainz's main name unless the owner sets their own (a `user` alias wins).
- A name in another script shows the original with the romanised alias as a hint.

### 5.2 Credits
- `artist_credit(id, uuid)` + `artist_credit_part(credit_id, position, artist_id, credited_as, join_phrase)`.
  - These are **shared rows**, as in MusicBrainz: releases, release groups, recordings and tracks point at a credit id.
  - The display string is derived, never stored.
  - Replaces `release_credit`/`recording_credit`. One splitter (§8) fixes all 114 multi-artist strings at once.
- `credit_role(id, artist_id, role, attributes JSON, credited_as, source, recording_id | track_id | release_id | work_id)` (CHECK: exactly one target).
  - **Full credits (owner):** composer, lyricist, arranger, producer, engineer, mixer, remixer, conductor, performer (with instrument/vocal attributes), orchestra, choir, featured, DJ-mixer.
  - These are the "who did what" relations. `artist_credit` stays the display credit.
- **OSTs (owner):** filed under the composer. The release group's display credit is the composer, and a `series` link points at the film or game.
  - `series(id, uuid, kind, name)`, with `kind` ∈ `film`, `tv`, `game`, `anime`, `musical`, `other`;
  - `release_group_series(release_group_id, series_id, position)`.
  - Compilations credit "Various Artists" (a special artist row) and each track keeps its own credit.

### 5.3 Works (owner: the full model, including classical)
- `work(id, uuid, kind, parent_work_id, part_number, language, created_at)`:
  - `kind`: `song`, `instrumental`, `aria`, `movement`, `symphony`, `opera`, `soundtrack`, `other`;
  - a movement points at its parent work.
- `work_alias` has the same shape as `artist_alias`.
- `recording_work(recording_id, work_id, kind, attributes JSON)`:
  - `kind`: `performance`, `partial`, `medley`;
  - attributes: `live`, `cover`, `instrumental`.
- **Covers (owner: linked, not grouped):** a cover performs the same work as the original. The song page shows "also performed by…". Lists and stats keep them separate, and a cover never shows under the original artist.

### 5.4 Recordings
- `recording(id, uuid, credit_id, version, duration_ms, hidden, created_at)`:
  - **`version`**: `original`, `live`, `edit`, `remix`, `demo`, `re_recording`, `acoustic`, `instrumental`, `other`.
  - **Remasters are the same recording** (owner and MusicBrainz agree): `remaster` is not a version.
  - **Shown grouped, counted separately (owner):** the song view groups recordings of one work by the same artist; scrobbles and stats count each recording with its version.
  - `hidden` is maintained: true when no copy is present.
- `recording_alias`: the same shape as the artist aliases.
- `recording_relation(from_recording, to_recording, kind, source, confidence)`:
  - `kind`: `edit_of`, `remix_of`, `instrumental_of`, `a_cappella_of`, `karaoke_of`, `samples`, `dj_mix_of`.
- A version suffix in a title (" - Live", " - 2018 Remaster", "(Radio Edit)") is parsed into `version`, or dropped for remasters. The printed title stays on the track.

### 5.5 Releases, media and tracks
- `release_group(id, uuid, credit_id, primary_type, secondary_types JSON, first_date, default_release_id)`:
  - `primary_type`: `album`, `single`, `ep`, `broadcast`, `other`;
  - secondary types: `compilation`, `soundtrack`, `live`, `remix`, `dj_mix`, `demo`, `spokenword`, `interview`, `audiobook`, …;
  - **`default_release_id`**: the edition shown by default, chosen as owned lossless, then most owned copies, then most tracks (Lidarr + Discogs' key release). The owner can pin another.
- `release(id, uuid, release_group_id NOT NULL, credit_id, status, date_year, date_month, date_day, country, barcode, packaging, disambiguation)`:
  - `status`: `official`, `promotion`, `bootleg`, `pseudo`;
  - the edition picker's label comes from beets' `aunique` fields: type, year, label, catalogue number, disambiguation.
- `release_label(release_id, label_id, catalog_number)` and `label(id, uuid, name)`.
- `medium(id, release_id, position, format, title, disc_id)`:
  - `format`: `cd`, `vinyl`, `digital`, `bluray`, `dvd`, `cassette`, `other`;
  - `disc_id` is the MusicBrainz disc id, for CD playback (M13).
- `track(id, uuid, medium_id, position, number TEXT, title, credit_id, recording_id, duration_ms)`: **the title and credit as printed on this release** ("Tubular Bells – Part One" vs "Pt. I"), as in MusicBrainz.
- Every release belongs to a release group. Grouping editions follows research/09:
  - by MBID;
  - else edition-stripped title + album artist + overlapping recordings;
  - **decided per folder by majority vote, never per file** (Picard's quorum), so one stray `DATE` can't split an album.

- **As built (A2 slice 5):** `track.release_id` stays next to `medium_id` (a composite foreign key keeps them consistent), so per-release queries don't change. The group's first date is computed on read instead of stored, and the group has a `default_pinned` flag. Details in STORE.md.

### 5.6 External ids
- `external_id(namespace, value, source, artist_id | release_group_id | release_id | recording_id | work_id | label_id | series_id)` (CHECK: exactly one target).
- `namespace`: `mb`, `isrc`, `acoustid`, `discogs_master`, `discogs_release`, `spotify`, `deezer`, `youtube`, `youtube_video`, `ytmusic`, `bandcamp`, `soundcloud`, `wikidata`, `lastfm`, `upc`.
- **ISRC is many-to-many and one-way** (research/09 A4): the same ISRC means the same recording; a different ISRC proves nothing.
- Uniqueness: `UNIQUE(namespace, value, target)`. The same MBID on two recordings is a merge signal, not an insert error.
- `mb_redirect(namespace, old_mbid, new_mbid)` follows MusicBrainz's own merges.

## 6. The journal, redirects and review
- `event(id, uuid, at, actor, kind, payload JSON, evidence JSON, confidence, undo JSON, undone_by)`:
  - **`actor`**: `user:<id>`, `scan`, `auto`, `provider:<name>`;
  - **`kind`**: `merge`, `split`, `rename`, `relink`, `tag_write`, `set_override`, `relation_add`, `relation_remove`, `copy_retire`;
  - **`evidence`** is a typed enum in Rust (`Mbid`, `Isrc`, `Fingerprint{ber, offset}`, `AudioHash`, `Position{release, disc, number, Δduration}`, `Text{score}`, `User`), stored as JSON;
  - the same journal records the tagger's file writes (M5): one undo mechanism for everything.
- `redirect(entity, old_id, new_id, event_id)`:
  - written by merges, read by every lookup by id or uuid;
  - client mirrors receive the redirect through the change log;
  - an undone merge removes its redirect and moves the references back from `undo`.
- `review_item(id, kind, subjects JSON, evidence JSON, confidence, state, created_at, decided_at, event_id)`:
  - **owner: a quiet inbox**, grouped by kind, with the evidence and one-click yes/no, batch decisions, never interrupting;
  - `state`: `open`, `accepted`, `rejected`, `expired`.
- **Automatic when sure** (owner): merges at high confidence (user > MBID > ISRC > fingerprint bit-error rate below ~0.05 with duration within 2 s, the threshold to be tuned on the real data), and **tag writes back into the files** (owner: automatic when sure, with undo). Everything else becomes a review item.
- **Hooks for the learned scorer** (owner: "hooks now, model in M5"; decisions_owner.md §Organiser AI):
  - every scored candidate pair (merge or review) stores its **feature vector** (`features JSON`: fingerprint bit-error rate, Δduration, ISRC/MBID agreement, title/artist similarities, version markers, tree/provenance…) and the **`scorer` version** that produced the confidence, on both `event` and `review_item`;
  - **`match_label(id, kind, subjects JSON, features JSON, label, source, created_at)`**: every accepted or rejected review, every undo of an automatic merge (a negative label) and every hand-labelled evaluation pair (`source = holdout`, never trained on) is kept as a training example.
  - Training then needs no rescan, and every decision ever made is in the dataset.
- `user_override(entity, id, field, value JSON, event_id)` holds the owner's corrections to scalar fields, applied on every read and every recomputation.

## 7. Names: `name_key` and sort keys
One function in `chorus-domain`, used everywhere `normalise` is used now (research/09 C5):
1. NFKC;
2. full Unicode case fold (`caseless` or `icu_casemap`; to be chosen at implementation, both permissive);
3. `&` → " and "; apostrophes and dots deleted ("Don't" = "dont", "R.E.M." = "rem");
4. separators = anything that is not a letter, number or mark (viramas and combining marks stay inside words);
5. collapse spaces;
6. artist keys only: drop a leading "the" or a trailing ", the".

Accents stay in the key; the accentless `fold` stays for scoring and search. **Nothing transliterates**: romanised names come from aliases (MusicBrainz, tags, the owner), never from guessing.

## 8. Splitting artist credits
Order of trust, shape-based (research/09 C4):
1. **Multi-value tags** (`ARTISTS`, several `ARTIST` fields, ID3v2.4 `\0`, MBIDs parallel to `ARTISTS`);
2. **strong separators**: `;`, ` / `, feat./ft./featuring, outside brackets;
3. **weak separators** (`, `, ` & `, ` and `, ` x `, ` with `): only when the whole string is *not* a known artist and *every* piece is. Otherwise keep the string whole and open a review item.

"Black Country, New Road" and "Earth, Wind & Fire" stay whole. The printed string survives as `credited_as` + `join_phrase`, so a split is reversible.

## 9. Per-user data
| Table | Notes |
|---|---|
| `liked` (existing) | love/hate per recording; its foreign key moves to redirect-aware handling (§2.3) |
| `star` | replaces `album_star`/`artist_star`: one table, target = release_group or artist (CHECK: exactly one). Albums are release groups now, not editions |
| `rating(user_id, stars 1–5, recording_id \| release_group_id \| artist_id)` | owner: 5 stars on all three, OpenSubsonic `setRating` |
| `exclusion(user_id, scope, recording_id \| release_group_id \| artist_id)` | owner: `scope` = `shuffle_radio` (the only one now; the CHECK lists the allowed scopes) |
| `copy_preference` | §4 |
| `playlist*` | §10 |

The library itself is shared (owner: "me, maybe a few others").

## 10. Playlists (DB = truth, files = a two-way mirror)
| Table | Notes |
|---|---|
| `playlist_folder(id, uuid, owner_id, parent_id, name)` | folders, nestable (owner) |
| `playlist(id, uuid, owner_id, folder_id, name, kind, rules JSON, source_uri, file_stem, revision, m3u8_hash, xspf_hash, written_at, created_at, updated_at)` | `kind`: `static`, `smart` (rules), `external` (e.g. ListenBrainz "created for": `source_uri`, refreshed) |
| `playlist_entry(id, uuid, playlist_id, sort_key TEXT, recording_id NULL, pinned_copy_id NULL, hints JSON, resolution, added_at, added_by)` | `sort_key` is a fractional index, so a reorder writes one row. `hints`: title, credit, album, duration, MBID, ISRC, provider URL. `resolution`: `resolved`, `unresolved`, `ambiguous`. **Unresolved entries are kept and shown**, and re-resolved when new files or merges arrive |
| `playlist_member(playlist_id, user_id, role)` | collaborative playlists (owner: possible) |

**Files (owner):**
- Written to `Playlists/<user>/<folder>/<name>.m3u8` **and** `.xspf`, atomically (temp file + rename), after every change.
- A scan that finds a different hash treats it as an external edit and applies it as a new revision. XSPF wins over M3U8. If the DB also changed since the last write, the DB wins and the file is imported as a conflict copy.
- Playlists found elsewhere (`Sync/ListenBrainz_recommendations`: 39 M3U8, 27 JSPF) are imported where they are.
- Export details are in research/09 B7, including a `#EXTCHORUS:` line and a chorus `extension` in XSPF.

## 11. Genres, lyrics, analysis
- **Genres (owner: every source kept apart, plus one curated taxonomy):**
  - `tag(id, name, key)`;
  - `entity_tag(tag_id, weight, source, user_id NULL, recording_id | release_group_id | artist_id)`;
  - `genre(id, uuid, name, mbid, parent_id)`, the taxonomy, seeded from MusicBrainz's genre list;
  - `tag_genre(tag_id, genre_id)`, which maps the raw tags onto the tree.
- **Lyrics (owner: several per song):** `lyrics(id, recording_id, language, kind, synced, body, offset_ms, source, file_id NULL)`, with `kind` ∈ `original`, `translation`, `romanised`.
- **Analysis**, added with its milestone (additive):
  - `recording_analysis` (BPM, key, energy) and `embedding(recording_id, model, vector BLOB)` (bliss, CLAP) for M9;
  - only the per-copy loudness and fingerprint (§4) are in the base.

## 12. Scrobbles, sync and the rest (carried over, re-pointed)
- **The scrobble tables** (`play`, `play_event`, `listen`, `listen_link`, `listen_link_block`, `outbox`, `sink_*`, `mb_lookup`) keep their semantics. Changes:
  - `play.track_id` → `copy_id` (the copy actually heard) + `recording_id`;
  - `listen_link.recording_id` follows redirects; a merge moves the rows, never cascades them away;
  - `listen_link_new` (`0005`) is folded into `listen_link`.
- **Auth tables** (`user`, `device`, `api_key`, `oidc_identity`, `session`) and `play_queue`: unchanged.
- **`change`:**
  - every entity that syncs emits a change, including **tombstones** and **redirects** (an M2 follow-up);
  - the `Change` enum stays exhaustive: adding an entity without its sync case is a compile error.
- **The client mirror** (`chorus-client-core/migrations/0001_mirror.sql`) follows: it stores public uuids and applies redirects.

## 13. Corrections to IDENTITY.md (from research/09)
- A **remaster is the same recording**: IDENTITY §2 listed it among different recordings.
- **ISRC is positive-only**, and a recording can have many. A single `recording.isrc` column is wrong.
- MusicBrainz has **no alias periods** for A Silver Mt. Zion and **no direct GY!BE link**: families are computed from members.
- `SoloProjectOf` is dropped: MusicBrainz models a solo name as the person (Robe).
- Added: redirects; printed track titles; shared credits; the default edition; segments; video copies; raw tag history; roles; works; series.
- AcoustID lookups need a **user key from 2027-01-01**: a config field, for M4.

## 14. What gets built now, and what is only tables
| Built in this refactor | Tables only (feature later) |
|---|---|
| Folded `0001`, `name_key`, the splitter, multi-value tag reading, `file_tags` history, library roots + provenance, copies with segments (CUE parsing), release groups filled by grouping, redirects + journal + review items (store and API), ISRC/MBID evidence, the scanner on the new model, playlists (DB + M3U8/XSPF/JSPF import and export), stars/ratings/exclusions on the new targets, the client mirror on uuids | fingerprint matching (`Fingerprinter` adapter with `fpcalc`, then rusty-chromaprint; M4/M5), video copies and Blu-ray chapters (very end), `credit_role` filled from MusicBrainz (M4), works filled from MusicBrainz (M4), the genre taxonomy seed (M4), lyrics providers (M4), automatic tag writes (M5), device profiles (M3/M6), the review inbox UI (M6) |

**Steps, each ending with a green gate and a commit:**
1. `name_key` + splitter + multi-value tag reading in chorus-domain/services, with regression tests from the real strings (research/09 C5).
2. The new `0001` (store layer only); store tests rewritten; `.sqlx` regenerated.
3. The scanner on the new model: roots, `file`, `file_tags`, copies, segments, release-group grouping, redirects; the real-library scan compared with research/08's numbers.
4. Scrobbles, likes and stars re-pointed; e2e green.
5. Playlists: store, API, files.
6. API DTOs (chorus-wire), OpenAPI blessed, web regenerated, client mirror.
7. Docs: STORE.md, IDENTITY.md (marked implemented), ARCHITECTURE.md, INDEX.md.

**Step A2 in slices** (session 005). The deploy waits for phase C (ROADMAP.md), so `0001` may keep growing until then. Each slice ends with the affected crates green under `docs/scripts/capped.sh`:
1. **Fold** 0002–0006 into `0001`, written as the final state: `listen_link` with its last CHECK, the `listen_link_new` table, and the final listen index. No query changes.
2. **Identity columns:**
   - `uuid` on every entity;
   - `artist_alias.key`/`sort_key`/`kind`, with lookups on the name key instead of `COLLATE NOCASE`;
   - `tag_key` no longer UNIQUE (evidence only; A3 groups with it).
3. **Files and copies:**
   - `library_root`, `file`, `file_tags`, `image`;
   - `local_file` becomes `file` + `copy` (provenance, segments, status), with hidden recordings.
4. **Shared credits:** `artist_credit` + parts replace `release_credit`/`recording_credit`; tracks get their printed credit.
5. **Releases:**
   - `release_group` required, with `default_release_id`;
   - `medium`; the track's printed title and number;
   - release fields (status, date, country, barcode).
6. **Tables only** (no behaviour yet; additive):
   - the journal and its companions: `event`, `redirect`, `review_item`, `match_label`, `user_override`;
   - ids and relations: `external_id`, `mb_redirect`, the artist and recording relations;
   - works, series, `credit_role`, labels;
   - genres and lyrics;
   - per-user data: ratings, exclusions, `copy_preference`;
   - playlists, filled in A5.

Release and recording titles stay in their `*_alias` tables (primary = the title), gaining a `key` column, which keeps the read paths' churn small.

**Measured goals on the real library** (research/08):
- the 12 ISRC-split pairs merge;
- King Gizzard is one artist;
- "A; B" strings become separate artists;
- `release_group` is filled (today 0 rows), with the 12 edition groups grouped;
- all 368 `Originals` files have a provenance;
- `Black Country, New Road` stays one artist.

**Step A3 as built (session 006):** every goal above is met on the real homeserver library (research/08 §"Measured after A3"). What was built:
- title decorations and merge rules (`chorus_domain::title`, `::identity`);
- provenance from the path;
- ISRC/MBID evidence as `external_id`;
- merges through the journal with redirects and exact undo (`merge.rs`);
- the identify stage (`identify.rs`);
- review decisions (`review.rs`);
- one folder, one album.

Deferred:
- **CUE parsing:** the library has no CUE sheet. The schema's segments are ready for one.
- **Edition facts by folder majority:** the first file still decides. No real case needed it.

**Step A4 as built (session 006):**
- `album_star` + `artist_star` → one `star` table on a release group or an artist; an album star is on the group, so every edition shows it, and it follows a group merge.
- `play.track_id` → `copy_id` (the copy the stream served; `browse::served_copy` is the one shared query) + `recording_id`.
- Ratings and exclusions: store (`rating.rs`), changes (`Change::Rating`, `Change::Exclusion`), Subsonic `setRating` and `userRating` on every song, album and artist listed. Exclusions have no Subsonic method; their routes come in A6 (API-SURFACE.md).
- Merges move `play`, `star`, `rating` and `exclusion` rows (the foreign-key coverage test lists them).
- The M2 e2e tests, the LB/Last.fm import tests and the sink tests pass unchanged. That is the exit condition: an import gives the same counts as before.

**Step A5 as built (session 006):** the exit test (`files_mirror_the_db_and_outside_edits_come_back`) is green.
- **Store** (`playlist.rs`, `playlist_mirror.rs`): folders, static and external playlists, ordered entries (`SortKey`, one row per move), members as viewer/editor, access checked on every read and write (no access is `NotFound`), unmatched entries kept with their hints, `Change::Playlist` for the owner and every member.
- **Files** (`chorus_services::playlist_files`): M3U8 (ours, `#EXTCHORUS:` ids), XSPF (`xspf` crate, ids in `<meta>`), JSPF (ours). The mirror goes to `Playlists/<owner>/<folders>/<name>.m3u8` + `.xspf`, written atomically, and rewritten only when the bytes differ.
- **Deviations from §10 above, and why:**
  - The per-playlist hash columns became a `playlist_file` table (path, format, blake3, revision): one playlist has several files, and an imported one keeps its own path.
  - **Conflicts:** §10 planned "the DB wins and the file is imported as a conflict copy". Built instead: when both changed, the file's **additions** are taken and nothing is removed or reordered. No entry is lost, and no second playlist appears for the user to reconcile.
  - "XSPF wins over M3U8" is moot: each file is read back on its own, in path order, and each applies its own edit.
  - Same-named playlists (or names differing only in case, which a FAT phone folds) get the later one's uuid block appended, so two playlists never share files.
- **Pairing without ids:** a file entry with no chorus entry id (an imported or hand-written file) is paired with an existing entry by `EntryHints::identity` (MBID, then location, then artist + title), so a refresh keeps matched entries' ids.
- **Import** (`playlist_files/import.rs`, `chorusd playlist import <user> <dir>`): JSPF > XSPF > M3U8 among same-name siblings; an http(s) `identifier` makes it `external` with that `source_uri`; folders follow the library path; idempotent by `playlist_file` and, for a moved external file, by `source_uri`. Measured in research/11.
- **When files are written:** `chorusd serve` runs the mirror at startup (after `--scan`) and every `--playlist-sync-secs` (default 60; 0 turns it off). `chorusd playlist sync` runs it once. `chorusd scan` never writes to the library. Since session 012 the mirror also stops in read-only library mode, and the library's playlist files are imported after each `serve` scan (design/SETTINGS.md §Slice 5).
- **Left for A6:** the playlist HTTP routes and the Subsonic playlist methods (API-SURFACE.md), and re-matching unresolved entries after a scan.
- **Deleted imports stay deleted** (owner): `delete_playlist` writes a `playlist_import_tombstone` row per source (its files outside `Playlists/`, and its `source_uri`), and the import skips them. `chorusd playlist deleted <user>` lists them; `chorusd playlist restore <user> <source>` lets one come back. The owner's plan is to import, delete the originals by hand, and keep only chorus' files (decisions_owner.md).

## 15. Answered by the owner (2026-12-09)
1. **Hidden songs never reach Subsonic apps.** They appear only in chorus's own clients, with the setting on.
2. **Streamed and cached songs are first-class.** They can be added to playlists and they count in stats, like any song. This is already true by design: playlists and listens attach to the recording, not the copy. "Owned" (a copy of kind `local`) is only a badge and a library filter. It also decides whether a like should fetch a proper copy (E3).
3. **Automatic tag writes cover `Originals` too**, the same as everywhere else, with undo. The owner's condition: **"make sure the certainty calculator is accurate."**
   - Before automatic writes are switched on (M5), the confidence score is calibrated on the real library: hand-labelled pairs from research/08/09 (the 12 ISRC pairs, the 35 same-title pairs, the King Gizzard spellings, the edition groups).
   - The measured precision at the chosen threshold is reported in docs.
   - A write happens only at a threshold that has produced zero wrong merges on that set.

_Updated in session-005 — 2026-12-09 (new: base schema design for review; §15 answered)._
_Updated in session-005 — 2026-12-09 (§3.1 as built)._
_Updated in session-006 — 2026-12-09 (A3 as built)._
_Updated in session-006 — 2026-12-09 (A4 as built)._
_Updated in session-006 — 2026-12-09 (A5 as built)._

_Updated in session-010 — 2026-12-10 (status: built)._

_Updated in session-012 — 2026-12-10 (pointer to read-only library mode)._
