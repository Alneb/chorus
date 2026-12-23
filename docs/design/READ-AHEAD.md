# Reading ahead: a song goes on when the network doesn't

**Status: built (2026-12-23).** Gap [G-421]. The coordinator's order (2026-12-23): design first, build later.

## What is so today
- A stream is read on a thread of its own into a window of its bytes (`Ahead` in `audio/source/ahead.rs`), and the decoder
  reads from there. The engine decodes 0.5 s ahead (`RING_SECONDS`, `audio/engine.rs`).
- A load, a seek or a stop ends a read that waits within 10 ms (`Shared::overtaken` in `audio/engine.rs`).
- When the network breaks while bytes are held, nobody is told: the reader tries again each time half of what is left has been
  played. Once the window is empty it tries on for 15 s (`PATIENCE`), the player says `Loading`, and the music begins again with
  5 s held (`RESUMES_SECONDS`). Only then does the load fail and the player asks for the song once more (`mend`).
- The spare address is taken after three tries without a byte (about 1.2 s of pauses, `FRUITLESS`), at once when the
  address refuses (403, 404, 410). Where the spare doesn't open either, it is asked again at the next try.
- `Sound::held` tells which part of the song is here, as a part of its file's bytes; the phone draws it in the plain position bar.

## What changes
`audio/source/ahead.rs` stands between `HttpSource` and the decoder: `Ahead`, a `MediaSource` with one thread
that reads the stream and a window of its bytes in memory. The bytes are kept **as they came**, not decoded: two minutes
are about 2.4 MB of Opus at 160 kbps, and 46 MB as samples.

| File | Change |
|---|---|
| `audio/source.rs` | `open` wraps the `HttpSource` in `Ahead`. `HttpSource` keeps its ranges, parts and spare; its count of tries moves to `Ahead`, which knows whether anybody is waiting yet. A `File` is read as before |
| `audio/engine.rs` | the ring stays at 0.5 s: volume, equaliser and speed must answer at once. `Cmd::Load`, `Seek` and `Stop` wake a read that waits, through a flag each open source shares with the engine. `fill` doesn't call a woken read a failure: a newer generation is on its way |
| `audio/mod.rs` | `AudioBackend::buffered() -> Option<Position>`, `None` by default (`FakeBackend`, a file) |
| `player.rs` | hands `buffered` on beside the position, read when asked and not pushed: it changes all the time |
| phone, terminal | the phone draws it in `PositionBar` in the colour of the track's line, a little stronger, no new colour. The terminal shows nothing new |

`buffered` is the end of the unbroken bytes after the read position, turned into time by the file's length and
the song's duration. That is an estimate where the bitrate varies, good enough for a bar. Without a length or a duration it is `None`.

## Limits
| What | Limit | Why |
|---|---|---|
| ahead, the song that plays | 2 minutes, at most 16 MB | a tunnel or a lift. FLAC at 1,000 kbps reaches about 15 MB |
| ahead, when the bitrate isn't known | 4 MB | |
| ahead, the preloaded song | 1 MB until it plays | its start is all a gapless join needs |
| behind | 1 MB | a small step back without asking again |
| the first bytes | 256 KB, kept for as long as the source is open | a container may look at its end first and come back |

That is about 19 MB at the most, given back when the song is replaced. The window is made of 64 KB pieces, so it
grows with what is there and isn't reserved.

The thread fills the window, stops, and reads on once half of it is played: a phone's radio sleeps between two
bursts. A connection the server closes meanwhile is no failure; the next burst opens one where it stopped. A
song that is skipped wastes at most the window, which is why it isn't the whole song.

## A seek
- **Into the window:** answered from memory, at once.
- **Up to 256 KB past its end:** the reader is nearly there, so the read waits for it.
- **Anywhere else:** the window is dropped (not the first bytes), the reader's request is given up, and a new one begins at the
  offset. Each request carries a number, so bytes of an older one are never put in.
- A stream that can't be asked for by range stays unseekable, except within the window.

## The network goes or changes
1. The connection breaks. The reader tries the same offset again: at once, then after 0.4 s, doubling up to 5 s.
   The music plays on from the window, and nobody is told.
2. The window runs empty. Now it counts: 15 s of further tries.
3. Then the spare address, if it is the same length, as today. An address that answers with a refusal (403,
   404, 410) is given up at once instead: YouTube's belong to the network that asked for them, so after a change
   from Wi-Fi to mobile the spare plays on, unheard.
4. Then the load fails and `mend` asks for the song anew, as today.

While the window is empty the engine renders silence and the position stands still. The player should say
`Loading` then, or the apps, which count on by themselves, run ahead of the music. After such a stop the music
begins again once 5 s of bytes are held, not with the first scrap (`HEAD_START_MS` is for a start).

## How it is tested
All without a sound card and without waiting: the tests' server (`source.rs`) gets a gate that lets a number of bytes through.
- `Ahead` alone: the bytes come out as they went in, in uneven reads; the window never holds more than its
  limits; it stops at full and reads on at half; the first bytes survive a jump to the end.
- Seeks: into the window without a request (the server counts them), past it with one, and two in a row where only the
  last one's bytes are read.
- The network: cut with a full window, the song is whole and nobody heard of it; cut for good, the spare
  goes on byte for byte; a refusal takes the spare without the 15 s; a spare of another length is never joined on.
- The engine: a seek, a skip and a stop while a read waits are answered within 100 ms, and none reports `Failed`.
- `buffered`: grows, never lies before the position, `None` for a file.
- By hand, on the owner's phone: airplane mode for 30 s, Wi-Fi to mobile, and an hour of battery beside today's.

## In which order
1. **Built.** A read that can be woken: a skip no longer waits for a dead connection.
2. **Built.** `Ahead` with its window and seeks.
3. **Built.** The slower giving up: `BackendEvent::Dry` and `Flows` tell the player that the sound stopped and that it goes on.
4. **Built.** `Sound::held`, and the phone's bar.

## Not part of it
- Keeping the bytes on disk: that is a download (OFFLINE.md).
- A setting for the size. If mobile data turns out to matter, the window can be shorter there.

## Open
- What a mobile provider does to a connection left alone for a minute between two bursts.
