# client-core: everything a chorus client does that is not drawing screens

_M3, session 004 (night of 2026-12-09). Crate: `crates/chorus-client-core`. Plan: PLAN §4, ADR 0007. Prior art: [research/07](../research/07-m3-clients.md). The TUI on top of it: [TUI.md](TUI.md)._

## Why it exists, and the one rule
Every chorus client (TUI, Tauri desktop, Android through UniFFI) is **screens on top of client-core**. The rule that shapes it all is the fix for tuna's "odd playback": **the player actor is the only owner of queue and playback state.** UIs send commands and render snapshots; the audio backend plays "this track now, that one next" and never holds a playlist (research/07 §1, lesson 1).

## Modules and dependencies

| Module | Does | Status |
|---|---|---|
| `login`, `credentials` | device pairing, the IdP device flow, keys on disk (AUTH.md) | built (M1) |
| `api` | the HTTP client: typed calls over chorus-domain types, error classes | **built (M3)** |
| `mirror` | the local SQLite database: library mirror, likes, queue, sync cursor, play-event outbox | **built (M3)** |
| `sync` | the `/api/sync` cursor engine that keeps the mirror current | **built (M3)** |
| `player` | the player actor: commands in, snapshots out; queue + transport; emits play events | **built (M3, skeleton)** |
| `audio` | `AudioBackend` trait, `FakeBackend` (tests), the cpal backend (feature `cpal`) | trait + fake **built**; cpal see §AudioBackend |
| `outbox` | durable play events, flushed to `POST /api/plays` | **built (M3)** |
| `connect` | Chorus Connect on `/api/events` (announce, report, obey, transfer) | designed (§Connect) |
| `offline` | pins + smart cache within a byte budget | designed (§Offline) |

**Dependencies:** chorus-domain (types and rules, no IO), reqwest (rustls), sqlx (SQLite, the same version and C library as the server: two different SQLite bindings in one workspace collide on `links = "sqlite3"`), tokio, uuid (v4 play ids). The audio stack (symphonia, cpal, rtrb, rubato) sits behind the **`cpal` feature** so the Android build (ExoPlayer renders) never compiles it. client-core never depends on server crates; tests do (dev-dependencies) to run a real chorusd in process.

## API client (`api`)

**Decision: hand-written, thin, typed; not generated.** Why (research/07 §7):
- progenitor, the maintained Rust generator, reads OpenAPI 3.0 only; ours is 3.1;
- most wire vocabulary is already shared Rust: `Change`, `QueueOp`, `Entry`, `QueueVersion`, `Repeat`, `PlayEventKind`, `EndReason`, `Feeling`, `Codec` and every id alias come from chorus-domain and are `Deserialize`;
- the few response shapes (`SyncPage`, `AlbumDto`, `TrackDto`, `QueueDto`, `PlayEventsOut`…) are small structs in `api::wire`, and **drift is caught by tests that run the real router in process** (`tests/` of this crate). A field the server renames breaks a test, not a user.
- Open question 1: move the server's DTOs into a shared `chorus-wire` crate (both sides then use one definition).

**Errors are classified once, exhaustively** (`api::Failure` → `Admission`), the shape ferrowarden's outbox uses (research/07 §2):

| Failure | Admission | Why |
|---|---|---|
| connect, DNS, TLS, timeout | `Retry` | the request never arrived |
| 5xx, 408, 429 | `Retry` | the server couldn't judge it |
| **401** | `HoldForCredentials` | a revoked or missing key says nothing about the data; keep it, ask for a login |
| 403 | `HoldForCredentials` | a key without the scope; a new login with the right scopes fixes it |
| 400, 404, 409, 422, other 4xx | `Refused` | sending the same bytes again will fail again |
| a 2xx body we can't decode | `Retry` | only safe because every write we retry is idempotent (play events are keyed by `(play, seq)`; sync is read-only); a persistent decode failure shows up as a stuck outbox, never as lost data |

## The mirror (`mirror`)

