# Chorus Connect

Chorus Connect gives every user one queue that any of their devices can play and every device can control. This page
describes the queue, the live session and the messages between them. It is for people who build clients and for
developers of the server. How the queue is ordered and shuffled is in [SHUFFLE](SHUFFLE.md).

- **One queue per user.** The devices take turns being the player.
- **Nothing moves by itself.** A second device shows "Playing on <device>" with controls. Playback moves only when the
  user presses play there or picks a device in the list.

## Two halves

| | The queue | The live player |
|---|---|---|
| What | entries, the current entry, shuffle, repeat | who plays, playing or paused, position, orders |
| Where | the database (`play_queue`, one row per user) | memory |
| After a restart | still there | empty, because nothing plays |
| Transport | `GET` and `POST /api/queue`, and the sync log | the WebSocket `/api/events` |
| Two at once | versions; an outdated edit answers 409 | one session per user; the last order counts |

The position belongs to the live half. The server saves it on a pause, on a transfer and when the player goes. It has no
version, because it changes all the time.

## The queue

Edits need the `playlists` scope:

```json
{ "expect": 12, "op": { "op": "append", "tracks": ["<id>"] }, "play": false }
```

`expect` is the version the client last saw. The operations are listed in
[SHUFFLE](SHUFFLE.md#the-two-layer-queue).

| Answer | Meaning |
|---|---|
| 200 | the new queue: `version`, `entries` (`id`, `track`), `current`, `repeat`, `position_ms`, `state` |
| 409 | somebody edited first. The body has the current `queue`: apply what the user meant to it and send again |
| 422 | the operation doesn't fit the queue, or `tracks` names ids that don't exist |
| 403 | the credential lacks the scope |

`entries` and `current` are the queue as one list. `state` is the whole document with both layers.

- **Entry ids** are unique and never used again, so an old "remove entry 7" can't hit another entry.
- **The version** grows by one with every successful edit. A failed edit changes nothing.
- **`play: true`** edits the queue and makes the playing device start the current entry, in one request. An edit that
  waited long to be sent loses its `play`, so nothing starts hours later. If the player is reconnecting, it is told
  when it is back, unless another song or device took over.

**Earlier queues.** `GET /api/queue/past` lists the last 20 queues, one for each album, playlist or artist, without
queues of a single song. `GET /api/queue/past/{id}` gives `source`, `tracks` and `start`, ready for `play_context`.
The apps have them in the queue's own menu, out of the way.

**Keep playing.** With the user setting `keep_playing`, the queue goes on as a [radio](RADIO.md) around its last songs when
the last one starts and repeat is off. None of its songs was in the queue already.

## The live session

Every open `/api/events` socket joins the session of its user and receives `welcome`, `devices` and `player` at once.
Watching needs the `library` scope; sending needs `playlists`.

### Messages from a client

```json
{"type":"announce","name":"desk","can_play":true,"instance":"…"}
{"type":"claim","position_ms":0,"entry":4,"speed":100}
{"type":"ack","epoch":8}
{"type":"state","epoch":8,"playing":true,"position_ms":61000,"entry":4,"volume":70,"speed":100}
{"type":"could_not_play","epoch":8,"why":"no such file"}
{"type":"trouble","what":"the next song came late"}
{"type":"command","target":null,"command":{"kind":"pause"}}
{"type":"transfer","to":7,"play":true,"position_ms":61000}
```

| Message | Meaning |
|---|---|
| `announce` | appear in the device list. `instance` is an id the client makes when it starts |
| `claim` | the user pressed play on this device |
| `ack` | the answer to a `start` |
| `state` | what the player does: at every change, and at least every 10 s |
| `could_not_play` | it is this device's turn, and nothing sounds |
| `trouble` | a line for the server's log; it changes nothing |
| `command` | an order for a device; `target: null` means the one that plays |
| `transfer` | move playback to another device |

Orders are `play`, `pause`, `seek` (`position_ms`, `entry`), `next`, `previous`, `volume` (`percent`) and `play_entry`
(`entry`). `play_entry` plays the queue's current entry from its start; a player whose queue has another one reads it
again. A `seek` names the entry it was meant for, so it does nothing if the song changed meanwhile.

`speed` is in percent of the recording. A client that doesn't send it plays at 100.

### Messages from the server

```json
{"type":"welcome","endpoint":7}
{"type":"devices","endpoints":[{"id":7,"name":"desk","can_play":true,"presence":"online"}]}
{"type":"player","active":7,"moving_to":null,"epoch":8,"playing":true,"position_ms":61000,"at":0,"entry":4,"volume":70,"speed":100}
{"type":"command","from":3,"command":{"kind":"start","epoch":9,"position_ms":61000,"play":true}}
{"type":"queue","queue":{"version":12}}
{"type":"failed","failure":{"kind":"no_answer","device":"Phone"}}
{"type":"error","message":"…"}
```

| Message | Meaning |
|---|---|
| `player` | the state of playback. The position is as of sending; a client runs it on from arrival |
| `command` | an order for this device. `start` and `stop` come only from the server |
| `queue` | the queue after an edit, when it has 500 entries or fewer; a longer one is read with `GET /api/queue`. Needs `playlists` |
| `failed` | `no_answer`, `player_lost` or `could_not_play`, with the device's name |
| `apps` | what the user's apps of other APIs play ([below](#apps-of-other-apis)) |
| `streams` | how the loading of the user's streamed songs goes ([DISCOVERY](DISCOVERY.md) §7) |
| `error` | a refused message; the socket stays open |

The same socket carries the sync log ([SYNC](SYNC.md)).

### The session

```text
Idle ──claim──► Active{who, epoch} ──transfer──► Handing{from, to, epoch, deadline}
                     ▲                               │ `to` sounds: `from` gets `stop`
                     └───────────────────────────────┘ no ack or sound in time: `from` goes on, in a new turn
```

- **A turn has a number, the epoch**, which only grows, also across restarts. `start`, `stop`, `ack` and `state` carry
  it, and one from an older turn is ignored. A late report can't undo a newer handoff.
- **A claim takes effect at once**, because the user is at that device. The old player gets `stop`.
- **A transfer asks first.** Music that plays goes on where it is until the new device sounds: its first `state` with
  `playing: true`. Until then `active` is the old player and `moving_to` names the new one. A song that takes seconds to
  load leaves no silence. Without an answer or without sound in time nothing moves, and the devices get `failed`.
- **The buttons are for the music where it goes.** A pause, a skip or another song meanwhile makes the new device the
  player at once, and it gets the command. `playing` is then false until it sounds.
- **Without sound the music goes back** to the device it came from, if that one had stopped already. This happens
  once, so playback never goes to and fro.
- **A device is its `instance`, not its socket.** When a connection breaks, the device shows as `reconnecting` and stays
  the player for a while. A client that closes its socket has left.
- **An app that died and starts again is a new `instance`.** What was lost under the same sign-in and name is then dropped
  at once, or the app would see its former self play.
- **No message is skipped.** A client that reads too slowly is disconnected and starts again from the full state.

### Limits

| What | Limit |
|---|---|
| Answer to a transfer | 5 s |
| First sound of a new player | 30 s |
| A broken connection stays the player | 15 s |
| A paused player is let go | after 10 minutes |
| Ping; a silent socket is closed | every 10 s; after 25 s |
| Messages waiting for a client | 256 |
| Message size | 64 KiB |
| Device name; reason of a failure | 64; 600 characters |
| The credential is checked again | every 60 s |

| Close code | Meaning |
|---|---|
| 4000 | a new connection of the same device took this one's place |
| 4401 | the credential is no longer valid |

### What a client keeps

A client keeps its **seat**: *remote*, *claiming* (play was pressed, and the server hasn't confirmed it) or *player* in a
turn.

- A device that was cut off and still sounds says so when it is back. The server makes it the player again or tells it to
  stop.
- A `start` or `stop` sent before the server heard the claim is ignored, because the user's press is newer.
- What the user asked for shows at once: a pause, skip, seek, volume or picked song. It stays until the player agrees or
  says something else, for 3 s at most.
- A lost connection is tried again after 1 s, then less often, up to every 30 s.

The rules exist twice: in `connect/seat.rs` of client-core and in `web/src/lib/player/seat.ts`. Both must give the answers
in `crates/chorus-client-core/tests/connect-examples.json`. Change a rule there first.

<a id="apps-of-other-apis-2026-12-22-g-461"></a>
## Apps of other APIs

An app that uses the Subsonic or Jellyfin API plays a queue of its own. It is not a device of the session: it never
becomes the player. chorus keeps what it reports in memory.

- **Shown:** `{"type": "apps"}` lists the user's apps with the song, playing or paused, and the position. A Subsonic app
  tells only the song. An entry goes when the app stops, 90 s after its song should have ended, or after 10 minutes when
  it is paused or the length is unknown.
- **Controlled:** `POST /api/apps/{device}/command` takes the same orders as above, except `play_entry`. The app must have
  announced that it takes orders and must hold its socket open ([JELLYFIN](JELLYFIN.md)). `steers` and `loud` say whether
  it takes orders and volume.
- **Queue to the app:** `POST /api/apps/{device}/hand` gives a connected app that takes orders the song that plays and
  those after it, 100 at most, and pauses the chorus device. Once the app says that it plays the first song, it is told
  the place in it. `ready` in `apps` lists the connected apps that play nothing.
- **Queue from the app:** `POST /api/apps/{device}/take` answers the app's queue and its place, and pauses the app. The
  client plays that queue. `offers` says that the app told its queue. When another chorus device is the player, it begins
  the song at its start.
- A Subsonic app has its own calls for this: `getPlayQueue` and `savePlayQueue` read and write the chorus queue.

`GET /api/listens/now` gives the same songs for clients without the socket.

## In the code

| Part | Where |
|---|---|
| The queue and its edits | `chorus_domain::queue` |
| Storage and earlier queues | `chorus_store::queue`, `past_queue` |
| The session: a pure state machine, and what saves the position | `chorus_services::connect`, `connect/session.rs`, `connect/saver.rs` |
| Routes and the socket | `chorus_api::queue`, `chorus_api::sync` |
| Tests over real sockets | `crates/chorus-api/tests/it/connect.rs`, `crates/chorus-client-core/tests/it/connect.rs` |

## Limitations

- Moving the queue to and from a Jellyfin app follows Finamp's code and has not been tried with the app itself [G-461].
- The live session is in the memory of one server process. Two processes can't share a user's session.
