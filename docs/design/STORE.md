# The store (chorus-store) and the scanner

_M1, first part. Written in session 001 (2026-12-08), when the store and scanner were first run against the owner's real library._

## What it is
`chorus-store` is the only code that talks SQL. Everything else (services, jobs, adapters) calls its
repository methods, and they take and return chorus-domain types. `chorus-services::scanner` is the
first user: it turns the files on disk into the library index.

## Database shape (`migrations/0001_schema.sql`)

**Folded again (session 005):** M2's migrations `0002`–`0006` (scrobbles, sink accounts, likes, link management, the listen index) are now sections of `0001_schema.sql`, written as their final state (`listen_link` with the `musicbrainz` method, `listen_by_user_key_time`). Both chains were built in SQLite and every object compared: identical (75 objects). Mentions of "migration 0002–0006" below and in SCROBBLES.md/PERF.md refer to those sections. `0001` keeps changing until the first deploy (after phase C, [ROADMAP.md](../ROADMAP.md)); see [REFACTOR-base-schema.md](../REFACTOR-base-schema.md).

**The migrations were squashed** (session 004, before the first deployment): M1's development migrations 0001–0010 became one file, `0001_schema.sql`, with the final shape. A script built both on empty databases and compared every table, column, CHECK, foreign key and index: identical (37 objects). The old files are in git history up to `a04f3ec`. A database created before the squash won't open (sqlx refuses a changed migration 1): delete it and rescan. **From now on migrations are permanent:** never edit an applied one, add `0002_…`.

| Table | Holds | Rebuildable by a rescan? |
|---|---|---|
| `user` | accounts (multi-user ready, one owner today) | no |
| `artist`, `artist_alias` | artists; every spelling of a name, with exactly one primary | yes |
| `release_group`, `release`, `release_alias`, `release_credit` | albums (MusicBrainz model) | yes |
| `recording`, `recording_alias`, `recording_credit` | the listened-to unit | yes |
| `track` | a recording on a release (disc, number; both nullable, not unique: messy tags) | yes |
| `local_file` | one `Asset::LocalFile`: path, tree, codec, size, mtime, audio properties, `.lrc` sidecar, scan generation | yes |
| `change` | the change log that clients sync from | n/a |
| `scan` | every scan run with its counts | n/a |
| `play`, `play_event` | raw playback (`0002_scrobbles.sql`, M2; [SCROBBLES.md](SCROBBLES.md)) | no |
| `listen`, `listen_link` | counted listens with their submitted text; MessyKey → recording links | no |
| `scrobble_sink`, `outbox`, `sink_ack` | forwarding to ListenBrainz/Last.fm, with the services' acknowledgements | no |
| `listen_link_block` | texts a person unlinked and keeps unlinked: automatic linking skips them (`0005_link_management.sql`) | no |
| `mb_lookup` | MusicBrainz's verdict per text key (matched recording as JSON, or a miss with its next check); global, not per user | no |

**Rules, and why:**
- **`STRICT` tables.** SQLite otherwise stores a string in an integer column without complaint.
- **Enum columns have `CHECK (… IN (…))`** using the wire names from chorus-domain's `wire_enum!`.
  The test `the_schema_accepts_every_domain_enum_value` inserts every `Codec::ALL`, `AliasSource::ALL` and `Tree::ALL` value.
  So adding a variant without a migration fails the gate.
