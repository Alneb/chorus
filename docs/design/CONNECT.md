# Chorus Connect: one queue, any device plays it, every device controls it

M1, session 001. Code:
- `chorus-domain::queue`: the queue and its edits (pure; property-tested);
- `chorus-store::queue`: storage and versioned edits; table `play_queue` in `0001_schema.sql`;
- `chorus-services::connect`: the live hub (presence, active player, commands, transfer); a pure state machine;
- `chorus-api::queue` (REST) and `chorus-api::sync` (the `/api/events` socket carries Connect).

Tests: the domain unit tests and property tests, the store tests, the hub tests (no sockets), and
`crates/chorus-api/tests/connect.rs` (real HTTP and two real WebSocket clients).

## The owner's choices (decisions_owner.md, 2026-12-08)
- **One queue per user**, Spotify-style. There is one "now playing", and devices take turns being the player. A
  handoff is "another device becomes the player": nothing to merge. Multi-room with different music in each room was
  explicitly not chosen.
- **Nothing jumps devices by surprise.** A second device shows "Playing on <device>" with remote controls. Playback
  moves only when the user presses play *there* (a takeover) or picks a device in the picker (a transfer).

## Two halves, on purpose

| | The queue | The live player |
|---|---|---|
| What | entries, the current entry, repeat | who is active, playing/paused, position, commands |
| Where | the store (`play_queue`, one JSON row per user) | memory (`Hub`) |
| Survives a restart | yes | no, and correctly so: after a restart nothing *is* playing |
| Transport | REST `GET/POST /api/queue` + a `Change::Queue` in the sync log | the `/api/events` WebSocket |
| Concurrency | optimistic versions (409 on stale) | one mutex; every message is a snapshot or a command |

Position is the bridge: the hub hands it to the store on **pause, transfer and the player disconnecting**
(`SavePosition`). The position is not versioned (it moves every second); `set_queue_position` writes no change-log row.

## The queue (`chorus_domain::queue`)

**Invariants, held by private fields + `apply` + `validate` on read-back:**
- entry ids are unique and never reused, so a stale "remove entry 7" can't hit a different entry;
- `current` is `None` or an existing entry;
- at most 10,000 entries;
- the version grows by exactly 1 per successful edit;
- a failed edit changes nothing.

A property test runs random sequences of 40 edits and checks all of these plus a storage round trip.

**Edits** (`POST /api/queue` body: `{"expect": <version>, "op": {...}}`):

| op | Effect |
|---|---|
| `{"op":"replace","tracks":[…],"start":2}` | play an album from its third track |
| `{"op":"append","tracks":[…]}` | add to the end |
| `{"op":"play_next","tracks":[…]}` | insert after the current entry |
| `{"op":"remove","entries":[…]}` | if the current entry goes, the next surviving entry becomes current |
| `{"op":"move","entry":e,"before":f}` | `before: null` moves it to the end |
| `{"op":"jump","entry":e}` | make an entry current: the player advancing, or a tap on a row; resets the position to 0 |
| `{"op":"clear"}` / `{"op":"set_repeat","repeat":"off\|all\|one"}` | |

**Answers:**
- **200:** the new queue `{version, entries:[{id, track}], current, repeat, position_ms}`.
- **409:** `{"error": …, "queue": <current>}`. Someone edited first; re-apply your *intent* on top of the current queue.
- **422:** the op doesn't fit the queue, or names unknown track ids (`{"tracks": [99]}`).
- **403:** the credential lacks `playlists`.

Every edit records `Change::Queue{user, version}`, so other devices learn about it through `/api/sync` and the push.

**Why one JSON row:**
- a queue is always read and written whole, never queried inside;
- one row makes every edit atomic;
- typical queues are small. A 10,000-entry queue is about 300 KB per edit, acceptable for something edited at human
  speed.
- The `version` column mirrors the body's.

**Unknown tracks** are checked with `json_each`. That one query is a runtime-checked `sqlx::query_scalar`: sqlx's
compile-time analysis can't describe table-valued functions ("no such table column: json_each.value"). It is
covered by a store test.

## The live hub (`chorus_services::connect`)

Every open `/api/events` socket joins its user's room and immediately receives
`welcome {endpoint}`, `devices {...}` and `player {...}`.