One SQLite file per server and user, at `<data dir>/chorus/<server-slug>/<user>/mirror.db` (Linux: `~/.local/share/chorus/…`). WAL, `STRICT` tables, migrations embedded with `sqlx::migrate!` (`crates/chorus-client-core/migrations/`). Queries are runtime-checked (`sqlx::query`), not `query!`: the offline `.sqlx/` data is built from the *server's* schema (ADR 0008), and the mirror is a different database. Every query is exercised by a test.

| Table | Holds | Fed by |
|---|---|---|
| `sync_state` (one row) | server URL, user, `cursor`, `snapshot_from` (a snapshot in progress), `snap` (the generation) | the sync engine |
| `artist` | id, name, album count | artist list + artist pages |
| `album` | id, name, credit, artist id, year, track count, duration | album list + album pages |
| `track` | id, album, **recording**, title, credit, disc, number, year, duration, codec, bitrate (shown in disc/number order) | the tracks walk + album pages |
| `liked` | recording → `love`/`hate` | `GET /api/likes` |
| `queue` (one row) | the server's queue document (version, entries, current, repeat, position) | `GET /api/queue` |
| `play_outbox` | unsent play events, keyed `(play, seq)` | the player |
| `play_outbox_refused` | events the server refused, with the reason (never silently dropped) | the outbox |

**Never stored:** signed stream and cover URLs. They expire after 6 h (API.md) and name a device generation; the player asks for a fresh one when it needs to play (`GET /api/library/tracks/{id}`).

**The server change this needed (made in M3):** `TrackDto` gained `recording` (its `RecordingId`). Likes and `Recording`/`Assets` changes name recordings; without it a client can't tell which tracks a change touches or which track a heart belongs to. Additive; OpenAPI snapshot and TS client regenerated.

## The sync engine (`sync`)

