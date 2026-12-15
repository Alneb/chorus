# Settings in the database: per-user settings, server settings, library directories

The owner's step 3 (session 007): **"Library roots and server settings move into the DB: the config file keeps only bootstrap (db path, listen address, secrets); roots and settings become DB rows edited over `/api/admin`, journaled, applied live."** Also decided: **"Per-user settings live in a `user_setting` table behind a typed `Setting` enum, with `GET/PATCH /api/me/settings`, mirrored to clients. First setting: show hidden songs."**

## What exists today
- **Configuration is CLI flags and environment variables** (`chorusd serve --root … --listen … --outbox-interval-secs … --playlist-sync-secs … --transcode-cache-mib … --ffmpeg …`, OIDC and proxy options, `CHORUS_*`). There is no config file. Changing anything means restarting.
- **One library directory** (`--root`). The schema's `library_root` is a *top-level folder inside it* (`ORIGINALS`, `Sync`, …), with a default provenance. Every `file.path` is a `LibPath` relative to the one directory.
- **Hidden rows** (recordings with no present copy, releases/artists with nothing visible) are always left out of native reads (`catalog.rs::HIDDEN`), waiting for the user's setting.

## Prior art
- **Navidrome**: configuration in a TOML file and env vars, and user preferences (UI theme, player options) in its DB, per user. Since 0.58 it has **several libraries** (`library` table: name, path), and users are given access per library. We take per-user settings in the DB and several directories as rows. Per-user library access is not wanted yet.
- **Jellyfin**: server settings are XML files edited from the admin UI and applied live; libraries are DB entities with several folders each; per-user display preferences are stored server-side. We take: edited over the admin API, applied live, with no restart.
- **beets**: one YAML config and one library directory. It shows what to avoid: a setting change needs a rerun.
- **Plex**: per-user "show hidden"-style options are server-side per account, so every device agrees. That is why ours are mirrored, not per device.

