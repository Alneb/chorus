# The store (chorus-store) and the scanner

_Written in session 001 (2026-12-08), when the store and scanner first ran against the owner's real library. Rewritten as "as built" in session 010 (ROADMAP step A7), after the base schema refactor (A1–A6), several library directories, the schema audit and several scrobble accounts. How it got here is kept at the end (§Build history)._

**Status:** built. The schema is `crates/chorus-store/migrations/0001_schema.sql`: one file, about 1,500 lines, 78 tables and 7 triggers. The schema audit ([SCHEMA-AUDIT.md](../history/SCHEMA-AUDIT.md)) was applied in session 009, so the keys and shape of every existing table are meant to be final; new features add tables (§The one-file rule).

## What it is
- `chorus-store` is the only crate that talks SQL. It owns the schema, the single writer, the change log and every query.
- Repository methods take and return chorus-domain types. An enum read back from the database goes through its `wire_enum!` parser, and a value it doesn't know is `StoreError::Corrupt`, never a silent default.
- Its users: `chorus-services` (the scanner, scrobbles, playlist files, playback), the adapters `chorus-api` and `chorus-subsonic` (reads, and per-user writes through `WriteTx`), and `chorusd` itself (the admin commands). [ARCHITECTURE.md](../ARCHITECTURE.md) says where the adapters call the store directly, and why that differs from the original hexagonal rule.
- Module map (`crates/chorus-store/src/`):

| Module | Owns |
|---|---|
| `lib.rs` | opening the database (pragmas, the two pools, migrations), `Store::write` |
| `write.rs` | `WriteTx`: the write transaction and the change log |
| `sync.rs` | reading the change log back (`GET /api/sync`), the sync window |
| `uid.rs` | public uuids: `resolve_uid` (live, moved through `redirect`, or unknown), row id → uuid |
| `library.rs` | the library index: identity from tags, files and copies, settle (hide, never delete) |
| `identify.rs`, `merge.rs`, `review.rs`, `edit.rs`, `credit_rule.rs` | the identify stage, merges and their exact undo, review decisions, manual edits, credit rules |
| `journal.rs` | reading curation state: the review inbox, the library journal, job counts |
| `browse.rs`, `catalog.rs`, `search.rs` | read models: flat Subsonic-shaped rows; the library as modelled (groups, editions, copies, profiles); the documents for the search index |
| `scan.rs`, `library_dir.rs` | scan runs and generations; library directories |
| `auth.rs` | users, devices, API-key hashes, sessions, password hashes |
| `versions.rs`, `fragments.rs` | versions of one song pointing at it; pieces of an edition put into it |
| `queue.rs` | the Connect play queue (versioned, compare-and-swap) |
| `scrobble.rs`, `links.rs`, `sink.rs`, `jobs.rs` | plays, listens and the listen outbox; link management and the MusicBrainz cache; scrobble accounts; outbox jobs other than listens |
| `like.rs`, `rating.rs`, `mark.rs` | likes and stars; ratings and exclusions; the per-user journal of marks |
| `copy_pin.rs`, `copy_rule.rs` | which copy plays: per-user pins and rules |
| `playlist.rs`, `playlist_create.rs`, `playlist_entry.rs`, `playlist_access.rs`, `playlist_folder.rs`, `playlist_mirror.rs` | playlists: listing, naming and deleting them; making and copying; their entries; who may do what, sharing and handing over; folders; what the file mirror needs |
| `settings.rs`, `server_settings.rs` | per-user settings; server settings (journaled) |

## The one-file rule
- **Until the first deploy, `0001_schema.sql` is edited in place.** Nothing is deployed (the deploy waits for the end of phase C, [ROADMAP.md](../ROADMAP.md)), and dev databases are deleted and rebuilt by a rescan. sqlx refuses to open a database whose migration 1 changed, which is the intended failure: delete it and rescan.
- **From the first deploy on, migrations are permanent:** never edit an applied one; add `0002_…`.
- **What "final" means** (owner, session 008; [SCHEMA-AUDIT.md](../history/SCHEMA-AUDIT.md) §"What final really means in SQLite"): every existing table's keys, `NOT NULL`s, `ON DELETE` actions and `CHECK` lists are right now, because changing them later is SQLite's 12-step table rebuild, which is dangerous on parent tables whose cascades would fire. What stays cheap later, and may therefore wait: new tables, new indexes, new nullable columns, new `NOT NULL DEFAULT` columns, new triggers.
- So uniqueness rules that might change are **named `CREATE UNIQUE INDEX`es** (droppable in one line), not inline `UNIQUE`s: `user_name`, and every "one per target" rule.
- Earlier squashes, for the record: M1's development migrations 0001–0010 were squashed into one file in session 004 (37 objects compared identical), and M2's 0002–0006 were folded in during session 005 (75 objects compared identical). "Migration 0002…0006" in older docs and module comments names sections of `0001` now.
- **Added in stage 4 of applying the audit** (session 009): the table `device_setting(device_id → device ON DELETE CASCADE, key, value JSON, updated_at, PRIMARY KEY (device_id, key))`, a device's own overrides of its user's settings (today only `stream_quality`), and the user setting `stream_quality` (§Settings).

