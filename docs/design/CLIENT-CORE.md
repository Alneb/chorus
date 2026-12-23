# client-core: everything a chorus client does that is not drawing screens

_M3, session 004 (night of 2026-12-09). Crate: `crates/chorus-client-core`. Plan: PLAN §4, ADR 0007. Prior art: [research/07](../research/07-m3-clients.md). The TUI on top of it: [TUI.md](TUI.md)._

## Why it exists, and the one rule
Every chorus client (TUI, Tauri desktop, Android through UniFFI) is **screens on top of client-core**. The rule that shapes it all is the fix for tuna's "odd playback": **the player actor is the only owner of queue and playback state.** UIs send commands and render snapshots; the audio backend plays "this track now, that one next" and never holds a playlist (research/07 §1, lesson 1).

## Modules and dependencies

| Module | Does | Status |
|---|---|---|
| `login`, `credentials` | device pairing, the IdP device flow, keys on disk (AUTH.md) | built (M1) |
| `api` | the HTTP client: typed calls over chorus-domain types, error classes | **built (M3)** |
| `mirror` | the local SQLite database: every mirrored GET answer as a DTO document with a reference index, the sync cursor, the outboxes | **rebuilt (session 008): see [MIRROR.md](MIRROR.md)** |
| `reads`, `writes`, `client` | one read interface for server and mirror; the safe-write outbox; the facade a UI holds | **built (session 008): [MIRROR.md](MIRROR.md)** |
| `sync` | the `/api/sync` cursor engine that keeps the mirror current | **built (M3)** |
| `player` | the player actor: commands in, snapshots out; queue + transport; emits play events | **built (M3, skeleton)** |
| `audio` | `AudioBackend` trait, `FakeBackend` (tests), the real `Engine` (`decode`, `convert`, `engine`, `source`, `output`; the cpal device behind the default `cpal` feature) | **built** (session 004), see §AudioBackend |
| `outbox` | durable play events, flushed to `POST /api/plays` | **built (M3)** |
| `connect` | Chorus Connect on `/api/events` (announce, report, obey, transfer) | designed (§Connect) |
| `cover`, `accent`, `search`, `explore`, `account_settings`, `prefs`, `media_keys` | covers on disk, the accent, online/offline search choice, explore pages, the user's settings, preference files, MPRIS | **built (session 012)**, see §Covers, accent… |
| `now` | what plays here or on another device, as the apps show it: the system's player and its buttons, the controls, the device picker | **built**, for both apps |
| `lyrics` | a recording's lyrics (online, cached per recording on disk), the best version, the sung line | **built (session 012)**, [LYRICS.md](LYRICS.md) §9 |
| `offline` | pins + smart cache within a byte budget | designed (§Offline) |

