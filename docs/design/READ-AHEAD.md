# Reading ahead

The native player reads a streamed song ahead of what sounds, so that playback goes on through a short loss of the
network. This page gives its limits and behaviour, for developers of the apps and for users who wonder what happens
when the connection drops. The code is `crates/chorus-client-core/src/audio/source/ahead.rs`. It covers the native
player in the phone and terminal apps; the web page uses the browser's own buffer.

## What is held

What is read ahead is in memory and goes when the song goes. Keeping songs on the device is a different feature
(downloads, [ANDROID](ANDROID.md)). Files on the device are read directly.

| What | Limit |
|---|---|
| Ahead of the position | 120 s of sound, 16 MB at most |
| The same, when the bitrate isn't known | 4 MB |
| A song that doesn't play yet | 1 MB |
| Behind the position | 1 MB |
| The beginning of the file | 256 KB, kept for its headers |
| One piece | 64 KB |

Reading stops when the window is full and goes on when half of it is left. **Why:** the radio of a phone can rest
between two longer reads.

`Sound::held()` tells which part of the song is here, as a share of its bytes. It is `None` for a file and for a stream
of unknown length. The Android app draws it in the position bar.

**The waveform of a stream** (`audio/drawn.rs`): a song that the app fetches from YouTube or Bandcamp by itself
([CLIENT-LOOKUPS](CLIENT-LOOKUPS.md)) never passes the server, so the app measures it. Every piece that is read goes to a
second decoder on a thread of its own as well, which keeps ten loudness readings a second and no sound. The picture so
reaches as far as the reading: about two minutes ahead of the position. After a jump further ahead it stops growing until
the reading passes the place it had reached. `Sound::drawn()` gives it. A stream that comes through the server is
measured there, once the server has all of it; the answer says `coming` until then and the apps ask again.

## Start and seek

- A song starts once 128 KB past its opening are read and 100 ms of sound are decoded.
- A seek inside the window needs no request.
- A seek up to 256 KB past the window waits for the running request, for 1 s at most. Further away, a new request
  starts at the new position.
- A stream whose server doesn't support ranges can only be sought inside the window. This is so for a transcode that is
  still being made. A seek further away asks for the song again, and the server then answers with the finished transcode
  ([DISCOVERY](DISCOVERY.md) §6). A song that waits paused in the middle when the app starts keeps its place the same way.

## When the network breaks

1. **While sound is held, playback goes on** and nothing is shown. The player asks again when half of what was left
   has played.
2. **A request that brings nothing is repeated**: three tries in a row, with a pause that starts at 400 ms and grows.
3. **When the sound runs out**, the player shows the song as loading. It waits 15 s, counted from the last byte that
   came. It plays on once 5 s of sound are held.
4. **After that the load fails**, and the player asks the server for the song again. If that fails too, it shows the reason
   the server gave.

An answer of 403, 404 or 410 means that the address is no longer valid. The player then takes the spare address at
once, if it has one. A spare is only used when its file has the same length, because the bytes must continue the same
file. Songs that an app looks up itself have the server's stream as the spare
([CLIENT-LOOKUPS](CLIENT-LOOKUPS.md)). When the server answers 502 or 503 for such a song, the app asks YouTube once more
by itself.

## Pages before they are opened

The server loads the pages somebody is likely to open next while they read, so that every app opens them at once
(`crates/chorus-api/src/ahead.rs`, `crates/chorus-services/src/whole/ahead.rs`):

| Shown | Loaded ahead |
|---|---|
| A search of the services | the first artist with their best known songs, and the first 3 albums |
| An artist's page | the first 3 albums that aren't here |

- It starts 1.2 s after the answer, and only what a person looked at last is loaded. **Why:** a search is sent while
  somebody still types, and each page is a question to a service.
- The answers stay in the server's memory: pages for 6 hours, searches for 10 minutes. Nothing new is written down.
- These are questions nobody waits for ([DISCOVERY](DISCOVERY.md) §4). None is asked while YouTube refuses the server,
  or once half of what an hour has for such questions was used: the rest is for downloads and next songs.

## Constants

| Constant | Value |
|---|---|
| `AHEAD_SECONDS` | 120 s |
| `PATIENCE` | 15 s without a byte once the sound ran out |
| `FRUITLESS` | 3 tries |
| `NEAR` | 256 KB past the window |
| `LOOK` | 10 ms between two looks for new bytes |
| `RING_SECONDS` | 0.5 s of decoded sound before the output |
| `HEAD_START_MS` | 100 ms of decoded sound before a start |
| Idle connection | closed after 15 s |
