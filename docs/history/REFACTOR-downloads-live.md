# Refactor: downloads and loading streams pushed live; a copy's origin says who set it

Three reviews on 2026-12-15 found the downloads page and the player's loading words polling without end, states that never cleared, and free Bandcamp downloads filed as purchases. The owner asked for a better design over patches: **the server pushes over the event socket it already has**, and **an origin carries who set it**, so that a weaker source never overwrites a stronger one. Built in session 020.

## Prior art
Read for the idea; no code copied.
- **Lidarr** (GPL-3.0), `Lidarr.Api.V1/Queue/QueueController.cs`: handles its internal `QueueUpdatedEvent` and `PendingReleasesUpdatedEvent` by broadcasting `ModelAction.Sync` over SignalR: "the queue changed, read it again", not the rows. Taken for the list (`changed`).
- **Navidrome** (GPL-3.0), `server/events/`: server-sent events; `RefreshResource` names what to refetch and `ScanStatus` carries progress itself; an event goes only to the clients of the user it concerns, some only to administrators; one queued message a client, more are dropped. Taken: the split between "read it again" and progress sent whole, and the choice per user. Not taken: dropping. A dropped last message is the stuck state the review found; here each socket compares the current state with what it last told.
- **beets** (MIT): its configuration reference has no setting that protects a value edited by hand, nor one that records where a file came from. Nothing to take for origins. The ranking here follows chorus's own locks on edited fields ([MANUAL-EDITS](../design/MANUAL-EDITS.md)).

## Push
Two messages on `GET /api/events` ([SYNC](../design/SYNC.md)); `chorus-api/src/feeds.rs` makes them.

| Message | To | Says |
|---|---|---|
| `downloads` `{now, changed}` | who may read `GET /api/downloads` (curate) | the download being made (step, bytes, `elapsed_ms`), and whether the list changed and should be read again |
| `streams` `{items}` | the listener only, administrators included | all of the user's streams that are loading or just failed; an empty list says they ended |

- **Sources.** The store signals when a commit touched the `download` table (`WriteTx::touch_downloads`), so every writer is covered, a love that downloads included. The download board and the stream board signal their own steps.
- **State, not events.** A socket keeps what it last told and sends what differs: at most every 500 ms, with a running download's bytes once a second. A new socket is told whatever is moving. A missed signal can't leave a wrong state, because the next look compares everything.
- **`elapsed_ms`**, not only `started_at`: the browser's clock and the server's can differ.
- **`GET /api/streams`** stays for clients without a socket and for one question after an audio error. It answers the caller's own streams; an administrator sees everyone's, their own first.
- **A stream is on the board while something holds its `Watch`**: dropping it (the client left, a 416, an error) takes it off. Failures stay 120 s. A local transcode is never on it.

## A download's life
- **The folder** is canonicalised and each folder on the way is checked, so a link can't lead out of the library; a hidden folder or name is refused or made visible, because the scanner skips hidden ones. The API and `chorusd admin` use the same check.
- **Same names** are numbered (`Intro (2).opus`).
- **Cancelled while it is being filed:** the move finishes, finds its row gone and removes the file it made. A `filed` row can't be removed, as its file would be scanned as another song.
- **A filed file that vanished** makes the row `failed`, with the reason.
- **The file is found again** by library directory and path inside it, as the scanner names files, not by comparing absolute paths.

<a id="origin"></a>
## Origin
`copy.origin_by` (migration 0010), weakest first:

| `origin_by` | Set by | Replaced by |
|---|---|---|
| `scan` | the folder's name, read at every scan | anything |
| `download` | chorus's own download record: `download`, and the service it streamed from | another download record, the owner |
| `owner` | `PATCH /api/library/copies/{id}` `{provenance, service}` | the owner, or undo |

- `OriginBy::yields_to` is the one rule. The scan and `download_done` both ask it.
- One field edited makes the whole origin the owner's: a service next to a provenance from someone else would describe no real event.
- Streams saved from Bandcamp go to `Bandcamp Streams/`: `Bandcamp/` is where purchases are.
- `download_done` records a change, so clients that hold the copy fetch it again.

## The client's sync
[CLIENT-CORE](../design/CLIENT-CORE.md) §Sync: one full copy an hour for being far behind, then paging; `Retry-After`, jitter, and about a minute of tries.

## Open
- ~~The number of discs is not known when a download is named, so disc 1 of a two-disc album gets no disc number~~ Fixed: the edition's discs in the library are counted [G-423]. A song downloaded before chorus knows of a second disc still gets none.
- The TUI ignores the two messages [G-420, G-421]. The app shows them: its page is the web's, and the core hands it every push.
