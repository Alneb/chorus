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
| `{"op":"arrange","entries":[e,f],"beside":g,"after":true}` | entries still to come go just before or after another one, in the order given, into its part of the queue (what the user queued, or the rest of the list) |
| `{"op":"jump","entry":e}` | make an entry current: the player advancing, or a tap on a row; resets the position to 0 |
| `{"op":"clear"}` / `{"op":"set_repeat","repeat":"off\|all\|one"}` | |

**Answers:**
- **200:** the new queue `{version, entries:[{id, track}], current, repeat, position_ms}`.
- **409:** `{"error": …, "queue": <current>}`. Someone edited first; re-apply your *intent* on top of the current queue.
- **422:** the op doesn't fit the queue, or names unknown track ids (`{"tracks": [99]}`).
- **403:** the credential lacks `playlists`.

**Queues left before:** an edit that starts something else (`PlayContext`, `Replace`, `Clear`) puts the queue it takes the
place of into `past_queue`, with the song it was at [G-477]: the last 20, not a song alone, not one whose songs are all in
the new queue, and one per album, playlist or artist. `GET /api/queue/past` lists them; going back to one is a `PlayContext`
with its songs, so shuffle, if on, mixes them anew.

**The queue goes on by itself** for users who switched on `keep_playing`: an edit that leaves nothing after what plays
(and nothing that repeats) has the server look for songs like it, in the background, and put 25 the queue hasn't had at the end
of the context as an edit of its own. If another edit came first, that one asks again. A queue changed offline waits until the
app is back.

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

Rebuilt in session 020 ([REFACTOR-connect](../history/REFACTOR-connect.md)). Every open `/api/events` socket joins its user's
room and immediately receives `welcome {endpoint}`, `devices {...}` and `player {...}`.

