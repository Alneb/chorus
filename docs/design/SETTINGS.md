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

## Slice 2: server settings (designed, not built)
- `server_setting(key, value JSON, updated_at, event_id)`, typed `ServerSetting`. The first ones: `outbox_interval_secs`, `playlist_sync_secs`, `transcode_cache_mib`, a scan schedule. The CLI/env values become *first-run seeds*: written once when the row is missing, then the DB wins. A flag set explicitly on the command line wins for that run and says so in the log.
- `GET/PATCH /api/admin/settings` (admin, browser only). Each change is one journal event (`kind = 'setting'`, before/after) and is undoable.
- Applied live: each consumer holds a `tokio::sync::watch` receiver; the outbox loop, the playlist mirror and the transcode cache re-read their value on change.
- Bootstrap only on the command line: `--db`, `--server-key`, `--listen`, the auth mode and its OIDC/proxy options. Those are security decisions an admin must not be able to change from a browser session that the setting itself governs.

## Slice 3: several library directories (designed, not built)
- `library_dir(id, path absolute, label, enabled)`; `file` gains `dir_id`, and the path stays relative to its directory (unique per directory). Today's `library_root` (top-level folders and their provenance) stays, scoped to a directory.
- `--root` becomes the seed of the first directory. `GET/POST/PATCH /api/admin/library-dirs` add, rename, disable or remove one (removing only when it holds no files, or with `?forget=true`, journaled). `POST /api/admin/scans {dir}` scans one directory.
- Streaming, the playlist file mirror (which writes under one directory, the first or a chosen one) and the scanner resolve `(dir, LibPath)` instead of `LibPath`. This is the largest change of the three, and its own REFACTOR doc when built.

_Written in [session-008](../memory/sessions/session-008-2026-12-10.md) — 2026-12-10 (slice 1 built, bugs it found)._