## Slice 1: per-user settings (built in session 008)
- **Table** `user_setting(user_id, key, value JSON, updated_at)`, PK `(user_id, key)`, `key` CHECKed against the domain enum `SettingKey` (wire names). A missing row means the default.
- **Typed in Rust**: `chorus_domain::settings::UserSettings { show_hidden: bool }` with `Default`. The store reads all rows into it (an unknown key is corruption, since the CHECK refuses one) and writes one key at a time from a typed patch. There are no stringly-typed values outside the store.
- **Routes**: `GET /api/me/settings` → `UserSettingsDto`; `PATCH /api/me/settings` with `UserSettingsPatch` (every field optional) → the new settings. Scope `library`: they shape library reads. Per user, so every device agrees.
- **Sync**: a change records `Change::Settings { user }`; like the other per-user changes, only that user's feed carries it. The mirror keeps the settings document (`DocKey::Settings`), and the parity test covers the route.
- **`lb_weeklies`**, **`like_owns`** (flags, off): the playlists ListenBrainz makes for the user, and a love that also downloads ([DISCOVERY](DISCOVERY.md) §12, §7). `like_owns` only counts for those who may curate.
- **`show_hidden`** is honoured by the native catalogue reads: release groups (list and page), editions, recordings, copies, artist profiles, and the bulk snapshot routes. When it is on, hidden rows read as rows, not 404: the release group, edition, recording and artist DTOs each carry `hidden` (`serde(default)`, so older mirrored documents still read). The legacy `/api/library/albums|artists|tracks` (to be retired) and Subsonic keep leaving hidden rows out.
- **The mirror after a flip**: when a sync page brings a settings document whose `show_hidden` differs from the mirrored one, the engine takes a fresh snapshot after the page, because hidden rows have to appear or disappear everywhere. The parity test flips it and compares.
- **Bugs it found** (fixed in session 008, found by the parity test's step 5):
  - `settle_library` deleted an empty recording that a playlist entry still named (a 500 from `playlist_entry`'s CHECK; without it the entry would have lost its song silently). It also deleted ones that plays, ratings, exclusions, copy preferences or curator overrides named. Those recordings now stay, hidden.
  - `settle_groups` moved default editions without a sync change.
  - The mirror didn't refetch artist profiles that embed a refetched album's summary.
- **Not journaled**: a user's own preference isn't library history. The owner's "journaled" is about server settings and roots (slices 2–3).

## Slice 2: server settings (built in session 008)
- **Table** `server_setting(key PK, value JSON, updated_at, event_id)`, `key` CHECKed against `chorus_domain::settings::ServerSettingKey`. Typed as `ServerSettings { outbox_interval_secs, playlist_sync_secs }`, with ranges checked in the domain (`invalid()`): outbox 1–3600 s, playlist sync 0–86400 s, where 0 pauses the mirror. Session 009 added `playlist_dir` (an absolute folder or unset), so values are typed `SettingValue::{Number(u32), Path(Option<String>)}` (serde untagged: a number, a string or `null` in JSON, in the table, the journal and `SettingChangeDto.before/after`); a value of the wrong kind for its key is refused (`BadSetting`). The API also checks that the folder exists. Changing it moves chorus' playlist files to the new folder (REFACTOR-library-dirs.md, As built).
- **Seeding**: `chorusd serve`'s `--outbox-interval-secs` and `--playlist-sync-secs` write keys never stored, once. After that the database wins, and the start log says so when the flags differ. The design's "an explicit flag wins for that run" was dropped: clap can't tell an explicit flag from its default without extra plumbing, and a value that silently changes per run is what this step removes.
- **Routes** (admin, `AdminScope`): `GET /api/admin/settings` returns the settings and the latest 50 changes. `PATCH` takes a partial body, answers the same page, and refuses out-of-range values with 400. `POST /api/admin/settings/history/{id}/undo` takes one change back. client-core has `admin_settings`, `set_admin_settings` and `undo_admin_setting`. The mirror parity lists the page as online-only.
- **Journal**: each real change is one `setting` event, with the changed keys' before/after as payload. Its undo is generic row replay: `Step::Updated` for a key that had a row, `Step::Inserted` for a first write, so undoing it returns the default. `undo_event` (the library route) answers "not found" for setting events; `undo_setting` answers "not found" for anything else. Setting events stay out of `/api/history`.
- **Applied live**: `ApiState::server_settings` is a `tokio::sync::watch::Sender<ServerSettings>`. After a change or an undo the API re-reads the table and sends the new value if it differs. The outbox loop reads its period each round and wakes on a change. The playlist mirror task always runs, idles while its period is 0, and wakes on a change.
- **Not in it yet** [G-092]: the transcode and art cache budgets (`Transcoder` and `ArtCache` would need a resizable budget), a scan schedule, and the web admin page for these routes.
- Bootstrap stays on the command line: `--db`, `--server-key`, `--listen`, the auth mode and its OIDC and proxy options. These are security decisions an admin must not be able to change from a browser session that they themselves govern.

## Slice 3: several library directories (built in sessions 008–009: [REFACTOR-library-dirs.md](../REFACTOR-library-dirs.md) §As built)
- `library_dir(id, path absolute, label, enabled)`; `file` gains `dir_id`, and the path stays relative to its directory (unique per directory). Today's `library_root` (top-level folders and their provenance) stays, scoped to a directory.
- `--root` becomes the seed of the first directory. `GET/POST/PATCH /api/admin/library-dirs` add, rename, disable or remove one (removing only when it holds no files, or with `?forget=true`, journaled). `POST /api/admin/scans {dir}` scans one directory.
- Streaming, the playlist file mirror (which writes under one directory, the first or a chosen one) and the scanner resolve `(dir, LibPath)` instead of `LibPath`. This is the largest change of the three, and its own REFACTOR doc when built.

## Slice 4: playback quality (built in session 010; schema audit question 6, answer a)

**Which copy** plays stays the copy rules' business (COPY-RULES.md, per network). This slice is
only **how** the chosen copy is delivered: the original bytes, or a transcode.

- **Presets** (`chorus_domain::quality::Quality`): `original`, Opus `high` 192 / `normal` 128 /
  `low` 64, and `mp3_high` 320 / `mp3_normal` 192 / `mp3_low` 128 for players without Opus.
  A source already in the target format at or under the bitrate is sent as it is.
- **One setting per person**, split by network: user setting `stream_quality`, JSON
  `{"wifi": <preset>, "mobile": <preset>}` (`StreamQuality`). Default: `original` on Wi-Fi,
  `normal` on mobile data. In `GET`/`PATCH /api/me/settings` (the patch replaces both presets).
- **A device may override it**: table `device_setting(device_id, key, value JSON, updated_at)`,
  key `stream_quality` (checked in Rust like `user_setting`'s keys); no row = the person's setting.
  `GET`/`PUT /api/devices/{id}/stream-quality` with `{"quality": <StreamQuality> | null}`: the
  device's owner's session (any of their devices), or **the device's own key** holding `stream`
  (that device only; another device's id, even the same person's, is a 404 like a missing one; a
  key without `stream` is a 403). So a client such as the TUI sets its own quality without a
  browser (owner, session 012). A change emits the user's `settings` sync change.
- **Precedence** (`playback::choose`, pure and unit-tested): `download`/`original_only` → the
  original; a request that names a known `format` (`raw`, `opus`/`ogg`, `mp3`) or a positive
  `max_kbps` → as it says; otherwise the device's override, else the person's preset for the
  request's network. `maxBitRate=0` and unknown formats say nothing (many Subsonic apps always send
  them), so the preset still applies.
- **Network:** the native API's `network` parameter picks the preset (left out, as the web
  player does: Wi-Fi's). Subsonic apps don't say theirs and get the **mobile** preset (owner,
  session 010: the usual Subsonic client is a phone, so data-saving is the safe guess); a desktop
  Subsonic app that should get originals gets them through its device override. The copy rules
  still see `any` for them (`StreamWish::network` vs `preset_network`). A signed URL carries its device, so a Cast receiver or car playing a phone's URL uses
  the phone's override; a browser session's URL has no device and uses the person's setting.

Prior art: Navidrome's per-player max bit rate and transcoding (GPL-3, the per-device idea);
Plexamp and Symfonium keep per-network quality on the client (the Wi-Fi/mobile split).

## The stream cache's size
`stream_cache_gb` (number, 0–100000, default 25): how many GB of streamed songs the server keeps
([DISCOVERY](DISCOVERY.md) §7). 0 keeps nothing new. Pinned songs are outside it. A change counts at once.

## Downloads (built in session 020)
The owner's choices (2026-12-14): the destination is a setting — a folder and a name pattern with a
preview — and the Downloads page shows the queue with progress and cancel, history and failures with
their reason and retry, whole albums and playlists, and a format choice that states its cost.
- **`download_dir`**: an absolute folder inside a library directory, or `null` for the first one.
  The API refuses a path outside the library directories (400 with the reason).
- **`download_pattern`**: a name pattern (`chorus_domain::naming::NamePattern`; grammar and fields in
  [TAGS-AND-RENAMER.md](TAGS-AND-RENAMER.md)); `null` uses the default
  `{source}/{albumartist}/{album}[ ({year})]/[{disc}-][{track:02} ]{title}`, also shown as
  `download_pattern_default` so the form can offer it as a placeholder. An invalid pattern is refused
  with 400 and the reason. `POST /api/downloads/preview` (`PreviewPattern`) returns an example path
  or the problem for a pattern/format (used by the Server page's live preview).
- **`download_format`**: `original` (default), `opus`, `m4a`, `mp3`; what a download is made as when
  its request names none, and the default shown on the Downloads page. The UI shows each format's
  cost (never re-encoded vs re-encoded at 160/256/320 kbps).
- All three are in `ServerSettingsDto`/`ServerSettingsPatch`, journaled, undoable and applied to the
  next download (each new ask reads the settings when its turn comes). The Server → Settings page
  edits them and previews the pattern.

## Slice 5: read-only library mode, and playlist import at scan time (built in session 012)

The owner (session 010): **a real read-only mode that disables every write to the library
(playlist mirror, future reorganise/tag writes), enforced in one place**, while the playlist
files already in the library are still imported (the owner's library holds 39 `.m3u8`; with the
old stopgap, `--playlist-sync-secs 0`, nothing imported them at all, so the TUI showed no
playlists). Registry ids: G-074 (the mode), G-089 (import at scan time).

**What writes under a library directory today** (checked by grepping every `fs::write`,
`create_dir`, `rename`, `remove_file` and `copy` in the server crates): only the playlist file
mirror (`playlist_files::sync`: write a file, remove one chorus wrote) and the playlist folder
move (`playlist_files::relocate`). Scans and imports only read; the database, the server key,
the transcode and art caches and the import spool sit beside the database.

**Prior art.**
- **Navidrome** (GPL-3.0; behaviour studied, no code taken) never writes to the music folder;
  it imports `.m3u`/`.nsp` playlists found during a scan (`AutoImportPlaylists`, on by default),
  owned by the first admin, and its own playlists live only in its DB. We take the scan-time
  import with an admin owner and its default; we keep our file mirror, switchable off.
- **Jellyfin** has per-library "save metadata/artwork into media folders" options, off by
  default; **beets** has `import.write`/`import.copy`/`import.move` (MIT). Both show the shape:
  one switch per kind of write, checked where the write happens. Ours is one switch for every
  kind, since the owner asked for exactly that, checked at one gate.
- **Lidarr/Plex** expect a writable library for renames and tags; a read-only mount makes them
  log errors per file. That is the failure we avoid: a read-only library is a mode, not an error.

**As built.**
- **The setting** `library_read_only` (a server setting, `SettingValue::Flag`, journaled and
  undoable like the others; typed `ServerSettings::library_writes: LibraryWrites::{Allowed,
  ReadOnly}`). Default: writable.
- **The flag** `chorusd serve --read-only-library` (`CHORUS_READ_ONLY_LIBRARY`) sets the setting
  at every start (one journal entry the first time). Unlike the seeding flags it is forced, not a
  first-start seed: a safety switch that a stored "writable" could silently override would be no
  switch. Without the flag the stored value stands, so turning the mode off is an explicit act
  (`chorusd settings set library_read_only false --by <admin>`, or the admin settings page).
- **The flag locks the mode** (owner, session 012, answering open question 2: "the settings page
  shows it locked by the server flag and refuses changes; only a restart without the flag turns
  it off"). Each `chorusd serve` start rewrites the table `server_setting_lock` from its flags:
  with `--read-only-library` it holds the lock `read_only_library_flag`
  (`chorus_domain::settings::SettingLock`, an enum: the setting it holds, the flag's name, and
  `holds(&settings)`); without it, no lock. The lock is checked in the store's one write path of
  the server settings (`WriteTx::change_server_settings`, behind the admin PATCH and `chorusd
  settings set`) and after an undo replays its rows (`WriteTx::undo_setting`): a change that
  would turn the mode off is `StoreError::Conflict`, which the API answers **409** with
  "library_read_only is locked by the server flag --read-only-library: restart chorusd without
  the flag to change it". The whole patch is refused, other keys included; a patch that leaves
  the mode on goes through. `GET /api/admin/settings` lists the locks
  (`settings.locked: [{key, by, flag}]`) so a settings page shows the row disabled with "locked by
  --read-only-library"; `chorusd settings show` says the same.
  - **Why the database, not the running process:** `chorusd settings set` is another process,
    and the library-write gate (`permit`) reads the stored setting. A lock held only in the
    server's memory would let the command line turn the mode off under a running server (the
    gate would then permit writes at once). Stored, every path sees it. It also outlives a
    crash: a server that started with the flag and stopped stays locked until a start without
    it, which is exactly "only a restart without the flag turns it off".
  - **Why a table, not a column of `server_setting`:** undoing a setting's first write deletes
    its row; a lock in that row would go with it.
  - **Prior art.** Grafana keeps settings saved in its database above its config file, with
    nothing in the UI saying so (its docs warn about it): a stored value silently beating the
    operator's file is the failure avoided here. GitLab shows a setting an instance administrator
    enforces as locked in the group and project settings pages, naming who locked it; we take
    that shape (a disabled row naming what holds it). No code taken.
  - **Tests:** `chorus-api/tests/settings.rs::
    a_start_flag_locks_read_only_mode_until_a_start_without_it` (the page lists the lock; a PATCH
    and an undo that would turn it off are 409 naming the flag and change nothing; the store's
    set-by-key behind `chorusd settings set` is a `Conflict`; other keys still change; no lock,
    then the mode turns off); the domain's `SettingLock` unit test.
  - **The web page** for server settings is not built yet (phase D, [G-092]); when it is, the
    locked row is disabled with "locked by --read-only-library" from `settings.locked`.
- **The one gate**: `chorus_services::library_writes::permit(store)` reads the setting and hands
  out a `LibraryWrite` token, or `None` in read-only mode. Every library writer takes
  `&LibraryWrite` (`sync_all`, `sync_playlist`, `relocate`, and below them `write_atomic`,
  `remove_if_ours`, `move_file`, `prune`), and outside this crate's unit tests `permit` is the
  only way to make one. So a future writer (the organiser's tag writes and moves, M5) cannot be
  called without passing the check: the "enforced in one place" the owner asked for is a type.
- **Who asks**: the mirror task (`chorus_server::playlists::Mirroring`) takes a permit per pass;
  read-only, it neither syncs nor follows a moved playlist folder, and logs that once. A settings
  change wakes it, so switching back to writable resumes at once. `sync_configured` (behind
  `chorusd playlist sync` and `POST /api/admin/playlist-files/sync`) refuses with
  `SyncError::ReadOnlyLibrary`; `chorusd settings set playlist_dir …` leaves the files where they
  are and says so.
- **Start-up check**: in read-only mode `chorusd serve` refuses to start when the database, the
  server key, the transcode or art cache or the import spool lies inside a library directory, since
  writing them would write into the library.
- **Import at scan time** (`playlist_import_at_scan`, a flag, on by default): after each scan of
  the library directories (`scan_dirs_and_relink`: `chorusd serve --scan` and the curation API's
  scans), the playlist files under every scanned directory are imported as the **oldest enabled
  admin's** playlists (`scans::import_playlists`), with the import's existing rules: one playlist
  per name, chorus' own mirror folder skipped, unchanged files left alone, deleted imports stay
  deleted. It only reads, so it runs in read-only mode too. A failure is logged and never fails
  the scan. `chorusd scan` (one `--root`, no settings) does not import.
- **The admin API** (wired after the services refactor merged, session 012): `GET/PATCH
  /api/admin/settings` carry `library_read_only` and `playlist_import_at_scan` like the other
  keys (`ServerSettingsDto`, `ServerSettingsPatch`; the domain's patch has a field per key, and
  `BadSetting::NotInPatch` is gone). A change is one journal entry, undoable, and applied live:
  the mirror task watches the settings, so turning read-only on stops the next pass and turning
  it off resumes at once. A forced sync in read-only mode (`POST
  /api/admin/playlist-files/sync`) answers **409 Conflict** naming the setting, from the one
  error mapping (`chorus-api` `service_call::sync_err`), instead of the generic 500.
  Tests: `chorus-api/tests/settings.rs` (the flags through PATCH, journal, live, undo) and
  `chorus-api/tests/admin.rs::a_sync_in_read_only_mode_is_a_conflict_that_names_the_setting`.
- **Test**: `chorus-server/tests/read_only.rs::
  a_read_only_library_is_byte_identical_after_scan_import_and_edits`: a library of WAVs and an
  `.m3u8`, read-only on; a scan (which imports the playlist), a playlist edit, a mirror pass, a
  forced sync (refused) and a playlist folder change; the whole tree (every path and its bytes)
  is identical before and after, yet the playlist exists with its entry matched. Then writes are
  allowed again and the same mirror pass writes `Playlists/<admin>/…`, so the check can fail.

**Questions for the owner** (defaults taken, reversible):
1. ~~Who owns playlists found by a scan?~~ Answered (owner, session 012): the oldest enabled
   admin, as built; the owner of a playlist can then hand it to another user
   (`PUT /api/playlists/{id}/owner`, API-SURFACE.md §Handing a playlist over).
2. ~~Should `--read-only-library` also stop an admin from turning the mode off while that run
   lasts?~~ Answered (owner, session 012): yes, the flag locks it; only a restart without the
   flag turns it off. Built: §The flag locks the mode above.

_Written in session-008 — 2026-12-10 (slices 1 and 2 built, bugs slice 1 found)._

_Updated in session-009 — 2026-12-10 (typed setting values, `playlist_dir`; slice 3 built)._

_Updated in session-010 — 2026-12-10 (slice 4: playback quality)._

_Updated in session-012 — 2026-12-10 (slice 5: read-only library mode, playlist import at scan time)._
_Updated in session-012 — 2026-12-10 (a device key may read and set its own device's stream quality)._
_Updated in session-012 — 2026-12-10 (the two read-only flags in the admin settings API; a read-only sync is a 409)._
_Updated in session-012 — 2026-12-10 (the art cache beside the transcode cache)._
_Updated in session-012 — 2026-12-10 (`--read-only-library` locks the mode: `server_setting_lock`, 409, open question 2 closed)._
_Updated in session-012 — 2026-12-10 (question 1 answered: scanned playlists stay the oldest admin's, and can be handed over)._
_Updated after session-017 — 2026-12-13 (admin no longer browser-only)._
_Updated in session-020 — 2026-12-14 (download folder, name pattern with preview, and format settings)._
