# The Server page (admin)

**Status:** being built (session 017, 2026-12-13). The backend (overview, storage, sources, log) is
written; the page follows.

## 1. What the owner asked

- "the tidy up and admin pages also need a rework they are not very good right now" (2026-12-13).
- Asked what is wrong with the Server page, they picked all four: **layout and look**, **what's
  missing**, **wording and clarity**, **background work** (jobs hard to follow).
- Asked what is missing, all four again: an **overview at the top**, a **server log viewer**,
  **storage and caches**, **data sources**.
- Layout: **an overview, then tabs** (Library · People & apps · Sources · Settings · Activity).
- Admin also works from the apps when a device is granted it ("Admin in apps too": AUTH.md).

The page before: one column of five fieldsets (folders, people, options, streams, background work and
everybody's apps), no summary, no state at a glance, no way to see what failed without a shell on the
server.

## 2. Layout

```text
┌ Server ─────────────────────────────────────────────────────────────┐
│ Overview: version · up 3 days · 12,345 songs · 1.2 TB free · 2 people│
│ ⚠ MusicBrainz isn't answering            → Sources                   │
│ ⚠ 3 errors in the last day               → Activity                  │
├ Library │ People & apps │ Sources │ Settings │ Activity ─────────────┤
│ (the chosen tab)                                                      │
└───────────────────────────────────────────────────────────────────────┘
```

- **Overview** (always shown): version, uptime, library size, free space per disk, people and apps,
  "scanning now", and **problems**, each with the tab that deals with it (a click opens it).
  Nothing to report shows one line: "All is well."
- **Library:** music folders (add, rename, turn off, remove; a scan), storage and caches (the database
  size, each cache's size against its limit, "Empty").
- **People & apps:** people (add, disable, admin), everybody's apps (last used, managing the server,
  remove).
- **Sources:** each outside service's health (below), the stream providers and the extractor.
- **Settings:** the server settings with their history and undo (unchanged, reworded).
- **Activity:** background work (scrobbles waiting, MusicBrainz lookups, scans), what the server does by
  itself, and the log. Each job tells how its last round went and when the next is; it can be run now, and
  a round can be stopped (not the playlist files': that one writes). One runtime runs them all
  (`chorus-services` `background.rs`) [G-456]: a panic ends only the pass and is logged; jobs that ask
  other services count their period over a restart, and run at once after a failed round or an update.

The tab is in the URL (`/server/sources`), so a problem's link and the back button work.

## 3. The reads (`/api/admin/*`, admin scope)

| Route | Answers | Notes |
|---|---|---|
| `GET overview` | `ServerOverview` | problems: a disk under 5 % free, a failing source, the sign-in service not found, errors in the last 24 h |
| `GET storage` | `Storage` | database (+ `-wal`, `-shm`) and each cache: bytes, files, limit |
| `POST storage/{cache}/empty` | `Storage` | `streams`, `transcodes`, `art`; kept songs (`pinned/`) and writes in progress are never touched |
| `GET sources` | `[SourceHealth]` | every service heard from since the start, and the sign-in service |
| `GET log?level=` | `[LogLine]` | the last 500 warnings and errors, newest first |

### Sources: how health is known

Every provider already reads its answers through `chorus_providers::http` (`read_body`/`read_bytes`)
and turns transport errors into `ProviderError::from_transport`, both with the service's name. Those two
places record into one in-memory registry (`chorus_providers::health`): a 2xx or 404 is a success, a
429/503 with `Retry-After` a wait, any other status or a transport error a failure. No provider changed.

- **In memory only.** A restart starts it again; the log file keeps the history. Nothing to migrate.
- **Shape, not a list:** a service appears once it has been asked; nothing is hardcoded. One not asked
  since the start isn't shown (rather than guessed as "off").
- The sign-in service (OIDC) is added from `AtIdp::found()`: chorus starts while it is down (AUTH.md).

### The log

A `tracing` layer in `chorusd` (`log_ring::Copy`) copies every WARN and ERROR into a ring of 500
(`chorus_api::status::LogRing`): time, level, target, message, and the other fields as `key=value`.
The fields are what the log file shows; they never carry secrets (chorus never logs credentials).

### Disks

`statvfs` (rustix) on each music folder and the database file; places on one file system (same
`f_fsid`) share an entry, labels joined.

## 4. Why not …

- **A metrics stack (Prometheus):** the owner wants one page, not a second service. The registry is
  plain data, so an exporter would be small if one is ever wanted.
- **Reading the systemd journal:** chorus runs in a container, without the journal; its own layer
  works everywhere.
- **Persisting health:** a restart is rare, and a stale "failing" after a fix would mislead.
