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
- **Routes** (admin, `AdminScope`): `GET /api/admin/settings` returns the settings and the latest 50 changes. `PATCH` takes a partial body, answers the same page, and refuses out-of-range values with 400. `POST /api/admin/settings/history/{id}/undo` takes one change back. client-core has `admin_settings`, `set_admin_settings` and `undo_admin_setting`. The mirror parity lists the page as online-only (admin is browser-only).
- **Journal**: each real change is one `setting` event, with the changed keys' before/after as payload. Its undo is generic row replay: `Step::Updated` for a key that had a row, `Step::Inserted` for a first write, so undoing it returns the default. `undo_event` (the library route) answers "not found" for setting events; `undo_setting` answers "not found" for anything else. Setting events stay out of `/api/history`.
- **Applied live**: `ApiState::server_settings` is a `tokio::sync::watch::Sender<ServerSettings>`. After a change or an undo the API re-reads the table and sends the new value if it differs. The outbox loop reads its period each round and wakes on a change. The playlist mirror task always runs, idles while its period is 0, and wakes on a change.
- **Not in it yet**: the transcode cache budget (`Transcoder` would need a resizable budget), a scan schedule, and the web admin page for these routes.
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

_Written in session-008 — 2026-12-10 (slices 1 and 2 built, bugs slice 1 found)._

_Updated in session-009 — 2026-12-10 (typed setting values, `playlist_dir`; slice 3 built)._

_Updated in session-010 — 2026-12-10 (slice 4: playback quality)._

_Updated in session-012 — 2026-12-10 (a device key may read and set its own device's stream quality)._
