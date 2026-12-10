# Refactor: several library directories (SETTINGS.md slice 3)

The owner's order (session 007): library roots and server settings move into the DB, edited over `/api/admin`, journaled, applied live; "several roots". Slices 1–2 (per-user and server settings) are built. This is slice 3. **Built in sessions 008–009** (§As built below); it changed the `file` key.

## Defaults taken (owner asleep), each open to the owner
1. **Every directory is visible to every user.** Navidrome 0.58 gives users access per library. We don't, until a second household member needs it. The schema leaves room for it (`library_dir` is a row, so a later `user_library_dir` join can restrict reads).
2. **The playlist file mirror writes into one directory**: the first enabled one, or the one marked `playlists = 1`. Two mirrors of the same playlist would fight.
3. **Removing a directory that still has files** needs `?forget=true`. That deletes its files' rows through the normal settle path: recordings that are user-touched stay hidden (the session-008 fix), and the rest goes. It is journaled as one event, and the undo rescans; it doesn't restore the rows.
4. **A directory is an absolute path on the server.** No URLs and no remote mounts handled by chorus.

## The owner's answers (session 008), replacing defaults 2 and 4
- **Default 2 → the playlist folder is a server setting** (`playlist_dir`), any absolute path, not necessarily one of the music folders; unset means the first music folder. Paths inside playlist files are always relative to the file (session 009), and moving the folder moves the files.
- **Default 3 stands** (removing a folder with files needs "forget").
- **Default 4 → a folder has a `kind`:** only `path` (a server path) is built; public web/WebDAV locations may come later. The column is there from the start so adding a kind never reshapes the table.
- **Default 1 stands for now;** per-user folder access is wanted later as one new table (`user_library_dir`).

## What exists (measured 2026-12-10)
- One `--root` (`LibRoot`), passed to `ApiState::root`, `Scans`, `Scanner`, `playback::{stream, cover_path}` (`root.join(&file.path)`, two places), Subsonic and the playlist file mirror. 14 files name `LibRoot`, 21 name `LibPath`.
- `file.path` is UNIQUE and relative to the one root. `library_root` is a *top-level folder inside it* (provenance defaults such as `ORIGINALS` → rip), which keeps its meaning, now scoped per directory.

## Prior art
- **Navidrome**: a `library` table (id, name, path, scan status). Every file row has `library_id`, and paths are unique per library. Scans run per library. We take the shape almost exactly.
- **Jellyfin**: libraries with several folders each (too much for us: one directory = one library).
- **beets**: one directory, which is the limitation this removes.

## Schema
- `library_dir(id, path TEXT NOT NULL UNIQUE CHECK(absolute), label, enabled, playlists, created_at, event_id)`.
- `file.dir_id INTEGER NOT NULL REFERENCES library_dir(id)`, with `UNIQUE(dir_id, path)` replacing `UNIQUE(path)`.
- `library_root.dir_id` (top-level folders are per directory).
- Folded into `0001_schema.sql` like the earlier refactors (pre-release: the DB is rebuilt by a rescan).

## Code
- `chorus_domain::path::LibDirs`: dir id → `LibRoot`, plus `resolve(dir, &LibPath) -> PathBuf`. It is the only way to turn a stored path into a file path. A `FileLoc { dir: DirId, path: LibPath }` newtype replaces bare `LibPath` wherever a stored file is named, so forgetting the directory is a compile error.
- `ApiState::root` becomes `dirs: watch::Sender<LibDirs>`, applied live like the server settings.
- `Scanner` walks one directory per run. `Scans::start(dir)`; `POST /api/admin/scans {dir?}` scans one directory, or all of them in turn.
- The playlist file mirror resolves the playlist directory from `LibDirs` each pass, and pauses when there is none.
- `chorusd --root` becomes the *seed* of the first directory (like the slice-2 settings): written once if `library_dir` is empty.