**Dependencies:** chorus-domain (types and rules, no IO), chorus-wire (the API's bodies and socket messages, §Wire types), reqwest (rustls), sqlx (SQLite, the same version and C library as the server: two different SQLite bindings in one workspace collide on `links = "sqlite3"`), tokio, uuid (v4 play ids). The audio stack (symphonia, cpal, rtrb, rubato) sits behind the **`cpal` feature** so the Android build (ExoPlayer renders) never compiles it. client-core never depends on server crates; tests do (dev-dependencies) to run a real chorusd in process.

## API client (`api`)

**Decision: hand-written, thin, typed; not generated.** Why (research/07 §7):
- progenitor, the maintained Rust generator, reads OpenAPI 3.0 only; ours is 3.1;
- most wire vocabulary is already shared Rust: `Change`, `QueueOp`, `Entry`, `QueueVersion`, `Repeat`, `PlayEventKind`, `EndReason`, `Feeling`, `Codec` and every id alias come from chorus-domain and are `Deserialize`;
- the response and request shapes (`SyncPage`, `AlbumDto`, `TrackDto`, `QueueDto`, `PlayEventsOut`…) are **the server's own definitions**, from the `chorus-wire` crate (§Wire types). A field the server renames is a compile error here, not a test failure and not a user's bug. The tests still run the real router in process (`tests/` of this crate) for behaviour.

### Wire types (`chorus-wire`) — built (session 005)

**Decision (owner, 2026-12-09, open question 1):** one crate, `crates/chorus-wire`, holds every JSON body of `/api/*` and every event-socket message. chorus-api serves them and derives the OpenAPI document from them; client-core decodes them. Before, client-core kept its own mirror structs (`api::wire`) and only in-process tests caught drift.

- **What moved.** From chorus-api: `ErrorBody`; `ArtistDto`, `AlbumDto`, `TrackDto`, `Page<T>`, `ArtistPage`, `AlbumPage`, `SearchResult`; `QueueDto`, `Edit`, `QueueConflict`, `QueueRejected`; `ChangeDto`, `SyncPage`, `Push`, `SyncPush`; `PlayEventIn`, `PlayEventsIn`, `PlayOut`, `PlayEventsOut`, `ListenDto`; `LikeDto`, `LikeIn`, `LikeOut`, `ListenDeleted`; `TextDto`, `MusicBrainzDto`, `UnlinkedDto`, `UnlinkedPage`, `SuspectDto`, `LinkIn`, `LinkOut`, `ResolveOut`; `AuthMethods`, `PasswordLogin`, `TokenRequest`, `NewDeviceKey`, `Me`, `Via`; `DeviceLoginMethods`, `IdpDeviceInfo`, `DeviceStart`, `DeviceStarted`, `UserCodeBody`, `PendingPairing`, `DeviceTokenRequest`, `DeviceGrantError`, `DeviceTokenRefusal`, `DeviceExchange`. From chorus-services (`connect`): `EndpointId`, `Remote`, `Command`, `Handoff`, `ClientMsg`, `EndpointView`, `PlayerView`, `ConnectOut` (services re-exports them; its `Hub` speaks them).
- **What stayed in chorus-api, and why.** The query-string extractors (`Paging`, `AlbumSort`, `SearchQuery`, `SyncQuery`, `LikesQuery`, `ListensQuery`, `PageQuery`, `SuspiciousQuery`, `UnlinkQuery`, `LoginStart`, `Callback`, `Signed`): they carry server-only methods (limits, keyset checks, `AlbumSort` → the store's `AlbumOrder`), and the client writes query strings, never decodes them. The conversions from store rows became free functions there (`queue_dto`, `new_device_key`): an inherent `impl` or a `From<StoreRow>` can't live beside a type from another crate.
- **What client-core still defines, and why.** `login::DeviceAuthorization` and `GrantError` parse RFC 8628 answers from chorusd *and* from IdPs, which may omit `verification_uri_complete`/`interval` and send codes outside chorus's `DeviceGrantError`; `credentials::Stored` is the on-disk format and must not change with the API.
- **Rules.** Ids are spelled as aliases (`TrackId`, never `Id<Track>`: the OpenAPI derive needs a named type). Every type derives `Serialize` *and* `Deserialize`. Dependencies: serde and chorus-domain only; utoipa only behind the `openapi` feature, which chorus-api turns on (client builds, Android included, never compile it). No axum, sqlx or tokio.
- **Typed better than before.** The client sends `Remote` (no `start`/`stop`: the server alone hands playback over, now a compile-time fact on the client too) and receives `Command` (`Handoff` or `Remote`). An unknown event-socket message is a decode error, logged at debug and skipped, as the old `Unknown` variant was.
- **Verification.** `docs/api/openapi.json` stayed byte-identical (`cargo test -p chorus-api --test openapi`, not re-blessed), so the web client needed no regeneration. chorus-wire's own tests round-trip the socket messages through the untagged unions.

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

> **Superseded (session 008):** the mirror below is M3's album/track mirror. It was replaced by the document mirror in [MIRROR.md](MIRROR.md) (§As built). Kept as history; the file layout and the WAL/runtime-checked notes still hold.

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
4. **Fetch** the planned objects (at most 8 requests in flight). A 404 on a refetch means "gone since": it becomes a delete. A request failing with `Retry` (429, 5xx) is asked again in place, seven times over about a minute (500 ms doubling to 30 s, each wait spread by ±50 %), before the pass gives up; the server's `Retry-After` (up to 60 s) counts instead when it gives one. One that got no answer is asked again once: a page's refetch is a burst of documents and can cross a proxy's per-IP rate limit, and failing the page threw its work away and asked for the same cursor again.
5. **Apply** every write **and the new cursor in one SQLite transaction**. A crash anywhere before the commit leaves the old cursor, so the pass repeats; nothing is half-applied.
6. `more: true` → go to 2 at once; when the mirror is more than 2,000 changes behind (`latest - cursor`) it snapshots instead, because replaying each change refetches its documents one by one while a snapshot copies the library in bulk pages. It does so at most once an hour: a server that changes faster than the mirror copies would otherwise be copied without end. `reset: true` → record the returned cursor, snapshot, continue.

**The snapshot** is three keyset walks, each in id order and a page (500) per transaction: `GET /api/library/artists?after=`, `/albums?after=`, `/tracks?after=` (`next` names the following page's `after`; absent on the last). On the real library that is about 2 + 2 + 26 requests, where the first design (album lists by offset, then every album page) needed ~830.
- **Why keyset, not offsets:** with offsets, a row deleted on the server between two pages shifts the next page by one and a row is skipped; if no change names that row's album, nothing ever sends it again. Keyset pages start after an id, so a deletion can't shift them. Test `a_full_copy_misses_nothing_when_rows_are_deleted_mid_copy` deletes a track between the first and second tracks page; mutated to offsets, it fails by missing exactly the predicted track.
- Rows created or changed mid-copy are in the change log after the snapshot's starting cursor, which the engine pulls next. A track listed before its album exists in the mirror (an album created after the album walk) is skipped; that album's `Release` change brings its page.
- Every row (artist, album, track) carries the snapshot generation; `finish_snapshot` sweeps the rows it didn't see. A resumed snapshot walks again in the same generation (idempotent upserts).

**The server fix this needed (made in M3):** a track added to, or removed from, a release that already existed recorded no change naming that release (`Assets`/`Recording` only). A client showing the album never learned of its new track. The store now records `Release{upsert}` when a track row is created in, or pruned from, a surviving release (test in `chorus-store`).

**Wake-ups:** a pass runs at start, after a `changed` push on `/api/events` (with §Connect), on a 5-minute timer as a fallback, and on demand. Failures follow the admission table: `Retry` backs off (5 s doubling to 5 min), `HoldForCredentials` stops and tells the UI.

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
| the backend failed | `ended{at, error}` (never counted against the track as a skip); the next song plays, but after three in a row without sound the player stops [G-458] |
| the third skip within moments | nothing is asked for until a song stays 0.4 s [G-458] |

`at` (wall time) comes from a per-play clock: the system time at `started`, plus a **monotonic** elapsed time for the play's later events. A wall-clock jump mid-play (NTP, a phone changing time zone) therefore can't make the server see time running backwards or a 3-hour pause; the server caps heard time by wall time + 2 s (SCROBBLES.md), and a monotonic clock is what keeps honest clients inside that cap.

## Queue sync (`queue_sync`, in the actor) — built

**Confirmed by the owner (2026-12-09):** replay my intents (open question 4). It was built ahead of the answer; "the server wins" would have changed only `QueueSync::adopt` (drop the pending intents instead of replaying them).

- **Model.** `base` = the last queue the server confirmed; `pending` = intents not confirmed yet; what plays and shows is `local` = `base` + `pending`, re-derived whenever `base` changes. Every edit, *including the player's own advancing* (`jump`), is applied locally at once and queued.
- **Sending.** One intent in flight at a time: `POST /api/queue {expect: base.version, op}`.
  - **200:** the intent is confirmed; the answer becomes `base`.
  - **409:** the body carries the server's queue, which becomes `base`, and the intents are replayed on it, then sending resumes.
    It counts whatever its version: a server restored from a backup counts from a lower one again. The same holds for the
    queue of a pass that found another history (`PassReport::restored`); any other queue told with a lower or equal
    version is old news.
  - **A lost answer:** an edit that may have arrived is sent again. When the server's queue turns out to hold the songs it
    added (they are the first new ones since `base`), it counts as confirmed: they were added twice before.
  - **422/400 (`Refused`):** that intent is dropped and reported in `Snapshot.error`.
  - **Unreachable/5xx (`Retry`):** retried after 1 s, doubling to 60 s. Intents pile up offline and replay on reconnect.
  - **401/403:** held until restart, with "log in again".
- **Someone else's edit** reaches the player as `Command::Adopt(QueueDto)` (from the session's sync loop: a `changed` push, then a sync pass that refetched the queue). Older versions are ignored. While an intent is in flight, the newer queue is **stashed** and adopted after the answer: adopting it at once could replay an intent the server had already applied (the duplicate-append race).
- **Entry ids.** `QueueDto` has no id counter, so a client's ids are provisional. Each intent remembers the ids it created. When a re-derivation or the server's answer mints others, later intents naming them (`jump`, `remove`, `move`) are rewritten, and the actor remaps the playing and preloaded entries through the same map, so playback continues without a restart. Test: `a_stale_edit_is_replayed_on_the_servers_queue_and_playback_follows_the_ids` (one `started` event across a 409 and an id remap).
- **An intent that no longer fits** (it removes an entry someone else already removed) is dropped with a notice; the others still apply.
- **Following the queue.** After any re-derivation, if the queue's current entry is no longer the one playing (a remote tapped a row, or removed what played), the actor plays the new current; if nothing is current, it stops.
- **Pending intents survive a restart** (session 017, G-009): after every change to the base or
  the intents, the actor hands `PendingQueue { base, ops }` to one writer task (a watch channel,
  so only the latest is written and saves never overtake each other), which keeps it in the
  mirror's `queue_pending` row (`PendingStore`, implemented by `Mirror`; no row when nothing is
  pending). At start the actor restores them before taking commands (`QueueSync::restore`
  replays the ops on their base; those that no longer fit are dropped and logged) and sends
  them; the mirrored server queue then arrives by `Adopt` and the intents are replayed on it as
  usual. Position goes to the server through Connect `state` reports, never as a queue edit.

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

**The real backend: `audio::engine::Engine`** (PLAN §4, research/07 §5, §5a). **Built 2026-12-09** (session 004); start one with `audio::output::open(Output::Device | Wav(path) | Silent)`, which returns the engine and its event stream for the player.

| Module | Does |
|---|---|
| `decode` | `TrackDecoder`: probe + decode one track to interleaved `f32` at the file's rate. symphonia (all its codecs and containers) plus `symphonia-adapter-libopus` for Opus (libopus built from source, `bundled`), registered in one `CodecRegistry`. Sample-accurate seek |
| `convert` | `Conformer`: channel mapping (mono spread, many → mono averaged, otherwise the first channels; a real 5.1 → stereo downmix is future work), then rubato's synchronous FFT resampler when rates differ. One per track: the resampler delay is cut at the start and the tail flushed at the end, so a track keeps its exact length (`ceil(frames × out / in)`) |
| `engine` | the worker thread, the ring, the `Renderer` (the output's callback), the `Engine` handle (`AudioBackend`) |
| `source` | `File`, or a stream URL read with reqwest's blocking client and `Range: bytes=N-` (a seek drops the body and reopens at the offset; a server that answers 200 instead of 206 makes the source unseekable) |
| `output` | `Device` (cpal's default device and config; the stream lives on its own thread since it isn't `Send` everywhere; f32/i16/u16/i32 samples), `Wav(path)` (32-bit float, real time) and `Silent` (real time, no sound), both from a clocked thread rendering what a device would have pulled every 10 ms |

**How it works.**
- **Worker thread:** takes commands, opens sources on short-lived helper threads (a slow server can't starve the track that is playing; the result comes back as a command, ignored if the load was replaced meanwhile), decodes, conforms, and fills the ring. It also turns the renderer's notes into `BackendEvent`s. A stream is read on a thread of its own, so that a load, a seek or a stop ends a wait for a dead connection ([READ-AHEAD](READ-AHEAD.md)).
- **Ring** (`rtrb`, ~0.5 s of samples) plus a second ring of **markers** at sample indexes: `Start{start_ms, announce}`, `Advance` (the preload takes over: gapless) and `End`. The renderer acts on a marker when its read position reaches it, so events match what is heard, not what was decoded. A third ring carries the renderer's notes back. The callback never blocks, allocates or locks.
- **Clock:** the renderer counts frames played; position = the load's start + frames ÷ rate. It publishes (generation, load, ms) in atomics; `Engine::position()` uses them when they belong to the newest generation, else the target of the last load or seek, so a seek reads back at once.
- **Generations** flush: `load`, `seek` and `stop` bump a shared counter **on the caller's thread**. The renderer falls silent at once instead of playing up to 0.5 s of old audio until the worker gets to the command; the first engine tests caught that. Each command carries its generation, the worker stamps its markers with it, and the renderer drops old samples up to the first marker of the newest one.
- **`Started` only for a load asked to play.** The player begins a play (a scrobble) on `Started`, so a seek or a paused load must not send it; this matches `FakeBackend` and is now in the trait's docs.
- **Gapless:** when the current track's decoder ends and a preload is open, the worker marks `Advance` right after the last sample and goes on decoding the next track into the same ring. A preload still opening then is too late for a gapless join: `End` is marked and the player loads the next track itself.
- **A seek in the last half second before a gapless switch**, after the worker has moved on to the next track: the renderer is still in the old one (`pos_load`). The worker makes the old track current again and the next one a preload from its start, so the seek lands in the track being heard. Tested.
- **Volume:** an atomic gain the renderer applies; percent² (50 % ≈ −12 dB). ReplayGain (a per-track gain sent by the server) is still to come; it will multiply in the worker.

**Findings from the tests** (each now covered by one):
- symphonia 0.6 has no `enable_gapless` option: the demuxers always fill packet `trim_start`/`trim_end`, and the decoders apply them. Decoded lengths are exact for Opus, Vorbis, MP3 (LAME header), FLAC and WAV.
- **Opus pre-skip** is trimmed by the libopus adapter, not by the Ogg demuxer, which only declares it as the track's delay. Packet timestamps therefore run 312 frames (the pre-skip) ahead of the audio. Seeking by timestamp has to subtract it (`pts_offset`), or it lands 312 frames late.
- **Seek drops audio by packet timestamp** (`pts + trim_start`), not by a frame count from the seek point. Vorbis's first packet after a decoder reset makes no audio, so a count dropped 1,024 frames too many.
- **Pre-roll after a seek:** decoders need earlier audio to converge. Measured worst error in the first 10 ms after the target, on a 0.5-amplitude sine:

  | Codec | no pre-roll | pre-roll | with it |
  |---|---|---|---|
  | Opus | 0.33 | 80 ms (RFC 7845's minimum): 0.038; 120 ms: 0.012; **200 ms**: 0.005 | 200 ms chosen (~1 ms CPU) |
  | MP3 | 0.55 (bit reservoir, overlap) | 30 ms: 1e-4 | **50 ms** chosen |
  | Vorbis, FLAC, WAV | fine | none | — |

**Tests** (all headless; ffmpeg makes the audio at test time, a 440 Hz sine, `audio::test_audio`, behind the `test-util` feature for the integration tests; a missing ffmpeg fails loudly):
- `decode`: every format decodes to the exact length and matches the ideal sine. Allowed error per format: Opus 0.02, Vorbis 0.02, MP3 0.005, FLAC 1e-5, WAV 1e-4. A one-frame shift costs up to 0.029, so these also catch misaligned trimming. Also: a sine cut into two files (at 1.5 s, which no codec frame size divides) decodes back to the sine; seeks to 1,234 ms, 5 ms, 2.5 s, 0 and 700 ms land on the exact frame.
- `convert`: 44.1 → 48 kHz in uneven blocks keeps `ceil(n × 48000/44100)` frames and the sine (error < 0.01); channel mapping.
- `engine`, through a renderer pulled by hand (never underrunning, so any silence is the engine's):
  - a track plays to its end;
  - **gapless across two files for Opus, FLAC, MP3 and Vorbis:** the exact frame count, the sine across the seam, `Started → Advanced{ended_at 1500} → Ended`, zero underruns. 15 of 15 runs green;
  - seek: position at once, exact frame, no new `Started`;
  - a seek just before a gapless switch;
  - pause (silence, position held, nothing lost or repeated);
  - a paused load announces nothing;
  - volume;
  - a missing file, and a broken preload that fails alone while the current track plays on;
  - stop, then a new load;
  - a 48 kHz file on a 44.1 kHz output keeps its length.
- `output`: `Silent` plays in real time; `Wav` writes exactly the track, every frame, then silence; `plays_on_the_device` (ignored in the gate, no sound card there) passed by hand on this machine on 2026-12-09: 1 s at 30 %, `Ended` at 1,000 ms, no underruns.
- `tests/audio.rs`, against a real chorusd: two library tracks as real Opus files, played from their **signed stream URLs** over HTTP, preloaded, rendered gaplessly into a WAV and checked sample by sample. Plus a streamed track started at 2 s, which seeks with Range and plays the last second in real time.

**The device goes** (a headset unplugged, a dock left): `audio/output/device.rs` opens a stream on the default device of that moment, in the engine's own rate, and the same renderer plays on where it was; with no device it looks again each second. **Surround** (3 to 8 channels) becomes stereo with every channel in it but the bass one (`convert.rs`, ITU-R BS.775, scaled so nothing is cut off). **A cut connection** is read on from where it broke, then from the spare address (`source.rs`).

**Not yet:** the resampler's filter doesn't run across a gapless seam when the device rate differs from the files' (each track is resampled on its own; inaudible for music). [G-011] Loudness is levelled in the engine's `sound.rs`. [G-010]

## The play-event outbox (`outbox`)

- `push` writes the event to `play_outbox` (SQLite) **before** anything else happens with it: a crash, a dead network or a week offline loses nothing (tuna's fire-and-forget lost them).
- A flusher sends the oldest events in batches of ≤ 500 (server limit 10,000 per request, 1,000 per play) and deletes them only after a 200. Resending is harmless: the server keys events by `(play, seq)`.
- On `Refused` (400/409…), one bad event must not block the rest forever: the flusher retries the batch **one play at a time**, and only the plays the server still refuses move to `play_outbox_refused` with the server's message (kept for inspection; a future "problems" screen shows them). A play whose stored event this version can't read moves there as well. A batch says when it was sent by the device's clock (`sent_at`): a clock more than a minute off is put right by the server, so its plays land where they belong [G-475].
- On `Retry` it backs off (1 s doubling to 5 min) and is woken early by a new event or by the network coming back; on `HoldForCredentials` it stops and reports "log in again".
- Needs a device key with `scrobble` (every `chorus_app` key has it).

## The offline plan (session 012) [G-078]

What a client can do with no server, per API operation and the client-core call behind it. The
classes:
- **mirror**: a read the local mirror answers (`Reads` on a synced `Mirror`); the same answer as
  the server's, proven by `tests/parity.rs` for every id the fixture holds.
- **queued**: a write that works offline. It is applied to the mirror at once and sent later, in
  order: the safe writes of `writes::Op` (owner, session 007: only writes that are idempotent on
  the server), the play-event outbox, and the queue's intents (replayed on the server's queue,
  §Queue sync).
- **online**: needs the server. Offline the call fails with `Failure::Unreachable` (admission
  `Retry`); a UI shows it as unavailable rather than queueing it. This covers deletes,
  member changes (a late replay could undo someone else's edit), curation, admin, logins and
  scrobble services, and the media URLs (audio offline is the offline manager's: pinned files).

Enforced by `tests/parity.rs::the_offline_plan_in_client_core_md_matches_the_code`: every
operation of the OpenAPI document is in this table exactly once; the `mirror` rows are exactly the
parity test's `MIRRORED`; every `ONLINE_ONLY` read is `online`; the `queued` rows are exactly the
operations `writes::Op`'s variants send (an exhaustive `match`, so a new variant fails to compile
until it is placed) plus the play outbox and the queue edit. A new route fails until it is added
here.

Prior art: offline-capable players (Symfonium; Finamp, MPL-2.0) browse and play downloaded
music offline and mark what needs the server as unavailable. We take that split for reads and add
a queue for the safe writes (MIRROR.md §Writes); deletes and member changes are never
queued, by the owner's rule above; playlists made, renamed and put in order are, since 2026-12-22
(the owner: "can't edit playlists" offline). Nothing was copied; only the behaviour was looked at.

| Operation | Route | Offline | client-core |
|---|---|---|---|
| `account_change_password` | `PUT /api/me/password` | online | — (browser only, or a person's own account action) |
| `account_create_device` | `POST /api/devices` | online | — (browser only, or a person's own account action) |
| `account_device_password` | `GET /api/devices/{id}/password` | online | — (browser only, or a person's own account action) |
| `account_revoke_device` | `DELETE /api/devices/{id}` | online | — (browser only, or a person's own account action) |
| `account_device_admin` | `POST /api/devices/{id}/admin` | online | — (browser only, or a person's own account action) |
| `alerts` | `GET /api/alerts` | online | `alerts` (an `alerts` sync change bumps `SyncView::alerts`; apps ask again) [G-033] |
| `discover_search` | `GET /api/discover/search` | online | `discover_search`, `discover::search` (the server searches; remote hits are stateless, DISCOVERY.md §6) [G-162] |
| `discover_materialise` | `POST /api/discover/materialise` | online | `materialise` (a `discover::Row`'s `hit` becomes a track; `Library::note` names it until the mirror has it) [G-165] |
| `discover_home` | `GET /api/discover/home` | online | `discover_home` (shelves with why; skip kinds you don't know) [G-314] |
| `discover_related_artists` | `GET /api/discover/artists/{id}/related` | online | `related_artists` (most aren't in the library) [G-181] |
| `discover_album` | `GET /api/discover/album` | online | `full_album` (every track, each with how it plays; `complete: false` means there may be more) [G-366] |
| `discover_artist_songs` | `GET /api/discover/artist/songs` | online | `artist_songs` (what an artist is known for, at most ten) [G-446] |
| `discover_artist_info` | `GET /api/discover/artist/info` | online | `found_artist_info` (a text about an artist the library doesn't have, and links) [G-373] |
| `discover_album_info` | `GET /api/discover/album/info` | online | `found_album_info` (the same of an album) [G-373] |
| `discover_artist` | `GET /api/discover/artist` | online | `full_artist` (every album, missing ones too) [G-366] |
| `discover_find` | `POST /api/discover/find` | online | `find_song` (asks the providers; a person chooses when it is unsure) [G-366] |
| `discover_save_album` | `POST /api/discover/save` | online | `save_album` (the server must read the album's list) [G-366] |
| `discover_dismiss_artist` | `POST /api/discover/dismiss` | online | `dismiss_artist` ("not interested") [G-183] |
| `track_waveform` | `GET /api/library/tracks/{id}/waveform` | online | `track_waveform` (offline, or for a stream: a plain position bar) [G-344] |
| `track_skips` | `GET /api/library/tracks/{id}/skips` | online | `track_skips` (the player asks for a `streamed` track and jumps over the parts) [G-256] |
| `track_look_up` | `GET /api/library/tracks/{id}/look-up` | online | `track_look_up` (`lookup::LookUps` asks YouTube with it; the player and the offline worker fall back to the server, CLIENT-LOOKUPS.md) [G-450] |
| `discover_providers` | `GET /api/discover/providers` | online | `discover_providers`, `discover::providers` (live provider and extractor health) [G-189] |
| `add_entries` | `POST /api/playlists/{id}/entries` | queued | Op::AddEntries (`add_entries` sends it) |
| `admin_add_library_dir` | `POST /api/admin/library-dirs` | online | `admin_add_library_dir` |
| `admin_create_user` | `POST /api/admin/users` | online | — (browser only, or a person's own account action) |
| `admin_devices` | `GET /api/admin/devices` | online | — (browser only, or a person's own account action) |
| `admin_extractor` | `GET /api/admin/extractor` | online | `admin_extractor` (`chorusd extract status`) [G-161] |
| `admin_extractor_hold` | `POST /api/admin/extractor/hold` | online | `set_extractor_hold` (`chorusd extract hold`/`release`) [G-161] |
| `admin_extractor_check` | `POST /api/admin/extractor/check` | online | `check_extractor` (`chorusd extract update`) [G-161] |
| `admin_overview` | `GET /api/admin/overview` | online | `admin_overview` (SERVER-PAGE.md) |
| `admin_storage` | `GET /api/admin/storage` | online | `admin_storage` |
| `admin_empty_cache` | `POST /api/admin/storage/{cache}/empty` | online | `admin_empty_cache` |
| `admin_sources` | `GET /api/admin/sources` | online | `admin_sources` |
| `admin_log` | `GET /api/admin/log` | online | `admin_log` |
| `admin_background` | `GET /api/admin/background` | online | `admin_background` [G-456] |
| `admin_run_background` | `POST /api/admin/background/run` | online | `admin_run_background` [G-456] |
| `admin_stop_background` | `POST /api/admin/background/stop` | online | `admin_stop_background` [G-456] |
| `admin_import_playlist_dir` | `POST /api/admin/playlists/imports` | online | — (browser only, or a person's own account action) |
| `admin_library_dirs` | `GET /api/admin/library-dirs` | online | `admin_library_dirs` |
| `admin_logout_user` | `POST /api/admin/users/{user}/logout` | online | — (browser only, or a person's own account action) |
| `admin_remove_library_dir` | `DELETE /api/admin/library-dirs/{id}` | online | `admin_remove_library_dir` |
| `admin_revoke_device` | `DELETE /api/admin/devices/{id}` | online | — (browser only, or a person's own account action) |
| `admin_set_admin` | `PUT /api/admin/users/{user}/admin` | online | — (browser only, or a person's own account action) |
| `admin_set_guest` | `PUT /api/admin/users/{user}/guest` | online | — (browser only, or a person's own account action) |
| `admin_set_disabled` | `PUT /api/admin/users/{user}/disabled` | online | — (browser only, or a person's own account action) |
| `admin_delete_user` | `DELETE /api/admin/users/{user}` | online | — (browser only, or a person's own account action) |
| `admin_restore_user` | `POST /api/admin/users/{user}/restore` | online | — (browser only, or a person's own account action) |
| `admin_set_library_dir` | `PATCH /api/admin/library-dirs/{id}` | online | `admin_set_library_dir` |
| `admin_set_password` | `PUT /api/admin/users/{user}/password` | online | — (browser only, or a person's own account action) |
| `admin_settings` | `GET /api/admin/settings` | online | `admin_settings` |
| `admin_sinks` | `GET /api/admin/sinks` | online | — (browser only, or a person's own account action) |
| `set_lastfm_app` | `PUT /api/admin/lastfm` | online | — (browser only, or a person's own account action) |
| `admin_sync_playlist_files` | `POST /api/admin/playlist-files/sync` | online | — (browser only, or a person's own account action) |
| `admin_users` | `GET /api/admin/users` | online | — (browser only, or a person's own account action) |
| `album` | `GET /api/library/albums/{id}` | online | `album` |
| `albums` | `GET /api/library/albums` | online | `albums_after` |
| `artist` | `GET /api/library/artists/{id}` | online | `artist` |
| `artist_image` | `GET /artist-image/{id}` | online | a signed URL the UI fetches |
| `artists` | `GET /api/library/artists` | online | `artists_after` |
| `changes` | `GET /api/sync` | online | `sync` |
| `clear_copy_pin` | `DELETE /api/copy-pins/{recording}` | online | `set_copy_pin` |
| `copy_pins` | `GET /api/copy-pins` | online | `copy_pins` |
| `copy_playlist` | `POST /api/playlists/{id}/copy` | online | `copy_playlist` |
| `copy_rules` | `GET /api/copy-rules` | mirror | `copy_rules` online; `Reads` answers from the mirror offline |
| `cover` | `GET /cover/{id}` | online | a signed URL the player or UI fetches |
| `found_cover` | `GET /cover/found/{token}` | online | a signed URL the player or UI fetches: the picture of a search row |
| `create_folder` | `POST /api/playlist-folders` | online | `create_folder` |
| `create_playlist` | `POST /api/playlists` | queued | Op::CreatePlaylist (`create_playlist_as` sends it); a smart one or one in a folder is online |
| `preview_smart_playlist` | `POST /api/playlists/preview` | online | `preview_smart_playlist` |
| `decide_review` | `POST /api/reviews/{id}` | online | `decide_review` |
| `decide_reviews` | `POST /api/reviews/batch` | online | `decide_reviews` |
| `delete` | `DELETE /api/likes/{recording}` | queued | Op::Like (`set_like` sends it) |
| `delete_copy_rule` | `DELETE /api/copy-rules/{id}` | online | `delete_copy_rule` |
| `deleted_imports` | `GET /api/playlists/deleted-imports` | online | `deleted_imports` |
| `deleted_playlists` | `GET /api/playlists/deleted` | online | `deleted_playlists` |
| `delete_folder` | `DELETE /api/playlist-folders/{id}` | online | `delete_folder` |
| `delete_listen` | `DELETE /api/listens/{id}` | online | `delete_listen` |
| `delete_playlist` | `DELETE /api/playlists/{id}` | online | `delete_playlist` |
| `device_approve` | `POST /api/auth/device/approve` | online | — (browser only, or a person's own account action) |
| `device_deny` | `POST /api/auth/device/deny` | online | — (browser only, or a person's own account action) |
| `device_pending` | `POST /api/auth/device/pending` | online | — (browser only, or a person's own account action) |
| `device_sign_out` | `POST /api/device/sign-out` | online | `sign_out` |
| `device_start` | `POST /api/auth/device/start` | online | `pair_start` |
| `device_stream_quality` | `GET /api/devices/{id}/stream-quality` | online | `device_stream_quality` (this device's own; `account_settings::device_quality`) |
| `device_token` | `POST /api/auth/device/token` | online | `pair_poll` |
| `edit` | `POST /api/queue` | queued | queue intents (`queue_sync`) (`edit_queue` sends it) |
| `past_queues` | `GET /api/queue/past` | online | `past_queues` |
| `past_queue` | `GET /api/queue/past/{id}` | online | `past_queue` |
| `edit_artist` | `PATCH /api/library/artists/{id}` | online | `edit_artist` |
| `edit_copy` | `PATCH /api/library/copies/{id}` | online | `edit_copy` |
| `edit_recording` | `PATCH /api/library/recordings/{id}` | online | `edit_recording` |
| `preview_tag_write` | `POST /api/tag-writes` | online | `preview_tag_write` |
| `apply_tag_write` | `POST /api/tag-writes/{id}/apply` | online | `apply_tag_write` |
| `undo_tag_write` | `POST /api/tag-writes/{id}/undo` | online | `undo_tag_write` |
| `edit_release` | `PATCH /api/library/releases/{id}` | online | `edit_release` |
| `edit_release_group` | `PATCH /api/library/release-groups/{id}` | online | `edit_release_group` |
| `entity_history` | `GET /api/library/{kind}/{id}/history` | online | `entity_history` |
| `events` | `GET /api/events` | online | `events` |
| `exclude` | `PUT /api/exclusions/{kind}/{id}` | queued | Op::Exclude (`set_exclusion` sends it) |
| `exclusions` | `GET /api/exclusions` | mirror | `exclusions` online; `Reads` answers from the mirror offline |
| `get` | `GET /api/queue` | mirror | `queue` online; `Reads` answers from the mirror offline |
| `get_artist_profile` | `GET /api/library/artists/{id}/profile` | mirror | `artist_profile` online; `Reads` answers from the mirror offline |
| `get_playlist` | `GET /api/playlists/{id}` | mirror | `playlist` online; `Reads` answers from the mirror offline |
| `get_recording` | `GET /api/library/recordings/{id}` | mirror | `recording` online; `Reads` answers from the mirror offline |
| `get_release` | `GET /api/library/releases/{id}` | mirror | `release` online; `Reads` answers from the mirror offline |
| `get_release_group` | `GET /api/library/release-groups/{id}` | mirror | `release_group` online; `Reads` answers from the mirror offline |
| `get_review` | `GET /api/reviews/{id}` | online | `review` |
| `import_get` | `GET /api/imports/{id}` | online | `import` |
| `import_list` | `GET /api/imports` | online | `imports` |
| `import_start` | `POST /api/imports` | online | `start_import` |
| `include` | `DELETE /api/exclusions/{kind}/{id}` | queued | Op::Exclude (`set_exclusion` sends it) |
| `jobs_status` | `GET /api/admin/jobs` | online | — (browser only, or a person's own account action) |
| `library_stats` | `GET /api/library/stats` | online | `library_stats` |
| `link` | `PUT /api/listens/links/{key}` | online | `link_text` |
| `list` | `GET /api/likes` | mirror | `likes` online; `Reads` answers from the mirror offline |
| `list_credit_rules` | `GET /api/library/credit-rules` | online | `credit_rules` |
| `find_listen` | `POST /api/listens/links/{key}/find` | online | `find_listen` |
| `heard_albums` | `GET /api/listens/albums` | online | `heard_albums` |
| `heard_songs` | `GET /api/listens/songs` | online | `heard_songs` |
| `play_counts` | `GET /api/listens/counts` | online | `play_counts` |
| `song_played` | `GET /api/listens/songs/{id}` | online | `song_played` |
| `artist_played` | `GET /api/listens/artists/{id}` | online | `artist_played` |
| `heard_artists` | `GET /api/listens/artists` | online | `heard_artists` |
| `listen_stats` | `GET /api/listens/stats` | online | `listen_stats` |
| `listen_recap` | `GET /api/listens/recap` | online | `listen_recap` |
| `listens` | `GET /api/listens` | online | `listens` |
| `playing_now` | `GET /api/listens/now` | online | `playing_now` |
| `list_history` | `GET /api/history` | online | `history` |
| `list_playlists` | `GET /api/playlists` | mirror | `playlists` online; `Reads` answers from the mirror offline |
| `list_recording_copies` | `GET /api/library/recordings/{id}/copies` | mirror | `recording_copies` online; `Reads` answers from the mirror offline |
| `list_recording_versions` | `GET /api/library/recordings/{id}/versions` | online | `recording_versions` |
| `find_entry` | `POST /api/playlists/{id}/entries/find` | online | `find_entry` (the server searches the providers) |
| `list_recording_lyrics` | `GET /api/library/recordings/{id}/lyrics` | online | `recording_lyrics`; `lyrics::LyricsStore` keeps each answer on disk, so a song heard online shows its words offline (LYRICS.md §9) |
| `fetch_recording_lyrics` | `POST /api/library/recordings/{id}/lyrics/fetch` | online | `fetch_recording_lyrics`; `LyricsStore` asks once per song per session when it has nothing synced (the server's provider looks it up now; G-220) |
| `say_recording_lyrics` | `PUT /api/library/recordings/{id}/lyrics` | online | `say_recording_lyrics` (`LyricsStore::say` keeps the answer on disk too) |
| `write_own_lyrics` | `PUT /api/library/recordings/{id}/lyrics/own` | online | `write_own_lyrics` (the desktop app's page keeps the answer on disk through `LyricsStore::heard`) |
| `choose_artist_picture` | `PUT /api/library/artists/{id}/picture` | online | — (the web's edit page) |
| `unchoose_artist_picture` | `DELETE /api/library/artists/{id}/picture` | online | — (the web's edit page) |
| `list_release_groups` | `GET /api/library/release-groups` | mirror | `release_groups, release_groups_after` online; `Reads` answers from the mirror offline |
| `list_reviews` | `GET /api/reviews` | online | `reviews` |
| `downloads` | `GET /api/downloads` | online | `downloads` [G-168] |
| `ask_downloads` | `POST /api/downloads` | online | `ask_downloads` (the server fetches in the background) [G-168] |
| `forget_download` | `DELETE /api/downloads/{id}` | online | `forget_download` [G-168] |
| `clear_downloads` | `POST /api/downloads/clear` | online | `clear_downloads` [G-168] |
| `preview_download_pattern` | `POST /api/downloads/preview` | online | `preview_download_pattern` (admin: the server's library folders) [G-168] |
| `streams` | `GET /api/streams` | online | `streams` (how the playing streams are going now) [G-421] |
| `logout` | `POST /auth/logout` | online | — (browser only, or a person's own account action) |
| `logout_everywhere` | `POST /api/me/logout` | online | — (browser only, or a person's own account action) |
| `match_entry` | `POST /api/playlists/{id}/entries/match` | online | `match_entry` |
| `me` | `GET /api/me` | online | `whoami` |
| `merge_entities` | `POST /api/merges` | online | `merge` |
| `methods` | `GET /api/auth/methods` | online | `methods` |
| `move_entry` | `POST /api/playlists/{id}/entries/move` | queued | Op::MoveEntries (`move_entries` sends it) |
| `like_all` | `POST /api/playlists/{id}/like-all` | online | `like_all` (one server transaction over every entry) |
| `move_track` | `POST /api/library/tracks/{id}/move` | online | `move_track` |
| `my_devices` | `GET /api/devices` | online | — (browser only, or a person's own account action) |
| `my_journal` | `GET /api/me/journal` | online | `my_journal` |
| `my_settings` | `GET /api/me/settings` | mirror | `my_settings` online; `Reads` answers from the mirror offline |
| `oidc_callback` | `GET /auth/oidc/callback` | online | — (browser only, or a person's own account action) |
| `oidc_device_exchange` | `POST /api/auth/oidc/device-exchange` | online | `idp_exchange` |
| `oidc_login` | `GET /auth/oidc/login` | online | — (browser only, or a person's own account action) |
| `password_login` | `POST /auth/login` | online | — (browser only, or a person's own account action) |
| `patch_folder` | `PATCH /api/playlist-folders/{id}` | online | `patch_folder` |
| `patch_playlist` | `PATCH /api/playlists/{id}` | queued | Op::RenamePlaylist (`patch_playlist` sends it); its folder and rules are online |
| `album_archive` | `GET /api/library/albums/{id}/archive` | online | a ZIP a browser saves |
| `playlist_archive` | `GET /api/playlists/{id}/archive` | online | a ZIP a browser saves |
| `list_recording_playlists` | `GET /api/library/recordings/{id}/playlists` | online | `playlists_holding`: a hint when a song is added |
| `playlist_history` | `GET /api/playlists/{id}/history` | online | `playlist_history` |
| `playlist_cover` | `GET /cover/playlist/{id}` | online | a signed URL the player or UI fetches |
| `post_events` | `POST /api/plays` | queued | the play-event outbox (`post_plays` sends it) |
| `put` | `PUT /api/likes/{recording}` | queued | Op::Like (`set_like` sends it) |
| `put_credit_rule` | `PUT /api/library/credit-rules` | online | `put_credit_rule` |
| `random_tracks` | `GET /api/library/random-tracks` | online | `random_tracks` |
| `mix_around` | `GET /api/library/mix-around` | online | `mix_around` |
| `genres` | `GET /api/genres` | online | `genres` |
| `genre_index` | `GET /api/genres/index` | online | `genre_index` |
| `genre_tracks` | `GET /api/genres/{id}/tracks` | online | `genre_tracks` |
| `genre_albums` | `GET /api/genres/{id}/albums` | online | `genre_albums` |
| `composers` | `GET /api/composers` | online | `composers` |
| `composer_tracks` | `GET /api/composers/{id}/tracks` | online | `composer_tracks` |
| `album_years` | `GET /api/library/years` | online | `album_years` |
| `holed_albums` | `GET /api/library/holes` | online | `holed_albums` |
| `artist_info` | `GET /api/library/artists/{id}/info` | online | `artist_info` |
| `batch` | `POST /api/batch` | online | — (the web page's own) |
| `release_group_info` | `GET /api/library/release-groups/{id}/info` | online | `release_group_info` |
| `entity_sources` | `GET /api/metadata/{kind}/{id}/sources` | online | `entity_sources` (claim lists are large; the mirror keeps the shown values: METADATA.md §17 Q7) |
| `metadata_sources` | `GET /api/metadata/sources` | online | `metadata_sources` |
| `metadata_record` | `GET /api/metadata/records/{source}/{kind}/{external_id}` | online | `metadata_record` |
| `metadata_lookup` | `POST /api/metadata/lookup` | online | `metadata_lookup` (asks the source now) |
| `link_entity_source` | `POST /api/metadata/{kind}/{id}/links` | online | `link_entity_source` (curate) |
| `unlink_entity_source` | `DELETE /api/metadata/{kind}/{id}/links/{source}` | online | `unlink_entity_source` (curate) |
| `use_entity_claim` | `POST /api/metadata/{kind}/{id}/fields/{field}/use` | online | `use_entity_claim` (curate) |
| `rate` | `PUT /api/ratings/{kind}/{id}` | queued | Op::Rate (`set_rating` sends it) |
| `ratings` | `GET /api/ratings` | mirror | `ratings` online; `Reads` answers from the mirror offline |
| `remove_entries` | `POST /api/playlists/{id}/entries/remove` | queued | Op::RemoveEntries (`remove_entries` sends it) |
| `resolve` | `POST /api/listens/resolve` | online | `resolve_listens` |
| `romanise` | `POST /api/romanise` | online | `romanise` |
| `restore_playlist` | `POST /api/playlists/deleted/{id}/restore` | online | `restore_playlist` |
| `restore_import` | `POST /api/playlists/deleted-imports/restore` | online | `restore_import` |
| `scan_status` | `GET /api/admin/scans` | online | `scan_status` |
| `search` | `GET /api/search` | online | `search` |
| `set_admin_settings` | `PATCH /api/admin/settings` | online | `set_admin_settings` |
| `set_copy_pin` | `PUT /api/copy-pins/{recording}` | online | `set_copy_pin` |
| `set_copy_rule` | `PUT /api/copy-rules` | online | `set_copy_rule` |
| `set_curator` | `PUT /api/admin/users/{user}/curate` | online | — (browser only, or a person's own account action) |
| `set_device_stream_quality` | `PUT /api/devices/{id}/stream-quality` | online | `set_device_stream_quality` (this device's own) |
| `set_member` | `PUT /api/playlists/{id}/members` | online | `set_member` |
| `set_my_settings` | `PATCH /api/me/settings` | online | `set_my_settings` |
| `shuffled` | `GET /api/library/shuffled` | online | `shuffled` |
| `sink_disable` | `POST /api/sinks/{account}/disable` | online | `set_sink_enabled` |
| `sink_enable` | `POST /api/sinks/{account}/enable` | online | `set_sink_enabled` |
| `sink_lastfm_finish` | `POST /api/sinks/lastfm/finish` | online | `lastfm_finish` |
| `sink_lastfm_start` | `POST /api/sinks/lastfm/start` | online | `lastfm_start` |
| `sink_list` | `GET /api/sinks` | online | `sinks` |
| `sink_remove` | `DELETE /api/sinks/{account}` | online | `remove_sink` |
| `sink_retry` | `POST /api/sinks/{account}/retry` | online | `retry_sink` |
| `sink_set_listenbrainz` | `PUT /api/sinks/listenbrainz/token` | online | `set_listenbrainz_token` |
| `snapshot_artists` | `GET /api/sync/snapshot/artists` | online | `snapshot_artists` |
| `snapshot_recording_copies` | `GET /api/sync/snapshot/recording-copies` | online | `snapshot_recording_copies` |
| `snapshot_recordings` | `GET /api/sync/snapshot/recordings` | online | `snapshot_recordings` |
| `snapshot_release_groups` | `GET /api/sync/snapshot/release-groups` | online | `snapshot_release_groups` |
| `snapshot_releases` | `GET /api/sync/snapshot/releases` | online | `snapshot_releases` |
| `split_recording` | `POST /api/library/recordings/{id}/split` | online | `split_recording` |
| `split_release` | `POST /api/library/releases/{id}/split` | online | `split_release` |
| `split_release_group` | `POST /api/library/release-groups/{id}/split` | online | `split_release_group` |
| `star` | `PUT /api/stars/{kind}/{id}` | queued | Op::Star (`set_star` sends it) |
| `stars` | `GET /api/stars` | mirror | `stars` online; `Reads` answers from the mirror offline |
| `start_scan` | `POST /api/admin/scans` | online | `start_scan` |
| `cancel_scan` | `DELETE /api/admin/scans` | online | `cancel_scan` |
| `stream` | `GET /stream/{id}` | online | a signed URL the player or UI fetches |
| `stream_copy` | `GET /stream/copies/{id}` | online | a signed URL the player or UI fetches |
| `suspicious` | `GET /api/listens/suspicious` | online | `suspicious` |
| `tag_write` | `GET /api/tag-writes/{id}` | online | `tag_write` |
| `tag_writes` | `GET /api/tag-writes` | online | `tag_writes` |
| `moves` | `GET /api/moves` | online | — (browser only, or a person's own account action) |
| `file_move` | `GET /api/moves/{id}` | online | — (browser only, or a person's own account action) |
| `move_rules` | `GET /api/moves/rules` | online | — (browser only, or a person's own account action) |
| `check_move_rules` | `POST /api/moves/rules/check` | online | — (browser only, or a person's own account action) |
| `preview_move` | `POST /api/moves` | online | — (browser only, or a person's own account action) |
| `apply_move` | `POST /api/moves/{id}/apply` | online | — (browser only, or a person's own account action) |
| `undo_move` | `POST /api/moves/{id}/undo` | online | — (browser only, or a person's own account action) |
| `steer_app` | `POST /api/apps/{device}/command` | online | `steer_app` |
| `token` | `POST /api/auth/token` | online | `password_token` |
| `track` | `GET /api/library/tracks/{id}` | online | `track` |
| `track_ids` | `GET /api/library/track-ids` | online | `track_ids` |
| `tracks` | `GET /api/library/tracks` | online | `tracks_after` |
| `transfer_playlist` | `PUT /api/playlists/{id}/owner` | online | `transfer_playlist` |
| `undo_admin_setting` | `POST /api/admin/settings/history/{id}/undo` | online | `undo_admin_setting` |
| `undo_event` | `POST /api/history/{id}/undo` | online | `undo_event` |
| `undo_my_change` | `POST /api/me/journal/{id}/undo` | online | `undo_my_change` |
| `undo_playlist_edit` | `POST /api/playlists/{id}/history/{edit}/undo` | online | `undo_playlist_edit` |
| `unlink` | `DELETE /api/listens/links/{key}` | online | `unlink_text` |
| `unlinked` | `GET /api/listens/unlinked` | online | `unlinked` |
| `unrate` | `DELETE /api/ratings/{kind}/{id}` | queued | Op::Rate (`set_rating` sends it) |
| `unstar` | `DELETE /api/stars/{kind}/{id}` | queued | Op::Star (`set_star` sends it) |

## Offline manager [G-012]
- **Pins** (album, playlist, liked) are kept as Opus on any network (owner, 2026-12-22), at 192 kbps unless changed to 128 or 64, in `<data dir>/chorus/<server>/files/` — never anywhere else (tuna's "never move files" rule extends to "never write outside our cache").
- **Smart cache:** recently played and the next N queued tracks, owned or streamed, within a byte budget (2 GB unless changed), evicted least-recently-played; pins never evicted. **On by default** (owner, 2026-12-13: "cache music, both owned and not owned, with a budget, so that the latest music is always available even when offline").
- A bounded worker pool (tuna's yt-dlp lesson), resumable with Range requests also after a restart (`<track>.part`, and `<track>.of`: which bytes it is the beginning of), checked by size (and a hash once the server exposes one).
- `TrackSource` prefers a local file, so offline playback needs no change in the player.
- A guest keeps nothing ([GUESTS](GUESTS.md) §No downloads): the worker asks `/api/me` before it downloads, and deletes what a member had kept once they are one.

## Connect client (`connect`) — built; rebuilt in session 020 by CONNECT.md

One `/api/events` socket per running client. It translates; the player stays the authority on transport.
- **The seat** (`connect/seat.rs`, pure): whether this device is the player, and what it must say. Its examples are
  shared with the web page ([CONNECT.md §What a client keeps](CONNECT.md#what-a-client-keeps)).
- **Connection.** Reconnects with backoff and announces the same `instance`. `ConnectHandle::awake()` (the app came to
  the front, or the network changed) pings at once, and reconnects if nothing answers.
- **`ConnectView`**: devices, the player, whether we are connected, what failed, and the queue's **`Standing`**:
  `Checking` (asking the server), `Remembered` (from the last time, no server) or `Current`. A UI must not show a
  *checking* queue's song as what plays.
- **The queue is read on its own** on connecting and whenever the player's entry isn't the one we know, not only with the
  library's sync. A failing sync therefore can't leave yesterday's queue.
- **A remote loads nothing:** while another device plays, edits only edit the queue, and a paused song from before is let go.
- **Tests:** `tests/it/connect.rs` over real sockets, among them `yesterdays_queue_is_replaced_even_while_the_library_cannot_sync`
  and `handing_over_and_straight_back_ends_where_the_user_said`.

## Session, library, playing (session 010) — built

Built with the TUI's first slice, under the owner's rule that **a client crate holds only UI**: whatever a web or desktop client would otherwise duplicate lives here (TUI.md §As built).
- **`session`**: `start(&Account, &Options) -> (Session, Streams)` wires one login: `Mirror` (at `mirror_path(data, server, user)` = `<data>/chorus/<host-port>/<user>/mirror.db`), `Client`, the outbox flusher, the player actor on the chosen `Audio` (`Device`, falling back to `Silent` with the reason in `Session::audio`; `Silent`; `None` = `FakeBackend`), Connect (optional), and the sync loop. `Session` is cheap to clone: `player(cmd)` queues commands on an ordered port drained by one task (refused edits come back on `Streams::problems`), `connect()`, `sync_now()`, `shutdown()` (bounded to 2 s). `Streams` holds the snapshot, Connect and sync `watch`es.
  - *Sync loop:* `Client::sync` (flush, then pull) at start, on Connect's `wake_sync`, and every 5 min. `SyncView { status, generation }`; `generation` counts passes that changed the mirror (a counter, since a `watch` may skip states). A pass that refetched the queue `Adopt`s it.
  - *Restore* (owner's answer 5): the mirrored queue is adopted before the first pass; once, and only while the player is idle or stopped, `StartAt { play: false }` at the saved position.
- **`library`**: `Library::load(&Mirror)` reads every `group`, `edition` and `artist` document, likes and playlists into memory: artists by sort name with albums newest first, each album's default-edition tracks, every edition's tracks indexed (so any queue entry has a title), `by_recording` (the default edition wins). Albums whose artists have no mirrored profile go under their first credited name. `search` (mirror FTS → `Hit::{Artist, Album, Track}`, grouped in that order, unknown keys skipped), `album_from(track)`, `hit_tracks`, `toggle_feeling` (the `Op::Like` a love/hate key means).
- **`playing`**: `Snapshot::position_now(clock)`, `current_index`, `up_next(n)`; `move_one(queue, index, down)` → the `Move` edit and the new index.
- **`format`**: `credit` (as printed, with join phrases), `clock` (`m:ss`/`h:mm:ss`), `sort_key`.
- **`credentials::choose`** (which stored login to open: `Use`, `LogIn`, `NoLogins`, `Several`) and **`login::log_in`** (method choice, the code shown through a `show(&Prompt)` callback, wait, `/api/me` check, store), with `choose_method`, `Server::canonical`, `default_device_name`.
- **Tests:** `tests/session.rs` (a whole session against a real chorusd: first sync bumps the generation, the library's shape, search, `album_from`, a like set then toggled off, playing through the port); unit tests in `playing`, `format`, `credentials`, `login`, `session`.

## Covers, accent, search, explore, settings, prefs, media keys (session 012) — built

Added for the TUI redesign (TUI.md §Redesign), here because the web and desktop clients need the same:
- **`cover`**: an edition's cover through a freshly signed URL (`GET /api/library/releases/{id}` → `cover_url`; the body fetched without the key), cached atomically as `<dir>/<edition>.img`, "no cover" remembered as `<edition>.none` for a while, `prune` to a byte budget oldest first; offline, cached covers load and uncached ones are a retryable error. `Library::cover_of(hit)` picks the edition: an album its shown (default) edition, a track its album's, an artist the first of its albums that has a cover.
- **`lyrics`**: `Api::recording_lyrics`; `LyricsStore::load` asks the server and writes the answer to `<mirror dir>/lyrics/<recording>.json` (atomically, the covers' helper), and answers from that file when the server is unreachable (any other failure is returned); `best` picks the version to follow (the server's order: original, synced, the owner's files first); `current_line(&Lyrics, offset_ms, position)` is the last stamp reached, 200 ms early (`LEAD_MS`). Tests: `tests/lyrics.rs` (online, then offline from the cache) and the unit tests on the lead and on plain/instrumental.
- **`accent`**: pure `pick` (24 hue bins weighted by chroma, greys don't vote, an almost colourless cover has none) and `readable` (cap saturation, move lightness until the WCAG contrast against `Background::{Dark, Light}` reaches the floor). Until the server stores an accent per album (DESIGN-UI §6).
- **`search`**: `search(client, library, query, Mode)`: `Auto` asks the server's ranked `/api/search` (3 s bound) and falls back to the mirror's FTS; `Offline` skips the wait. `Answer { hits, source }` says who answered; server ids the mirror doesn't hold are dropped.
- **`explore`**: `artist_page` (discography grouped by `Kind`: Albums, EPs, Singles, Live, Compilations, Soundtracks, Remixes, Other; edition counts; related artists), `album_page` (editions with `edition_label`, the shown edition's tracks by disc), `copies` (a recording's files: the format selector, which one plays by default), `playlist_page` (every entry, matched or not; `play_from`). All read the mirror.
- **`account_settings`**: quality presets per network (`Net::{Wifi, Mobile}`), `show_hidden`, scrobble accounts read-only; changes are online-only `PATCH /api/me/settings`. **This device's override** (session 013): `device_quality` / `set_device_quality` read and set the device's own `GET`/`PUT /api/devices/{id}/stream-quality` with its own id (`Session::device_id`, from the stored credentials), online only; `step_device` cycles "follows your setting" → every preset (one preset for both networks; per-network overrides stay a web-UI thing), `device_label` names it.
- **`prefs`**: a client's own TOML files in `~/.config/chorus/` (`load`, `save` atomically; a broken file is an error naming the file and line, never replaced).
- **`media_keys`** (feature `media-keys`, default on): MPRIS and media keys through souvlaki over zbus; one thread owns the controls; `Publisher` publishes only on change (track, play/pause flip, a ≥ 1 s position jump, volume); requests become player `Command`s; no session bus → the client runs without.
- **Tests:** unit tests in each module (accent picks and contrast, cover cache and negative cache, search ordering, explore grouping and labels, settings patches, prefs round trip and typos, the media-keys publisher), `tests/explore.rs` against a real chorusd.

## Imports, arranging the library, mixes (session 016) — built
- **`imports`** [G-158]: `files_at(path)` (a file, or every visible file directly in a folder, by name; refused over the server's 1 GiB limit before any byte is read; files the format doesn't read are sent and reported by the server as ignored), `expand` (`~/`), `step_format`, `format_label`, `import_line` / `import_detail` (totals and per-file reports), `any_running`. The upload and polling stay `Api::start_import` / `Api::imports`.
- **`arrange`** [G-226, G-118]: `Filter` (all, loved, rated, starred, lossless, lossy, added in the last 30 days), `Sort` (name, recently added, newest release), `Arrangement::label`, `Library::arranged(arrangement, now)` → the artists and albums to show, in order; `cycle` for pickers. `library::Album` gains `added` (from `ReleaseGroupDto.added_at`) and `lossless` (some edition's `rank.owned_lossless`).
- **`playing::play_mix`** [G-259]: the server's mix as a `ContextRef::Mix` context with shuffle off (the mix is already in its shuffler's order).

## Threads and runtimes
- client-core is async (tokio). The TUI runs one multi-thread runtime; the actor, sync and outbox are tasks. Android (UniFFI) gets a runtime owned by client-core and a blocking facade.
- The audio callback thread belongs to cpal; the decode thread is a plain `std::thread`. Neither touches tokio or SQLite.

## Tests
- **Against a real chorusd in process** (`tests/support`): the real `chorus_api::router` over a real store on a loopback port, a real user and device key. Sync (snapshot, incremental, deletes, reset), the outbox (a play posted, judged and counted as a listen; offline then flushed; a refused play set aside) and the player emitting events through the outbox to the server.
- **Queue sync and Connect** (`tests/connect.rs`): a stale edit replayed after a 409 with ids remapped; two clients handing playback over.
- **Unit:** queue intents (replay, id remap, dropped intents, stale versions), the exhaustive change planner, the admission table, the player's rules with `FakeBackend` and a paused clock, mirror round trips.
- No audio device is needed anywhere in the gate.

## Open questions for the owner
1. ~~**Shared wire types.**~~ **Answered (2026-12-09): a `chorus-wire` crate**, used by the server and client-core; `openapi.json` must stay byte-identical. **Built** (session 005, §Wire types). Was: Move the API DTOs from chorus-api into a `chorus-wire` crate used by the server and client-core (recommended: one definition, no drift; a mechanical refactor that keeps `openapi.json` byte-identical), or keep the client's own structs checked by tests (today).
2. ~~**Opus decoding.**~~ **Answered (2026-12-09): "opus is super important".** Decision: `symphonia-adapter-libopus` with libopus built from source (`bundled`), behind the decoder seam, so a pure-Rust decoder can replace it later (candidates and when to revisit: research/07 §5a).
3. ~~**Mirror scope.**~~ **Answered: the full catalogue mirror on every client, the phone included** (browsing works offline everywhere; it is only metadata, ~2–3 MB). Pins decide only which *audio* is downloaded. Was: Full library on the TUI and desktop (recommended: offline browsing; ~2–3 MB for the real library), and pins-only on the phone?
4. ~~**Offline queue edits.**~~ **Answered: replay my intents** (the provisional `queue_sync` becomes final). Was: Replay my intents on top of the server's queue when I come back (recommended), or "the server wins" (Spotify-like, simpler, loses offline edits)?
5. ~~**Which device plays after a restart?**~~ **Answered: load the queue paused at the saved position.** Was: When the TUI starts and nothing plays anywhere, should it load the queue paused at the saved position (recommended), or do nothing until asked?

## Next
1. ~~The server queue sync in the actor (online edits, 409 rebase) + the Connect client.~~ Done (session 004); pending intents to be persisted in the mirror.
2. ~~A keyset-paged `GET /api/library/tracks?after=` for snapshots.~~ Done (session 004): `after` on the artists, albums and tracks lists.
3. ~~The cpal backend.~~ Done (session 004): `audio::engine::Engine`, see §AudioBackend.
4. The offline manager.
