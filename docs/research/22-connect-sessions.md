# Playing on several devices: how others keep one session

Asked 2026-12-15: Connect was flaky, and the phone showed yesterday's song as today's. The design that
follows is [REFACTOR-connect](../REFACTOR-connect.md). Read: public documentation and search results. **No
code was read for this survey and none is reused.**

| System | What it does | For chorus |
|---|---|---|
| **Spotify Connect** ([transfer playback](https://developer.spotify.com/documentation/web-api/reference/transfer-a-users-playback)) | one session per user; a transfer names one device, and `play` says whether it must start or keep its state. Its documentation warns that the order of a transfer and other player calls isn't guaranteed | taken: one session, `play` in the transfer. The missing order is what turns (epochs) give us |
| **Google Cast** ([media messages](https://developers.google.com/cast/docs/media/messages)) | the receiver numbers each playback (`mediaSessionId`); pause, seek and stop must name it, and it is void after a stop. An answer carries the `requestId` that caused it. An idle player says why: finished, cancelled, interrupted, error. No heartbeat is described | taken: a number per turn, so a late message can't act on a newer one; a reason when a session ends. Not taken: commands that must name the turn. Ours go to "whoever plays", which is what a pause button means |
| **Jellyfin SyncPlay** ([a third party's reference](https://mhbxyz.github.io/OpenWatchParty/technical/jellyfin-syncplay-reference) and forum threads, as quoted by a search) | a group on the server is idle, waiting, playing or paused; members report *buffering* and *ready*, and the group waits for all | taken: the state machine is the server's, and a device says when it is ready. Not taken: waiting for everyone. Users report long waits after one person seeks, and only one device plays here |
| **Music Assistant** ([transfer queue](https://www.home-assistant.io/actions/music_assistant.transfer_queue/)) | moves a queue to another player; starting there is a choice (`auto_play`, off by default) | the same as our `play`. How it keeps the position couldn't be confirmed from what we found |
| **MPRIS** ([player interface](https://specifications.freedesktop.org/mpris/latest/Player_Interface.html)) | the position isn't announced as it moves: clients run it on at the rate and are told of jumps (`Seeked`). `SetPosition` names the track, and one for another track is ignored as stale. *Stopped* means there is no current track | taken: a clock at each client between reports; *Stopped* and nothing shown when nothing plays here |
| **Android media session** ([guide](https://developer.android.com/media/legacy/mediasession)) | the session's metadata carries the artwork as a bitmap, at most 320×320 dp; bigger ones are scaled down | taken: the cover is given as a small bitmap. The system can't fetch our signed URLs, nor anything offline |

## What none of them told us
How long to wait for a device whose connection broke. The numbers in CONNECT.md (10 s between pings, 25 s of
silence, 15 s to come back) are our own, to be judged on a real phone.

_Updated in session-020 — 2026-12-15._
