# Sync, background jobs and offline: what other servers' code does

Asked 2026-12-22, for the parts of chorus judged weakest: sync, real time, one device controlling another, offline,
background work. Read on that day: the code of **Immich** (AGPL-3.0), **Jellyfin** (GPL-2.0), **Navidrome** (GPL-3.0),
**Finamp** (MPL-2.0) and **Music Assistant** (Apache-2.0). Ideas only: **no code was copied**. How one session moves
between devices was compared before, in [research/22](22-connect-sessions.md).

## Sync

| Where | What it does | For chorus |
|---|---|---|
| Immich `sync.service.ts` | one request streams every changed row, its data included, as lines; the client acknowledges per kind | our changes are notices, and each named page is one more request. The server can already answer many at once (`/api/batch`), which only the web used: [G-454] |
| the same | a kind can be marked "copy again" for every device (`isPendingReset`), used when an upgrade changes what a row holds | **we had nothing for this**: a field added by an upgrade never reached pages nobody edited. Built: `MIRROR_SHAPE` |
| the same | deletions are kept 31 days, and a client away for 30 starts over: the log always outlives the promise | built: the change log is trimmed after 60 days, and a cursor older than its floor is told `reset` |
| Navidrome `sse.go` | the first event says the server's version and start time; a "still here" event every 15 s that the page can see | a browser never sees our pings, so a dead socket goes unnoticed, and an open page doesn't learn of an upgrade: [G-455] |
| the same | the client that made a change isn't told of it; an event for a full client is dropped | not taken: ours pulls after its own edit too, which costs little and can't be wrong. A client that is full is closed, never thinned out |

## Background jobs

| Where | What it does | For chorus |
|---|---|---|
| Jellyfin `ScheduledTaskWorker.cs` | each task has a name, a state, progress, a cancel, a time limit, and its last result kept on disk; a failure is caught and shown | our loops have none of it: a panic ends one until the next restart and nobody is told: [G-456] |
| Jellyfin triggers | the next run counts from the last one, over restarts | every sweep of ours runs at each start, all together: [G-456] |
| Music Assistant `tasks/controller.py` | at most N at once; what a person started goes first; each task keeps its last log lines; run now, retry, cancel | the same list, for the Server page: [G-456] |
| Navidrome `buffered_scrobbler.go` | after a failure a new play doesn't cut the waiting time short, and a service's own "retry after" counts | to compare with our outbox [G-457] |

## Devices and queues

| Where | What it does | For chorus |
|---|---|---|
| Music Assistant `player_queues/README.md` | next and previous show at once, but only the last of a burst is played, a second later | a burst of skips from another device starts every song in between: [G-458] |
| the same | after a seek, reports from before it are ignored for up to 10 s | ours: a hope of 3 s (`connect/hope.rs`), the same idea |
| the same | stops after a few songs in a row that got no audio, instead of running through the queue while the network is down | to check in our player: [G-458] |
| Music Assistant `players/SCENARIOS.md` | every situation has a number, what must happen, and the test that shows it | taken for our own device tests when they grow |
| Finamp `playon_service.dart` | connects again when the app is shown and when the network changes; gives up after 5 minutes | ours does both and never gives up |
| Finamp `offline_listen_helper.dart` | listens made offline are only written to a file, for the user to hand in | ours are sent by themselves |
