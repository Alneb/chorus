# The Server page

The Server page of the web interface shows an administrator how the server is doing and holds its administration. This
page describes its parts and the API routes behind it, for administrators and developers.

A device can open it too, once it has been granted the right to manage the server: see [AUTH](AUTH.md).

## Overview

The overview stands above the tabs and is always shown.

| Shown | Detail |
|---|---|
| Version and uptime | since this server process started |
| Library | artists, albums, songs and files |
| Disks | free space where the music and chorus's own data are; places on one file system share an entry |
| People and apps | apps and devices that aren't revoked, of every user |
| Scan | whether a library scan is running |
| Problems | what needs attention, each with a link to the tab that deals with it |

A problem is reported when:

- a disk has less than 5 % free;
- an outside service failed at its last call;
- the sign-in service (OIDC) hasn't been found;
- the server logged errors in the last 24 hours.

## Tabs

The open tab is part of the address (`/server/sources`), so links and the browser's Back button work. `/server` is the
Library tab.

| Tab | Holds |
|---|---|
| Library | the music folders and scans; the size of the database and of each cache, with a button to empty a cache |
| People & apps | users; the apps and devices of everybody |
| Sources | the health of each outside service; the stream providers and the extractor |
| Settings | the server's settings, with their history and undo ([SETTINGS](SETTINGS.md)) |
| Activity | background work, the jobs the server runs by itself, and the log |

## Routes

All routes are under `/api/admin/` and need the `admin` scope.

| Route | Answers | Notes |
|---|---|---|
| `GET overview` | `ServerOverview` | the overview with its problems |
| `GET storage` | `Storage` | bytes and files of the database and of each cache, and each cache's limit |
| `POST storage/{cache}/empty` | `Storage` | `cache` is `streams`, `transcodes` or `art` |
| `GET sources` | `[SourceHealth]` | every service asked since the server started, and the sign-in service |
| `GET background` | `[BackgroundJob]` | each job: its state, its last round and the next |
| `POST background/run` | `[BackgroundJob]` | runs a job now; the body names it (`{"name": "…"}`) |
| `POST background/stop` | `[BackgroundJob]` | stops the round a job is in; it runs again at its next time |
| `GET log?level=` | `[LogLine]` | the newest warnings and errors first |
| `GET reports` | `[ReportDto]` | what went wrong, the last first |
| `POST reports/{report}/done` | | one was dealt with |

### Caches

| Cache | Holds |
|---|---|
| `streams` | songs played from the streaming services |
| `transcodes` | songs converted for a device's sound quality |
| `art` | covers and artist pictures |

A cache can be emptied at any time; chorus fills it again when needed. Songs the server keeps on purpose and files that
are being written stay.

### Which services work

`GET /api/services` is for everybody who is signed in: each outside service with how it stands now and in each of the
last 24 hours. Administrators also get how often it was asked and answered in a day and a week, the last error, and
whether YouTube accepts the uploaded cookies. The web shows it under Settings, Services; the Android app under
Settings, Outside services.

The counts come from the questions chorus asks anyway. Nothing is asked only to see whether it answers. They are kept
by the hour for 30 days (table `service_hour`). "Songs from YouTube" counts the sound itself: YouTube can answer every
search and still refuse the songs.

| State | Meaning |
|---|---|
| `works` | at most one in five of the last two hours' questions failed, or of the last hour it was asked in |
| `trouble` | more than one in five failed |
| `down` | it failed more than once and never answered |
| `waiting` | it asked chorus to wait |
| `quiet` | nobody asked in that hour |

### Health of the outside services

Every provider reads its answers through `chorus_providers::http`, which records them by service name in
`chorus_providers::health`.

| State | Meaning |
|---|---|
| `ok` | the last answer was fine |
| `failing` | the last call failed |
| `waiting` | the service asked chorus to wait (`Retry-After`), or its request budget is used up |
| `unused` | not asked since the server started |
| `off` | not set up on this server |

A service appears once it has been asked, so there is no fixed list to maintain; only the Invidious sites an operator
listed ([DISCOVERY §4](DISCOVERY.md#4-providers-and-the-extractor-sidecar)) are there from the start. YouTube has an entry of its own with
the number of calls in the last hour and day against its budget.

The record is in memory only. **Why:** a "failing" kept over a restart would still be shown after the cause was fixed.
The log file keeps the history.

### Background jobs

One runtime runs every recurring job (`background.rs` in `chorus-services`).

- A panic ends only the round it happens in, and is logged.
- A job that asks other services counts its period over a restart. After a failed round or an update it runs at once.
- A round can be stopped when its job says so (`can_stop`). The one that writes playlist files can't.

### Reported problems

What went wrong, in the table `report`, until somebody pressed "Dealt with" (owner, 2026-12-27). Told by

* the apps by themselves (`POST /api/reports`, kind `auto`): a mistake of the program nobody caught, a song that
  couldn't be played or didn't come to the phone, and on Android a crash or a hang, told at the next start;
* a player over the event socket (`Trouble`, `CouldNotPlay`): a slow beginning, a handover that failed;
* the server: its own errors, looked for in its log every two minutes, a crashed task among them;
* a person: "Report a problem" at the foot of the web's side bar, at the top of its settings and in the menu under their
  name (on a phone: behind the settings button), and as the first line of the Android app's settings.

**The offer to report** (owner, 2026-12-27: "suggest it if the app detects an error, without being bothersome"). No window
opens by itself. "Report it" stands beside a line that is said anyway, and the window it opens has what failed written in
already, so that Send is enough. Rules (`Suggesting`, the same on the web and Android): never twice about one thing, half
an hour between two, three at most until the page or the app is started again.

| What failed | Offer |
|---|---|
| a mistake of the program, the server's own error (500), a song that couldn't be played | beside the line that says so |
| on the web, a mistake nobody caught | a line of its own, when no other is shown and an offer is due |
| a page that didn't load, by a mistake or a 500 | beside "Try again", always: it is in nobody's way |
| Android: the app crashed | at the next start |
| no network, a service that doesn't answer, a refusal | none |

What isn't offered is still told by the apps by themselves, as above.

With each go the last things the app did, and the server's warnings of the ten minutes before. An automatic one that
comes again is counted: names in quotes, numbers and the app's version don't tell two apart. What a person wrote always
stands by itself. 500 are kept, those dealt with going first. Nothing leaves the person's own server; an app without the
network keeps its reports (Android) or drops them (web).

### Log

A `tracing` layer copies every warning and error into a ring of the last 500 (`LogRing`). Each line has its time, level,
target, message and the other fields as `key=value`, as in the log file. chorus never logs credentials.

**Why a copy of its own:** chorus often runs in a container without a system journal, and this works everywhere.
