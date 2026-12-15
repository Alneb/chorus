# Curation API (A6): reviews, the journal, merges, scans, stats, jobs

The curation routes of the native API (`/api/…`), built in session 007 over what the store and
services already did. Plan and scopes: [API-SURFACE.md](API-SURFACE.md). Identity, merges and
the journal underneath: [IDENTITY.md](IDENTITY.md), [STORE.md](STORE.md).

## Routes

| Method | Path | Scope | What |
|---|---|---|---|
| GET | `/api/reviews?kind&state&limit&offset` | `curate` | the inbox: open first, then oldest first; each item with evidence, confidence, scorer, both sides as they are today, `decidable`; the page carries `total` and `open` |
| GET | `/api/reviews/{id}` | `curate` | one item |
| POST | `/api/reviews/{id}` `{verdict: accept\|reject}` | `curate` | accept = merge as the caller; reject = keep apart for good |
| POST | `/api/reviews/batch` `{decisions: [{id, verdict}]}` | `curate` | one transaction: all decided, or (on the first refusal) none |
| GET | `/api/history?actor&kind&entity&before&limit` | `curate` | the journal, newest first, keyset-paged (`next` = the `before` of the next page) |
| GET | `/api/library/{kind}/{id}/history` | `curate` | every event that touched one entity, under any uuid it was known by |
| POST | `/api/history/{id}/undo` | `curate` | undo a merge; answers the `split` event that records it |
| POST | `/api/merges` `{from, into}` | `curate` | merge two recordings, releases or release groups by hand (201 + the event) |
| POST | `/api/admin/scans` | `curate` | start a scan of the library root in the background (202; 409 while one runs) |
| GET | `/api/admin/scans` | `curate` | the running scan's progress and the last scan's report (+ this process's last identify summary) |
| GET | `/api/library/stats` | `library` | what `chorusd stats` prints: artists, releases, recordings, files, files per codec |
| GET | `/api/admin/jobs` | `admin` | read-only background jobs: MusicBrainz lookup cache counts, deliveries per account/sink/queue/state, the scan |
| PUT | `/api/admin/users/{name}/curate` `{curator: bool}` | `admin` | grant or revoke a user's `curate` |

`/api/me` gained `curate: bool` so clients know whether to show curation screens.

**`/api/events` pushes (curators only):** `{"type":"reviews","open":N}` on connect and whenever
the open count changes (re-checked after every store commit and on every ping, because rejecting
a pair commits no library change and so wakes no sequence), and `{"type":"scan","progress":…}`
for every stage/batch of a running scan, `null` when it ends. The playback link in client-core
ignores both (they are for curation screens).

Every operation has an explicit, unique `operation_id` (main's `operation_ids_are_unique` test).
Client-core has one typed method per route (`crates/chorus-client-core/src/api.rs`); the web
client is regenerated (`web/src/lib/api/schema.ts`).

## Decisions and why

### Who curates (the grant)
The owner decided (session 006, `docs/memory/decisions_owner.md`): admins curate, and an admin
can grant `curate` to another user. Before this step every first-party session and every app
device carried `curate` whatever the user, so a non-admin could merge. Now:

- `user.curator` (new column, `0001_schema.sql` edited in place per the pre-deploy policy).
- `UserRow::curates() = is_admin || curator`.
- `Principal::allows(scope)` = the credential *carries* the scope **and** the user holds the role:
  `admin` needs `is_admin`, `curate` needs `curates()`. A paired device keeps `curate` in its
  stored scope list, but it only works while its user curates, so revoking takes effect at once
  without touching devices. (This also tightened `admin` on devices: before, a device whose
  scope list said `admin` was trusted on that alone. No admin routes existed yet, so nothing
  relied on it.)
- The route takes the user's **name**, not an id: users have no public uuid yet, and names are
  unique. When the accounts work gives users uuids, this path should switch (question below).

### Reviews
- Review items had no public id; the routes may only expose uuids, so `review_item.uuid`
  (UUIDv7) was added and `identify.rs` fills it where it opens items. `ReviewUid`/`Review`
  joined the domain ids so `Found<Review>` works like every other path id.
- **Sides are shown as they are today**, not as they were when the item opened: each subject
  uuid is resolved through redirects to its live holder, then titled (primary alias), credited,
  dated and counted. A side that no longer exists is `now: null`; an item whose kind the store
  can't decide yet (`group_editions`, `merge_artists`, `split_credit`, `link_listen`, `tag_write`) lists with `decidable: false` and is refused (400) on decide.
- **`match_mb` is decided like the others** (2026-12-15): the item carries the proposed records
  (`candidates`: title, artist, date, songs, picture, page); accept links the first (an event that can be undone),
  reject refuses them all (no event, like every reject: it can't be undone) [G-441]. Another candidate is chosen with
  `POST /api/metadata/release/{id}/links`.
- **Batch = one write transaction.** Every id is resolved first (an unknown id 404s before
  anything is written), then each decision runs in the same `WriteTx`; the first refusal returns
  400 and the transaction is dropped, so nothing is decided. Tested.

### The journal and undo
- Only `merge` and `split` events are ever written today, so the journal is those. Payload ids
  are internal; the read side turns each back into the uuid it was known by: the live row's, else
  its redirect's old uuid (merged away), else its retired uuid (deleted).
- **Entity history** finds every internal id the uuid ever named (live, redirected, retired) and
  lists the merges into or out of them plus the splits that undid those. A merged-away uuid keeps
  its own history: this route deliberately does not redirect.
- **Undo of library events needs `curate`.** A person's own marks (likes, stars, ratings,
  exclusions) have had their own journal and undo since session 008 (`/api/me/journal`,
  [MANUAL-EDITS.md](MANUAL-EDITS.md)), and a playlist's entry edits their own history since
  session 010.
- Store changes (approved by the lead): an already-undone event and an event with nothing to undo
  (a split) are now `Refused` (400) rather than `Corrupt` (500); an unknown id is `NotFound`; and
  undoing a merge whose survivor was merged away since is refused with the later event's uuid
  ("undo that first"). Without that check the reverse steps would move rows that now live
  elsewhere. Refusal texts carry uuids only, never internal ids.
- `Actor::parse` and `Actor::kind` read `event.actor` back for the actor filter
  (`scan`, `auto`, `user`, `provider`).

### Manual merges
`POST /api/merges` takes two typed references (`{"recording": uuid}` etc.), resolves each to its
live row (so a merged-away uuid merges its survivor), refuses different kinds and "already one",
and records the caller as actor with `Evidence::User`, confidence 1. Artists merge too (session
008; see [MANUAL-EDITS.md](MANUAL-EDITS.md#artist-merge-built-session-008) for credits and MBIDs).

### Scans
`chorusd scan` and the `--scan` start-up already ran `Scanner::scan()` then relinked unlinked
listens. That pair moved into `chorus_services::scans::scan_and_relink` (the CLI now calls it),
and a new `Scans` handle wraps it for the server:

- one scan at a time (`start()` returns `AlreadyRunning` → 409), spawned on the runtime so the
  request returns 202 at once;
- progress through a `tokio::sync::watch` channel: the scanner got an optional progress hook,
  called at each stage and batch (and `scan()` was split to stay under 100 lines);
- the last identify summary is kept in memory (this process only; the `scan` table has no column
  for it and adding one wasn't needed yet).

`ApiState` gained `scans: Scans`. Only one library root exists, so `POST` takes no body; "one
root or all" arrives with multiple roots.

#### Watching the files
The server also watches the enabled library directories (`chorus-server::watcher`; owner,
2026-12-14), so a download, a copy or a reorganisation is scanned without a restart or a click
[G-253]. Fixed after two reviews (2026-12-14 and 2026-12-15):

- **What counts.** A file a scan reads (audio, a lyrics sidecar, a playlist file: one enum,
  `chorus_domain::library_file::LibraryFile`, which the scanner's walk uses too) once it is *closed after writing*,
  moved in or removed; any directory created, moved or removed, whatever its name (a folder named
  "Vol. 2", "St. Anger" or "R.E.M." was dropped before, its name read as an extension; inotify sends
  one event for a whole tree moved in); a moved-away entry, which nothing can look at any more; an
  overflowed kernel queue (below). A file being created
  or growing (`Modify(Data)`) never counts, so a slow copy is read once it is complete instead of
  every 30 s half-written. Cover images don't count: covers are looked up on disk when asked for,
  never indexed. Tools' hidden entries (`.stfolder`, `.tuna-incoming`) and chorus's own playlist
  folder (`Places::playlists()`, which the mirror writes and the playlist import skips) never count.
  Links are not followed (`with_follow_symlinks(false)`), as the scan doesn't follow them; a library
  directory that is *itself* a link works, for the watcher and the scan.
- **Lost events (an overflow).** inotify's queue holds 16,384 events by default; past that the kernel
  drops them and says only that it did. notify adds the watch for a new folder when it sees the
  folder's event, so a folder created meanwhile has none, and changes in it would never be seen
  again. inotify(7) advises to start over, and so the directory is *watched afresh* (next point), then
  scanned. In that order: whatever lands in between is either seen by the new watch or found by
  the scan.
- **One flag, not a queue.** notify's thread sets a `dirty` flag and wakes the loop; nothing grows
  with the number of events. A burst ends after 3 s without a change, or 30 s after it began.
- **Scans never overlap.** The watcher starts one scan and waits for it to end; a scan already
  running (a person's, a download's) is waited out first. A change during a scan sets the flag
  again, so exactly one more scan follows. A scan that panics gives its slot back
  (`scans::Slot`), so nothing waits on it forever.
- **The watched set follows the store and the disk.** Every minute and after every scan, the enabled
  directories are compared with the watched ones, each kept as the device, inode and **mount** it was
  watched as. A directory removed and made again has another inode. A disk unmounted and mounted again
  keeps both device and inode while every watch on it has died, and notify reports no unmount, so only
  the mount's id tells; a remount inside one minute is caught too. Either way it is watched afresh, and
  a scan follows when it holds files. A watched directory that is itself moved or removed
  (`DELETE_SELF`/`MOVE_SELF`) is re-checked at once. The stat calls and the recursive watch (one
  inotify watch per folder) run on the blocking pool.
- **Watched afresh means a new watcher.** Each library directory has its own notify watcher (one
  inotify instance; the usual limit is 128 per user). Starting over drops the old instance whole, so
  no stale watch is left, and the other directories keep theirs. Removing the old watches one by one
  instead makes the kernel send an event for each, which could overflow the queue again.
- **A failed look concludes nothing.** Only "not there" or "not a directory" drops a watch. Any other
  error (a permission, a network share's hiccup) keeps it; before, one such error dropped the watch and
  the next check ran a full scan.
- **Stopping never hangs, and ends the scan.** Every wait (the quiet window, a running scan) also waits
  for the stop signal, and `Watcher::stop` gives up after 10 s. The server then stops the running scan,
  whoever started it (`Scans::stop`, at most 8 s): the walk stops at the next entry, the readers at the
  next file, and the stages between batches. A stopped scan keeps the batches it committed, is recorded
  as failed ("the scan was stopped") and **marks nothing missing**, since it saw only some of the
  files. The next scan skips what was already read. Merging recordings at the end can't be interrupted;
  past the 8 s the process exits and the database rolls the open transaction back.
- **Network file systems** (NFS, SMB/CIFS) send no events for changes made on another machine;
  there, only the start-up scan and the ones a person asks for see them until a scan schedule
  exists [G-092].

What it still misses:

- **An empty mount point.** A scan of a library directory whose disk is not mounted finds nothing and
  marks its files missing. The fix (skip it while the index has files there) changes what a scan
  concludes, so it needs the owner's yes [G-410].
- **A long copy.** The 30 s cap scans in the middle of it [G-430].
- **A disk mounted inside a library directory.** Only the library directory's own mount is compared
  [G-431].
- **Kernels before 6.8** have no mount id that is never reused (`STATX_MNT_ID_UNIQUE`). They give the
  older id, which the next mount may get again, so a remount inside one minute can still be missed
  there. Before 5.8 there is none, and only the device and inode are compared.

**What the first fix claimed.** The message of commit 085b03f5 lists six things its code did not do.
Where each stands since 2026-12-15:

| Claimed | Now |
|---|---|
| one shared extension list in `chorus-domain` | built: `LibraryFile` |
| symlinked library folders are resolved | no code was needed: notify, the walk and the look all follow a link given as the directory. A test holds it |
| a rescan after a remount | built for the watcher (the mount id); the empty mount point is open [G-410] |
| a re-sync after lost events | built (watched afresh, then scanned) |
| stopping asks a running scan to stop | built (`Scans::stop`) |
| scans run in `spawn_blocking` | no change, on purpose: the walk and the file reads already did. The rest of a scan waits on the database, which is async work and would gain nothing on a blocking thread |

`--watch false` (`CHORUS_WATCH=false`) leaves only the start-up scan and the ones a person asks for.
Tests (`watcher.rs`): which events count, by kind and entry, with folder names that look like
extensions; a burst of five files is one scan, and a file written during a person's scan gets
exactly one more; stopping during a ten-minute quiet window returns at once (the test now waits until the
burst is settling: before, it could pass without any burst); a directory removed and made again is
watched afresh, and so is the same disk on another mount; an overflow gives a missed folder its watch
back; a linked library directory is watched and scanned. The mount test injects the look, since a test
can't mount a disk; another checks that the kernel really names a mount. `scans.rs`: a panicking scan
frees the slot (through the function every scan starts with: the old test rebuilt that code by hand);
stopping ends the running scan; a stopped scan marks nothing missing.

### Jobs
There is no general job table. `GET /api/admin/jobs` shows what exists: the MusicBrainz lookup
cache (`mb_lookup`: matched, waiting, due now), deliveries per account (`outbox` listens and
`sink_job` likes/deletions, per sink and state), and the scan's progress. Admin-only because it
lists every account.

## Prior art (design only, no code copied)
- **Subsonic/OpenSubsonic `startScan` / `getScanStatus`** (Navidrome implements both, GPL-3.0):
  start returns at once, status is polled (`scanning`, `count`). We keep that shape and add a
  push. Subsonic never exposes it here: curation is not in the adapter (owner decision).
- **Jellyfin scheduled tasks** (GPL-2.0-only: inspiration only): `POST` to start a task, progress
  over the websocket. Same split here: `POST` + `/api/events`.
- **MusicBrainz edit history and merges**: per-entity history pages, merges keeping the old MBID
  as a redirect. Our entity history and "a merged-away uuid keeps resolving" follow that model.
- **beets** (MIT) `import` asks the user only when unsure: the quiet inbox idea (already in
  IDENTITY.md).
- **The library watcher:** Navidrome (GPL-3.0) watches its music folders and waits for them to be
  quiet (`Scanner.WatcherWait`) before a scan; chorus takes the quiet window and
  skipping hidden entries. Jellyfin's real-time monitoring (GPL-2.0-only: behaviour only) also
  waits for a delay before acting on a change. beets (MIT) has no watcher: its importer runs when a
  person runs it, which is chorus's `--watch false`. The events come from the
  [notify](https://github.com/notify-rs/notify) crate (CC0-1.0), inotify on Linux.

## Built since this was written
- **Artist merges, moving a track, credit rules (splitting or joining a credit), the default
  edition** and the rest of API-SURFACE's manual edits: session 008,
  [MANUAL-EDITS.md](MANUAL-EDITS.md). Splitting what the scanner joined: session 010.
- **Undoing per-user events:** the per-user journal (session 008).
- **Several library directories:** session 009
  ([REFACTOR-library-dirs.md](../REFACTOR-library-dirs.md)); a scan names its directory.

## Not built
- **Persisting the identify summary:** in memory only [G-003].
- **A general jobs table / cancel a scan** [G-004].
- **An unmounted disk's mount point** is a readable, empty directory, so a scan of it (the
  start-up one, or a person's) marks every file of that library directory missing until the disk
  is back and scanned again. The watcher never scans a directory that came back empty, but the scan
  itself should skip an empty directory while the index has files there (needs the owner's yes:
  emptying a folder on purpose would then need a scan of its own) [G-410].

## Questions for the owner
1. ~~`PUT /api/admin/users/{name}/curate` names the user by name.~~ **Answered: switched to user
   uuids** with the accounts routes (session 008).
2. ~~Should a user be able to undo their own per-user changes?~~ **Built** with the manual edits
   (session 008): the per-user journal.
3. The identify summary of the last scan: worth a column on `scan` so it survives a restart?
   (Default: no, until a screen wants it.)

## Tests
- Store (`journal.rs`): the journal names merges by uuid and follows their undo (filters, keyset
  paging, entity history from either side); undo refusals (already undone, a split, survivor
  merged away, unknown id) and undo in order; the inbox with both sides; job counts.
- API (`crates/chorus-api/tests/curation.rs`): a non-curator gets 403 on every curate route and
  an admin grants/revokes `curate` (non-admin 403 on admin routes); accepting a review merges and
  undo restores the state; a batch is all-or-nothing; merges by hand undo only in order; scans
  run in the background and report; stats; jobs.
- Client-core: the new methods' query strings.

_Written in session-007 — 2026-12-09._
_Updated in session-008 — 2026-12-10 (manual edits slice 1)._
_Updated in session-008 — 2026-12-10 (artist merge)._
_Updated in session-012 — 2026-12-10 (gap registry ids; stale "not built" items corrected)._
_Updated in [session-020](../memory/sessions/session-020-2026-12-14.md) — 2026-12-14 (the library watcher fixed after the review: events, overlap, remounts, stopping, prior art)._
_Updated in [session-020](../memory/sessions/session-020-2026-12-14.md) — 2026-12-15 (the watcher after its second review: lost events, remounts, stopping a scan, what the first fix claimed)._
_Updated in [session-020](../memory/sessions/session-020-2026-12-14.md) — 2026-12-15 (match questions)._