**Client → server** (text frames; they need the `playlists` scope; watching needs only `library`):
```json
{"type":"announce","name":"desk","can_play":true,"instance":"…"}  // appear in the picker
{"type":"claim","position_ms":0,"entry":4}                        // the user pressed play here
{"type":"ack","epoch":8}                                          // the answer to a `start`
{"type":"state","epoch":8,"playing":true,"position_ms":61000,"entry":4,"volume":70,"speed":100}
{"type":"could_not_play","epoch":8,"why":"no such file"}            // our turn, and nothing sounds
{"type":"trouble","what":"the next song came 45.7 s after the end; …"}  // for the server's log, changes nothing
{"type":"command","target":null,"command":{"kind":"pause"}}       // null = the active player
{"type":"transfer","to":7,"play":true,"position_ms":61000}        // the device picker
```
Remote commands: `play`, `pause`, `seek{position_ms, entry}`, `next`, `previous`, `volume{percent}`, and `play_entry{entry}`
(play the queue's current entry from its start; a player whose queue has another one reads it again).
A `seek` names the entry it was meant for, so one that arrives after the song changed does nothing (an older client names none: it is obeyed) [G-474].

**A song picked for the device that plays** takes one request: `POST /api/queue` with `"play": true` edits the queue, and
the server sends every device the new queue and the player a `play_entry`. A device that is only a remote sends it so by
itself (client-core's player does; the page's `#pick`). An edit that waited long for the server loses its `play`: nothing
starts somewhere hours later. Picked while that device is reconnecting, it is told when it is back; not if another song became current or
another device took over meanwhile.

**Server → client:**
```json
{"type":"welcome","endpoint":7}
{"type":"devices","endpoints":[{"id":7,"name":"desk","can_play":true,"presence":"online"}]}
{"type":"player","active":7,"moving_to":null,"epoch":8,"playing":true,"position_ms":61000,"at":1796…,"entry":4,"volume":70,"speed":100}
{"type":"command","from":3,"command":{"kind":"start","epoch":9,"position_ms":61000,"play":true}}
{"type":"queue","queue":{"version":12,…}}   // after every edit, up to 500 entries; needs `playlists`. A longer one is read
{"type":"failed","failure":{"kind":"no_answer","device":"Phone"}}
{"type":"error","message":"…"}   // a refused message; the socket stays open
```

### The session (`connect/session.rs`, pure)
```
Idle ──claim──► Active{who, epoch} ──transfer──► Handing{from, to, epoch, deadline}
                     ▲                               │ ack from `to`: `from` gets `stop`
                     └───────────────────────────────┘ no ack in time: `from` goes on, in a new turn
```
- **A turn (epoch)** is a number that only grows. `start`, `stop`, `ack` and `state` carry it; one from an older turn is
  ignored. That is how two handoffs in a row, or a report that was still on its way, can't undo each other.
- **Claim ("play here")** takes effect at once: the user is at that device. The old player gets `stop`.
- **Transfer** asks first. The old player plays on until the new one answers. Without an answer within 5 s nothing moves, and the
  user's devices are told (`failed`).
- **Nobody is told that a new player plays before it says so.** From its answer to its first report the view has `playing: false`
  and `moving_to` still names it ("Moving to Desk…"); a client reports `playing` only once sound came. After 30 s without it the
  hub treats it as `could_not_play` (owner, 2026-12-22).
- **A new player without sound gives the music back.** Until its first report with `playing`, the hub remembers where the
  music came from; `could_not_play` hands it back there, from where it left, once (never to and fro). Any `could_not_play`
  is told to the user's other devices (`failed`), also one in the middle of a queue. A page the browser won't let sound says
  so too.
- **A device is its `instance`**, an id its client makes when it starts, not its socket. When a connection *breaks*, the
  device shows as `reconnecting` and stays the player for 15 s; back in time, it has its old endpoint id again. A client
  that closes its socket has left, except with code 4000, which means that a new connection takes its place.
- **Silence.** The server pings every 10 s and counts a socket dead after 25 s without a word.
- **A player paused for ten minutes** is let go: its position is saved and no device is shown as playing.
- **Nothing is dropped.** A client whose outbox (256) is full is disconnected and starts over from the snapshots, instead
  of missing a message.
- **`start`/`stop` can't be forged:** clients may only send the `Remote` type, which has no such variants.
- **The position** is sent as of the moment of sending; a client runs it on from its arrival. It is saved on pause, on a
  transfer and when the player goes.
- **Rooms are per user.** Another user's room is never touched (tested).

### What a client keeps
Its **seat**: *remote*, *claiming* (play was pressed, the server hasn't confirmed) or *player* in a turn. The rules are
`connect/seat.rs` in client-core and `web/src/lib/player/seat.ts` in the page; both must answer
`crates/chorus-client-core/tests/connect-examples.json` alike. Change a rule there first.
- A device that was cut off and still sounds says so when it is back; the server makes it the player again or tells it
  to stop.
- A `start` or `stop` sent before the server heard our claim is ignored: the user's press is newer.

- **Speed** (2026-12-22, percent of how the song was recorded): in `state`, `claim` and `player`, so that the position runs on at it everywhere. A client that doesn't know it sends none: 100.
- **What was asked shows at once** (`connect/hope.rs`): a pause, a skip, a seek, a volume or a picked song for the device that plays is
  shown until that device agrees, says something else, or 3 s have passed.

Tests: `connect/session.rs` and `connect/tests.rs` (racing handoffs, a phone dropping off Wi-Fi, no sockets), and
`crates/chorus-api/tests/it/connect.rs` and `crates/chorus-client-core/tests/it/connect.rs` (real sockets).

## Apps of other APIs (2026-12-22) [G-461]
Finamp over the Jellyfin API, or a Subsonic app, plays its own queue. It is therefore **not** an endpoint of the hub: it
never becomes the player, takes playback from nobody, and isn't a place to move the music to. What it reports is kept by
`chorus_services::scrobble::apps`, in memory:
- **Shown** as `{"type": "apps"}` on the event socket, all of the user's apps each time one says something: name, song,
  playing or paused, position. It goes when the app stops, 90 s after its song should have ended, or after 10 minutes of
  silence when paused or of unknown length. A Subsonic app names its song only (`scrobble` with `submission=false`), so
  it has no position.
- **Controlled** with `POST /api/apps/{device}/command`, the same orders as between devices (`play_entry` excepted), if
  the app said it takes them and holds its socket open ([JELLYFIN](JELLYFIN.md)). `steers` and `loud` say which; clients draw no buttons for the
  others. The app's next report says what came of it.
- Clients list them under the devices in "Play on", and on the History page. `GET /api/listens/now` stays for older
  clients and says the song as every list does.

Left: moving the queue between such an app and a chorus device [G-461].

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
- ~~Volume is relayed but not part of `PlayerView`.~~ Built in session 020: the player reports it. [G-016]


**Two layers (session 013, SHUFFLE.md):** the queue is now Spotify's context + user queue. `Append` and `PlayNext` go to the user queue (end / front), which plays before the rest of the context and is emptied by a new one (owner, 2026-12-16); `Replace` starts a context of plain tracks; `Move` reorders only the user queue (a context entry moved there is promoted); new ops `PlayContext`, `Advance`/`Previous` (conditional on what plays now), `SetShuffle`, `ClearUserQueue`. `GET /api/queue` keeps the flat `entries`/`current` view and adds `state`, the whole two-layer document, which client-core's provisional queue uses so an offline replay matches the server [G-113, G-151].
