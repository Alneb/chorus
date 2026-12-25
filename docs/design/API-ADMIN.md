# API: accounts and administration

The routes for a person's own devices, password, scrobble accounts and imports, and those with which an administrator
runs the server. It is for client developers, and for administrators who prefer the API to the command line. Everything
`chorusd` can do on a running server has a route here.

The general conventions are in [API](API.md); signing in is in [Authentication](AUTH.md).

## One's own account

These need a browser session (or the trusted proxy's user). A device key is refused with `403`, and so is a request that a
browser marks as coming from another site.

| Route | What it does | `chorusd` |
|---|---|---|
| `PUT /api/me/password` | Changes one's password; the current one is needed if there is one | `user passwd` |
| `POST /api/me/logout` | Ends every browser session and the URLs signed for them; devices keep working | `user logout` |
| `GET /api/devices` | One's devices, revoked ones included | `device list` |
| `POST /api/devices` | Adds a device: `{"name", "kind"}` | `device add` |
| `GET /api/devices/{id}/password` | Shows a Subsonic app password again | `device password` |
| `DELETE /api/devices/{id}` | Revokes a device | `device revoke` |
| `POST /api/devices/{id}/admin` | Lets one of one's devices manage the server, or stops it | |

**Why only a person:** a stolen key must not be able to make more keys, read passwords or lock its person out.

- The API key of a new device is shown once, in the answer. The app password can be shown again, because it is derived
  and not stored ([Authentication](AUTH.md#credentials)). A revoked device, or a kind without one, answers `409`.
- Setting a password is rate-limited like signing in: a wrong current password is `401`, too many tries `429`. It answers
  `404` where the server has no password login.
- Somebody else's device or scrobble account answers `404`, like one that does not exist.

Two routes are for devices: `POST /api/device/sign-out` revokes the key it is called with, and
`GET`, `PUT /api/devices/{id}/stream-quality` holds one device's own [playback quality](SETTINGS.md#playback-quality).

## Sinks

A sink is an account at a service that receives listens: ListenBrainz, Last.fm or a server that speaks the same protocol.
These routes need the `scrobble` scope and concern the caller's own accounts. How deliveries work is in
[Scrobbles](SCROBBLES.md#outbox).

| Route | What it does | `chorusd` |
|---|---|---|
| `GET /api/sinks` | The accounts with their health and deliveries, and whether Last.fm can be linked | `sink list` |
| `PUT /api/sinks/listenbrainz/token` | Connects a ListenBrainz-protocol account, or replaces its token | `sink lb set` |
| `POST /api/sinks/lastfm/start`, `/finish` | Links a Last.fm-protocol account | `sink lastfm link` |
| `POST /api/sinks/{account}/enable`, `/disable` | Switches forwarding on or off | `sink enable`, `disable` |
| `POST /api/sinks/{account}/retry` | Sends failed deliveries again | `sink retry` |
| `DELETE /api/sinks/{account}` | Removes the account | `sink remove` |

- `url` in the first call names another server than the default; `backfill_since` also forwards listens since that time.
- A credential is checked with the service before it is stored, sealed with the server's key, and never sent back.
- **Last.fm takes two calls.** `start` answers a page to approve chorus on, and a token. `finish` with that token
  completes the link. Until the page was approved it answers `409`, so a client may ask again. The token is valid for 60
  minutes and only for the person who started. Without a Last.fm API account on the server, `start` answers `409`.

## Imports

Listening histories are uploaded and read in the background. These routes need the `scrobble` scope; the command is
`chorusd import`. The formats are in [Services and imports](SINKS-IMPORTS.md#imports).

| Route | What it does |
|---|---|
| `POST /api/imports?format&forward` | Starts an import from `multipart/form-data`, each file in a part named `file` (`202`) |
| `GET /api/imports` | One's last 50 imports, newest first |
| `GET /api/imports/{id}` | One import: `running`, `done` or `failed`, with a report per file |

`format` is `listenbrainz`, `lastfm`, `maloja`, `spotify` or `youtube_music`. An upload may be 1 GiB in all (`413` above
that). One import per person runs at a time (`409` for a second). Listens are sent on to one's scrobble accounts only with
`forward=true`.

### Resumable imports

An import continues after a restart of the server.

- The uploaded files are kept in `import-spool/` next to the database until the import ends, each under a number. The
  name it was uploaded with is only shown, never used as a path.
- Each file's report is stored when the file was read. After a restart, the files without a report are read again.
- Reading a file twice is harmless: a listen that is there already is counted as `already_there`, and one that was
  deleted stays deleted.
- If the uploaded files are gone, the import fails and says to upload them again.

## Users

These need the `admin` scope, as everything below. `{user}` is a UUID, so renaming someone breaks no reference.

| Route | What it does | `chorusd` |
|---|---|---|
| `GET /api/admin/users` | Everyone: rights, how they sign in, devices, whether the account is off or will be erased | `user list` |
| `POST /api/admin/users` | Creates a user: `name`, optionally `admin`, `guest`, `password` | `user add` |
| `PUT /api/admin/users/{user}/password` | Sets a password without the old one | `user passwd` |
| `PUT /api/admin/users/{user}/admin`, `/curate`, `/guest` | Grants or takes away a role | `user admin`, `curate`, `guest` |
| `PUT /api/admin/users/{user}/disabled` | Switches the account off or on | `user disable`, `enable` |
| `POST /api/admin/users/{user}/logout` | Ends all browser sessions | `user logout` |
| `DELETE /api/admin/users/{user}` | Deletes the account | `user delete` |
| `POST /api/admin/users/{user}/restore` | Brings a deleted account back | `user restore` |
| `GET /api/admin/devices`, `DELETE /api/admin/devices/{id}` | Everyone's devices; revokes one | `device list`, `revoke` |
| `GET /api/admin/sinks` | Everyone's scrobble accounts with their counts, read only | `sink list` |

- The last enabled administrator cannot be demoted, disabled or deleted, and nobody can disable or delete themselves.
- A guest is neither administrator nor curator ([Guests](GUESTS.md)).
- Where a group at the sign-in service decides a role, it decides again the next time the person signs in
  ([Authentication](AUTH.md#groups)).
- Deleting switches the account off at once and erases it after 30 days
  ([Authentication](AUTH.md#disabling-and-deleting-an-account)).

## Libraries

| Route | What it does |
|---|---|
| `GET /api/admin/libraries` | Every library: its folders, what they hold, who uses it; and where a new one's folder may be made |
| `POST /api/admin/libraries` | Makes one: `name`, `path` (made if it isn't there), and optionally the `person` it is for |
| `PATCH /api/admin/libraries/{id}` | Changes the name, or where its downloads go and how they are named |
| `DELETE /api/admin/libraries/{id}` | Forgets one that nobody uses. Its files stay |
| `PUT /api/admin/users/{user}/library` | Gives somebody another library |

- From the second library on, everybody is told of their own library's files only.
- The first library is everybody's who wasn't given another. It stays, and its downloads follow the server's settings.
- A folder inside another library's, or around one, is refused. So is making one on a container's own disk.
- Whoever has a library of their own adds songs to it (`Me.adds`) without the right to correct shared names.
- There is no `chorusd` command: only the running server can keep people apart from the moment a library is there.

## Library directories

| Route | What it does | `chorusd` |
|---|---|---|
| `GET /api/admin/library-dirs` | The folders chorus scans, with their files | `dir list` |
| `POST /api/admin/library-dirs` | Adds one: `path` on the server, optionally `label` | `dir add` |
| `PATCH /api/admin/library-dirs/{id}` | Changes the label, or whether it is scanned | `dir set` |
| `DELETE /api/admin/library-dirs/{id}?forget` | Removes one. While it has files, only with `forget=true` | `dir remove` |

The files themselves are never touched. Scans are in [Curation](API-CURATION.md#scans).

## The server

| Route | What it does |
|---|---|
| `GET /api/admin/overview` | Version, library size, free disk space, people, apps, and problems in plain words |
| `GET`, `PATCH /api/admin/settings` | The [server settings](SETTINGS.md#server-settings) and their latest changes |
| `POST /api/admin/settings/history/{id}/undo` | Undoes a change of a setting |
| `GET /api/admin/background`, `POST …/run`, `…/stop` | The jobs the server repeats by itself, how each last went; runs or stops one by `name` |
| `GET /api/admin/jobs` | MusicBrainz lookups, deliveries per account, and the scan |
| `GET /api/admin/storage`, `POST …/{cache}/empty` | The sizes of the database and the caches; empties `streams`, `transcodes` or `art` |
| `GET /api/admin/sources` | Each outside service chorus talked to since it started, and how it answers |
| `GET /api/admin/log?level` | The latest warnings and errors, at most 500, since the server started |
| `GET /api/admin/extractor`, `POST …/check`, `…/hold` | The stream extractor, its updates, and a switch that holds them |
| `PUT`, `DELETE /api/admin/extractor/cookies` | The [YouTube cookies](DISCOVERY.md#4-providers-and-the-extractor-sidecar) for when YouTube refuses the server; they are never given back |
| `PUT /api/admin/lastfm` | The server's [Last.fm API account](SCROBBLES.md#the-lastfm-api-account) |
| `POST /api/admin/playlists/imports` | Imports the playlist files under a library folder as one person's playlists |
| `POST /api/admin/playlist-files/sync` | Writes and reads the playlist files now |
| `POST /api/downloads/preview` | Shows where a download pattern would put a song |

A folder of playlists is named relative to the library. Paths and links that lead out of it are refused.

[The Server page](SERVER-PAGE.md) of the web app is built on these routes.

## Ports

Some work belongs to parts of the program that `chorus-api` does not know, such as linking accounts and reading import
files. The crate declares it as traits in `crates/chorus-api/src/ports.rs`, and `chorusd` supplies the implementations
(`crates/chorus-server/src/api_ports.rs`). Tests supply fakes. A server built without one answers "not available on this
server".

## Jobs and restarts

There is no single table of jobs. Each kind of work keeps what it needs to go on after a restart:

| Work | After a restart |
|---|---|
| Downloads | The ones not finished are fetched |
| Imports of listens | Go on where they were |
| Tag writes and file moves | One that was cut off is settled before the server answers |
| Scans | The next scan goes on from what the last one kept |
| Slow repeated jobs | Run when their time comes, or at once if the last round failed or chorus is a new version |
| Other repeated jobs | Run at once |