- **Names are aliases, never columns** (Koito's pattern). A partial unique index (`WHERE is_primary = 1`) enforces one primary per entity, mirroring `Aliases` in the domain.
- **Credits are ordered parts** with join phrases. The display string is derived, never stored.
- **Times are Unix milliseconds.**
- **`change.seq` is `AUTOINCREMENT`**, so a sequence number is never reused, even after compaction deletes the newest rows. A client's sync cursor can never point at a different change.

## The single writer
- The **write pool has exactly one connection**, so our own writers are serialised by construction and never fight over the lock with `SQLITE_BUSY`.
  Every write transaction starts with `BEGIN IMMEDIATE`, so it never fails half-way upgrading a read lock.
- The **read pool** (8 connections, `read_only`) never waits on the writer: WAL lets readers see the last commit.
- The plan said "a writer task with a channel". A one-connection pool is the same thing with less code: the pool *is* the queue.
  If batching many small writes from different callers into one transaction ever matters (scrobble bursts), a task in front of the pool can be added without changing the `WriteTx` API.
- **Pragmas:**
  - WAL;
  - `synchronous = NORMAL` (durable except the last commits before a power cut, which a rescan or a client resend recovers);
  - foreign keys on; 5 s busy timeout;
  - 256 MB `mmap_size`; 16 MB page cache per connection; `temp_store = memory`;
  - `PRAGMA optimize` on close.

## `WriteTx`: the change log can't be forgotten
- Repository methods that change synced data are `impl WriteTx` methods, and each calls `record(Change)` next to its SQL.
- `commit()` writes the recorded changes into `change` **in the same transaction**, then announces the newest `seq` on a `tokio::sync::watch` channel (the WebSocket push, later in M1).
- Changes are de-duplicated per transaction: a batch touching one artist 40 times logs it once.
- A dropped `WriteTx` rolls back, and logs nothing.

## Compile-time-checked queries
- Every query is `sqlx::query!` or `query_scalar!`, checked against the real schema.
- Builds use the committed offline data in `.sqlx/` (`SQLX_OFFLINE=true` in `.cargo/config.toml`), so no database is needed to compile.
- **After changing a query or a migration, run `bash docs/scripts/sqlx-prepare.sh`.** It builds `target/sqlx-dev.db` from the migrations and rewrites `.sqlx/`. Commit the result.
- The gate runs it with `--check`, so stale offline data fails the gate.
- sqlx-cli 0.9.1 is installed with `cargo install sqlx-cli --no-default-features --features sqlite,completions --locked`.

## Identity from tags (until MusicBrainz matching, M4)
- **Artist:** by MBID, else by any alias with the same text, ignoring case, else a new artist.
- **Release:** by MBID, else by `tag_key` = normalised (album-artist credit, album).
- **Recording:** by MBID, else by `tag_key` = release key + normalised (artist credit, title, disc.track).
  - The **track position is in the key** so that several "Untitled" or "Interlude" tracks on one album don't merge.
  - The **same album in two trees does merge**: a Spotify `.ogg` and a YT `.opus` of one track are one recording with two assets, which is what tiers and dedup need.
- **Same album, different release MBIDs → one release** (keeps the first MBID). Merging is the safe direction; telling editions apart is M4's job.
  A regression test covers it, because the first real scan crashed on exactly this.
- **One artist string is never split** ("Simon & Garfunkel", "AC/DC"). A multi-valued `ARTISTS` tag gives real parts.
  Join phrases are recovered from the display string when it contains the names in order ("Metric feat. Brie Larson" → `[" feat. ", ""]`); otherwise ", " / " & ".
- **Gaps are filled from the path:** a missing title becomes the file stem, a missing album the folder name, a missing artist "Unknown artist".

## The scanner
Its stages are logged by name with counts and timings:
1. **walk:** lists audio files by extension (lofty then identifies the real format from the content).
   - **Skips tools' hidden entries by their shape:** one leading dot, then a letter, no spaces (`.tuna-incoming`, `.stfolder`, `.Trash-1000`).
   - A bare leading dot is not enough: the library has Metallica's "...And Justice For All", and ".38 Special" is a band. That first version wrongly skipped the Metallica album.
2. **diff:** compares against the index's size + mtime fingerprints. Unchanged files are only stamped with the new scan generation.
3. **read:** lofty in parallel on the blocking pool (one worker per core), cover art not loaded, relaxed parsing. Written in transactions of 256 files.
   An unreadable file is logged with its path and counted, never fatal.
4. **sweep:** only if the walk had no errors. Removes files the scan didn't see, then tracks, recordings, releases and artists left with nothing.
   - **Listens are safe from it (M2):** listens never reference a recording; they keep their text and a MessyKey, and only `listen_link` points at the recording (ON DELETE CASCADE). A sweep unlinks; the resolver links again when the file comes back. Likes (later) still need a guard.

## Measured on the real library (2026-12-08, `~/Music` = the laptop's mirror of `Sync/`)
| | |
|---|---|
| Audio files found | **2,739** (matches coldstore's recorded count exactly) |
| Indexed | 2,739 files → 2,731 recordings, 825 releases, 597 artists |
| Codecs | 1,951 Vorbis (Spotify), 788 Opus (YT) |
| First scan | 8.1 s cold (most of it two batches at 2.6–4.1 s of cold disk reads); writes 30–90 ms per 256 files |
| Rescan, nothing changed | **63 ms** |
| `.lrc` sidecars | 2,256 files have one |
| Recordings with an MBID in the tags | 225 |
| Tracks without a number | 51 |
| Merged copies (one recording, two files) | 8, all correct: Spotify + YT copies, an OST copy, and one true duplicate file (Metallica "To Live Is To Die" under two names), which triage should surface |
| Multi-artist credits with recovered join phrases | 15 |
| Unreadable | 0 after skipping tuna's 4 half-downloaded `.temp.opus` files |

**Rerun on the squashed schema (session 004, M1 wrap-up):** identical counts: 2,739 files → 2,731 recordings, 825 releases, 597 artists, 0 errors. First scan 4.7 s (warm disk), rescan 134 ms. A plain `find` sees 4 more audio files; all 4 are in tuna's hidden staging folder `YTMusic/Tracks/.tuna-incoming/`, which the scanner skips on purpose.

Run it yourself (read-only on the library):
```
cargo build --release -p chorus-server
./target/release/chorusd --db /tmp/chorus.db scan --root ~/Music
./target/release/chorusd --db /tmp/chorus.db stats
```

## Search (history: FTS5, since replaced by chorus-search; see SEARCH.md)
- **Two external-content FTS5 indexes, kept in sync by triggers**, so no Rust path can forget to index:
  - `name_fts` over `name_doc`: one row per alias of every artist and release. Every spelling is searchable.
  - `recording_fts` over `recording_doc`: one row per recording with title + artist credit + release names in one text. A query mixing fields ("simon bridge", "king gizz shang") matches.
    The doc is rebuilt in one SQL statement whenever a recording gains a track (`WriteTx::refresh_recording_doc`).
- **Tokenizer:** `unicode61 remove_diacritics 2` (lagrima = Lágrima), with prefix indexes for 2 and 3 letters.
- **`fts_query`** turns input into `"word"*` terms joined by AND. Input is always quoted, so FTS syntax (`AND`, `"`, `*`, `(`) is plain text, never an error or an injection.
  Nothing searchable (empty, punctuation) means no filter: everything, paged.
- The migration backfills existing databases: the real DB went to 1,426 name docs and 2,731 recording docs on upgrade.

## Next in M1
- the native API (axum + OpenAPI), then OpenSubsonic;
- streaming and the transcode cache;
- auth; sync (`GET /api/sync?since=`) on top of `change`; Connect;
- the perf harness with a synthetic 100k library.

_Updated in [session-001](../memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (migrations squashed)._
_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-08 (M2 scrobble tables)._
_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (0005 tables)._

**Identity columns (A2 slice 2, session 005):**
- every library entity (`artist`, `release_group`, `release`, `recording`, `track`) has a public `uuid` (UUIDv7 as text, UNIQUE), minted by the store (`library.rs::public_id`). Nothing reads it yet; sync, exports and the client mirror move to it later in phase A.
- `artist_alias` carries `key` (`NameKey::artist`), `sort_key` (`key::sort_key`) and `kind` (`AliasKind`). The scanner's artist lookup matches `key` (index `artist_alias_by_key`), no longer `text COLLATE NOCASE`: "King Gizzard & The Lizard Wizard" and "King Gizzard And The Lizard Wizard" are one artist. The artist list orders by `sort_key` (index `artist_alias_primary_by_sort`): case, accents and a leading "The" are ignored.
- `release.tag_key` and `recording.tag_key` are no longer UNIQUE (plain partial indexes): they are evidence. The lookup still groups on them, unchanged, until A3.

**Files and copies (A2 slice 3a, session 005):** `local_file` is gone. In its place:
- `library_root`: one row per top-level folder, created by the scanner on first sight, matched case-insensitively (`Originals` = `ORIGINALS`), with a default provenance (`Provenance::default_for`: ORIGINALS → rip, Sync/Discover → download, SORT → unknown). It replaces the hardcoded `tree` CHECK.
- `file`: every file chorus knows (path, kind, size, mtime, scan generation; `content_hash`/`audio_hash`/`missing_since` are for later steps).
- `copy`: one playable source of a recording (`Asset`), local today; cached/remote/cd and segments (CUE, mixes, Blu-ray chapters) are allowed by the schema. `track_id` is the track the tags named. `lossless` is a generated column, checked against `Codec::class` by a test. A rescan updates the whole-file copy in place, so its uuid survives a retag.
- `file_tags` and `image`: tables only; filled in slice 3c and later.
Behaviour is unchanged in 3a: an unseen file is still deleted with its copies, and `prune_orphans` still deletes empty tracks/recordings. Slice 3b replaces that with "missing + hidden".

**Missing and hidden (A2 slice 3b, session 005):** a file the scan did not see is no longer deleted. `WriteTx::mark_missing` sets `file.missing_since` and turns its copies `missing`; `WriteTx::settle_library` (was `prune_orphans`) then:
- deletes tracks with no copy at all (a retag moved the file);
- **hides** recordings with no present copy, releases with no visible recording, and artists with no visible release (`hidden` columns), and shows them again when a copy returns, with the same ids;
- deletes a recording only when it has no track, no copy, no listen link and no like; releases without tracks and artists without credits as before.
To clients a hidden row looks deleted (a `Delete` change; every list, page, single get and the search index filter `hidden = 0`), and reappearing sends an `Upsert`. The "show hidden" setting needs the mirror on uuids (later in phase A). `counts()` reports visible rows and present files. Before this, a missing file cascaded its recording's listen links away (`listen_link` is ON DELETE CASCADE): that can no longer happen through a scan.

**Raw tag history (A2 slice 3c, session 005):** the scanner reads every tag of a changed file with lofty's format-specific readers (`rawtags.rs`; the generic view drops unknown fields such as Spotify's `spotifyid` or `producer`) and `NewLocalFile.raw_tags` carries the JSON and its blake3 hash. `WriteTx::record_tags` adds a `file_tags` row only when the hash differs from the file's latest version, so every version ever seen is kept once. A file whose raw tags can't be read is still indexed (logged as a warning). Verified on real Opus and Ogg files from the library, and on every other container with converted test files (below).

**Releases, media and printed tracks (A2 slice 5, session 005):**
- **Every release has a release group** (`release.release_group_id NOT NULL`). A group is created per new release with the release's credit and the tags' types (`RELEASETYPE` / `MUSICBRAINZ_ALBUMTYPE`, parsed by `chorus_domain::release::parse_release_types`). Releases whose tags share a release group MBID join one group. A3 does the real edition grouping.
- **Default edition:** `settle_library` → `settle_groups` sets `release_group.default_release_id` for every unpinned group that has a choice. The order is visible first, then owned lossless (a present local copy with `lossless = 1`), then most present copies, then most tracks, then oldest id. `default_pinned = 1` keeps the owner's pick. Groups with a single release skip the ranking. A group's first date is computed on read, not stored.
- **Release fields:** a partial date (`date_year`/`date_month`/`date_day`, from `PartialDate`, preferring the release date over `YEAR` and the recording date), `country` (two upper-case letters), `barcode`, plus `status`, `packaging` and `disambiguation`. Nothing fills those last three yet: lofty has no item key for the status, and M4 brings them from MusicBrainz. The facts come from the first file that creates the release; A3 decides them per folder by majority.
- **`medium`** (`release_id`, `position` = the disc number or 1, `format` from `MEDIA`, `title` from `DISCSUBTITLE`, `disc_id` for M13). Deleted by settle once it has no tracks.
- **`track`** gets `medium_id` and keeps `release_id` for the per-release queries. A composite foreign key `(medium_id, release_id) → medium(id, release_id)` makes the two agree. It also stores the **title and credit as printed** (`title`, `credit_id`), `position` (order on the medium), `number` (printed text) and `duration_ms`. Album track lists, track rows and the text of listens now show the printed title and credit, not the recording's.
- Known gaps: a vinyl-style number such as "A1" isn't parsed yet (the scanner keeps the leading digits only, so `number` is NULL there). Files converted with ffmpeg write some fields under names lofty doesn't map: `TXXX:RELEASETYPE` and `TXXX:MEDIA` in MP3 (Picard writes `MusicBrainz Album Type` and `TMED`), and `DATE` in APEv2 (the standard key is `Year`). The raw tags keep those fields, so a later step can read them.

**Tables only (A2 slice 6, session 005):** the base now holds every table from REFACTOR-base-schema.md §5–§11, which nothing reads or writes yet. They are: artist and recording relations; `credit_role`; works with aliases and `recording_work`; series; labels; `external_id`; `mb_redirect`; release and artist images; `release_video`; the journal (`event`, `redirect`, `review_item`, `match_label`, `user_override`); ratings, exclusions and `copy_preference`; playlists (folders, entries, members); genres (`tag`, `entity_tag`, `genre`, `tag_genre`); and lyrics. `artist` gained `kind` and `disambiguation`, and `recording` gained `version`. Columns that point at one of several entities use `CHECK ((a IS NOT NULL) + … = 1)`, and a unique index over `ifnull(column, 0)` allows one row per target. Each feature that fills a table adds its chorus-domain enum and extends the enum-value test. `album_star`/`artist_star` stay until A4 replaces them with `star` on release groups.

**The scanner on the new model (A3, session 006):**
- **Title decorations** (`chorus_domain::title`): `Title::parse` splits a title into its core and trailing decorations (Remaster, a `RecordingVersion`, Edition, Featuring, Note). A " - …" suffix or a bracket comes off only when it is recognised, so "Tubular Bells - Part One" and "Thick as a Brick (Part 1)" keep theirs. `recording.version` is filled from it.
- **Merge rules** (`chorus_domain::identity`): `judge_recordings` and `judge_groups`, pure, with typed `Evidence`. Recordings: a shared MBID or ISRC merges, two disjoint MBID sets never do; otherwise the same artists, title core and version, not on one release together, within 2 s → merge, within 5 s or a length unknown → review. Groups: a shared group MBID merges, two different ones never do; otherwise the same album artists and title core, then shared recordings or an edition word → merge, a lone "(Live)" or two plain equal titles → review. These are the owner's answers (decisions_owner.md §A3).
- **Lookup at scan time:** MBID → ISRC (any of the file's ISRCs, as `external_id` rows) → tag key → `recording_key` (the tag keys of merged-away recordings, so a rescan of their files finds the survivor).
- **Provenance** comes from the path's shape (`Provenance::infer`): a source folder first (Spotify/YTMusic/Downloads → download, Bandcamp → purchase, CDs → rip, or transcode when lossy), then the tree (`Originals` → rip, lossy in `Sync` → transcode).
- **Merges** (`merge.rs`): `WriteTx::merge` moves every row that references the merged entity, listed in `RECORDING_REFS`/`GROUP_REFS`/`TRACK_REFS`; a test compares the lists with the schema's foreign keys, so a new referencing table fails the tests until it is listed. A row whose twin already points at the survivor is deleted and kept whole in the undo log. Names are copied across as non-primary aliases. Two tracks of one release merge with their recordings. A redirect keeps the old id and uuid resolving, and chains are kept one hop deep. The `event` row stores the evidence, confidence, scorer (`rules-v1`) and the steps to reverse. `WriteTx::undo_event` replays them backwards (a test checks every row comes back byte for byte), writes a `split` event and a negative `match_label`, and the pair is never merged automatically again.
- **The identify stage** (`identify.rs`, between read and sweep): candidates are bucketed by ISRC, MBID and (artists, title core), and only pairs within a bucket are judged; a bucket over 64 is skipped and counted. Merge verdicts are joined with union-find, and each group merges into one survivor (MBID'd first, then the oldest) with one event per merged member. Review verdicts open a `review_item` once. Pairs refused before (an undone merge, a rejected review) are skipped. A second run over an unchanged library does nothing.
- **One folder, one album** (`release_in_folder`): before a new release is created, a release of the same album artist with a file in the same folder is reused when the titles agree once a leading "[1985] " or "Album Artist - " is dropped (`title::album_core`). The clean form becomes the primary title, the others stay aliases. The folder's files are found by a range on the `file.path` index ("dir/" < path < "dir0"). On homeserver it changes nothing: the two splits it was built for turned out to be files with no usable tags (research/08 §"Measured after A3"); "Jordan Lake Sessions: Volumes 1 and 2" / "3 and 4" in one folder stay two releases.
- **Tagless files** (owner: "inherit + review"): the scanner marks an album title it guessed from the folder (`EditionFacts.album_from = AlbumFrom::Path`), and the release's title gets the alias source `inferred`, the weakest. After a scan, `identify_tagless` joins such a release to its folder's album when exactly one tagged release has files directly in that folder and the guessed release has files in no other folder. The join is a **release merge** (`MergeKind::Release`, `RELEASE_REFS`):
  - the release joins the survivor's group (the whole group merges when it was the only edition, so stars and ratings follow);
  - tracks of a recording both releases hold merge;
  - tracks on a disc position the survivor also has move onto its disc, and the emptied disc is kept in the undo log;
  - foreign keys are deferred to commit (`PRAGMA defer_foreign_keys`), because a track's composite key to its disc holds only after both its disc and its release moved.

  It also opens a `merge_releases` review item carrying the merge's `event_id`. `decide_review` **confirms** it (accept) or **undoes** it as the user (reject; `Outcome::Undone`); the undo's negative label keeps it from coming back. Known gap: a merged-away release keeps no tag key, so if a joined file changes on disk, the rescan creates its guessed album again and asks again.
- **Differing ISRCs:** when both recordings carry ISRCs and none is shared, the 2-second rule merges only if a song or album title says remaster (`title::mentions_remaster`); otherwise review. This came from the owner's Moonchild question.
- **Deciding a review** (`review.rs`, `WriteTx::decide_review`): accept merges the pair as the user (`Actor::User`, `Evidence::User` added; undoable like any event), the older entity surviving; reject marks the item rejected, and identify skips rejected subjects forever. Both write a `match_label` (source `review`) for the future scorer. Subjects are uuids followed through `redirect`, so an item opened before a later merge still resolves; a side that no longer exists expires the item. Deciding twice is `StoreError::Refused`. Only `merge_recordings` and `group_editions` are decidable so far. The HTTP/TUI side is A6.

**Per-user data on the new targets (A4, session 006):**
- **Stars** are one table, `star`, on a release group or an artist (exactly one, a CHECK; one row per target, a unique index). Starring any edition stars its group (`WriteTx::star_album` resolves the release), so `Store::personal` shows every edition as starred. The change is `Change::AlbumStar { group }`.
- **Plays** record the copy heard (`play.copy_id`, the copy `browse::served_copy` picks, the same query the stream uses) and its recording (`play.recording_id`). A copy can go while the recording stays. A play id resent with a track of the same recording is the same play; another recording, or a track that doesn't exist, is `PlayRefusal::OtherTrack`.
- **Ratings and exclusions** (`rating.rs`): `WriteTx::set_rating` (1–5 `Stars`, `None` removes; the same value again changes nothing) and `set_exclusion` (scope `shuffle_radio`), on a `rating::Target` (recording, release group or artist). Changes: `Change::Rating` / `Change::Exclusion`, private, scope `playlists`. `Store::personal` maps ratings onto Subsonic's ids (a recording's rating onto each of its tracks, a group's onto each edition) for `userRating`.
- **Merges move all of it:** `play.recording_id` is in `RECORDING_REFS` and `star.release_group_id` in `GROUP_REFS`. When both sides were rated or starred, the survivor's row stays and the other is kept in the undo log (tests in `like.rs` and `rating.rs`).

**Playlists (A5, session 006):**
- `playlist.rs`: folders (`create_playlist_folder`, `ensure_playlist_folders` find-or-create a chain), `create_playlist` (static) and `create_external_playlist` (with `source_uri`), rename/delete, members, entries (add at a `Place`, move one, remove), `set_entry_match`, and the reads. Access (`chorus_domain::playlist::Access`) is checked in the store; no access is `NotFound`.
- `playlist_mirror.rs`: what the file writer needs (`entry_facts`, `playlist_place` with uuid and `source_uri`), lookups for reading files back (`recording_by_uuid`; `recording_at_path`, exact then ASCII-caseless, one file only), the `playlist_file` rows (`record_playlist_file`, `forget_playlist_file`, `playlist_at_path_nocase` for mirror-path collisions), `playlist_by_source`, and `apply_file_edit` (`Desired::Keep | New`; rekeys only when the order changed).
- `recording_by_mbid` / `recordings_by_isrc` read `external_id`, so a merged-in recording's ids are found.

**Testing the raw tag reader on every format (session 005):** the owner's laptop library has only Opus and Ogg, so two FLACs from `~/Downloads` were copied, given unusual tags with ffmpeg (`ARTISTS` with two names, `ISRC`, `MUSICBRAINZ_TRACKID`, `RELEASETYPE`, `MEDIA`, `BARCODE` and a made-up `CHORUS_TEST_CUSTOM`), then converted with ffmpeg into MP3 with ID3v2.4 + ID3v1, MP3 with ID3v2.3, Ogg Vorbis, Opus and WavPack (APEv2). The M4A was written the way Picard tags one: ffmpeg's standard `ilst` atoms, plus the custom fields as iTunes freeform atoms (`----:com.apple.iTunes:…`) added with mutagen. ffmpeg's own `-movflags use_metadata_tags` writes QuickTime `mdta` keys instead, which no tagger uses, so it's not a fair test. `CHORUS_TAGTEST_DIR=<dir> cargo test -p chorus-services --lib every_format_keeps_unknown_keys -- --ignored` checks that the custom key, ISRC and title survive in every file, plus the cover in FLAC, MP3 and M4A. It found two bugs, both fixed:
- WavPack, Monkey's Audio, Musepack, WAV and AIFF went through lofty's generic view, which drops unknown keys. They now use their native readers (APEv2, ID3v2).
- MP4 fourccs were decoded as UTF-8, so iTunes' `©nam` (byte 0xA9) became `\u{fffd}nam` and every standard iTunes key lost its name. They're now decoded as Latin-1, as iTunes does (unit test `itunes_keys_keep_their_copyright_sign`).

Measured: 900–1,480 bytes of JSON per file (ID3v2.4 + ID3v1 is the largest).

**Shared credits (A2 slice 4, session 005):** `release_credit` and `recording_credit` are replaced by `artist_credit` + `artist_credit_part`, shared rows as in MusicBrainz: `release.credit_id` and `recording.credit_id` point at one, and the same credit (same artists, names and joins; `credit_key`) is stored once. The "by artist" album order walks `artist_credit_part_first_by_name` then `release_by_credit`, ordering ties by credit then release id. `settle_library` deletes credits nothing uses before deciding which artists are uncredited.

**Migration 0006 (`0006_listen_key_time.sql`, session 004 night):** `listen_by_user_key (user_id, messy_key)` replaced by `listen_by_user_key_time (user_id, messy_key, listened_at)`, so per-key aggregates (the unlinked report, the review of links) read the index alone. Why and the measurements: [PERF.md §"Scrobbles at 100k"](PERF.md#scrobbles-at-100k-m2-hardening-session-004-night-of-2026-12-09).

_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (migration 0006)._
_Updated in [session-005](../memory/sessions/session-005-2026-12-09.md) — 2026-12-09 (0002–0006 folded)._
_Updated in [session-005](../memory/sessions/session-005-2026-12-09.md) — 2026-12-09 (A2 slices 2–5: uuids, alias keys, files and copies, hidden, raw tag history, shared credits, releases and media; raw tag format test)._
_Updated in [session-006](../memory/sessions/session-006-2026-12-09.md) — 2026-12-09 (A3: merges, journal and undo, ISRC evidence, the identify stage)._
_Updated in [session-006](../memory/sessions/session-006-2026-12-09.md) — 2026-12-09 (A4: stars on groups, plays on copies, ratings and exclusions)._
_Updated in [session-006](../memory/sessions/session-006-2026-12-09.md) — 2026-12-09 (tagless files: inherit + review; release merges)._
_Updated in [session-006](../memory/sessions/session-006-2026-12-09.md) — 2026-12-09 (A5 playlists)._