## Routes (admin)
- `GET /api/admin/library-dirs` lists them with file counts and the last scan.
- `POST` adds one (the path must exist and be readable).
- `PATCH /{id}` changes the label, enabled or playlists flag.
- `DELETE /{id}[?forget=true]` removes one.
- Each change is a journaled `library_dir` event. Undo restores the row (for a forget, the files return with the next scan).
- **chorusd** gets the same: `chorusd dir list|add|set|remove [--forget]` (owner, session 008: chorusd covers every admin action; `cli_parity.rs` fails until they exist).

## Interactions added later in session 008
- **Copy rules** (design/COPY-RULES.md) prefer a `folder` by `copy_rule.root_id → library_root`. With `library_root.dir_id`, a folder name is per directory; the API's `folder` then takes `dir/folder` when two directories share a top folder name, and a plain name while it is unique.
- **The schema column `library_dir.kind`** (`path` only) goes in with step 1.

## Two traps found while starting (2026-12-10)
- **The scan's "missing" sweep is global.** `mark_missing` marks every file whose `seen_scan` isn't this scan's (and `touch_files` updates by bare path). With per-directory scans, scanning directory B would mark all of A's files missing, and with them their copies. The fix: **the scan names its directory** (`scan.dir_id`, `begin_scan(dir)`). `upsert_file`, `touch_files`, `mark_missing` and the scanner's path lookups (`moved_track`, the existing copy at a path) all scope by `(SELECT dir_id FROM scan WHERE id = ?)`. `NewLocalFile` then needs no directory of its own: a file can only be written by a scan of its directory. A regression test must scan B and check A's files stay present.
- **Playlist files name songs relative to themselves** (`../Artist/Album/01.flac`; matching in `playlist_mirror.rs` compares against `file.path`). A playlist in directory A can't name a song in directory B relatively. (Superseded in session 009: always relative, see As built.) Default: entries outside the playlist directory are written as absolute paths (most players read them: Navidrome, foobar2000, mpv), and read back by stripping a known directory prefix. Relative entries keep matching within the playlist directory. The playlist mirror tests then need a two-directory case.
- 27 store queries read or match `file.path`. The readers that build a real path (`catalog.rs` copies and streams, `browse.rs` stream and cover, the playlist mirror) gain `dir_id`. The rest (identify's folder grouping, `Sync/%` ordering) stay path-only, but identify must group by `(dir_id, folder)`: the same folder name in two directories is two albums.

## Steps (each a commit, tests at the end of the slice)
1. Schema and `FileLoc` in the store; the scanner takes `(DirId, LibRoot)`; seeding from `--root`. Every existing test keeps one directory.
2. `LibDirs` in `ApiState`; playback, covers, Subsonic and the playlist mirror resolve through it.
3. Admin routes, journal and undo, live apply; client-core methods; OpenAPI, wire and web regeneration.
4. Tests: two directories with the same relative path (both kept, both stream), a disabled directory hidden from scans, forget, and the seed. Then the full gate.

## As built (sessions 008–009)
- **Schema:** `library_dir(id, uuid, path, label, kind, enabled, …)`, `file.dir_id` with `UNIQUE(dir_id, path)`, `scan.dir_id`, `library_root.dir_id`. Ids are `LibraryDirId`/`LibraryDirUid` (named after the entity, like every other id: the OpenAPI schema is `LibraryDirUid`, and the wire-parity test caught the first `DirUid` alias).
- **Scans:** a scan names its directory; touch, mark-missing, fingerprints, moved-track and folder grouping are scoped to it. `scans::scan_dirs_and_relink` (API scans, `chorusd serve --scan`) walks every enabled directory in turn, then relinks listens once. A disabled directory is skipped; one that isn't readable now (an unmounted disk) is skipped with a warning and **keeps its files** (never marked missing). `chorusd scan <root>` still scans the one directory it names. **`--root` seeds the first directory once**, at start-up, while `library_dir` is empty (`chorus_server::seed_root`); the first version re-seeded it on every scan, which would have brought back a directory an admin removed. `Scans::new` no longer takes a root.
- **Playback:** `PlayableFile.dir` + `abs()`; the transcode cache key is the absolute path.
- **Admin:** `GET/POST /api/admin/library-dirs`, `PATCH/DELETE …/{id}[?forget=true]` (409 while files remain), `chorusd dir list|add|set|remove [--forget]`.
- **The playlist folder** (`playlist_dir`, a server setting): server settings now hold typed values (`SettingValue::{Number, Path}`; `SettingChangeDto.before/after` is a number, a path or `null`). `PATCH /api/admin/settings {"playlist_dir": "/srv/playlists"}` (must exist; `null` unsets it), `chorusd settings set playlist_dir /srv/playlists|none`.
- **The playlist mirror** resolves through `playlist_files::places::Places`, rebuilt from the DB at every pass (`Places::configured`), so a new folder or playlist folder applies at the next sync:
  - stored files `Playlists/<owner>/…` live under `playlist_dir`, else `<first directory>/Playlists/` (the old layout, unchanged when unset);
  - ~~a song is written relative to the playlist file when the song's directory also holds the file, else absolute~~ (the first version). **Since session 009 every song is written relative to the playlist file**, with `../` where needed, even from a playlist folder outside the music (the owner: "the paths i dont care, i think relative they work better"; `sync::relative_to`, lexical). Absolute locations other players wrote are still read;
  - read back, a location belongs to the deepest directory holding it (`Places::locate`), and `recording_at_path(dir, path)` is scoped to it (the same relative path in two directories is two files);
  - an entry's stored location is relative to the first directory when under it, else absolute (`song_stored`/`song_file`); **since session 009** `chorus-dir:<directory uuid>/<path>`, independent of the order (SCHEMA-AUDIT.md §Places). The helpers are now `Places::portable`/`portable_file`, and an import tombstone's source uses the same portable text (the first try keyed it by `FileLocation`'s text, which held the directory's row id and reached clients through `/api/playlists/deleted-imports`);
  - an imported source is stored relative to the first directory when under it, else absolute; **since session 009** a typed `FileLocation` (playlist folder, a named directory, or absolute).
  - ~~changing `playlist_dir` leaves the old copies where they were~~ (the first version). **Changing `playlist_dir` moves the playlists** (the owner, session 009: "if i move the playlist folder the playlists should move"): `playlist_files::relocate` syncs at the old folder (outside edits are read first), moves each file chorus wrote (`Playlists/…` rows; a rename, or copy + delete across disks; a file already at the new path is replaced), removes the folders it emptied, then syncs at the new folder so the relative song paths fit the new place. The owner's own files in the old folder stay. It runs in the mirror task when the setting changes live (API PATCH or undo, even while the mirror is paused) and in `chorusd settings set|undo`.
- **Tests:** a scan of one directory leaves the others alone (store); every enabled directory scanned, a disabled one not, an unreachable one keeps its files (services); admin routes (`tests/library_dirs.rs`); `Places` round trips and the deepest-directory rule; locations across directories and with a dedicated playlist folder. Test fixtures now seed their library directory explicitly (`testutil::store_with_lib`, `seed_lib`): several opened a store without one and failed on the `scan.dir_id` foreign key.

## Still open
- Per-user folder access (`user_library_dir`), wanted later (owner).
- A folder `kind` other than `path` (web/WebDAV), maybe later (owner).
- The Subsonic `getMusicFolders` answer lists one virtual folder **by design** (SUBSONIC.md §One music folder).

_Updated in session-009 — 2026-12-10 (as built: scans of every directory, the playlist folder, `Places`; then always-relative song paths, and moving the playlist folder moves the files)._

_Written in session-008 — 2026-12-10 (with the two traps found while starting; CLI and copy-rule interactions added)._
_Updated in session-009 — 2026-12-10 (song and file locations no longer depend on the first directory; tombstones in the portable form)._

_Updated in session-010 — 2026-12-10 (one virtual music folder, by design)._
