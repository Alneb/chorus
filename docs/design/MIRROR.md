# The client mirror and offline use

Every chorus app keeps a copy of the server's library and of your own data in a local SQLite database, the mirror. Lists
open at once, and you can browse, play kept music and make changes without the server. The first section is for users.
The rest is for developers of `chorus-client-core`.

The browser has no mirror: it reads the server.

## Using chorus offline

An app knows that it is offline as soon as the phone says there is no network, or a few seconds after the server stops
answering. It then says so and shows what it has. When the server is back, it sends what waited and updates itself.

| Works without the server | Needs the server |
|---|---|
| Browsing the whole library: albums, artists, songs, genres, composers, playlists | Discover, and searching the streaming services |
| Searching the library, also with typing mistakes | Listening history and statistics |
| Playing music that is kept on the device | Playing anything else |
| Loving, starring, rating and hiding | Correcting the library, and administration |
| Making a playlist, renaming it, adding, removing and moving songs | Deleting a playlist the server has, its folders, its members and a smart playlist's rules |
| Changing the queue | Controlling another device |
| Lyrics that were shown before or are kept | Looking up new lyrics |

What you change shows at once. The app sends it in the order you made it when the server is back. If the server refuses
a change, the app takes it back and says so.

### Keeping music on a device

- **You choose** albums, artists, playlists, songs or your loved songs to keep. They stay until you change your mind.
- **chorus chooses** the next songs of the queue and what you played lately, within a limit (2 GB by default). You can
  change the limit or turn this off. The songs played longest ago make room for new ones.
- **Kept music is Opus,** at 192 kbit/s by default; 128 and 64 are the other choices.
- **Downloads use any network** and go on until they are done, also after a restart.
- **Kept files belong to the recording.** A song that is on a single and on an album is downloaded once and plays from
  both.

The Kotlin app has a Downloads screen and a filter, "On this phone". The desktop app has the page "On this device",
which takes the home page's place while the server is away. Both show what is kept, what is still to come and what
failed.

## Documents

The mirror stores what the API returns: each answer is one JSON document, a row of `doc(kind, id, body, sort, snap)`.

| Kind | Document |
|---|---|
| `group`, `edition`, `recording`, `artist` | the page of an album, one of its editions, a song, an artist |
| `copies` | the files and streams of a song |
| `playlist`, `playlists` | one playlist with its entries, and the list of all |
| `likes`, `stars`, `ratings`, `exclusions` | your marks, each list as one document |
| `queue`, `settings`, `copy_rules` | the queue, your settings and your rules for which copy plays |

- **One mirror per server and user.** An answer that depends on who asks is stored as that user sees it.
- **Every client has its person's full catalogue** ([SYNC](SYNC.md) says what that is with several libraries). What you keep on a device decides only which music is stored.
- **URLs are stored without their signature.** Signatures expire. A client asks for a fresh URL when it plays, and a
  cover is found by the unsigned one.
- **An upgrade copies only what it must.** The mirror remembers the shape of each kind, and fetches again only the kinds
  whose shape changed.

### References

A document shows other things: a playlist holds the titles of its songs. `doc_ref` records every id a document
mentions. When a song changes, the client fetches every document with a reference to it.

**Why:** the server says only what changed, and needn't know which pages show it.

When two entries were merged, `doc_moved` leads from the old id to the one that stayed.

### Other tables

| Table | Holds |
|---|---|
| `sync_state` | the cursor of the last sync, the server's id, the document shapes |
| `doc_search`, `doc_search_words` | the full-text index and its words |
| `edition_track` | which edition a song is on, kept by triggers on `doc` |
| `genre_index` | which songs have which genre; asked once a day, or an hour after a change |
| `write_outbox`, `play_outbox`, `queue_pending` | what waits to be sent: changes, plays, edits of the queue |
| `write_outbox_refused`, `play_outbox_refused` | what the server refused, with the reason |

## Bootstrap

A new device copies the library through the snapshot routes:

`GET /api/sync/snapshot/{kind}?after=<key>&limit=<n>` → `{ items, next, total }`

| Point | Value |
|---|---|
| Kinds, in this order | `release-groups`, `releases`, `artists`, `recordings`, `recording-copies` |
| Page size | 100 by default, 500 at most; the client asks for 500 |
| `total` | how many there are, on the first page only |

- An item is built by the same code as the detail route, so the two can't differ.
- The client notes the newest change before it starts, and replays what came after it at the end.
- Entries the snapshot didn't see are removed at its end.
- Playlists and marks have no snapshot route. The client fetches them as usual.

### First sync

Albums and editions come first, because a library list needs nothing else. The client publishes its progress for each
kind (`SnapshotProgress`), and a UI reloads the library after each finished kind. The first albums therefore appear
while the rest is still being copied. `SyncView::synced()` tells that the first sync is done.

A snapshot page costs the server the same few statements at any size, and a test in `chorus-api` holds it to that
(`snapshot_queries.rs`). The client writes each page in one transaction while it fetches the next.

A second start opens the library from the kept mirror and only fetches what changed.

After that a UI reads the library again only when a pass changed something it shows (`PassReport::library`). The queue
alone isn't that: it changes with every song, and the player has it already.

## Changes

After the snapshot the client follows the change feed ([SYNC](SYNC.md)). Each kind of change has an action, in one
exhaustive `match`.

