# Refactor: Connect by turns, and the apps without a server

The owner, 2026-12-15: "So it does work but its flaky, in my android app it showed a song from yesterday, and its
not too smooth, but android had other problems and i was not able to test it further, also the cover does not appear
in the player from the system". Built in session 020. Prior art:
[research/22](research/22-connect-sessions.md). The rules as they stand: [design/CONNECT](design/CONNECT.md).

## What was wrong

| Seen | Cause |
|---|---|
| Yesterday's song | The queue was read again only as part of the whole library's sync, which was failing. The app started from its saved queue and showed that as current. After a sleep its socket was half dead and the next try could be a minute away. The notification kept the last paused song |
| Two devices playing, or none | A handoff was two messages sent at once (`stop` and `start`), with no answer. Either could be lost (`try_send` into a full outbox), and a late report from the old player took playback back |
| A short loss of Wi-Fi ended the session | The active player *was* its socket |
| A dead phone stayed the player | Nothing timed out a silent socket |
| Controls that lag and a position that jumps | Every click waited for the round trip, and every report moved the position |
| Failures nobody saw | Errors went to the log |
| No cover in the system's player | The Android service was never given one; the desktop had no MPRIS |

## What replaced it
- **The server owns a state machine**: idle, active, or handing over. Each change of player is a numbered turn, and
  reports and answers from an older turn are ignored.
- **A handoff is answered.** The old player plays on until the new one says it is ready. No answer in time: nothing
  moves, and the user is told.
- **A device isn't its connection.** It has an id of its own and is waited for when its connection breaks.
- **Clients follow one table of rules** (`crates/chorus-client-core/tests/connect-examples.json`), run against both
  the Rust client and the web page.
- **A song has a standing**: *checking* (the server is being asked: no song is shown), *remembered* (no server: "From
  last time, offline") or *current*. The queue is read on its own, so a failing library sync can't leave an old one.
- **What was asked shows at once** and is corrected when the player says otherwise, or after 2.5 s.
- **Offline, the pages answer from the mirror** (the song in the bar, albums, artists), with covers from the core's
  cache, a list of what is kept, and a mark on the songs that play without the server.

## Left out on purpose
- Music in several rooms at once: not what Connect is here (decided 2026-12-08).
- Swipe gestures [G-397].

## Order of deployment
The server first. An app with these changes sends `claim` and `ack`, which an older server can't read. Older apps
keep working with the new server: a report without a turn still counts as it did.

_Updated in session-020 — 2026-12-15._