Implements SYNC.md's client side. One pass:
1. **First run** (no cursor): read `latest` (`/api/sync?since=<latest-probe>`), **snapshot**, then continue from that `latest`. Changes made during the snapshot are replayed after it; upserts are idempotent (SYNC.md §"A brand-new client").
2. **Pull** `GET /api/sync?since=<cursor>&limit=500`.
3. **Plan** the page: map every change to an action through one **exhaustive `match` on `Change`** (a new variant is a compile error here, which is the point of `Change`):

   | Change | Action |
   |---|---|
   | `Artist{upsert}` | refetch the artist (`/api/library/artists/{id}`) |
   | `Artist{delete}`, `Release{delete}` | delete the row (a release's tracks go with it) |
   | `Release{upsert}` | refetch the album page (album + tracks; the track list is replaced) |
   | `Recording{upsert\|delete}`, `Assets` | refetch every mirrored album holding that recording |
   | `Like` | refetch the likes list (one request whatever the number of changes) |
   | `Queue` | refetch the queue (the player is told; §Player) |
   | `Device`, `Listen`, `Playlist`, `AlbumStar`, `ArtistStar`, `Request` | not mirrored in M3: skipped, the cursor still advances (named in the match so each is a decision, not an accident) |

   Actions are de-duplicated per page (a scan's 500 `Assets` changes on one album make one request).
4. **Fetch** the planned objects (at most 8 requests in flight). A 404 on a refetch means "gone since": it becomes a delete.
5. **Apply** every write **and the new cursor in one SQLite transaction**. A crash anywhere before the commit leaves the old cursor, so the pass repeats; nothing is half-applied.
6. `more: true` → go to 2 at once. `reset: true` → record the returned cursor, snapshot, continue.

**The snapshot** is three keyset walks, each in id order and a page (500) per transaction: `GET /api/library/artists?after=`, `/albums?after=`, `/tracks?after=` (`next` names the following page's `after`; absent on the last). On the real library that is about 2 + 2 + 26 requests, where the first design (album lists by offset, then every album page) needed ~830.
- **Why keyset, not offsets:** with offsets, a row deleted on the server between two pages shifts the next page by one and a row is skipped; if no change names that row's album, nothing ever sends it again. Keyset pages start after an id, so a deletion can't shift them. Test `a_full_copy_misses_nothing_when_rows_are_deleted_mid_copy` deletes a track between the first and second tracks page; mutated to offsets, it fails by missing exactly the predicted track.
- Rows created or changed mid-copy are in the change log after the snapshot's starting cursor, which the engine pulls next. A track listed before its album exists in the mirror (an album created after the album walk) is skipped; that album's `Release` change brings its page.
- Every row (artist, album, track) carries the snapshot generation; `finish_snapshot` sweeps the rows it didn't see. A resumed snapshot walks again in the same generation (idempotent upserts).

**The server fix this needed (made in M3):** a track added to, or removed from, a release that already existed recorded no change naming that release (`Assets`/`Recording` only). A client showing the album never learned of its new track. The store now records `Release{upsert}` when a track row is created in, or pruned from, a surviving release (test in `chorus-store`).

**Wake-ups:** a pass runs at start, after a `changed` push on `/api/events` (with §Connect), on a 5-minute timer as a fallback, and on demand. Failures follow the admission table: `Retry` backs off (1 s doubling to 5 min), `HoldForCredentials` stops and tells the UI.

## The player actor (`player`)

A tokio task owning, and alone owning:
- the queue: a `chorus_domain::queue::Queue`, so every edit goes through the same `apply` and the same invariants as on the server (unique, never-reused entry ids; `current` always valid; ≤ 10,000 entries; version +1 per edit);
- the transport: `Idle | Loading | Playing | Paused | Stopped`, position, volume;
- the current play: its `PlayId`, next `seq`, track.

**Commands in** (`PlayerHandle`, an mpsc sender): `Edit(QueueOp)` (replace/append/play-next/remove/move/jump/clear/repeat), `Play`, `Pause`, `Toggle`, `Next`, `Previous`, `Seek(Position)`, `SetVolume(Volume)`, `Stop`, `Shutdown`.
**Snapshots out** (`watch::Receiver<Snapshot>`): `{queue: Arc<Queue>, transport, position, position_at, volume, error}`. The queue is behind an `Arc`, so a 10,000-entry queue costs nothing to republish; the UI extrapolates the position from `position_at` while playing, and the actor republishes once a second to correct drift. A slow UI only ever sees the newest snapshot (`watch` coalesces).

**Rules:**
- `Previous` restarts the current track if more than 3 s were played, else jumps to the previous entry (the convention of Spotify, ncspot and tuna's `N`).
- End of queue: repeat `all` wraps, `one` replays the entry, `off` → `Stopped` on the last entry (where radio will continue, E4).
- Every backend instruction carries a **`LoadId`**; backend events carry it back, and events for anything but the current or preloaded load are ignored. That is what makes "the user pressed next while the old track's end-of-stream event was in flight" a non-event (the class of race tuna fought by following mpv's `playlist_pos`).
- **Gapless:** when a track starts, the actor resolves the next entry and calls `preload`; the backend reports `Advanced{load}` when it crossed into it without a gap.
- **Resolving a track** to something playable (`TrackSource`: an offline file, else a fresh signed URL) is async and never blocks the command loop: it runs in a task and comes back as an internal message with its `LoadId`.

**Play events** (PLAN §2), generated by the actor, which is the only place that knows both the transport and the queue:

| What happened | Events |
|---|---|
| a track starts playing | new `PlayId` (UUID v4), seq 0 `started{at: start position}` |
| pause / resume | `paused{at}` / `resumed{at}` |
| seek | `seeked{from, to}` |
| the backend finished it (or advanced gaplessly) | `ended{at, completed}`; the next track gets a new play |
| next, jump, previous, replace while playing | `ended{at, skipped}` |
| stop, clear, the device handing off, quitting | `ended{at, stopped}` |
| the backend failed | `ended{at, error}` (never counted against the track as a skip) |

`at` (wall time) comes from a per-play clock: the system time at `started`, plus a **monotonic** elapsed time for the play's later events. A wall-clock jump mid-play (NTP, a phone changing time zone) therefore can't make the server see time running backwards or a 3-hour pause; the server caps heard time by wall time + 2 s (SCROBBLES.md), and a monotonic clock is what keeps honest clients inside that cap.

## Queue sync (`queue_sync`, in the actor) — built; **provisional**

**Provisional:** this is open question 4's recommended option (replay my intents), built ahead of the owner's answer at the coordinator's request. If the owner prefers "the server wins", only `QueueSync::adopt` changes (drop the pending intents instead of replaying them).

- **Model.** `base` = the last queue the server confirmed; `pending` = intents not confirmed yet; what plays and shows is `local` = `base` + `pending`, re-derived whenever `base` changes. Every edit, *including the player's own advancing* (`jump`), is applied locally at once and queued.
- **Sending.** One intent in flight at a time: `POST /api/queue {expect: base.version, op}`.
  - **200:** the intent is confirmed; the answer becomes `base`.
  - **409:** the body carries the server's queue, which becomes `base`, and the intents are replayed on it, then sending resumes.
  - **422/400 (`Refused`):** that intent is dropped and reported in `Snapshot.error`.
  - **Unreachable/5xx (`Retry`):** retried after 1 s, doubling to 60 s. Intents pile up offline and replay on reconnect.
  - **401/403:** held until restart, with "log in again".
- **Someone else's edit** reaches the player as `Command::Adopt(QueueDto)` (from `connect::follow_sync`: a `changed` push, then a sync pass that refetched the queue). Older versions are ignored. While an intent is in flight, the newer queue is **stashed** and adopted after the answer: adopting it at once could replay an intent the server had already applied (the duplicate-append race).
- **Entry ids.** `QueueDto` has no id counter, so a client's ids are provisional. Each intent remembers the ids it created. When a re-derivation or the server's answer mints others, later intents naming them (`jump`, `remove`, `move`) are rewritten, and the actor remaps the playing and preloaded entries through the same map, so playback continues without a restart. Test: `a_stale_edit_is_replayed_on_the_servers_queue_and_playback_follows_the_ids` (one `started` event across a 409 and an id remap).
- **An intent that no longer fits** (it removes an entry someone else already removed) is dropped with a notice; the others still apply.
- **Following the queue.** After any re-derivation, if the queue's current entry is no longer the one playing (a remote tapped a row, or removed what played), the actor plays the new current; if nothing is current, it stops.
- **Not yet:** pending intents live in memory (a crash loses unsent offline edits; persisting them in the mirror is a small follow-up). Position goes to the server through Connect `state` reports, never as a queue edit.

## AudioBackend

```rust
pub trait AudioBackend: Send {
    fn load(&mut self, load: LoadId, source: Source, start: Position, play: bool);
    fn preload(&mut self, load: LoadId, source: Source);  // gapless: decode ahead
    fn play(&mut self);
    fn pause(&mut self);
    fn seek(&mut self, to: Position);
    fn stop(&mut self);
    fn set_volume(&mut self, volume: Volume);
    fn position(&self) -> Position;                      // of the current load
}
// and an mpsc of BackendEvent::{Started{load}, Advanced{load}, Ended{load}, Failed{load, error}}
```
Non-blocking by contract: real work happens on the backend's own threads. `Source = Url(String) | File(PathBuf)`.

**`FakeBackend`** (always compiled; tests and `--audio none`): positions advance with an injected `Clock` (`ManualClock` in tests; tokio's paused time would also stall the HTTP of the integration tests), so tests advance time deterministically; a `FakeControl` handle lets a test end a track, fail it, or check what was loaded.

**The cpal backend** (feature `cpal`; PLAN §4, research/07 §5). **Status: designed, Opus decided (research/07 §5a), not built yet.** It was next on 2026-12-09, but /home was down to 3.5 GB free (one rebuild of the workspace writes ~5 GB to `target/debug`), and the brief allows deleting only `target/debug/incremental`. Building symphonia, libopus and cpal needs the owner to free space (e.g. `cargo clean`, 71 GB in `target/debug`). Planned tests, all headless (a `Silent` output, no audio device in the gate):
- decode a few seconds of a tone generated in the test with ffmpeg as Opus, Vorbis, MP3 and FLAC; check the length (± one frame) and that it isn't silence;
- **gapless across two Opus files:** split one continuous tone into two files; the decoded concatenation must have no gap and no click at the seam. Pre-skip trimmed from the first packet, end padding from the granule position; checked by sample count and by the absence of a discontinuity at the boundary;
- seek, and position from the frame counter.

The design:
- **decode thread:** symphonia (FLAC, MP3, Vorbis, WAV, ALAC, AAC) plus `symphonia-adapter-libopus` for **Opus** (symphonia has no Opus decoder, and the owner's `Sync/` tree is Opus); `enable_gapless` trims encoder delay and padding; samples converted to f32, resampled with rubato when the file rate differs from the device's, multiplied by the volume and ReplayGain factor;
- **rtrb** SPSC ring buffer (~0.5 s) between the decode thread and the device callback: no locks, no allocation in the callback;
- **cpal** callback pulls frames; the frame counter it advances is the clock: position = frames played since the load's first frame. When the decode thread moves to the preloaded track it writes a boundary marker (frame index + `LoadId`); the callback crossing it emits `Advanced`;
- **seek** flushes the ring (a generation counter the callback checks) and asks the decoder to seek;
- **outputs:** `Device`, `Wav(path)` (real-time render to a file, for checking without speakers) and `Silent` (no device: silence, not an error), as in the owner's poke-audio;
- **HTTP sources** are read through a small blocking reader with a read-ahead buffer (reqwest blocking off the async runtime), with Range requests for seeking (the server supports Range on files, API.md).
- **ReplayGain:** a gain the player applies; the value comes from the server with the track (R128 tags for Opus, ReplayGain tags otherwise). Computing loudness (ebur128) is a server scan job, not a client one.

## The play-event outbox (`outbox`)

- `push` writes the event to `play_outbox` (SQLite) **before** anything else happens with it: a crash, a dead network or a week offline loses nothing (tuna's fire-and-forget lost them).
- A flusher sends the oldest events in batches of ≤ 500 (server limit 10,000 per request, 1,000 per play) and deletes them only after a 200. Resending is harmless: the server keys events by `(play, seq)`.
- On `Refused` (400/409…), one bad event must not block the rest forever: the flusher retries the batch **one play at a time**, and only the plays the server still refuses move to `play_outbox_refused` with the server's message (kept for inspection; a future "problems" screen shows them).
- On `Retry` it backs off (1 s doubling to 5 min) and is woken early by a new event or by the network coming back; on `HoldForCredentials` it stops and reports "log in again".
- Needs a device key with `scrobble` (every `chorus_app` key has it).

## Offline manager (designed, not built in M3)
- **Pins** (album, playlist, liked) download the original file, or a transcode per network profile (`wifi: original`, `metered: opus 96`), into `<data dir>/chorus/<server>/files/` — never anywhere else (tuna's "never move files" rule extends to "never write outside our cache").
- **Smart cache:** recently played and the next N queued tracks, within a byte budget, evicted least-recently-played; pins never evicted.
- A bounded worker pool (tuna's yt-dlp lesson), resumable with Range requests, checked by size (and a hash once the server exposes one).
- `TrackSource` prefers a local file, so offline playback needs no change in the player.

## Connect client (`connect`) — built; uses CONNECT.md as is

One `/api/events` socket per running client (`tokio-tungstenite`, rustls like reqwest). It translates; the player stays the authority on transport.
- **On connect:** `announce{name, can_play: true}`. Reconnects with backoff (1 s doubling to 60 s), announcing again, because the server forgets endpoints. While disconnected, the player is told nobody else is active.
- **`player` messages** update `ConnectView` (the device picker, "Playing on X") and tell the actor `OtherPlayer(bool)`. While another endpoint plays and nothing plays here, **edits only edit the queue**: the active player follows it through sync. That is the owner's "nothing jumps devices by surprise".
- **Commands:** relayed remote control becomes ordinary player commands. `start{position_ms, play}` fetches the server's queue, `Adopt`s it, then `StartAt{at, play}`. `stop` stops the player; its `ended{stopped}` is the play event.
- **`state` out:** sent on every transport or entry change, and every 10 s while this endpoint is active. From a non-active endpoint it is sent only when playing (a paused report would be refused), and that report *is* the takeover. `Loading` is never reported (it would flicker "paused").
- **UI calls:** `ConnectHandle::{command, transfer, play_here}`. "Play here" starts the queue's current entry at the active player's position, extrapolated with its `at`.
- **`hello`/`changed`** wake `follow_sync`, which runs a sync pass and hands a refetched queue to the player.
- **Test** `two_clients_hand_playback_over`: two devices of one user over real sockets to an in-process chorusd. A plays; B is a remote whose edit A follows; B's `next` skips A; B transfers to itself (A stops, B plays the same entry); A takes over with "play here" (B stops). The play events of both are checked. Run 15 times in a row without a flake.

## Threads and runtimes
- client-core is async (tokio). The TUI runs one multi-thread runtime; the actor, sync and outbox are tasks. Android (UniFFI) gets a runtime owned by client-core and a blocking facade.
- The audio callback thread belongs to cpal; the decode thread is a plain `std::thread`. Neither touches tokio or SQLite.

## Tests
- **Against a real chorusd in process** (`tests/support`): the real `chorus_api::router` over a real store on a loopback port, a real user and device key. Sync (snapshot, incremental, deletes, reset), the outbox (a play posted, judged and counted as a listen; offline then flushed; a refused play set aside) and the player emitting events through the outbox to the server.
- **Queue sync and Connect** (`tests/connect.rs`): a stale edit replayed after a 409 with ids remapped; two clients handing playback over.
- **Unit:** queue intents (replay, id remap, dropped intents, stale versions), the exhaustive change planner, the admission table, the player's rules with `FakeBackend` and a paused clock, mirror round trips.
- No audio device is needed anywhere in the gate.

## Open questions for the owner
1. **Shared wire types.** Move the API DTOs from chorus-api into a `chorus-wire` crate used by the server and client-core (recommended: one definition, no drift; a mechanical refactor that keeps `openapi.json` byte-identical), or keep the client's own structs checked by tests (today).
2. ~~**Opus decoding.**~~ **Answered (2026-12-09): "opus is super important".** Decision: `symphonia-adapter-libopus` with libopus built from source (`bundled`), behind the decoder seam, so a pure-Rust decoder can replace it later (candidates and when to revisit: research/07 §5a).
3. **Mirror scope.** Full library on the TUI and desktop (recommended: offline browsing; ~2–3 MB for the real library), and pins-only on the phone?
4. **Offline queue edits.** Replay my intents on top of the server's queue when I come back (recommended), or "the server wins" (Spotify-like, simpler, loses offline edits)?
5. **Which device plays after a restart?** When the TUI starts and nothing plays anywhere, should it load the queue paused at the saved position (recommended), or do nothing until asked?

## Next
1. ~~The server queue sync in the actor (online edits, 409 rebase) + the Connect client.~~ Done (session 004); pending intents to be persisted in the mirror.
2. ~~A keyset-paged `GET /api/library/tracks?after=` for snapshots.~~ Done (session 004): `after` on the artists, albums and tracks lists.
3. The cpal backend (feature `cpal`) once open question 2 is answered; until then `FakeBackend`/`Silent`.
4. The offline manager.

_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (M3 design)._
_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (keyset snapshots)._
_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (queue sync, provisional; Connect client)._
_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (Opus decision)._
_Updated in [session-004](../memory/sessions/session-004-2026-12-08.md) — 2026-12-09 (audio backend status)._
