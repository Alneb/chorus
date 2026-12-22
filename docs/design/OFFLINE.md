# Offline, quick answers and playing on another device: the plan

The owner, 2026-12-22: offline needs "a lot" of work and a better plan; so do the API, how quickly the clients
answer, and playing on another device. This is that plan. Asked the same day, the owner chose:
- downloads run on **any network**, and what is kept is **always Opus**;
- first controlling another device, then streamed songs that start sooner;
- the Kotlin app first; the web pages need the same, because they are the desktop app;
- all four offline pains count (slow to notice, downloads that stop, not seeing what is here, playlists that can't be
  edited), and "the UI is just weird and it just feels off".

 What exists is described in [CLIENT-CORE](CLIENT-CORE.md),
[MIRROR](MIRROR.md) and [CONNECT](CONNECT.md).

## What is wrong today (read in the code, 2026-12-22)

| | What a person sees | Why |
|---|---|---|
| 1 | In a tunnel the app hangs before it admits to being offline | The phone knows at once that its network is gone, and nobody tells the core: it finds out by requests that time out. The screen follows the Connect socket instead, after 4 s more |
| 2 | "Keep on this phone" stops when the app is left | Only playback holds the process. Nothing goes on with the downloads later |
| 3 | A long download starts from nothing | Half files are deleted at every start |
| 4 | Kept music is far larger than it needs to be | It is fetched in the original quality: a lossless album is ten times its Opus size |
| 5 | Nobody can see what is kept, what is missing, or why | One line in Settings. A full disk is a raw error, tried again every minute |
| 6 | Without the server the library is mostly songs that can't play | They are dimmed; nothing shows only what plays |
| 7 | Playlists can't be made, renamed or put in order offline | Those writes need the server [G-025] |
| 8 | Pause on another device seems to do nothing for a moment | The button changes when the other device's answer has come back |
| 9 | A song picked for another device starts late | Edit, wait for the server, send "play this", the device reads the queue, then loads: four trips one after another |
| 10 | A heart redraws every list | The whole song list is read again for each mark |
| 11 | Artist and album pages fill in piece by piece, each time | Their extra shelves are asked for again on every visit, and are missing offline |

## Rules

1. **The device's own knowledge first.** No network means offline now, not after a timeout.
2. **What a person does shows at once**, and is taken back with a word if it failed.
3. **Kept music is Opus, on any network.** A file that is Opus or another lossy format within the bitrate stays as it is.
4. **A download goes on until it is done:** after the app is closed, the phone restarts or the network changes.
5. **One truth:** "away" is client-core's `Line`, for every client and every screen.
6. **Never a dead end:** offline, a screen shows what it has, and says what is missing.

## Steps, each a release

**Step 1: honest and quick (built).**
- `Line::network(false)`: away at once, without a request; back: asked at once. Android tells it.
- The apps' offline line follows `Line`.
- Another device's buttons answer at once: the asked-for state is shown until that device reports, for 3 s at most.
- Downloads: Opus always; half files are kept and continued after a restart; a full disk is said in words and waits.
- A heart changes its rows only.

**Step 2: downloads that finish, and can be seen (built).**
- An Android job goes on with what is missing on any network, with a notification while it works.
- A Downloads screen: each thing kept with its progress and size, what failed and why, free space, the limit for songs kept by themselves. Beside it, the albums, artists and songs that are here, in the library's own lists, and what the server downloads for itself.
- Library: "On this phone" as a filter, chosen by itself while away. Search and Home follow it. The desktop app has a page
  for it instead, which takes the home page's place while away: what is left, what failed, albums and songs.

**Step 3: another device plays at once (built).**
- One request edits the queue and has the active device play it (`play` on `POST /api/queue`).
- The socket brings the queue itself instead of "it changed, read it".
- A device the music was handed to that can't play it gives it back, and every device hears why [G-383].

**Step 4: the rest offline.**
- Playlists made, renamed and put in order offline: ids made by the client, sent in order [G-025]. **Built.**
  A change the server refuses is taken back on the device and holds up nothing behind it.
- Composers offline, from the credits the mirror has, and search offline, over playlists and with typos [G-027]. **Built.**
  Genres in the mirror [G-332]: a field on the recording's page, once the server side is merged.
- An artist's and album's extra shelves are kept, shown at once, and refreshed behind.

**Step 5: the feel.** Every screen of the Kotlin app is looked at beside the best music apps, on pictures from the walk:
spacing, type, what a tap does, what moves, what a screen says while it waits. The findings are written down first,
then fixed, and carried over to the web pages, together with the Downloads page and the filter of step 2.

## How it is measured

The phone walk (`apps/android/walk`) gets offline steps: network off, the offline line within 1 s, a kept song plays,
a mark is given, network on, the mark arrives. Two clients in client-core's tests, with 80 ms of delay each way, time
a pause and a picked song on another device. The numbers go to [PERF](PERF.md). Targets:

| | Target |
|---|---|
| Network off → the app says so | 1 s |
| A tap on a control of another device → it shows | 100 ms |
| A song picked for another device → it is told to play | 1 round trip |
| A page opened before → its content | first frame |