## Conventions, and why
- **`STRICT` tables.** SQLite otherwise stores a string in an integer column without complaint.
- **Enum columns carry `CHECK (… IN (…))`** with the wire names of chorus-domain's `wire_enum!` types. Tests insert every `ALL` value (`the_schema_accepts_every_domain_enum_value` in `library.rs`, and the same in `catalog.rs` and `scrobble.rs`), so adding a variant without the schema fails the tests. The lists a planned feature would extend were extended in the audit, because a CHECK can't be altered without a rebuild.
- **Open sets stay text, checked in Rust:** setting keys (audit answer 1: a new setting needs no schema change), `device.scopes` (comma-separated `Scope` names), `change.entity`, `match_label.kind`, `image.mime`.
- **Names are aliases, never columns** (Koito's pattern): `artist_alias`, `release_alias`, `recording_alias`, `work_alias`, each with exactly one primary per entity (a partial unique index `WHERE is_primary = 1`, mirroring `Aliases` in the domain). Every alias has a `source` (`user`, `musicbrainz`, `file_tag`, `provider`, `scrobble`, `inferred`); a `user` fact is never overwritten by a scan.
- **Credits are shared, ordered parts** (`artist_credit` + `artist_credit_part`, MusicBrainz's model): position, artist, the name as credited, join phrase. The same credit is stored once (`artist_credit.key`); the display string is derived, never stored.
- **"Exactly one target"** is a set of nullable foreign keys with `CHECK ((a IS NOT NULL) + (b IS NOT NULL) + … = 1)`, never a polymorphic `(kind, id)` pair, so foreign keys and cascades still work. "One row per target" is a unique index over `ifnull(column, 0)` (NULLs are all distinct to SQLite).
- **JSON columns** are `CHECK (json_valid(…))`, and arrays also check `json_type`. They hold what is read and written whole and never queried inside (the queue, tag versions, evidence, undo logs, setting values).
- **Derived values are generated columns**, never set by hand: `copy.lossless` and `copy.pick_rank` from the codec and audio properties.
- **Times are Unix milliseconds** (`UnixMs`). Calendar dates are partial: `release.date_year/month/day` (three integers, with CHECKs that a month needs a year), and `artist_relation.begin_date/end_date` as MusicBrainz text (`YYYY`, `YYYY-MM`, `YYYY-MM-DD`).

## Keys: row ids inside, uuids on the wire
- **Every table has an integer row id** (fast joins). It never leaves the server: the API, Subsonic, the change log's `uid` column, the client mirror and exports name things by a **public UUIDv7**, stored as 36-character text, minted by the store, never reused, never derived ([REFACTOR-public-ids.md](../history/REFACTOR-public-ids.md)).
- **Tables with a uuid:** `user`, `artist`, `artist_credit`, `release_group`, `release`, `recording`, `track`, `library_dir`, `copy`, `device`, `listen`, `scrobble_account`, `work`, `series`, `label`, `event`, `review_item`, `copy_rule`, `playlist_folder`, `playlist`, `playlist_entry`, `genre`, `lyrics`. A `play`'s primary key is itself a uuid the client mints, so an offline client can send events later.
- **Named by a natural key instead:** stars, ratings, exclusions and copy pins (user + target), `liked`, `listen_link` (user + text key), settings (owner + key), `image` (content hash), `session` and `api_key` (token hashes).
- In Rust, `Id<T>` is the row id and `Uid<T>` the public one: different types, so passing one where the other belongs fails to compile.
- **Merged-away ids keep resolving.** A merge writes `redirect(entity, old_id, new_id, old_uuid, event_id)`, flattened at merge time so one hop always reaches the survivor. `Store::resolve_uid` answers `Live`, `Moved(survivor)` or `Unknown`; the API turns `Moved` into a 308, Subsonic follows it silently.
- **Deleted rows keep their uuid nameable.** Triggers copy the uuid of a deleted artist, release group, release, recording, track, copy, playlist or listen into `retired_uid(entity, id, uuid)`, so the `delete` change a client receives still names the uuid it knows. Works and the rest have uuids but no trigger yet (cheap to add when they get their own sync changes). [G-061]
- **`AUTOINCREMENT` where an id is written into text or a reused id would mislead:** `user` (ids appear in `event.actor = 'user:<id>'`, journal payloads and `sink_job.subject`; a new user must not inherit a deleted user's journal), `scrobble_account` (a reused id would hand a removed account's late answers to a new one), and `change.seq` (a sync cursor must never point at a different change). A `listen` has no `AUTOINCREMENT` but follows the same rule: `insert_listen` takes the id above every living and deleted (`retired_uid`) one, since an outbox answer or a `listen:<id>` delete job may still be about the deleted listen. Everywhere else SQLite may reuse the highest id, which is harmless.

## The tables, by group
"Rebuildable" means a rescan of the files recreates it; everything else is user data or history and must be backed up.

| Group | Tables | Holds | Rebuildable |
|---|---|---|---|
| Users | `user` | accounts: uuid, name (unique case-insensitively, no `@`, so a local name never looks like a user on another server), admin and curator flags, argon2id password hash, a session generation, `disabled_at` | no |
| Library identity | `artist`, `artist_alias`, `artist_credit`, `artist_credit_part` | artists (kind, disambiguation, MBID, `hidden`), every spelling with its name key and sort key, shared credits | yes, except `user` aliases and the effects of merges and edits, which live in the journal |
| | `release_group`, `release`, `release_alias`, `medium`, `track` | albums (MusicBrainz model): the group with its types and default edition; editions with partial date, country, barcode, status; discs; tracks with the title, number and credit **as printed** | yes (same exception) |
| | `recording`, `recording_alias`, `recording_key` | the song as performed (version, duration, first ISRC as a lookup cache), and the tag keys of recordings merged into it | yes (same exception) |
| Files and copies | `library_dir`, `library_root`, `file`, `file_tags`, `image`, `copy` | the scanned folders, their top-level folders with a default provenance, every file chorus knows, every version of its raw tags, pictures by hash, every playable source of a recording | mostly: `library_dir` is configuration, and `file_tags` keeps history a rescan can't recreate |
| Sync and scans | `change`, `scan` | the change log clients sync from; every scan run with its counts and generation | n/a |
| Devices and sessions | `device`, `api_key`, `oidc_identity`, `session`, `play_queue` | clients with kinds, scopes and generations; API-key hashes; OIDC subjects; browser session hashes; the Connect queue (one per user, one JSON document) | no |
| Scrobbles | `play`, `play_event`, `listen`, `listen_link`, `listen_link_block`, `mb_lookup` | raw playback, counted listens with their submitted text, text-key → recording links, keys a person keeps unlinked, MusicBrainz's verdict per text | no |
| Forwarding | `scrobble_account`, `outbox`, `sink_ack`, `sink_job` | each person's scrobble accounts (a protocol at an address), one delivery per (listen, account), the services' acknowledgements, like and delete jobs | no |
| Marks | `liked`, `star`, `rating`, `exclusion` | love/hate per recording (or per text/MBID while unlinked), stars on release groups and artists, 1–5 ratings, shuffle/radio exclusions | no |
| Which copy plays | `copy_preference`, `copy_rule` | song pins (every edition, or one), and rules per level and network | no |
| Journal and curation | `event`, `redirect`, `retired_uid`, `review_item`, `match_label`, `user_override`, `credit_rule` | every identity change with evidence and undo, merged-away ids, deleted uuids, the review inbox, training labels, scalar locks, the owner's readings of printed credits | no |
| Settings | `server_setting`, `user_setting` and `device_setting` | runtime server settings (journaled), per-user settings, per-device overrides | no |
| Playlists | `playlist_folder`, `playlist`, `playlist_entry`, `playlist_member`, `playlist_file`, `playlist_import_tombstone`, `playlist_deleted` | folders; playlists (static, smart, external, generated); ordered entries pointing at recordings; members; the files that mirror them; deleted imports | no |
| Tables only (filled by later milestones) | `artist_relation`, `credit_role`, `work`, `work_alias`, `recording_work`, `series`, `release_group_series`, `label`, `release_label`, `external_id`, `mb_redirect`, `release_image`, `artist_image`, `release_video`, `tag`, `entity_tag`, `genre`, `tag_genre`, `lyrics` | see §Tables only (`external_id` is already in use) | — [G-057] |

## The single writer
- The **write pool has exactly one connection**, so our own writers are serialised by construction and never fight over the lock with `SQLITE_BUSY`. Every write transaction starts with `BEGIN IMMEDIATE`, so it never fails half-way upgrading a read lock.
- The **read pool** (8 connections by default, `read_only`, all opened at start: a lazily opened one made the first request after start-up take about a second) never waits on the writer: WAL lets readers see the last commit.
- The plan said "a writer task with a channel". A one-connection pool is the same thing with less code: the pool *is* the queue. If batching many small writes from different callers into one transaction ever matters (scrobble bursts), a task in front of the pool can be added without changing the `WriteTx` API ([ADR 0008](../adr/0008-single-writer-pool-and-offline-sqlx.md)).
- **Pragmas:** WAL; `synchronous = NORMAL` (durable except the last commits before a power cut, which a rescan or a client resend recovers); foreign keys on; 5 s busy timeout; 256 MB `mmap_size`; 16 MB page cache per connection; `temp_store = memory`; `PRAGMA optimize` on close.
- **The single writer makes check-then-write atomic**, which several rules rely on instead of a UNIQUE index: listen de-duplication (a time window can't be an index), one like per user and target (a rescan's `SET NULL` could make two rows collide), the queue's version check.

## `WriteTx` and the change log
- **Repository methods that change synced data are `impl WriteTx` methods**, and each calls `record(Change)` next to its SQL, so a caller can't forget it. `commit()` writes the recorded changes into `change` **in the same transaction**, then announces the newest `seq` on a `tokio::sync::watch` channel (the `/api/events` WebSocket push). A dropped `WriteTx` rolls back and logs nothing.
- **Changes are de-duplicated per transaction:** a batch touching one artist 40 times logs it once. Every row a transaction stamps uses the transaction's one `now`.
- **`Change`** (chorus-domain `change.rs`) is an exhaustive enum. `Artist`, `Release`, `Recording` and `Assets` (a recording's copies changed) are shared; `Playlist`, `Like`, `AlbumStar` (on a release group), `ArtistStar`, `Rating`, `Exclusion`, `Listen`, `Queue`, `Device`, `Request`, `Settings`, `CopyPin` and `CopyRules` are private to one user. `Change::visibility` is an exhaustive `match`, so a new variant must decide who sees it. A shared change has `change.user_id` NULL.
- **`change.uid`** is filled at commit with the entity's public uuid (looked up live, then in `redirect`, then in `retired_uid`), so a delete still names what the client holds. `GET /api/sync` serves `ChangeDto`s that name entities by uuid only.
- **A merge is a `Delete` of the merged-away entity plus an `Upsert` of the survivor** (and of the releases and recordings that point at it). There is no "redirect" change: a client that still holds the old uuid gets a 308 when it refetches, and the client mirror replaces the document with the survivor's.
- **Hidden rows look deleted to clients:** hiding sends a `Delete`, showing again an `Upsert` with the same uuid (§Hidden, never deleted). A user with `show_hidden` on reads them through the catalogue routes.
- **Sync window:** `SyncWindow::admits(cursor)` refuses a cursor older than the compaction floor (`compact_changes`, hourly: older than 60 days, the newest 50,000 stay) or newer than anything this database issued (a restored or replaced database); the client then re-snapshots. Details: [SYNC.md](SYNC.md). [G-043]

## The journal: events, undo, redirects, review
- **`event`** records every identity change, by anyone: `actor` (`user:<id>`, `scan`, `auto`, `provider:<name>`), `kind` (merge, split, rename, relink, tag_write, set_override, relation_add/remove, copy_retire, copy_add, credit_rule, mark, setting, library_dir, file_move, acquire, playlist), a JSON payload, typed `evidence`, and the learned scorer's hooks (`features`, `scorer`, `confidence`; today's scorer is the rule set `rules-v1`). `undone_by` links an undone event to its undo.
- **Two kinds of undo:**
  - **Row replay** for the library (merges, edits, credit rules, settings, library directories): the event's `undo` log lists every row it inserted, updated or deleted, with the old values (`Step::Inserted | Updated | Deleted`), and `WriteTx::undo_event` replays them backwards. A test checks that every row comes back byte for byte. An undone merge writes a `split` event and a negative `match_label`, and identify never merges that pair automatically again.
  - **Semantic undo** for a user's own marks (`mark.rs`): the earlier value of a like, star, rating or exclusion is set again through the normal write path, so the sync changes and the like's outbox jobs happen too. Refused when the mark changed since. Row replay would have skipped the outbox ([MANUAL-EDITS.md](MANUAL-EDITS.md)).
- **Merges** (`merge.rs`) move every row that references the merged entity, listed in `*_REFS` tables per kind (recording, release group, release, track, artist, credit). `the_reference_lists_cover_every_foreign_key` compares those lists with the schema's foreign keys, so **a new table that references a library entity fails the tests until it is listed**. A row whose twin already points at the survivor is deleted and kept whole in the undo log. Names are copied over as non-primary aliases; a merged artist's MBID is kept as an `external_id` of the survivor and a merged recording's tag keys in `recording_key`, so a rescan of the old files finds the survivor instead of recreating the old entity. During a release merge, foreign keys are deferred to commit (`PRAGMA defer_foreign_keys`), because a track's composite key to its disc only holds after both have moved.
- **`review_item`** is the quiet inbox: what chorus wasn't sure enough to decide alone, with subjects (uuids, followed through `redirect`, so an item survives later merges), evidence, confidence and state (`open`, `accepted`, `rejected`, `expired`). Decidable today: `merge_recordings`, `group_editions`, `merge_releases`. Accepting merges as the user (`Actor::User`, undoable); rejecting keeps the pair apart, as a `separate` event whose undo opens the question again. Both write a `match_label`. The other kinds are in the CHECK for M4/M5.
- **`match_label`** keeps every decision as training data for the learned scorer (M5): reviews, undone automatic merges (negatives), and a hand-labelled holdout (`source = holdout`, never trained on).
- **`user_override(entity, id, field, value, event_id)`** is the lock a manual edit leaves: the value is written into the entity's column, and recomputations (settle, rescans) respect the lock. Renames are `user` aliases made primary instead. A moved track's lock is `user_override('track', id, 'release')`.
- **`credit_rule(text, parts)`** is the owner's reading of a printed credit (one name made several, or several made one), applied when written and on every scan; the parts must spell the text exactly ([MANUAL-EDITS.md](MANUAL-EDITS.md)).

## Hidden, never deleted
- After a scan, `WriteTx::mark_missing` sets `file.missing_since` on the files the scan didn't see and turns their copies `missing`. `WriteTx::settle_library` then:
  - deletes tracks with no copy at all (a retag moved the file);
  - **hides** recordings with no present copy, releases with no visible recording, and artists with no visible release or recording (`hidden` columns), and shows them again, with the same ids and uuids, when a copy returns;
  - deletes a recording only when nothing points at it: no track, copy, listen link, like, play, rating, exclusion, copy pin, playlist entry or curator lock. An artist a user starred, rated or excluded stays, hidden;
  - re-ranks the default editions of groups that aren't pinned (`settle_groups`), recording the sync change.
- Why: listens, likes, ratings, playlists and stats attach to recordings, and a disk that is unmounted for a day must not erase them. The cascades from library rows into user data therefore fire only on an explicit purge, or when a library directory is removed with "forget".
- `counts()` reports visible rows and present files.

## Files, copies and library directories
- **`library_dir`** is a folder the server scans: `uuid`; `kind` (`path` only today: web/WebDAV locations may come later without reshaping the table); `role` (`library`, with `stream_cache` and `staging` reserved for discovery and for M5's arrivals); an absolute `path`; a label; `enabled`. Every directory is visible to every user; per-user access would be one join table (`user_library_dir`), wanted later. `chorusd --root` seeds the first directory once, while the table is empty; the admin API and `chorusd dir …` manage the rest ([REFACTOR-library-dirs.md](../history/REFACTOR-library-dirs.md)). [G-045]
- **`library_root`** is a top-level folder *inside* a directory, created by the scanner the first time it sees one, matched case-insensitively (a case mismatch between two spellings of one folder once left 368 files without a provenance), with a `default_provenance` and room for sub-path rules.
- **`file`** is every file chorus knows: `(dir_id, path)` unique, the path relative to its directory (`LibPath`). The store hands both out together as a `FileLoc`, whose `abs()` is how a stored file becomes a real path; where only the directory's id is kept (`library_op_item`), `LibDirs` finds it. `kind` (audio, video, playlist, lyrics, image, cue, log, other); size and mtime (the scanner's fast path); `seen_scan`; `missing_since`. `content_hash` and `audio_hash` (a checksum of the decoded audio that a retag doesn't change) are columns for later steps. [G-058]
- **A scan names its directory** (`scan.dir_id`): it may only see, add or mark missing that directory's files. Scanning directory B never marks A's files missing (a regression test). A directory that isn't readable (an unmounted disk) is skipped with a warning and keeps its files.
- **`file_tags`** keeps every version of a file's raw tags ever seen: a new row only when the blake3 hash of the structured JSON changes, whoever changed them. The JSON keeps every tag block of the file, every value of multi-value fields, native keys and descriptions, and pictures by hash ([REFACTOR-base-schema.md](../history/REFACTOR-base-schema.md) §3.1).
- **`copy`** is one playable source of a recording (`Asset`):
  - `kind`: `local` (a library file), `cached` (a cached stream), `remote` (stream only: `provider` + `provider_ref`), `cd` (a disc id and track); `media`: audio or video;
  - an optional segment (`segment_start_ms`/`segment_end_ms`: CUE albums, DJ mixes, Blu-ray chapters, a YouTube "full album") and `stream_index` (one audio stream of a multi-stream file);
  - `provenance` (rip, rip_verified, transcode, download, purchase, stream_cache, stream, upload, capture, unknown) and `provenance_of` (the copy it was transcoded from);
  - codec, bitrate, sample rate, bit depth, channels, duration; loudness, fingerprint and measured quality (filled later); `status` present, missing or retired; [G-010, G-017]
  - `track_id`: the track the file's tags named.
  - One copy per (file, segment, stream) and per (provider, ref, segment): unique indexes.
- **`pick_rank`** is the default "which copy plays" order in one generated column: lossless first, then bit depth, sample rate, bitrate (a missing value counts 0, so a lossless file without a bitrate still beats any lossy one). Every "which copy plays" query orders by it: one definition. A user's pins and rules override it (§Marks and which copy plays).
- A rescan updates the whole-file copy in place, so its uuid survives a retag.

## Scrobbles, accounts and the outbox
Details and the rules: [SCROBBLES.md](SCROBBLES.md), [REFACTOR-scrobble-accounts.md](../history/REFACTOR-scrobble-accounts.md).
- **`play` / `play_event`:** one playthrough on one device (a client-minted uuid), with the copy heard and its recording kept apart (a copy can go while the recording stays), and its raw events keyed `(play_id, seq)`, so a resent event is ignored. CHECKs tie `to_ms` to seeks and `reason` to ends, as the domain enum's variants do.
- **`listen`:** a counted listen with its uuid and the text as submitted, kept forever, plus a `MessyKey` (blake3 of the normalised artist, title and release). A listen **never points at a recording**: `listen_link (user, messy_key) → recording` does, so relinking one key relinks every listen with it, and a scan that drops a recording only unlinks. `origin` (`played`, `external`, `imported`) is tied by CHECKs to `device_id` and `import_source`. Duplicates are refused inside the write transaction (`same_listen`).
- **`scrobble_account`:** any number per person, each a **protocol at an address** (`listenbrainz` covers listenbrainz.org, Koito, Maloja, a self-hosted LB; `lastfm` covers last.fm and Libre.fm), unique per (user, protocol, base URL). The credential is sealed (XChaCha20-Poly1305 under a key derived from the server key, its AAD bound to user, protocol and base URL, so a sealed value copied onto another row doesn't open). `generation` is bumped with every new credential, so a late answer about the old one never marks the account broken. `state` is `active` or `needs_auth` (deliveries held without contacting the service).
- **`outbox` (listen, account)** and **`sink_job`** (likes and listen deletes, one job per account, coalesced per subject while pending) share one state machine (`Delivery`: pending, sent, failed, held), with a lease on claimed rows so a crash retries. **`sink_ack`** is written in the same transaction that marks a delivery sent and checked again when claiming: an acknowledged listen is never sent to that account again. Removing an account drops its queue (`ON DELETE CASCADE`); disabling keeps it. A CHECK makes a Last.fm delete job impossible.

## Marks and which copy plays
- **`liked`:** love or hate per user and recording; while unlinked, per text key or recording MBID. The text is kept for every like, so a like survives a rescan (`recording_id ON DELETE SET NULL`, then relinked like a listen). Uniqueness is kept by the store in the transaction, not by an index (a constraint failing inside the scanner's delete would stop the scan).
- **`star`** is on a release group or an artist (exactly one): starring any edition stars its album, so the star survives a rescan that recreates an edition and follows a group merge. Not forwarded (neither service has album or artist loves).
- **`rating`** (whole stars 1–5, audit answer 9) and **`exclusion`** (scope `shuffle_radio`; `recommendations` and `release_radar` reserved) target a recording, a release group or an artist.
- **`copy_preference`** pins one copy of a recording for a user, on every edition (`release_id` NULL) or on one edition, where it beats the every-edition pin. **`copy_rule`** chooses at a level (edition, album, artist, everything; narrower wins) and on a network (`any`, `wifi`, `mobile`) by a preference: a codec, lossless, the smallest, a provenance, or a stream. Never a folder: folders move when the library is reorganised, a copy's origin doesn't (audit answer 4). Applied by `browse::served_copy` through `chorus_domain::copy_rule::resolve`, the one query every stream uses ([COPY-RULES.md](COPY-RULES.md)).
- Every change to a like, star, rating or exclusion is a private `mark` event in the per-user journal (§The journal).

## Settings
[SETTINGS.md](SETTINGS.md) has the design.
- **`server_setting(key, value JSON, updated_at, event_id)`:** runtime settings edited by admins, journaled (one `setting` event per change, undoable), applied live through a `watch` channel. Keys today: `outbox_interval_secs`, `playlist_sync_secs`, `playlist_dir`. Seeded once from the command line; after that the database wins. Bootstrap (database path, server key, listen address, auth mode) stays on the command line on purpose.
- **`user_setting(user_id, key, value JSON, updated_at)`:** a person's own settings; a missing row is the default. Keys: `show_hidden`, and `stream_quality` (below). Not journaled (a preference isn't library history); synced as `Change::Settings`.
- **`device_setting(device_id, key, value JSON, updated_at)`** (stage 4 of applying the audit, session 009): a device's overrides of its user's settings. Today only `stream_quality`: the user's setting is a preset per network (Original, High, Normal, Low, with MP3 variants for players without Opus), and one device (a phone) can override it. *Which* copy plays stays the copy rules' business; this is only how the chosen copy is delivered.
- **Keys are checked by the program, not the schema** (audit answer 1): `SettingKey` and `ServerSettingKey` in `chorus_domain::settings`, so a new setting needs no schema change. An unknown key read back is corruption.

## Playlists
Design and as-built notes: [REFACTOR-base-schema.md](../history/REFACTOR-base-schema.md) §10 and §14 "A5 as built", [REFACTOR-library-dirs.md](../history/REFACTOR-library-dirs.md).
- **The DB is the truth; files are a two-way mirror.** `playlist_folder` nests (sibling names unique, at the top level too, through an `ifnull(parent_id, 0)` index). `playlist.kind` is `static`, `smart` (with `rules`), `external` (with `source_uri`, e.g. a ListenBrainz "created for" playlist, refreshed) or **`generated`** (with `generator`: `captured`, `release_radar`, `daily_mix`, `discover`). CHECKs tie each kind to its column.
- **A smart playlist's songs are entries like any other** [G-117], so that every client, Subsonic, the mirror files and offline play read it without knowing rules. `chorus_domain::smart` decides in plain Rust; the store (`smart.rs`) reads the facts once per person: the library's songs and the streamed ones they played or love, never hidden or hated ones. It is filled when its rules change and by a sweep every 10 minutes. Filling writes the difference only: a song that stays keeps its entry (id and `added_at`), and the same songs write nothing. Entries are read-only by hand (403), as a `generated` one's; "save a copy" makes a static list. After a hand-over the rules answer for the new owner; a guest's are not filled, since rules draw from the whole library.
- **Generated playlists are read-only** (audit answer 7): chorus makes and refreshes them; the store refuses entry changes and the API answers 403; "save a copy" (`copy_playlist`, `POST /api/playlists/{id}/copy`) makes a static playlist the user owns.
- **`playlist_entry`** points at a recording, or at nothing: `sort_key` is a fractional index, so a reorder writes one row; `hints` keep what the entry said (title, credit, album, duration, MBID, ISRC, provider URL); `resolution` is `resolved`, `unresolved` or `ambiguous`, and an unresolved entry is kept and shown. `pinned_copy_id` can pin a copy for that entry.
- **`playlist_member`** (editor or viewer, with `added_at`). Access is checked in the store on every read and write; a playlist someone can't see is `NotFound`.
- **Deleting a user hands over their shared playlists** (audit answer 3): the trigger `user_hands_over_playlists` (BEFORE DELETE on `user`) gives each playlist that has other members to the member who joined first, editors before viewers, takes it out of the old owner's folders and bumps its revision (its files are renamed under the new owner); the new owner stops being a member. Private playlists go with the user. It is a trigger so that no way of deleting a user can skip it.
- **`playlist_file`** is one file mirroring a playlist. `place` is `playlist_dir` (chorus' own files, relative to the playlist folder), `library_dir` (an imported source inside a named directory) or `absolute`; never "relative to the first folder", which changed meaning when folders were added or removed. `hash` (blake3 of the bytes last written or read) tells an outside edit from our own write; `revision` is the playlist revision those bytes hold. A case-insensitive index catches names that would collide on a case-folding phone.
- **`playlist_import_tombstone`:** an imported playlist its owner deleted stays deleted; the import skips its source until it is restored.
- **`playlist_deleted`:** a deleted playlist whole, as JSON, for 30 days (dropped when the next one is deleted). `restore_playlist` makes the rows again under the same uuid; songs are found by uuid or by the one they were merged into, and one that is gone stays by its name.

## Tables only [G-057]
These exist so that later milestones add rows instead of reshaping tables. What reads or writes them today:
- `artist_relation` (member_of, subgroup_of, renamed_to, founder_of, supporting_musician_of, tribute_to, collaboration, is_person, spin_off; unique per (from, to, kind)): read into artist profiles (`catalog.rs`) and moved by merges; nothing writes them yet outside tests (MusicBrainz in M4, curation later). Families are computed from shared members, never stored. [G-018]
- `recording_relation`: `version_of` and `medley_of` from names and lengths (`versions.rs`, `fragments.rs`); the other kinds wait for MusicBrainz.
- `recording_work`, `work`, `work_alias`, `credit_role`, `series`, `release_group_series`, `label`, `release_label`: moved by merges, and `credit_role` read by the recording page; filled from MusicBrainz in M4.
- `external_id` is **in use** for ISRCs (namespace `isrc`, many per recording, positive evidence only) and merged-away MBIDs; the other namespaces (Discogs, Spotify, setlist.fm…) wait for their providers. `mb_redirect`: M4.
- `image`, `release_image`, `release_group_image`, `artist_image`: **in use** (G-102) for pictures fetched from outside ([COVER-ART](COVER-ART.md) §Fetched pictures); covers in the files or folder need no row. `release_video`: video playback is planned for the very end.
- `tag`, `entity_tag`, `genre`, `tag_genre`: **in use** (G-245): every source kept apart, one curated list, read through the view `track_genre` ([GENRES](GENRES.md)); the tree is G-331.
- `lyrics` (several per song: original, translation, romanised; plain, line- or word-synced): synced lyrics come in phase C; the `.lrc` sidecar is still a flag on the copy (`has_lrc`).
- Each feature that fills one adds its chorus-domain enum and extends the enum-value tests.

## Compile-time-checked queries
- Most queries are `sqlx::query!` or `query_scalar!`, checked against the real schema; dynamic SQL (a merge's per-table moves, some read models) uses `sqlx::query`, with tests behind it.
- Builds use the committed offline data in `.sqlx/` (`SQLX_OFFLINE=true` in `.cargo/config.toml`), so no database is needed to compile.
- **After changing a query or the schema, run `bash docs/scripts/sqlx-prepare.sh`.** It builds `target/sqlx-dev.db` from the migrations and rewrites `.sqlx/`. Commit the result. The gate runs it with `--check`, so stale offline data fails the gate.
- sqlx-cli 0.9.1: `cargo install sqlx-cli --no-default-features --features sqlite,completions --locked`.

## Identity from tags, and merging
The rules are pure functions in chorus-domain; the scanner and `library.rs`/`identify.rs` apply them. [IDENTITY.md](IDENTITY.md) has the model and what is still design.
- **Names:** `NameKey` (`chorus_domain::key`): NFKC, case fold, `&` → "and", apostrophes and dots dropped, separators collapsed, and a leading "the" dropped for artists. Accents stay in the key; nothing transliterates. Artist lookup matches the key (index `artist_alias_by_key`), so "King Gizzard & The Lizard Wizard" and "King Gizzard And The Lizard Wizard" are one artist. Sort keys come from the romanised alias when one exists.
- **Credits** (`chorus_domain::split`): multi-value tags (`ARTISTS`, repeated fields) first; then strong separators (`;`, ` / `, feat.) outside brackets. Weak ones (`&`, `,`, `and`) never split on their own, so "Earth, Wind & Fire" and "Black Country, New Road" stay whole. The owner's credit rules then re-read printed credits. Join phrases are recovered from the display string when it contains the names in order.
- **Lookup at scan time:** an artist by MBID (merged-away MBIDs included, through `external_id`), else by name key, else a new one. A recording by MBID → any of the file's ISRCs (`external_id`) → tag key → `recording_key`. A release by MBID, else by tag key (normalised album-artist credit + album), else a release of the same album artist with a file in the same folder whose title agrees once decorations such as a leading "[1985] " are dropped ("one folder, one album", `release_in_folder`).
- **Tag keys are evidence, not identity:** `release.tag_key` and `recording.tag_key` have plain indexes, not UNIQUE. The recording key includes the track position, so several "Untitled" or "Interlude" tracks on one album don't merge.
- **The identify stage** (after the read stage): candidates are bucketed by ISRC, MBID and (artists, title core), and only pairs within a bucket are judged (a bucket over 64 is skipped and counted).
  - `judge_recordings`: a shared MBID or ISRC merges, two disjoint MBID sets never do; otherwise the same artists, title core and version, not on one release together, within 2 s merges; within 5 s the album names decide (equal, or one is only a single named after the song), else review; with a length unknown equal album names merge and others are distinct. Two different ISRCs merge at 2 s only if a title says remaster.
  - `judge_groups`: a shared group MBID merges, two different ones never do; otherwise the same album artists and title core, then shared recordings or an edition word merges, two plain equal titles go to review, and another version ("(Live)", a remix) without either stays apart.
  - Verdicts are joined with union-find; each group merges into one survivor (MBID'd first, then the oldest), one event per merged member. Pairs refused before are skipped, so a second run over an unchanged library does nothing.
- **Title decorations** (`chorus_domain::title`): `Title::parse` splits off a recognised trailing remaster, version (`RecordingVersion`, filled into `recording.version`), edition, featuring or note; "Tubular Bells - Part One" and "Thick as a Brick (Part 1)" keep theirs.
- **Tagless files** (owner: "inherit + review"): an album title guessed from the folder gets the alias source `inferred`; after a scan, such a release is joined by a release merge to its folder's one tagged release, and a `merge_releases` review item carries the merge's event, so the owner confirms it or undoes it.
- **Default edition:** visible first, then owned lossless, then most present copies, then most tracks, then the oldest; `default_pinned` keeps the owner's pick.
- **Provenance from the path's shape** (`Origin::infer`, `chorus_domain::asset`): the *outermost* folder naming a source decides what a copy is and, for a download or a purchase, from which service (`copy.service`): `CDs/` → rip (transcode when lossy), `Bought/`, `Purchases/`, `Store/` → purchase, `Bandcamp/`, `Qobuz/`, `iTunes/` → a purchase from that store, `Downloads/` → download, `Spotify/`, `YTMusic/`, `YouTube/`, `SoundCloud/`, `Deezer/`, `Tidal/` → a download from that service; names match ignoring case, punctuation and a plural "s". Outermost, because the owner's layout since 2026-12-14 is `<Source>/<Artist>/<Album (year)>/`: an artist or an album named like a source ("Tidal", "Vinyl") deeper down must not decide (the first version searched innermost first). Without a source folder, the old trees are a last guess (`ORIGINALS/` → rip, a lossy file in `Sync/` → transcode); `Imports/` and anything else is `unknown`.
- **The origin follows the file** (`WriteTx::settle_origins`, the scan's stage 3c): every scan reads each local copy's origin again from its path and applies `Origin::moved_to`. A file the scan found moved keeps its row (G-195) but follows its new folder (`Spotify/` → `CDs/` makes it a transcode with no service); a folder naming nothing (`Imports/`) forgets nothing; a folder naming no service (`Downloads/`) keeps the service chorus recorded when it downloaded the file itself (`download.service`, copied onto the copy by `download_done`); chorus's own facts (`rip_verified`, `upload`, `capture`, `stream`, `stream_cache`) are never replaced by a guess; and only a copy whose origin a scan set is read again: `copy.origin_by` (`scan` < `download` < `owner`, migration 0010) says who set it, and a weaker source never replaces a stronger one ([REFACTOR-downloads-live](../history/REFACTOR-downloads-live.md#origin)). The owner sets provenance and service by hand [G-413]. A rule learned later (`Bought/`, added 2026-12-14) reaches the files already indexed at the next scan, without their files changing.
- **Gaps are filled from the path:** a missing title becomes the file stem, a missing album the folder name, a missing artist "Unknown artist".

## The scanner
Its stages are logged by name with counts and timings (`chorus-services::scanner`):
1. **walk:** lists the audio files of one library directory by extension (lofty then identifies the real format from the content). Tools' hidden entries are skipped by their shape: one leading dot, then a letter, no spaces (`.stfolder`, `.Trash-1000`, a downloader's staging folder). A bare leading dot is not enough: "...And Justice For All" and ".38 Special" are real names, and the first version wrongly skipped the Metallica album.
2. **diff:** compares against the index's size + mtime per file. Unchanged files are only stamped with the new scan generation; one that was missing (its disk was away) is present again.
3. **read:** lofty in parallel on the blocking pool (one worker per core), cover art not loaded, relaxed parsing; the raw tags through lofty's format-specific readers (the generic view drops unknown keys such as Spotify's `spotifyid`). Written in transactions of 256 files. An unreadable file is logged with its path and counted, never fatal.
4. **identify:** §Identity above.
5. **sweep:** mark missing, then settle (§Hidden, never deleted). A folder or file the walk couldn't look at (a closed `lost+found`, a read error) shields only the files known inside it, which stay as they were; a name that isn't UTF-8 is skipped and counted, since the index never knew it. After a walk that broke off somewhere it can't name, nothing is swept.

The scanner only reads the library: it never writes tags or moves files. `chorusd serve --scan` and the API's scans walk every enabled directory in turn, then relink listens once; `chorusd scan <root>` scans the one directory it names.

## Measured on the owner's library
**First run (2026-12-08, a laptop copy of the library, M1 schema):**

| | |
|---|---|
| Audio files found | **2,739** (the count the owner's earlier tool had recorded) |
| Indexed | 2,739 files → 2,731 recordings, 825 releases, 597 artists |
| Codecs | 1,951 Vorbis (Spotify downloads), 788 Opus (YouTube downloads) |
| First scan | 8.1 s cold (most of it two batches at 2.6–4.1 s of cold disk reads); writes 30–90 ms per 256 files |
| Rescan, nothing changed | **63 ms** |
| `.lrc` sidecars | 2,256 files have one |
| Recordings with an MBID in the tags | 225 |
| Tracks without a number | 51 |
| Merged copies (one recording, two files) | 8, all correct: Spotify + YouTube copies, an OST copy, and one true duplicate file under two names |
| Multi-artist credits with recovered join phrases | 15 |
| Unreadable | 0, after skipping 4 half-downloaded `.temp.opus` files in a downloader's hidden staging folder |

**Rerun on the squashed schema (session 004):** identical counts; first scan 4.7 s (warm disk), rescan 134 ms.

**After A3 (session 006, on the server's copy of the library):** every goal of research/08 met: the 12 ISRC-split pairs merged, King Gizzard one artist, "A; B" strings split, release groups filled with the 12 edition groups grouped, every `Originals` file with a provenance, "Black Country, New Road" whole. The measuring script is `docs/scripts/identity-goals.py` (read-only on scan databases).

**At 100k tracks:** [PERF.md](PERF.md) (the perf harness on a synthetic library; its run on the final schema is A7's other half).

Run it yourself (read-only on the library):
```
cargo build --release -p chorus-server
./target/release/chorusd --db /tmp/chorus.db scan --root /path/to/music
./target/release/chorusd --db /tmp/chorus.db stats
```

## Testing the raw tag reader on every format (session 005)
The owner's library has only Opus and Ogg, so two FLACs were given unusual tags with ffmpeg (`ARTISTS` with two names, `ISRC`, `MUSICBRAINZ_TRACKID`, `RELEASETYPE`, `MEDIA`, `BARCODE` and a made-up `CHORUS_TEST_CUSTOM`), then converted into MP3 with ID3v2.4 + ID3v1, MP3 with ID3v2.3, Ogg Vorbis, Opus and WavPack (APEv2). The M4A was written the way Picard tags one: ffmpeg's standard `ilst` atoms, plus the custom fields as iTunes freeform atoms (`----:com.apple.iTunes:…`) added with mutagen. ffmpeg's own `-movflags use_metadata_tags` writes QuickTime `mdta` keys instead, which no tagger uses, so it's not a fair test. `CHORUS_TAGTEST_DIR=<dir> cargo test -p chorus-services --lib every_format_keeps_unknown_keys -- --ignored` checks that the custom key, ISRC and title survive in every file, plus the cover in FLAC, MP3 and M4A. It found two bugs, both fixed:
- WavPack, Monkey's Audio, Musepack, WAV and AIFF went through lofty's generic view, which drops unknown keys. They now use their native readers (APEv2, ID3v2).
- MP4 fourccs were decoded as UTF-8, so iTunes' `©nam` (byte 0xA9) became `\u{fffd}nam` and every standard iTunes key lost its name. They're now decoded as Latin-1, as iTunes does (unit test `itunes_keys_keep_their_copyright_sign`).

Measured: 900–1,480 bytes of JSON per test file (ID3v2.4 + ID3v1 is the largest); 1.7–3 KB for the library's real Opus and Ogg files.

A vinyl-style number ("A1", "B", "12b") is kept as printed in `track.number`; without leading digits `track.position` stays NULL, and an album's tracks then come by side and number. Files converted with ffmpeg write some fields under names lofty doesn't map (`TXXX:RELEASETYPE` and `TXXX:MEDIA` in MP3, `DATE` in APEv2): the scanner takes those from the raw tags when the common view has none. [G-059]

## Known gaps and stale comments
- **Designed but built differently:** [REFACTOR-library-dirs.md](../history/REFACTOR-library-dirs.md) §Schema lists `library_dir.playlists` and `event_id` (not built: the playlist folder became the `playlist_dir` server setting, and directory changes are journaled as `library_dir` events) and omits the `role` column the audit added. [G-058]
- **Not built:** CUE parsing (the library has no CUE sheet; segments are ready for one); deciding review kinds other than the three merges. [G-060, G-062] An edition shows what most of its files say [G-020].
- **Stale comments in the code** (to fix with the next schema edit):
  - the schema's "tables only" banner says nothing reads or writes those tables yet, but the journal, review, overrides, credit rules, settings, ratings, exclusions, copy pins and rules, playlists and `external_id` all sit under it and are in use; [G-063]
  - the `release_group` and `release.tag_key` comments still describe A3 as future work; `artist.hidden`'s comment names `WriteTx::settle` (it is `settle_library`); the file header says user data comes "in later migrations"; [G-063]
  - ~~several store modules cite old migration numbers; `scanner.rs`' stage 5 says the sweep removes files~~ corrected in session 017. The two items above sit inside `0001_schema.sql`: editing it changes the migration's checksum, so they wait for the next schema change; [G-063]

## Build history
How the store reached this shape, step by step. Kept because the "why" of several rules is in these steps.
- **M1 (sessions 001–004):** the first schema (`local_file`, `release_credit`/`recording_credit`, `album_star`/`artist_star`), the single writer, `WriteTx` and the change log, FTS5 search (since replaced by the in-memory `chorus-search`, [SEARCH.md](SEARCH.md)), the scanner. Migrations squashed in session 004.
- **M2 (session 004):** plays, listens, links, the outbox, likes and jobs, link management and the MusicBrainz cache. `listen_by_user_key_time` replaced `listen_by_user_key` so per-key aggregates read the index alone ([PERF.md](PERF.md) §"Scrobbles at 100k").
- **A2 (session 005):** M2 folded into `0001`; uuids on every library entity; alias keys and sort keys; `local_file` → `library_root` + `file` + `copy`; missing and hidden instead of deleted; raw tag history; shared credits; release groups required, media, printed tracks, release fields; every planned table added as "tables only".
- **A3 (session 006):** title decorations, merge rules, the identify stage, merges with redirects and exact undo, review decisions, one folder one album, tagless files and release merges.
- **A4 (session 006):** one `star` table on release groups and artists; plays on copies and recordings; ratings and exclusions.
- **A5 (session 006):** playlists in the DB, the M3U8/XSPF/JSPF mirror, imports and their tombstones.
- **A6 (sessions 006–008):** uuids on the wire and `retired_uid`; the curation API over the journal; manual edits (`user_override`), the default-edition pin, artist merges, moving a track, credit rules; the per-user journal of marks; copy pins and rules; per-user and server settings; users and devices named by uuid. Found on the way: `settle_library` deleted recordings and artists that user data still named (fixed: hidden instead).
- **Sessions 008–009:** several library directories (the `file` key became `(dir_id, path)`, scans scoped to a directory, the playlist folder as a server setting, playlist files keyed by place).
- **Session 009, the schema audit applied:** user names unique case-insensitively, without `@`, and `AUTOINCREMENT` user ids; listens got uuids and `lb_msid`; the CHECK lists that planned features extend (codecs, provenances, providers, file kinds, device kinds, event and review kinds, work and series kinds, namespaces, cover types, tag sources, exclusion scopes); `library_dir.role`; segments on streams and stream indexes on copies; unique keys for remote copies and artist relations; lyrics reshaped; setting keys checked in Rust; copy rules by provenance instead of folder; `playlist_file` by place; the `generated` playlist kind and the user-delete handover trigger; several scrobble accounts per person (`scrobble_account` replaced `scrobble_sink` and `sink_account`).
- **Sessions 009–010, stage 4:** `device_setting` and the `stream_quality` setting.