| Change | Fetched again |
|---|---|
| `Artist` | the artist, and every document that shows it |
| `Release` | the edition, its album, and every document that shows it |
| `Recording`, `Assets` | the song, its copies, and every document that shows it |
| `Playlist` | the playlist and the list of playlists |
| `Like`, `AlbumStar`, `ArtistStar`, `Rating`, `Exclusion` | that list |
| `Queue`, `Settings` | that document; changing whether hidden songs show compares the whole copy ([below](#looking-itself-over)) |
| `CopyPin` | the copies of that song |
| `CopyRules` | the rules and every list of copies |
| `Alerts` | nothing; the client is told, and asks |
| `Device`, `Listen`, `Request` | nothing; these are online only |

A 404 deletes the document. The limits and retries are in [CLIENT-CORE](CLIENT-CORE.md#sync-engine).

### Looking itself over

A change says what was edited, and not every page that reads otherwise because of it: after merges and undone merges
a page here could stay wrong. Once a day the client therefore compares every catalogue document with the server's
by the sum of its content (`GET /api/sync/sums/{kind}`, [SYNC](SYNC.md#comparing-a-kept-copy)), and fetches again
only those that differ, are missing, or are gone. The person's own lists are fetched with them.

- Comparing runs beside the passes. The wrong documents are replaced between two passes, so an older page never
  replaces a newer one.
- A kind is compared only when the server and the app know the same fields. After an upgrade of one side it waits for
  the other.
- **Far behind** (more than 2,000 changes) the client compares at once instead of reading the changes one by one: a
  busy server writes tens of thousands a day, most of them about the same few pages. It copies the library anew only
  when the server can't compare. The library stays readable meanwhile.
- A kind whose fields are new, or of which more than 2,000 documents differ, is copied in bulk in place; the others
  aren't touched.
- 10,000 songs are about 1 MB of sums in all. `sync/sums.rs` has the code.

## Reads

`trait Reads` has one method for each read the mirror can answer, and returns the server's own type. `Api` implements it
over the network and `Mirror` from the database. A client uses it through `Client`:

| Method of `Client` | Does |
|---|---|
| `reads()` | reads from the mirror |
| `api()` | calls that need the server |
| `write(op)` | makes a change that also works offline |
| `sync()` | sends what waits, then fetches what changed |
| `freshness()` | when the last sync ended, whether it was complete, and how many changes wait or were refused |

`reads::answer` maps a request's path to these methods, for the app that shows the web interface.

### Flat pages

The routes for plain lists (`/api/library/tracks`, `albums`, `artists` and their single items) aren't stored. `flat.rs`
puts their answers together from the documents, and also those for genres, composers and the search page. They say a
little less than the server's: no loudness, and URLs without a signature.

### Search

The index covers titles, artist names and aliases, and ignores accents. Every word of a query must match, as the
beginning of a word, and a match in the title counts most. When nothing matches, known words a letter or two away are
tried. The server ranks differently ([SEARCH](SEARCH.md)); clients prefer its answer when it is there.

## Writes

A change that is safe to send twice goes through the outbox. These are the operations of `writes::Op`:

| Operation | Changes |
|---|---|
| `Like`, `Star`, `Rate`, `Exclude` | a mark; setting it to nothing removes it |
| `AddEntries`, `RemoveEntries`, `MoveEntries` | the songs of a playlist |
| `CreatePlaylist`, `RenamePlaylist` | a playlist |

- **Shown at once.** The change is applied to the mirror in the transaction that queues it. It is applied again after
  each page of a sync, so a fetched document never hides a change that wasn't sent.
- **Ids are made on the device** for new playlists and entries, and the server keeps them.
- **Sent in order,** by one sender at a time. A sync sends the outbox before it fetches.
- **What the server took lately** is kept in memory (`writes::Sent`) and applied once more over any answer that was asked for before: a page of changes takes seconds to read, and what it holds of a playlist or the hearts is older than what was done meanwhile.
- **A playlist just changed** is read from the server at once (`Client::write_and_see`): the log would tell of it only after all that changed before.
- **Refused changes** go to `write_outbox_refused` with the reason, and what they touched is fetched again. The person hears of each once (`Writes::why_refused` with the press, `Writes::untold` after a sync).
- **An error of the server (500)** holds back the later changes about the same thing; the others go on. After three such
  errors in a row all wait, because the server itself seems broken. A change that failed five times over at least a day
  is set aside like a refused one.
- **A playlist the server never had** is deleted on the device alone, with everything that waits for it.

Other changes go straight to the server and fail at once when it isn't there.

### A server at a new address

The mirror remembers the server's own id. When you sign in to the same server at another address, the client finds the
old mirror by that id and moves it, with everything that wasn't sent (`mirror/moved.rs`).

## The parity test

`crates/chorus-client-core/tests/it/parity.rs` holds the mirror to the server's answers. It fills a server, syncs a
mirror, changes the server, syncs again, and compares both for every id, with the signatures of URLs removed.

- Every read of the OpenAPI document must be in `MIRRORED` or in `ONLINE_ONLY` with a reason. A new route fails the test
  until it is in one of them.
- Every kind of change must occur in the test.
- Search is compared only by what it finds, because its ranking differs on purpose.

`parity_random.rs` does the same with random edits. Run it by hand; `PARITY_SEED` repeats a run.

## Limitations

- After rare edits, such as undoing an old merge, a page can differ from the server's for up to a day, until the mirror
  looks itself over.