**Client → server** (text frames; they need the `playlists` scope; watching needs only `library`):
```json
{"type":"announce","name":"desk TUI","can_play":true}       // appear in the device picker
{"type":"state","playing":true,"position_ms":61000,"entry":4} // the player's state
{"type":"command","target":null,"command":{"kind":"pause"}}  // remote control; null = the active player
{"type":"transfer","to":7,"play":true}                        // the device picker
```
Remote commands are `play`, `pause`, `seek{position_ms}`, `next`, `previous` and `volume{percent}`.

**Server → client:**
```json
{"type":"welcome","endpoint":7}
{"type":"devices","endpoints":[{"id":7,"name":"desk TUI","device":11,"can_play":true}]}
{"type":"player","active":7,"playing":true,"position_ms":61000,"at":1796…,"entry":4}
{"type":"command","from":3,"command":{"kind":"start","position_ms":61000,"play":true}}
{"type":"error","message":"…"}   // a refused message; the socket stays open
```
The sync messages `hello` and `changed` share the socket (SYNC.md).

**Rules:**
- **State from the active endpoint** is the player's state, broadcast to the user's other connections. A report that
  goes from playing to paused also saves the position.
- **Takeover ("play here"):** a `state` with `playing: true` from a non-active endpoint that can play makes it
  active. The old player gets `stop`. A *paused* report from a non-active endpoint is refused (`NotAPlayer`), so an
  idle device can't steal the player just by existing.
- **Transfer:** the target must have announced `can_play`. The old player gets `stop`. The new one gets
  `start{position_ms, play}`, with the position extrapolated to now if it was playing. The position is saved.
- **Commands** are forwarded to the target (default: the active player). The player executes them and reports its new
  state. The server relays only; the player stays the authority on transport. A track change is a queue `jump` edit,
  sent by the player over REST.
- **Wire shape of `command`:** one flat object with one `kind`. `Command` is an untagged union of `Handoff` (`start`, `stop`) and the
  relayed `Remote`; an earlier tagged variant wrote `kind` twice (see [OPENAPI.md](OPENAPI.md), bug 1).
- **`start`/`stop` can't be forged:** clients may only send the `Remote` type, which has no such variants (a serde
  test proves a forged `start` is refused).
- **The player disconnecting** sets `active: null`, `playing: false` and saves the position. Leaving always runs,
  however the socket ended (close, error, revocation 4401).
- **Backpressure:** each connection has a bounded outbox of 64 messages with `try_send`. A stuck client loses messages
  instead of growing server memory. Most messages are snapshots, so the next one repairs the gap.
- **Rooms are per user.** Another user's room is never touched (tested).

## Known limits, accepted
- A position saved before the user's first queue edit has no row to land in (`UPDATE` matches nothing). There is
  nothing to resume in that case anyway, and the test documents it.
- Hub state is per process. One chorusd is the deployment model, so that's fine.

## Gaps and next steps
- Track details aren't embedded in the queue DTO; clients resolve ids through the library routes or their mirror.
  Embedding them is cheap to add if the web UI wants it. [G-014]
- Shuffle isn't built yet. Its design, with the two-layer queue (context + user queue) that replaces this flat
  queue, is [SHUFFLE.md](SHUFFLE.md): a stored seed + permutation per pass, three algorithms (pure, spread,
  weighted), the QueueOp changes and their Connect sync semantics. [G-015, G-113, G-150–G-156]
- Volume is relayed but not part of `PlayerView`. [G-016]

_Updated in session-001 and session-002 — 2026-12-08._
_Updated in session-004 — 2026-12-08 (migrations squashed)._
_Updated in session-012 — 2026-12-10 (gap registry ids; stale "not built" items corrected)._
_Updated in session-013 — 2026-12-11 (shuffle design linked; owner's answers in SHUFFLE.md)._

**Two layers (session 013, SHUFFLE.md):** the queue is now Spotify's context + user queue. `Append` and `PlayNext` go to the user queue (end / front), which plays before the rest of the context and survives a new context; `Replace` starts a context of plain tracks and keeps the user queue; `Move` reorders only the user queue (a context entry moved there is promoted); new ops `PlayContext`, `Advance`/`Previous` (conditional on what plays now), `SetShuffle`, `ClearUserQueue`. `GET /api/queue` keeps the flat `entries`/`current` view and adds `state`, the whole two-layer document, which client-core's provisional queue uses so an offline replay matches the server [G-113, G-151].
_Updated in session-013 — 2026-12-11 (two-layer queue)._
