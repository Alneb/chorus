# Sync

How a client keeps a copy of the library and of a person's own data up to date: a change log it pulls, and a WebSocket
that tells it when to pull. It is for client developers; the copy that chorus's own apps keep is described in
[Local copy and offline](MIRROR.md).

## What always holds

Every client keeps to these, and `tests/it/storm.rs` of `chorus-client-core` looks at them after every step while answers
are lost, late or overtaken, passes break off, and apps are killed.

1. **What a person did shows from that moment on,** until the server's state that includes it is here. A pass, a copy
   of everything or a restart in between changes nothing about it.
2. **No answer covers a newer one.** What was asked for first never replaces what was asked for after it, whichever comes
   last. This counts from asking, since nobody knows when the server read it.
3. **A write counts once,** however often it is sent. Sent again after its answer was lost, it doesn't undo what somebody
   did in between.
4. **After a quiet moment the copy is the server's.** What a client only supposes (a write the server took, one it
   refused) is noted in the copy itself, and stays noted until it was read from the server afterwards. No client relies
   on a change in the log for that: the server logs none when nothing changed there.
5. **Nothing is dropped unsaid.** A write is waiting, taken, or refused with the reason, and a person is told of the last.
6. **Broken off anywhere, it goes on.** Documents and the cursor that belongs to them are written in one transaction, and
   one document that can't be read holds up no other.
7. **One account's and one library's data never shows in another's.** A copy belongs to one server and one person, and
   another `sees` starts it afresh.

## The change log

Every write that changes synced data records a change in the same transaction. The log therefore never disagrees with the
data, and its order is the order of the commits.

A change is a notification, not a copy:

```json
{"seq": 41, "at": 1796728392422, "entity": "release", "id": "0190…", "op": "upsert"}
```

The client fetches again what it shows or stores. **Why:** a change can then never carry stale data, the log stays small,
and each client decides what it keeps.

