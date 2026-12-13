# Schema audit: is the schema finished?

**Status:** answered by the owner and applied (sessions 009–010): answers 1–4, 6, 7 and 10 built, 5 designed,
8 and 9 need nothing now; each question below says what was decided. Written as a list of findings,
recommendations and questions (session 009, 2026-12-10).

## Why this exists
The owner decided in session 008 that no client is built until the schema is "finished". Their
definition: **every existing table's keys and shape are final.** Whatever a planned milestone
(M0–M14 in [PLAN.md §10](../PLAN.md), in the order of [ROADMAP.md](../ROADMAP.md)) would change in
an existing table is done now. Brand-new tables may be added later as additive migrations, but they are
designed on paper now. The owner also asked to look at features that are in no milestone (social,
DJ sets and live recordings, several servers), so that adding them later doesn't reshape anything.

## How this was checked
- Every table of `crates/chorus-store/migrations/0001_schema.sql` (78 tables, as of the working
  tree on 2026-12-10, including the per-edition pin change) was read column by column.
- Each milestone in PLAN.md §1–§10, ROADMAP.md phases A–F, the design docs (STORE, IDENTITY,
  COPY-RULES, SETTINGS, SCROBBLES, SINKS-IMPORTS, SYNC, MIRROR, CONNECT, AUTH, MANUAL-EDITS,
  CLIENT-CORE), REFACTOR-base-schema.md and REFACTOR-library-dirs.md was read for what it needs
  from the store.
- Every owner decision in memory/decisions_owner.md marked "to
  build" was checked against the tables.
- A few claims were checked in the code (how playlist files store paths, what the API uses as a
  listen id, which journal kinds exist).

## What "final" really means in SQLite
This decides what must be done now and what can wait, so it comes first.

**Cheap later** (a one-line migration, no copying, safe on a big table):
- a new table;
- a new index (a new UNIQUE index only if no duplicates exist by then);
- a new **nullable** column, even with a CHECK or a foreign key (SQLite tests a new CHECK against
  existing rows since 3.37);
- a new `NOT NULL` column **with a constant default** (`… NOT NULL DEFAULT 'photo' CHECK (…)`);
- a new trigger.

**Expensive later** (the "12-step" table rebuild: create a new table, copy every row, drop the
old one, rename):
- adding a value to a `CHECK (x IN (…))` list;
- changing a primary key or an inline `UNIQUE`;
- changing `NOT NULL`, a column type, a generated column's expression;
- changing an `ON DELETE` action.

A rebuild is not exotic, but on a **parent** table it is dangerous: dropping the old `copy`,
`recording` or `user` table while foreign keys are on runs every `ON DELETE CASCADE` below it, and
sqlx runs each migration inside a transaction, where `PRAGMA foreign_keys` can't be switched off.
It can be done (`PRAGMA defer_foreign_keys`, careful ordering), but it is exactly the "substantial
change" the owner wants to avoid. So:

> **Rule used in this audit:** get every CHECK list, key, NOT NULL and ON DELETE right now on the
> big and central tables (`user`, `artist`, `release_group`, `release`, `recording`, `track`,
> `file`, `copy`, `listen`, `play`, `playlist`, `playlist_entry`, `device`). Leaf tables with a
> handful of rows (settings, rules) can survive a rebuild, but it's better to get them right too.
> Nullable columns can be added later and are only marked "add with its milestone".