| Entity | Whose | Scope needed to see it |
|---|---|---|
| `artist`, `release`, `recording`, `assets` (a song's files) | Everyone's | `library` |
| `device`, `settings`, `copy_pin`, `copy_rules`, `alerts` | One person's | `library` |
| `playlist`, `like`, `album_star`, `artist_star`, `rating`, `exclusion`, `queue` | One person's | `playlists` |
| `listen` | One person's | `scrobble` |
| `request` | One person's | `capture` |

A client skips an entity it does not know.

## Pull

`GET /api/sync?since=<cursor>&mark=<mark>&limit=<n>` needs the `library` scope. `limit` is 500 by default and 5,000 at
most. The answer holds the changes the caller may see, oldest first:

| Field | Meaning |
|---|---|
| `changes` | The changes after `since` |
| `cursor` | Where to ask from next. It also moves past changes the caller may not see |
| `mark` | Belongs to `cursor`; send both back. It tells this history from that of a restored backup |
| `more` | The page was full: ask again now |
| `reset` | The cursor cannot be continued: take a fresh snapshot |
| `latest` | The newest number in the log |
| `shapes` | A fingerprint of the form of each kind of document (below) |
| `server` | The server's own id, the same at every address it has |

### The first copy, and after a reset

1. Keep the `cursor` of the answer.
2. Fetch the snapshot.
3. Pull from that `cursor`.

Changes made during the snapshot are then replayed. That is harmless, because applying a change twice gives the same
result.

| Snapshot route | Content of `items` |
|---|---|
| `GET /api/sync/snapshot/artists` | Artist profiles |
| `GET /api/sync/snapshot/release-groups` | Albums with their editions |
| `GET /api/sync/snapshot/releases` | Editions with media and tracks |
| `GET /api/sync/snapshot/recordings` | Songs |
| `GET /api/sync/snapshot/recording-copies` | Songs' copies |

Each item is what the route of that one entity answers. `limit` is 100 by default and 500 at most. `after` takes the
`next` of the page before, which is absent on the last page. The first page also gives a `total` for a progress display.

### Comparing a kept copy

`GET /api/sync/sums/{kind}?after=&limit=` answers every document of one kind as `{id, sum}`, in the pages of the snapshot.
`kind` is `release-groups`, `releases`, `artists`, `recordings` or `recording-copies`. The sum is 32-bit FNV-1a over the
document's content: its fields in the order of their names, without those that are null, without the signatures of URLs, and
fractions to a thousandth (`chorus_wire::sync::sum`). A client whose document sums otherwise fetches it again. Compare only
while `shapes` says that both sides know the same fields.

### What an app keeps

`PUT /api/sync/kept` with `{tracks, albums, artists}`: everything the app keeps for listening without the server, each time
in place of what it said before. The apps send it when it changed, and once a day. The server doesn't delete a streamed song
that an app keeps ([DISCOVERY](DISCOVERY.md#songs-nobody-kept)).

### When a cursor is reset

| Reason | How it is noticed |
|---|---|
| **Compacted** | The changes after it were dropped. Changes older than 60 days are deleted each hour, but the newest 50,000 always stay |
| **Another history** | The cursor is newer than the log, or its `mark` does not fit: the database was restored or replaced |

### When only the form changed

`shapes` has a number for each kind: `albums`, `editions`, `artists`, `recordings`, `copies` and `own` (the person's
playlists, marks, queue and settings). A client stores the numbers it copied with. When one differs, because the server or
the client was upgraded, the client copies that kind again, in place, and goes on from its cursor.

`sees` stands for what this person and key may see. When it changes, only a fresh snapshot is right. Someone who becomes a
guest thereby gets an empty library on their devices at the next pull, and someone who becomes a member the shared one.

### A library of one's own

On a server with several libraries, a copy holds its person's: the snapshots have what is in their library and what they
reached elsewhere (loved, rated, played, followed or in a playlist of theirs). The feed still names every change, and says
`away` where the thing is none of theirs. The client then drops what it holds of it, and asks for nothing. Loving a song of
another library sends that song along.

Someone given another library gets another `sees`. A client that copies names itself with the header `x-chorus-keeps`:
a page of something it shouldn't hold is `404` for it, while a person who opens a link still sees the page.

A client that meets a document it cannot read keeps what it had, and copies the kind again once it is upgraded itself.

## Push

`GET /api/events` is a WebSocket that needs the `library` scope: a bearer key for apps, the cookie for a browser. A
browser session may open it only from the origin of `--public-url`.

| Message | Meaning |
|---|---|
| `{"type": "hello", "latest": 6919}` | Sent on connecting. A client that is behind pulls now |
| `{"type": "changed", "latest": 6921}` | Something the person may see was committed. Pull |
| `{"type": "alive"}` | To browsers only, every 10 s, because a page cannot see the socket's pings |
| `{"type": "error", …}` | A message from the client was refused |
| `streams` | The person's streams that are loading or have just failed |
| `apps` | The person's Jellyfin and Subsonic apps that play now |
| `reviews`, `scan`, `downloads` | To curators only ([Curation](API-CURATION.md#pushes-to-curators)) |
| `welcome`, `devices`, `player`, `command`, `queue`, `failed` | [Connect](CONNECT.md) |

- **No library data travels on the socket.** A missed push only delays the pull, so reconnecting is simple: connect, read
  `hello`, pull.
- **The client may send** Connect's messages, which need the `playlists` scope, up to 64 KiB each.
- **Privacy:** one person's activity never wakes another person's clients.

| Timing | Value |
|---|---|
| Wait after a commit, so that a burst makes one push | 200 ms |
| Between pushes while only songs' files change | 10 s |
| Ping | every 10 s |
| A client that stays silent is disconnected after | 25 s |
| A client that does not take a message is disconnected after | 10 s |
| Credentials are checked again | at every push, and at least every 60 s |

| Close code | Sent by | Meaning |
|---|---|---|
| `4401` | The server | The credentials are no longer valid: the device was revoked, the session ended, or a right was lost |
| `4000` | The client | It opens a new connection in place of this one, so it has not left |

## Changes that name nothing of their own

- A merge, and its undo, move people's likes, stars, ratings, exclusions, pins and copy rules to another row. Each person
  gets a change of their own for it.
- A change to a playlist folder is told as a `playlist` change with the nil UUID. Read the list of playlists again.
- An album whose track list changed is told as a `release` change, also when the album itself stayed the same.

## Rules for contributors

- A new kind of change is a variant of `chorus_domain::change::Change`. The compiler then asks whose it is
  (`visibility`), which scope may read it (`read_scope`) and what it is called (`entity`). Choose the narrowest scope that
  a client showing the data has.
- Never write to the `change` table outside `WriteTx::commit`. The cursor relies on numbers being in commit order.
- `latest` comes from SQLite's `AUTOINCREMENT` counter, not from the highest row, so it never goes back when old rows are
  deleted.

| Part | Where |
|---|---|
| The changes | `crates/chorus-domain/src/change.rs` |
| Reading and compacting the log | `crates/chorus-store/src/sync.rs` |
| Pull and push | `crates/chorus-api/src/sync.rs`, snapshots in `snapshot.rs` |
| The client's side | `crates/chorus-client-core`, and `web/src/lib/live.svelte.ts` for the web app |