One more tool: an inline `UNIQUE` can't be dropped without a rebuild, but a **named `CREATE UNIQUE
INDEX`** can be dropped and recreated in one line. Uniqueness rules that might change (user names
across servers, folder paths) should be named indexes. The schema already does this for most
"one per target" rules.

## Summary: every table and its verdict
- **Ready**: nothing to change now. New nullable columns may come with their milestone.
- **Change now**: a CHECK list, key, NOT NULL, ON DELETE or type should change before the first
  deploy (details in the sections below).
- **Ask**: depends on a question for the owner (§Questions).

| Table | Verdict | In one line |
|---|---|---|
| `user` | Change now | name unique case-insensitively as a named index; refuse `@` in names; `AUTOINCREMENT` (ids are written into journal text) |
| `artist` | Ready | M4's dates and area are nullable columns |
| `artist_alias` | Ready | `locale` (nullable) with M4 |
| `artist_credit`, `artist_credit_part` | Ready | |
| `release_group` | Ready | |
| `release` | Change now | `status` gains MusicBrainz's `withdrawn`, `expunged`, `cancelled` |
| `release_alias`, `recording_alias` | Ready | `kind`, `sort_key`, `locale` can be added with defaults (romanised titles, M4) |
| `recording` | Change now | `version` gains `dj_mix`, `a_cappella`, `karaoke`; decide what `recording.isrc` is next to `external_id` |
| `recording_key` | Ready | |
| `medium` | Ready | `other` covers rare formats; optionally add `sacd` |
| `track` | Ready | |
| `library_dir` | Change now | a `role` (library, stream cache, staging); the path CHECK must depend on `kind` |
| `library_root` | Ask | top folders will be recreated by the reorganise job; copy rules key on them |
| `file` | Change now | `kind` gains `cue` and `log` (CUE sheets, rip logs) |
| `file_tags`, `image` | Ready | |
| `copy` | Change now | codec list (Blu-ray and DSD codecs) and the two generated columns; provenance `stream`, `upload`; segments on streamed copies; an audio stream index; a provider list; a unique key for remote copies; an index on `provenance_of` |
| `change`, `scan` | Ready | |
| `device` | Change now | `kind` gains `jellyfin_app` (M14) and `server` (a peer server) |
| `api_key`, `oidc_identity`, `session` | Ready | |
| `play_queue`, `play_event` | Ready | |
| `play` | Ready | a nullable `context` (album, playlist, radio…) is cheap; worth adding with the clients |
| `listen` | Change now | a public `uuid` (the API names listens by row id today); `import_source` list; `lb_msid` (decided; built) |
| `listen_link` | Change now | `method` gains `acoustid`, `provider` |
| `scrobble_sink`, `outbox`, `sink_ack`, `sink_account`, `sink_job` | Ask | one account per service per user is baked into the keys; the service list is in five CHECKs |
| `liked`, `star` | Ready | the "stars keep names" answer is covered by "hidden, never deleted" |
| `listen_link_block`, `mb_lookup` | Ready | |
| `artist_relation` | Change now | no uniqueness at all: add `UNIQUE (from_artist, to_artist, kind)` |
| `recording_relation` | Change now | `kind` gains `mashup_of` |
| `credit_role` | Change now | a few roles (`writer`, `librettist`, `orchestrator`, `mastering`, `compiler`); indexes on `track_id`, `release_id` |
| `work` | Change now | `kind` follows MusicBrainz's work types (classical "full model") |
| `work_alias`, `recording_work` | Ready | |
| `series` | Change now | `kind` gains `tour`, `festival`, `radio_show`, `catalogue`, `release_series` |
| `release_group_series`, `label`, `release_label`, `mb_redirect` | Ready | |
| `external_id` | Change now | more namespaces (`iswc`, `setlistfm`, `mixcloud`, `discogs_artist`…); maybe a concert target (Ask) |
| `release_image` | Change now | `kind` follows the Cover Art Archive types |
| `artist_image`, `release_video` | Ready | |
| `event` | Change now | `kind` gains `library_dir`, `file_move`, `playlist`, `acquire`; an index on `actor` |
| `redirect` | Change now (small) | `entity` gains `genre`, `copy` |
| `retired_uid`, `match_label`, `credit_rule` | Ready | |
| `review_item` | Change now | `kind` gains M4/M5's kinds |
| `user_override` | Change now (small) | `entity` gains `label`, `series`, `genre` |
| `server_setting`, `user_setting` | Ask | the key CHECK will grow with every setting |
| `rating` | Ask (small) | whole stars 1–5 or finer |
| `exclusion` | Change now (small) | `scope` gains `recommendations`, `release_radar` |
| `copy_preference` | Ready | |
| `copy_rule` | Ask | `prefer = 'root'` names a top folder that the reorganisation will remove |
| `playlist_folder` | Ready | |
| `playlist` | Change now + Ask | a `generated` kind for chorus's own playlists; what happens to shared playlists when the owner is deleted |
| `playlist_file` | Change now | its `path` key is relative to "the first library folder", which can change |
| `playlist_entry` | Ready | index on `pinned_copy_id`; stored locations need the same fix as `playlist_file` (inside JSON) |
| `playlist_import_tombstone` | Ready | the same location fix, in content only |
| `playlist_member` | Ready | index by `user_id` |
| `tag`, `tag_genre` | Ready | |
| `entity_tag` | Change now | `source` gains `lastfm`, `discogs`, `spotify`, `bandcamp` |
| `genre` | Ready | moods as a `kind` column with a default (cheap) |
| `lyrics` | Change now | line vs word sync, the format, the provider, a `uuid`, a uniqueness rule |

About 30 tables need a change now; nearly all of them are a longer CHECK list. The changes that
reshape something (a key, a NOT NULL, a CHECK with logic) are fewer: `copy`, `library_dir`,
`playlist_file`, `listen`, `user`, `artist_relation`, `lyrics`, and the sink tables if the owner
wants several accounts per service.

---

## Per milestone

### M0 foundations, M1 server core (done)
Built, and the tables they made (`user`, the library, `device`, `api_key`, `session`, `change`,
`play_queue`) are in use. What the rest of M1 and OpenSubsonic still need:
- **OpenSubsonic bookmarks** (`createBookmark`, `getBookmarks`: resume a long track). Useful for
  2-hour DJ mixes and concert videos. **New table later:** [G-030]
  `bookmark(user_id FK CASCADE, recording_id FK SET NULL, copy_id FK SET NULL, position_ms, comment, created_at, updated_at, PRIMARY KEY (user_id, recording_id))`.
- **OpenSubsonic shares** (`createShare`): see §Social. New table later. [G-031]
- **Several music folders in `getMusicFolders`:** `library_dir` already has what it needs.
- **User roles** (Subsonic's `downloadRole`, `shareRole`, `streamRole`…): today `is_admin` and
  `curator` are booleans. More booleans are `NOT NULL DEFAULT 0` columns: cheap. **Ready.**
- **`user.name` is `UNIQUE` and case-sensitive.** `Alice` and `alice` can both exist, and sharing a
  playlist is done by typing the exact name (owner, session 008). **Change now:** drop the inline
  `UNIQUE`, add `CREATE UNIQUE INDEX user_name ON user(name COLLATE NOCASE)`, and
  `CHECK (instr(name, '@') = 0)` so a local name can never look like a user on another server
  (§Several servers). Prior art: Mastodon (AGPL-3) keeps a case-insensitive unique index on
  `(lower(username), lower(domain))`, with `domain` NULL for local accounts.
- **`user.id` can be reused.** `INTEGER PRIMARY KEY` without `AUTOINCREMENT` lets SQLite reuse the
  highest id after a delete, and user ids are written into text: `event.actor = 'user:<id>'`,
  journal payloads, `sink_job.subject`. Once users can be deleted (owner: "designed later"), a new
  user could inherit an old user's journal. **Change now:** `user.id INTEGER PRIMARY KEY
  AUTOINCREMENT` (the `change` table already does this for the same reason). [G-001]
- **Session methods** (`oidc`, `local`): passkeys would extend the list. The owner said credentials
  stay as they are. **Ready.**

### M2 scrobbles (core done)
Decisions marked "to build" in SCROBBLES.md, and what they need: [G-049, G-051]
- **Q12, love on ListenBrainz by MSID:** "store LB's MSID per listen". **`listen.lb_msid TEXT
  CHECK (lb_msid IS NULL OR length(lb_msid) = 36)`.** Cheap later, but decided, so add it now.
- **Q15, tombstones for deleted listens:** **new table**
  `listen_tombstone(user_id FK CASCADE, messy_key, listened_at, deleted_at, PRIMARY KEY (user_id, messy_key, listened_at))`.
- **Q13, album and artist stars keep their names:** the later rule "hidden, never deleted while user
  data points at it" (MANUAL-EDITS.md, the settle fix) already keeps a starred artist or album row
  alive through rescans. **Recommendation:** record Q13 as superseded. Nothing to change.
- **Q6, share strong links between users:** keep `listen_link` per user. A shared MBID/ISRC link
  is deterministic, so each user's resolver reaches the same row. If a shared table is ever
  wanted, it is new (`listen_link_shared(messy_key PK, recording_id, method, …)`).
- **Q21, pause Last.fm server-wide:** a server setting (see the settings question).
- **Listen ids are integers on the wire.** `DELETE /api/listens/{id}` takes `ListenId`, an int64.
  Every other user-facing row is named by a uuid (owner, session 007). Listens are also what a
  second server or an export would carry. **Change now:** `listen.uuid TEXT NOT NULL UNIQUE
  CHECK (length(uuid) = 36)`, and the API names listens by it.
- **`listen.import_source`** is `listenbrainz | lastfm | maloja | spotify`. The owner used YouTube
  Music and Jellyfin, and Google Takeout has a YouTube Music history; Koito and Navidrome export
  too; another chorus server would be a source. **Change now:** add `youtube_music`, `jellyfin`,
  `navidrome`, `koito`, `librefm`, `chorus`, `csv` (a generic file).
- **`listen_link.method`:** fingerprints (M4/M5) and provider ids will link texts too. **Change
  now:** add `acoustid`, `provider`.
- **The sink tables** (`scrobble_sink`, `outbox`, `sink_ack`, `sink_account`, `sink_job`) repeat
  `CHECK (sink IN ('listenbrainz','lastfm'))` five times, and `scrobble_sink`/`sink_account` are
  keyed `(user_id, sink)`: **one account per service per user.** multi-scrobbler (MIT) supports
  Libre.fm, Maloja, Koito and any ListenBrainz-compatible server by URL, and someone may forward to
  two ListenBrainz-compatible servers at once (listenbrainz.org and a self-hosted Koito). Adding a
  service later rebuilds five tables, one of them `outbox` (one row per listen per sink, the
  largest table after `listen`). **Ask** (question 2). The recommended shape:
  `sink_account(id PK, uuid, user_id FK CASCADE, service CHECK IN ('listenbrainz','lastfm','librefm','maloja','koito','lb_compatible'), base_url NULL, account_name, sealed, generation, enabled, state, …)`,
  and `outbox`, `sink_ack`, `sink_job` keyed by `sink_account_id` instead of the service name.
  `scrobble_sink` folds into it (the on/off switch is the `enabled` column).
- **`play` context.** M9 radio needs to know whether a skip happened in radio, in an album or in a
  playlist ("skips tune it"); Wrapped wants "how you found it". Nullable `context_kind`
  (`album`, `playlist`, `radio`, `search`, `queue`, `discovery`) and `context_uid` columns are
  cheap later. **Ready**, but worth adding with the client play reports so old plays have it.

### M3 client-core and the TUI (phase C)
- **Play queue:** one JSON row per user (owner: one queue per user). Radio state (seed, dial)
  fits in the JSON body. **Ready.**
- **Offline downloads:** client-side by design (CLIENT-CORE.md §Offline manager). If the web UI
  should one day show "what is on my phone", that is a new table
  `device_download(device_id FK CASCADE, copy_id FK CASCADE, bytes, added_at)`. **Ready.**
- **Playback quality per network:** see §Playback quality and question 6.
- **`device.kind`** is `chorus_app | subsonic_app | scrobbler | capture`. **Change now:** add
  `jellyfin_app` (M14's Jellyfin API subset has its own clients) and `server` (a peer chorus
  server, §Several servers). A browser is a `chorus_app` device (owner: one device per browser).

### Phase B discovery (M8's stream tier)
- **Remote copies** (`copy.kind = 'remote'`, `provider`, `provider_ref`) exist. Three gaps (all changed in `0001`, session 009): [G-032]
  1. **`provider` is free text** and nothing stops the same stream from becoming two copies.
     **Change now:** `CHECK (provider IS NULL OR provider IN ('ytmusic','youtube','bandcamp','soundcloud','mixcloud','chorus','cd'))`
     (the same names as `external_id.namespace` where they overlap), and
     `CREATE UNIQUE INDEX copy_one_per_stream ON copy(provider, provider_ref, ifnull(segment_start_ms, -1)) WHERE file_id IS NULL`.
  2. **There is no provenance for a stream.** The list has `stream_cache` (a cached file) but
     nothing for "played from YouTube Music, nothing stored". **Change now:** add `stream`.
  3. **Segments are refused on streamed copies:** `CHECK (file_id IS NOT NULL OR segment_start_ms IS NULL)`.
     A YouTube "full album" video with chapter times, or a Mixcloud/SoundCloud DJ set with a
     tracklist, is exactly a streamed file cut into songs. **Change now:** drop that CHECK (the
     unique index in point 1 covers remote segments).
- **The stream cache** stores files as `copy(kind = 'cached')`, which needs a `file`, which needs
  `file.dir_id NOT NULL` pointing at a `library_dir`. The cache folder isn't a music folder: it
  must not be scanned as one, browsed as one, or reorganised. **Change now:** a `library_dir.role`
  column, `NOT NULL DEFAULT 'library' CHECK (role IN ('library','stream_cache','staging'))`.
  `staging` is for M5's arrivals (identified before they are placed). The scanner, the browse
  lists and the playlist mirror look at `role`.
- **Which streamed songs show in the library?** Today a recording is visible when any copy is
  present, and a remote copy counts as present. Every stream anyone plays would then appear in
  everyone's album and artist lists. **Ask** (question 5).

  **Owner's answer (session 009): a streamed song shows in a person's library lists only when
  they liked it, starred its album, or put it in a playlist they can see; owned songs always
  show.** No table changes shape, so nothing is applied now; this is the phase-B design:
  - `hidden` stays what it is: the server-wide "no present copy" flag. A recording whose only
    present copies are remote (`copy.file_id IS NULL`, provenance `stream`) is *not* hidden: it
    is reachable from history, search, playlists and its links for everyone.
  - The library lists (albums, artists, songs, Subsonic `getAlbumList2`, the sync feed's library
    scope) gain one per-user predicate: the recording has a present local copy, **or** a row in
    `liked` for that user, **or** a `star` on its release or release group by that user, **or** an
    entry in a playlist the user owns or is a member of. Albums and artists show when at least one
    of their recordings passes.
  - Cost: three `EXISTS` joins on already-indexed per-user tables, evaluated only for recordings
    without a local copy. If A7's harness shows it slow at 100k tracks, the fallback is a derived
    `user_library_recording(user_id, recording_id)` table kept by triggers on the three sources,
    which is additive.
  - The sync feed: a streamed song entering a user's lists (they like it) is a library-scope
    upsert for that user only, so the feed's library scope becomes per user for remote-only
    recordings. Noted for the phase-B sync work; no shape change.
- **Like-to-own requests (B5, M5):** new table, see M5.
- **The Spotify CSV import** makes a playlist with unresolved entries: `playlist_entry.hints` and
  `resolution` already cover it. **Ready.**

### Phase D, M6: web, stats and Wrapped
- **Stats** read `listen`, `listen_link` and `play`. The indexes for per-user time ranges exist.
  PERF.md suggests a per-key summary table for the unlinked page: new, additive. **Ready.**
- **In-app alerts** (owner: "alerts in the chorus apps": a paused Last.fm, a capture not found, a
  new release, a review waiting). **New table later:** [G-033]
  `notification(id, uuid, user_id FK CASCADE NULL = every admin, kind CHECK (…), subject_uid NULL, body JSON, created_at, read_at NULL, dismissed_at NULL)`.
- **Settings page:** user and server settings (question 1).
- **UI presets** (Focus, Library, Compact, Curator) and themes are per-user settings (question 1).

### M4 providers, metadata, lyrics (phase E; lyrics pulled into phase C)
- **Lyrics.** The table has `synced INTEGER (0/1)` and `source IN ('file','embedded','lrclib','provider','user')`.
  PLAN §9 plans word-synced lyrics (NetEase/QQ via amll-lyric, "stored as TTML or enhanced LRC"),
  and the owner's lyrics order names Musixmatch and Genius. **Change now:**
  - `sync TEXT NOT NULL CHECK (sync IN ('none','line','word'))` instead of `synced`;
  - `format TEXT NOT NULL CHECK (format IN ('plain','lrc','enhanced_lrc','ttml'))`;
  - `source` gains `musixmatch`, `genius`, `netease`, `qq` (each can be turned off, so the UI must
    know which one gave the text), or a separate `provider` column with `source = 'provider'`;
  - `uuid` (a client picks a version, the user may prefer one);
  - a uniqueness rule so a refetch replaces instead of duplicating:
    `UNIQUE INDEX ON lyrics(recording_id, source, kind, ifnull(language, ''), ifnull(file_id, 0))`.
  - A per-copy timing offset (a remaster with a longer lead-in) is a new table later: [G-034]
    `lyrics_offset(lyrics_id, copy_id, offset_ms)`.
- **External ids.** `namespace` lacks ids M4 and the hypothetical features use. **Change now:**
  add `iswc` (works), `isni`, `discogs_artist`, `discogs_label`, `itunes`, `tidal`, `qobuz`,
  `amazon`, `beatport`, `genius`, `musixmatch`, `setlistfm`, `mixcloud`, `1001tracklists`,
  `imdb`, `tmdb`, `igdb` (series: films and games), `lb_msid`. Keep `upc` (the barcode is also a
  column).
- **Credit roles.** The list misses roles MusicBrainz and Discogs use often. **Change now:** add
  `writer`, `librettist`, `orchestrator`, `mastering`, `compiler`. Instruments and vocal parts
  stay in `attributes`. Add indexes `credit_role(track_id)` and `credit_role(release_id)`: without
  them, every track deleted by a scan scans the whole table for the cascade.
- **Works.** `kind IN ('song','instrumental','aria','movement','symphony','opera','soundtrack','other')`
  is short for "the full model, including classical". **Change now:** follow MusicBrainz's work
  types, in snake case: add `ballet`, `cantata`, `concerto`, `etude`, `incidental_music`,
  `madrigal`, `mass`, `motet`, `musical`, `operetta`, `oratorio`, `overture`, `partita`,
  `quartet`, `sonata`, `song_cycle`, `suite`, `symphonic_poem`, `zarzuela`.
- **Series.** `kind` covers film, TV, game, anime, musical. **Change now:** add `tour` (concert
  tours: live albums and setlists), `festival`, `radio_show` (DJ mixes are often episodes:
  BBC Essential Mix, A State of Trance), `catalogue` (classical catalogues: BWV, K.),
  `release_series` ("Now That's What I Call Music"). A work's place in a catalogue is a new link
  table later (`work_series`).
- **Release status.** **Change now:** add `withdrawn`, `expunged`, `cancelled` (MusicBrainz's
  full list).
- **Cover art.** `release_image.kind IN ('front','back','booklet','medium','other')`. **Change
  now:** add the Cover Art Archive types `tray`, `spine`, `obi`, `liner`, `sticker`, `poster`,
  `track`, `matrix`, `raw`. Which front is shown (embedded vs folder vs CAA: "artwork variants")
  is a `position INTEGER NOT NULL DEFAULT 0` column: cheap later. `artist_image` needs a `kind`
  (photo, logo, banner, background: fanart.tv's types), also cheap later with a default.
- **Genre sources.** `entity_tag.source IN ('user','musicbrainz','listenbrainz','file_tag','provider')`.
  PLAN §9 uses Last.fm tags, Discogs styles, Bandcamp tags, and the Spotify scrape has artist
  genres. Folding them all into `provider` loses which one said it, which the curated mapping
  needs. **Change now:** add `lastfm`, `discogs`, `bandcamp`, `spotify`.
- **Moods** next to genres: a `genre.kind TEXT NOT NULL DEFAULT 'genre' CHECK (kind IN ('genre','mood'))`
  column is cheap later. **Ready.**
- **Artist facts** (begin/end, area, gender; MusicBrainz): nullable columns, cheap. **Ready.**
  Use one partial-date encoding for them (see cross-cutting).
- **Romanised titles** (owner: "search and sort by the romanised name too"): `release_alias` and
  `recording_alias` lack `kind`, `sort_key`, `locale`. All three can be added with defaults.
  **Ready**; add them with M4.
- **`recording.isrc`** next to `external_id(namespace = 'isrc')`: REFACTOR-base-schema §13 says a
  single ISRC column is wrong, yet it stayed (indexed). **Change now (decide):** either drop it, or
  document it as "the first ISRC seen, a cache of `external_id`". Recommended: document it.

### M5 acquire and organise (phase E)
- **Journal kinds.** `event.kind` has no kind for the moves and acquisitions M5 makes, nor for
  library folder changes (REFACTOR-library-dirs.md says they are journaled; the code doesn't
  journal them today, and no kind exists). **Change now:** add `library_dir`, `file_move`
  (the reorganise job), `acquire`, `copy_add`, `playlist` (MANUAL-EDITS.md: playlist edits are
  "the next most useful undo").
- **Review kinds.** `review_item.kind` covers merges, splits, links, MB matches and tag writes.
  **Change now:** add `identify_file` (a tagless file), `acquire_match` (is this download the song
  I wanted), `tag_conflict` (files and DB disagree: owner, "handle contradictions explicitly"),
  `move_file`, `retire_copy` (old copies as a cleanup suggestion), `relate_artists`,
  `map_genre`, `link_playlist_entry`.
- **Overrides and redirects.** `user_override.entity` gains `label`, `series`, `genre`;
  `redirect.entity` gains `genre` and `copy` (two copies found to be one file). Small tables.
- **File kinds.** `file.kind IN ('audio','video','playlist','lyrics','image')`. CUE sheets
  (segments, already planned) and EAC/XLD rip logs (evidence for `rip_verified`, and M13) have no
  kind. **Change now:** add `cue`, `log`, `other`.
- **Provenance.** **Change now:** add `upload` (a file sent from a client or the web UI; Subsonic
  has an `uploadRole`) next to `stream` (phase B). The list lives in three CHECKs
  (`library_root.default_provenance`, `copy.provenance`, `copy_rule.provenance`): change all three.
- **New tables later**, sketched: [G-004, G-035]
  - `job(id, uuid, kind CHECK (…), state CHECK ('queued','running','done','failed','cancelled'), priority, payload JSON, progress JSON, error, created_at, started_at, finished_at, user_id NULL)`:
    PLAN §3.6's durable job queue ("there is no general job table" today, API-CURATION.md).
  - `request(id, uuid, user_id FK CASCADE, origin CHECK ('like','capture','want','radar','manual'), recording_id NULL FK SET NULL, release_group_id NULL, hints JSON, state CHECK (…), created_at, done_at)`:
    like-to-own (E3), `♪!` captures (E5), the "listened but not owned" want list (SCROBBLES Q20).
  - `acquisition(id, request_id, provider, provider_ref, state, file_id NULL, copy_id NULL, log JSON, …)`.
  - The learned scorer's data is already in `event.features`, `review_item.features` and
    `match_label`. **Ready.**

### M6 again: per-user journal
`GET /api/me/journal` filters `event` by `actor = 'user:<id>'` and `kind = 'mark'`, with only an
index on `at`. **Add** `CREATE INDEX event_by_actor ON event(actor, id)` (cheap any time).

### M7 Atlas capture
- `device.kind = 'capture'` exists. Requests: the `request` table above.
- **The "Captured" playlist** is made and refreshed by chorus. So are Release Radar (E6), the
  daily mixes (M9) and chorus's own discovery mixes (E3). `playlist.kind` is
  `static | smart | external`; `external` needs a `source_uri`, `smart` needs `rules`. A
  chorus-made playlist is neither. **Change now:** add `generated` to the kind list and a
  `generator TEXT` column with `CHECK ((kind = 'generated') = (generator IS NOT NULL))`
  (values such as `captured`, `release_radar`, `daily_mix`, `discover`). The "why" of each entry
  (PLAN §5: every item carries its Why) fits in `playlist_entry.hints`.

### M9 radio and recommendations
- **New tables later** (REFACTOR-base-schema §11 already says so): [G-036]
  `recording_analysis(recording_id PK, copy_id, bpm, key, energy, …, analysed_at)`,
  `embedding(recording_id, model, vector BLOB, PRIMARY KEY (recording_id, model))` (sqlite-vec).
- **Exclusions.** `exclusion.scope IN ('shuffle_radio')`. Recommendations from outside (M8/M9)
  and release radar (M10) are other places where "never suggest this" makes sense. **Change now
  (small):** add `recommendations` and `release_radar`. The owner declined stats and scrobbling
  exclusions; those stay out.
- **Radio sessions** fit in the queue's JSON. **Ready.**

### M10 release radar
- Followed artists = starred artists plus top listened (PLAN E6): `star` and stats. **Ready.**
- Upcoming releases not in the library should not become `release` rows (they would appear in
  lists). **New table later:** [G-037]
  `radar_release(id, uuid, artist_id FK CASCADE, mbid NULL, title, release_date, kind, source, seen_at, dismissed_by JSON)`.

### M11 Android, M12 desktop
Nothing new on the server. Cast and Snapcast targets are Connect endpoints (announced, not
stored). Discord presence is a user setting. **Ready.**

### M13 CD playback and ripping
- `medium.disc_id`, `copy.kind = 'cd'` and `provenance = 'rip_verified'` exist.
- A `cd` copy has no CHECK tying it to anything. A disc in a drive is temporary; storing it as a
  copy invites stale rows. **Recommendation:** never store `cd` copies (the tier is computed,
  ADR 0004), or add `CHECK (kind <> 'cd' OR (provider = 'cd' AND provider_ref IS NOT NULL))`
  with `provider_ref = '<disc id>:<track>'`. Decide now because it's a CHECK on `copy`.
- Rip logs: `file.kind = 'log'` (M5 above). AccurateRip results: `copy.quality` JSON. **Ready.**

### M14 Jellyfin subset, plugins
- Jellyfin clients authenticate as devices: `device.kind = 'jellyfin_app'` (above). Jellyfin's
  per-user "UserData" (play count, favourite, position) maps onto listens, likes and bookmarks.
- Plugins: a new `plugin_kv(plugin, key, value, PRIMARY KEY (plugin, key))`. **Ready.**

### At the very end: concert video playback
- A Blu-ray concert is one `file` (kind `video`) tied by `release_video`; each chapter is a
  `copy` with `media = 'video'` and a segment.
- **Codecs.** Blu-ray audio is LPCM, Dolby TrueHD, DTS-HD Master Audio (all lossless), DTS, AC-3
  or E-AC-3. None is in `copy.codec`, so every chapter would be `other`, and `lossless` and
  `pick_rank` would rank a lossless TrueHD track below any MP3. **Change now:** add `pcm`,
  `truehd`, `dts_hd_ma`, `dts`, `ac3`, `eac3`, and for audio files `dsd`, `tta`, `mpc`, `wma`,
  `wma_lossless`, `mp2`. The lossless set in **both** generated columns (`lossless`, `pick_rank`)
  and in `copy_rule.codec` follows (`pcm`, `truehd`, `dts_hd_ma`, `dsd`, `tta`, `wma_lossless`
  join it). Note that `pick_rank` clamps the sample rate at 2^20 − 1 Hz, so DSD (2.8 MHz and up)
  ranks like 1 MHz PCM; acceptable, but say so in the comment.
- **Several audio tracks in one file.** A Blu-ray title often carries a stereo LPCM track and a
  5.1 DTS-HD track. `copy_one_per_segment` allows one copy per `(file, segment)`, so the second
  track can't be a copy. **Change now:** `copy.stream_index INTEGER` (NULL = the file's default
  audio stream), part of the unique index:
  `UNIQUE INDEX copy_one_per_segment ON copy(file_id, ifnull(segment_start_ms, -1), ifnull(stream_index, -1)) WHERE file_id IS NOT NULL`.
- Video facts (video codec, width, height) are nullable columns: cheap later. **Ready.**
- A copy rule preferring stereo or surround (`prefer` = `channels`) would extend
  `copy_rule.prefer`, a small table. Optional now.

---

## Hypothetical features (no milestone)

### Social and sharing (the owner's favourite)
Prior art: **Navidrome** (GPL-3) has a `share` table (id, user, resource ids, expiry,
downloadable, visit count) behind Subsonic's `createShare`; **Funkwhale** (AGPL-3) has follows,
public libraries and favourites; **Spotify** has public profiles, followers, collaborative and
followed playlists, and Jam (shared listening); **Last.fm/ListenBrainz** have public listen
histories and follows. What we take: shares as their own rows with a token, follows as a join
table, privacy as settings. What we avoid: Navidrome's comma-separated resource ids (no foreign
keys), and a public-by-default history (the owner chose private listen pages).

What each piece needs:
- **Follow users:** new `user_follow(follower_id FK CASCADE, followee_id FK CASCADE, created_at, PRIMARY KEY (follower_id, followee_id))`. Nothing existing changes.
- **Public profiles:** `user.display_name`, `user.bio`, `user.avatar_hash` (FK `image`) are
  nullable columns: cheap. Who sees what (listens, likes, now playing) are user settings
  (question 1).
- **Activity feed:** computed from `listen`, `liked`, `star`, `playlist` with the privacy
  settings, or a new `activity(id, uuid, user_id, kind, subject_uid, at, visibility)` table. The
  `change` table is not the feed: it is per-device sync and gets compacted.
- **Sharing by link** (the owner's "public, no-account link, far future"): new table
  `share(id, uuid, token_hash UNIQUE, owner_id FK CASCADE, playlist_id | release_group_id | recording_id (exactly one, FK CASCADE), allow_download, expires_at, revoked_at, created_at, visits)`.
  Streams for a share reuse the signed URL machinery with a share-bound key.
- **Playlist visibility** (private, members, followers, public): `playlist.visibility TEXT NOT NULL DEFAULT 'private' CHECK (…)`:
  cheap later. Following someone else's public playlist: new `playlist_follow(user_id, playlist_id)`,
  or a `follower` role in `playlist_member` (a CHECK change on a small table).
- **Comments and reactions** on others' things: new tables
  `comment(id, uuid, user_id FK CASCADE, target (exactly one of playlist_id, release_group_id, recording_id), body, created_at, edited_at, deleted_at)` and
  `reaction(user_id, target…, kind, created_at)`.
- **Shared listening** (Spotify Jam, "listen along"): the owner's "one queue per user" stays. A
  jam is the host's queue plus guests who follow it and may add to it. New table
  `listen_along(host_id FK CASCADE, guest_id FK CASCADE, can_edit, since, PRIMARY KEY (guest_id))`.
  Each guest's plays are still their own `play` rows (with `context_kind = 'jam'` if the context
  column exists). Nothing existing changes.
- **What the existing tables need for social: three things.**
  1. **User deletion.** `playlist.owner_id ON DELETE CASCADE` deletes every playlist the user
     owns, including collaborative ones other people added to and followed. Changing an
     `ON DELETE` later is a rebuild of `playlist`. **Ask** (question 3).
  2. **Names.** The case-insensitive user name index (M1 above).
  3. **Public ids.** `listen.uuid` (M2 above). Everything else a feed or share would name already
     has a uuid.

### DJ sets, mixes and live recordings
Prior art:
- **MusicBrainz** models a DJ mix as a release (secondary type `dj-mix`) whose tracks are the
  mixed recordings, with a "DJ-mixed by" credit and "DJ-mix of" recording relations. Unknown
  tracks are credited to the special artist `[unknown]`. Concerts are `event` entities with a
  place and a date, linked to recordings by "recorded at".
- **Mixcloud** stores a mix as one upload with "sections": a start time and a track (artist,
  title) each.
- **1001tracklists** adds cue times, unknown tracks shown as "ID – ID", mashups ("w/": two tracks
  at once), and links to the source stream.
- **setlist.fm** models an event (artist, venue, city, date, tour) with sets of songs, each with
  notes ("cover of", "with guest", "tape").

What we take: MusicBrainz's release-of-segments model (it is what `copy` segments already
express), `[unknown]` for "ID" tracks, the tour as a series, and setlist.fm's event + songs as a
separate entity. What we avoid: a separate "tracklist" structure next to tracks (the release's
tracks *are* the tracklist), and storing other sites' data wholesale.

Is `copy.segment_start_ms`/`segment_end_ms` enough? Mostly yes, with four gaps (changed in `0001`, session 009): [G-038]
1. **The whole mix as one playable thing.** A mix file can have a whole-file copy (segment NULL)
   and segment copies at once (the unique index allows it). The whole-file copy needs a recording
   of its own, and `recording.version` has no value for it. **Change now:** add `dj_mix` (it
   also covers a whole-concert recording). Link it to its parts with `recording_relation`
   (`dj_mix_of`, already there).
2. **Overlapping segments** (crossfades) are allowed by the schema already. Good.
3. **Mashups.** A segment playing two tracks at once is a recording of its own, related to both.
   **Change now:** `recording_relation.kind` gains `mashup_of`.
4. **Streamed mixes.** A Mixcloud, SoundCloud or YouTube set can't have segments today (phase B
   above). **Change now:** allow segments on remote and cached copies.
- **Scrobbling a mix:** a play of the whole-file copy can produce one listen per segment heard
  (one play already may make several listens; PLAN §2 mentions Maloja's split rule). That is
  behaviour, not schema. **Ready.**
- **Unknown tracks ("ID – ID"):** a recording credited to a special `[unknown]` artist, like
  "Various Artists". **Ready.**
- **Where the tracklist came from** (1001tracklists, Mixcloud, a CUE file, the user): nullable
  `copy.segment_source`, or a value in `event.evidence` when the segments are written. Cheap later.
- **Concerts and setlists:** a concert is not a release (you may have attended it with no
  recording, or own three tapes of it). **New tables later:** [G-039]
  `concert(id, uuid, mbid, date (partial), venue, city, country, tour_series_id NULL FK series)`,
  `concert_artist(concert_id, artist_id, role)`, `release_concert(release_id, concert_id)`,
  `setlist_entry(concert_id, set_number, position, work_id NULL, recording_id NULL, text, notes JSON)`,
  and per user `concert_attended(user_id, concert_id)` (a social favourite). The only existing
  table affected is `external_id`: its "exactly one target" CHECK would need a `concert_id`
  (a rebuild). **Ask** (question 8).
- **Concert video:** covered at the end of the milestones (codecs, audio stream index).

### Several servers (sync or federation)
Prior art: **ActivityPub** (W3C) and **Mastodon** (AGPL-3): every object has a URI; remote
accounts are rows in the same accounts table with a `domain` (NULL = local), unique per
`(username, domain)`. **Funkwhale** (AGPL-3) federates music libraries over ActivityPub: each
federated row has an `fid` (its URI) and a `domain`; a remote track is an "upload" that streams
from the other server. **ListenBrainz** shows that listens travel well as text + MBIDs.

What we take: remote users as `user` rows with a domain; a nullable `fid` (federation URI) on
federated rows; a friend's song as a **remote copy** (`copy.kind = 'remote'`, `provider = 'chorus'`):
the stream tier already models "a song you can play from somewhere else". What we avoid:
federating whole catalogues by default (Funkwhale's heaviest part), and any cross-server foreign
key (each server's ids are its own).

Two cases:
- **Two chorus servers of the same owner** (a laptop that mirrors the home server). Library rows differ per
  server (each has its own files), so the servers match recordings by MBID, ISRC and text, as
  `listen` and `liked` (which keep their text) and `playlist_entry.hints` already allow. The
  per-user data that would travel: listens (need `listen.uuid` to be idempotent), likes, stars,
  ratings (natural keys), playlists (uuids), settings. Plays from the other server have no local
  device: `play.device_id` is `NOT NULL`, so the peer is a `device` of kind `server` (M3 above).
- **Federation with friends.** Users from another server need rows (for playlist members, follows,
  comments). With the Mastodon model they are `user` rows with a `domain` column (nullable: cheap
  later) and no password. That works only if `user.name` uniqueness can become
  `(name, domain)`: a named index (M1 above), not an inline `UNIQUE`. Also, a local name must not
  contain `@` (M1 above). [G-040]
- **Ownership:** a library row belongs to its server; user data belongs to its user's home
  server; a remote song is a remote copy. Nothing in the existing tables assumes otherwise once
  the M1 and M2 changes are in.
- **Later, additive:** `peer(id, uuid, base_url, name, public_key, state, created_at)`, nullable [G-040]
  `fid` columns on `user`, `playlist`, `listen`; `outbox`-style delivery of activities.

### The folder reorganisation job
The owner: "eventually we will recreate the dir structure". What keys on a path or a folder name
today:

| Where | What it stores | What a move does | Verdict |
|---|---|---|---|
| `file (dir_id, path)` | the file's place | the job must update `path` in place, in the same transaction as the move, journaled as `file_move` | Ready (with the `file_move` kind) |
| `copy`, `file_tags`, `lyrics`, `release_video` | `file_id` | follow the file row | Ready |
| scanner re-linking (`audio_hash`, `content_hash`) | content | a move made *outside* chorus is re-linked by `audio_hash` | Ready |
| `library_root` (top folders, `default_provenance`) | a top folder name | the new layout may have no `Originals`/`Sync` split; top folders could become artist names | Ask (question 4) |
| `copy_rule.root_id` (prefer = `root`) | a top folder | `ON DELETE CASCADE` deletes the user's rule silently when the folder row goes | Ask (question 4) |
| `playlist_file.path` (primary key) | relative to "the first library folder" (lowest `library_dir.id`) or absolute | removing or re-adding the first folder changes what every stored path means | **Change now** |
| `playlist_entry.hints.location`, `playlist_import_tombstone.source` | the same convention, in content | same | Change the convention (content only) |
| identify's folder grouping ("one folder, one album") | folder names as evidence | a regrouping after a move must not undo merges: merges are journaled and redirects stay | Ready |
| the transcode cache key | the absolute path | a stale cache entry after a move; not in the DB | Ready (not schema) |

**Change now for `playlist_file`:** store where the path is relative to, explicitly:
`playlist_file(place TEXT NOT NULL CHECK (place IN ('playlist_dir','library_dir','absolute')), dir_id NULL FK library_dir, path, …, PRIMARY KEY (place, ifnull(dir_id, 0), path))`
(as a unique index, since an expression can't be in a primary key), with
`CHECK ((place = 'library_dir') = (dir_id IS NOT NULL))`. Stored song locations in hints and
tombstones use the same `(dir uuid, path)` pair. Today's `Places::song_stored` strips "the first
directory" (`crates/chorus-services/src/playlist_files/places.rs`), which is order-dependent.

**Applied (session 009):** `playlist_file(id, place, dir_id, path, …)` with the two CHECKs, the
unique `(place, ifnull(dir_id, 0), path)` index and a `NOCASE` index for chorus' own files; the
domain `FileLocation` enum (`PlaylistDir(path) | LibraryDir(dir, path) | Absolute(path)`) is
the only way code names one. Import tombstones use the portable text `chorus-dir:<directory
uuid>/<path>` (or the absolute path), because the deleted-imports list reaches the API.
Song locations in entry hints are `chorus-dir:<directory uuid>/<path>` or absolute (the hints
reach the API, so the public uuid, not the row id). The oldest directory now matters only as the
default playlist folder when `playlist_dir` is unset. Test
`locations_survive_the_first_directory_going`.

### Playback quality preferences (user settings vs device profiles)
The owner: "always the Opus, always the FLAC, or transcode, depending on mobile data vs Wi-Fi";
pins override; the client knows the network and sends `format`, `max_kbps`. Prior art:
**Navidrome** (GPL-3) keeps a `player` table per client with its own max bit rate and transcoding;
**Plexamp** and **Symfonium** keep quality per network on the client; **Jellyfin**
(GPL-2.0-only: inspiration only) has per-device profiles sent by the client.

Two separate things:
1. **Which copy** plays: `copy_rule` already does this per network (level `all`, `network = mobile`,
   `prefer = codec opus` is "always the Opus on mobile"). **Ready.**
2. **How it is delivered** (transcode or not, to what, how many kbps): a user setting
   `stream_quality` with a JSON value `{"wifi": {...}, "mobile": {...}}` (one key, so one CHECK
   value), and, if wanted, a per-device override in a new table
   `device_setting(device_id FK CASCADE, key, value JSON, updated_at, PRIMARY KEY (device_id, key))`.
   **Answered a) and built** in session 010: SETTINGS.md §Slice 4.

### Anything else that would reshape an existing table
- **Several users' libraries** (per-user folders): `user_library_dir(user_id, dir_id)` is new
  (owner: later). One consequence to note: `hidden` is global (a recording is visible if any copy
  is present), so per-user folder access makes visibility a per-user join at read time. No shape
  change; a performance note for then. [G-041]
- **Lyrics and translations:** covered in M4.
- **Artwork variants:** `release_image.position` (cheap), more kinds (change now, M4).
- **Rating scales:** `rating.stars BETWEEN 1 AND 5`. Half stars or 0–100 is a CHECK change.
  **Ask** (question 9).
- **Genres and moods:** covered (M4).
- **Radio state:** in the queue JSON. Ready.
- **Offline downloads per device:** client-side; `device_download` if the server must know.
- **Stems / karaoke** (separating the vocals, as Apple Music and Spotify now do): a stem is a new
  recording related by `instrumental_of` or `a_cappella_of` (both exist), whose copy is made by
  chorus. `recording.version` gains `a_cappella` and `karaoke` so the versions agree with the
  relations (change now, small). Provenance `transcode` with `provenance_of` covers "made from
  that copy".
- **Explicit/clean versions:** a nullable `recording.explicit` column: cheap later.
- **Gapless data** (encoder delay and padding) per copy: nullable columns, cheap later.
- **Journal growth.** `event` gains a row per like, star and rating (`mark`), and per setting;
  `file_tags` keeps every tag version; `change` grows until compaction (SYNC.md plans it). None
  needs a shape change. A retention rule for old `mark` events can come later. [G-042]
- **Uploads from clients:** provenance `upload` (M5 above) and a `staging` folder role.

---

## Cross-cutting checks

### Every user-facing row has a uuid
Has one: `user`, `artist`, `artist_credit`, `release_group`, `release`, `recording`, `track`,
`library_dir`, `copy`, `device`, `work`, `series`, `label`, `event`, `review_item`, `copy_rule`,
`playlist_folder`, `playlist`, `playlist_entry`, `genre`, and `play` (its id is a uuid).
Named by a natural key, which is fine: `star`, `rating`, `exclusion`, `copy_preference` (user +
target), `liked` (user + recording), `listen_link` (user + text key), `user_setting`, `image`
(content hash), `session` and `api_key` (hashes).
**Missing, should have one:**
- `listen`: named by row id on the wire (`ListenId`). **Change now.**
- `lyrics`: a client chooses among versions. **Change now** (with the lyrics change).
- `medium`: named by position within its release; fine while discs are never addressed alone.
- `artist_relation`, `credit_role`, `external_id`: curation will add and remove them. A uuid is
  a nullable column plus a unique index later; or name them by their natural key. Ready.
- `scan` and imports: imports are in-memory jobs named by an integer (`/api/imports/{id}`); the
  `job` table (M5) should have a uuid from the start.
- `retired_uid` triggers exist for artist, release group, release, recording and playlist only.
  Tracks, copies, works and the rest have uuids but no trigger. Triggers are cheap to add later.

### Per-user tables cascade on user delete
Checked every table with a `user_id` or `owner_id`. All cascade (`device` and its `api_key`,
`oidc_identity`, `session`, `play_queue`, `play` and `play_event`, `listen` and its
`outbox`/`sink_ack`, `listen_link`, `listen_link_block`, `scrobble_sink`/`sink_account`,
`sink_job`, `liked`, `star`, `rating`, `exclusion`, `copy_preference`, `copy_rule`,
`user_setting`, `playlist_folder`, `playlist`, `playlist_member`, `playlist_import_tombstone`,
user rows of `entity_tag`, `change`). `playlist_entry.added_by` is `SET NULL`: right.
Two gaps (both settled in session 009: `AUTOINCREMENT`, and question 3): [G-044]
- `event.actor = 'user:<id>'` is text, not a foreign key, so it dangles after a delete, and with id
  reuse it points at the wrong user (fix: `AUTOINCREMENT` on `user`).
- `playlist.owner_id` cascades: the question is whether it should (question 3).

### CHECK lists a planned feature would extend
SQLite can't alter a CHECK. Every list below is extended by something planned or hypothetical; the
proposed additions are in the sections above.

| CHECK list | Repeated in | Extended by |
|---|---|---|
| codec | `copy.codec`, the generated `copy.lossless` and `copy.pick_rank`, `copy_rule.codec` | Blu-ray concerts, DSD, other formats |
| provenance | `library_root.default_provenance`, `copy.provenance`, `copy_rule.provenance` | streams (B), uploads (M5) |
| copy provider | none today (free text) | B: needs a list |
| `library_dir.kind` (+ a new `role`) | | the stream cache (B), staging (M5), WebDAV (later) [G-045] |
| `file.kind` | | CUE (segments), logs (M13) |
| scrobble sink | `scrobble_sink`, `outbox`, `sink_ack`, `sink_account`, `sink_job` | more services, several accounts |
| `listen.import_source` | | YouTube Music Takeout, Jellyfin, another chorus |
| `listen_link.method` | | fingerprints, provider ids |
| `device.kind` | | Jellyfin clients (M14), peer servers |
| `event.kind` | | M5, library folders, playlist undo |
| `review_item.kind` | | M4, M5 |
| `external_id.namespace` | | M4, setlists, mixes, works |
| `credit_role.role`, `work.kind`, `series.kind`, `release.status`, `recording.version`, `recording_relation.kind` | | M4 (classical), DJ mixes, live |
| `release_image.kind` | | M4 cover art |
| `entity_tag.source` | | M4 genres |
| `lyrics.source`, `lyrics.synced` | | M4 lyrics |
| `exclusion.scope` | | M9, M10 |
| `user_override.entity`, `redirect.entity` | | M4, M5 |
| `playlist.kind` | | M7, M9, M10 (generated playlists) |
| `user_setting.key`, `server_setting.key` | | **every new setting** (question 1) |
| `rating.stars` | | finer scales (question 9) |

**The `source` vocabulary differs per table** (`artist_alias`: user, musicbrainz, file_tag,
provider, scrobble, inferred; `artist_relation`: no `scrobble`, `inferred` or `auto`;
`external_id`: `auto` but no `scrobble`; `release_image`: embedded, folder…). Each list is right for
its table, but a shared Rust enum with per-table subsets would keep them from drifting. No schema
change needed.

### Foreign key ON DELETE behaviour
- Library rows are hidden, never deleted, while user data points at them (settle fix). The
  cascades from `recording`, `release_group` and `artist` into `rating`, `star`, `exclusion`,
  `copy_preference`, `copy_rule` therefore only fire on a purge or a "forget". Consistent.
- `liked.recording_id`, `play.copy_id`, `play.recording_id`, `playlist_entry.recording_id` and
  `pinned_copy_id` are `SET NULL`, keeping user data. Right.
- `copy_rule.root_id ON DELETE CASCADE` silently deletes a user's rule (question 4).
- `playlist.owner_id ON DELETE CASCADE` (question 3).
- `play.device_id` and `listen.device_id` have no action (devices are revoked, never deleted). A
  user delete cascades both sides in one statement, which SQLite allows. Right.

### Indexes planned queries need
All additive (cheap any time), listed so they aren't forgotten. The first group matters for
scans, because each foreign key without an index on the child side makes every parent delete scan
the child table:
- `copy(provenance_of)`: every deleted copy scans `copy` for the `SET NULL`.
- `playlist_entry(pinned_copy_id)`, `liked(recording_id)` (the existing index starts with
  `user_id`), `release_group(default_release_id)`, `credit_role(track_id)`,
  `credit_role(release_id)`, `copy_preference(copy_id)`, `external_id(release_group_id)`,
  `external_id(work_id)`.
- `star`, `rating`, `exclusion` by target (their unique indexes start with `user_id`).
- `playlist_member(user_id)`: "playlists shared with me".
- `event(actor, id)`: the per-user journal.
- `artist_relation(from_artist, to_artist, kind)` **unique** (today duplicates can be inserted;
  `recording_relation` has this as its primary key). Do this one now, before duplicates exist.
- `copy(provider, provider_ref, …)` unique for remote copies (phase B above), now.

### Text columns that should be enums, and enums that should stay text
- Should get a CHECK: `copy.provider` (phase B), `lyrics.language` and `work.language` (shape:
  a BCP 47 tag, e.g. `CHECK (length(language) BETWEEN 2 AND 12)`).
- Fine as text, validated in Rust: `device.scopes` (comma-separated `Scope` names; new scopes
  need no rebuild), `change.entity`, `match_label.kind`, `image.mime`, `release.packaging`,
  `release_group.secondary_types` (JSON). These are open sets on purpose.

### Timestamps and dates
- Every instant is Unix milliseconds (`*_at`, `listened_at`, `mtime_ms`). Consistent. The only
  seconds are inside setting values whose names say so (`outbox_interval_secs`).
- **Calendar dates use two encodings:** `release.date_year/month/day` (three integers with CHECKs)
  and `artist_relation.begin_date/end_date` (free text). M4 adds artist dates and the concert
  table would add more. **Recommendation:** one partial-date encoding everywhere. The three
  integer columns are the stricter one; `artist_relation` can switch now (small table).

### Paths and names used as identity
- `file (dir_id, path)`: correct for a file, provided the reorganise job updates rows in place.
- `library_root.path`: a top folder name, used by copy rules (question 4).
- `playlist_file.path`: order-dependent "first folder" (change now).
- `user.name`: identity for sharing by name (owner's choice); case-insensitive uniqueness needed.
- `credit_rule.text`, `listen_link.messy_key`, `mb_lookup.messy_key`: text is the identity by
  design (a printed credit, a submitted text). Right.
- `genre.name UNIQUE`: renaming a genre to an existing name fails, which is the right answer.
- **Integer row ids inside text and JSON:** `event.actor`, `sink_job.subject` ("recording:12"),
  `user_override.id`, `redirect.old_id`, journal payloads. Fine inside one server (merges rewrite
  them through `redirect`), never to be exported. With `AUTOINCREMENT` on `user`, safe.

---

## Questions for the owner
Each question changes an existing table, so each is needed before the schema is final. The first
option is the recommendation.

**The owner's answers (session 009):** 1 a; 2 a (refined: an account is a protocol + address, loves and deletes go to every account that can take them, optional backfill from a date); 3 b (hand over automatically, not the recommended a); 4 a; 5 a; 6 a (refined: presets; Subsonic apps get the mobile preset, session 010); 7 a; 8 a; 9 a; 10: the household on one server and anyone with a link; federation interesting but not planned.

**1. New settings: should adding one be a big change?**
Every setting you'll ever have (playback quality, privacy, theme, the radio dial, "pause
Last.fm") is a row in a settings table, and today the database keeps a fixed list of allowed
setting names. Adding a name to that list later means copying the table. The tables are tiny, so
it's safe, but it happens with almost every feature.
- **a) Let the program check setting names, not the database (recommended).** The Rust code
  already only accepts known settings. New settings then need no database change at all. The
  risk: a bug could write a misspelt setting; the code's tests catch that.
- b) Keep the database list, and list every setting we can foresee now. Fewer changes later,
  but some will still come.
- c) Keep it as it is and copy the table each time.

**2. Scrobbling to several services: one account each, or several?**
Today you can forward your listens to one ListenBrainz account and one Last.fm account. Some people
also run their own scrobble server (Maloja, Koito) that speaks ListenBrainz's language, or want
two ListenBrainz-style servers at once.
- **a) Allow several accounts, each with its service and an address (recommended).** You could
  add "my own Koito" next to listenbrainz.org later without any database change. It reshapes five
  scrobble tables now, before anything is deployed.
- b) One account per service, but list more services now (Libre.fm, Maloja, Koito). Smaller
  change; a second ListenBrainz-style server would still not fit.
- c) Keep only ListenBrainz and Last.fm.

**3. When a user is deleted, what happens to their playlists that others use?**
Today deleting a user would delete every playlist they own, including shared ones where others
added songs, and (with social features) ones others follow.
- **a) Refuse to delete a user who still owns shared playlists; the delete screen asks to hand
  each one to another member or delete it (recommended).** Nothing disappears by surprise.
- b) Hand shared playlists automatically to the oldest editor; delete the private ones.
- c) Delete everything they own (today's behaviour).

**4. Copy rules by folder ("prefer my `Originals` folder"), now that the folders will be recreated.**
A copy rule can prefer a top folder. When the reorganise job builds the new folder layout, those
folders disappear, and today the rule is then deleted without telling you. A copy's origin
("CD rip", "download", "stream") is stored on the copy itself and survives any move.
- **a) Drop "prefer a folder"; prefer an origin instead (recommended).** "My CD rips first" works
  before and after the reorganisation.
- b) Keep "prefer a folder", but the reorganise job rewrites the rules to the new folders, and a
  rule whose folder is gone is kept and shown as broken.
- c) Keep it as it is.

Related: should the top folders (`Originals`, `Sync`) keep a meaning after the reorganisation, or
is "where a file came from" only the copy's origin from then on?

**5. Which streamed songs show up in your library?**
Once discovery works, every song played from YouTube Music, Bandcamp or SoundCloud becomes a song
in chorus. Today any song with a playable copy shows in the album and artist lists, for every
user.
- **a) A streamed song appears in your library lists only when you liked it, starred its album,
  or put it in a playlist; otherwise it is reachable from history, search and playlists
  (recommended).** That is how Spotify's "Your Library" feels. Owned songs always show.
- b) Every streamed song anyone played shows for everyone (simplest; the lists grow with every
  stream).
- c) Streamed songs never show in library lists; only in search, playlists and history.

**6. Playback quality: per person, or per device too?**
You want "always Opus on mobile data, FLAC on Wi-Fi" or "transcode on mobile".
- **a) One setting per person, split by Wi-Fi and mobile, with an optional override per device
  (recommended).** Your phone and your laptop follow the same rule unless you say otherwise for
  one of them.
- b) Per person only. Simplest; the TUI on a fast desktop gets the same choice as the phone.
- c) Per device only. Each device is set up separately.

**7. Chorus-made playlists (Release Radar, Captured, daily mixes).**
These are refreshed by chorus. Should you be able to edit them?
- **a) Read-only, refreshed by chorus; "save a copy" makes a normal playlist you own
  (recommended).** Like Spotify's Discover Weekly.
- b) Editable; a refresh keeps your removals and additions.
Either way the playlist table needs a new kind now.

**8. Concerts as things of their own.**
You own live albums and concert Blu-rays. A concert could be a thing in chorus: its date and
venue, the tour, the setlist (from setlist.fm), "concerts I attended", even with no recording.
- **a) Later, as new tables; prepare only the external id list now (recommended).** Linking a [G-039]
  concert's setlist.fm id would then need one small table copy when it comes.
- b) Prepare it now: an empty concert table and its link columns, so nothing changes later.
- c) Not wanted: live albums stay albums.

**9. Ratings: whole stars only?**
Ratings are 1 to 5 whole stars (what Subsonic apps send).
- **a) Keep whole stars (recommended).** Every app you'd use speaks it.
- b) Allow half stars (store 1–10). Some apps (Plex-style) use them; Subsonic apps would round.

**10. A reflective one: who is the social side for?**
Household members on your server, friends on their own chorus servers, or anyone with a link?
The answer decides how much of the "several servers" preparation matters. What is in this audit
(case-insensitive names without `@`, uuids on listens, user ids never reused) keeps all three
open at almost no cost.

---

## What this audit did not cover
- The client mirror's own schema (`crates/chorus-client-core/migrations/`): it stores DTOs and
  follows the wire, so it changes with the API, not with this list.
- Performance at 100k tracks of the new indexes (A7's perf harness).
- Whether every CHECK addition matches its Rust enum: the store's enum-value tests enforce that
  once each enum gains the values.

_Written in session-009 — 2026-12-10 (draft by an audit agent, to be reviewed)._
_Updated in session-009 — 2026-12-10 (scrobble accounts and playlist-file places applied; answer 5's design)._

_Updated in session-010 — 2026-12-10 (answer 6 built)._
_Updated in session-012 — 2026-12-10 (gap registry ids; stale "not built" items corrected)._

_Updated in session-012 — 2026-12-11 (owner-request audit: the answers listed under the questions)._
