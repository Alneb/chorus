# API: curation

The routes that change the library for everybody: deciding what belongs together, merging, reading and undoing the
history, and scanning. It is for client developers and for administrators who want to know what a scan does by itself.

The rules behind the decisions are in [Identity](IDENTITY.md); editing single fields is in
[Manual edits](MANUAL-EDITS.md).

## Who curates

Administrators curate. An administrator can let another person do so too, with `PUT /api/admin/users/{user}/curate`. A
guest never curates.

A request needs both: a credential that carries the `curate` scope, and a person who may curate. A paired app keeps
`curate` in its list of scopes, but it works only while its person is a curator. Taking the right away therefore works at
once, without touching their devices. `GET /api/me` answers `curate`, so that a client knows whether to show the screens.

## Routes

All need the `curate` scope unless noted.

| Route | What it does |
|---|---|
| `GET /api/reviews?kind&state&limit&offset` | The questions, open ones first and then the oldest first, with `total` and `open` |
| `GET /api/reviews/{id}` | One question |
| `POST /api/reviews/{id}` | Answers it: `{"verdict": "accept"}` or `"reject"` |
| `POST /api/reviews/batch` | Answers several, all or none: `{"decisions": [{"id", "verdict"}]}` |
| `GET /api/history?actor&kind&entity&before&limit` | The library's history, newest first |
| `GET /api/library/{kind}/{id}/history` | Every event that touched one entity |
| `POST /api/history/{id}/undo` | Undoes an event |
| `POST /api/merges` | Merges two entities by hand: `{"from", "into"}` |
| `POST /api/library/{recordings,release-groups,releases}/{id}/split` | Splits off what does not belong together |
| `POST /api/library/tracks/{id}/move` | Moves a track to another place |
| `GET`, `PUT /api/library/credit-rules` | How a printed credit is read |
| `POST /api/admin/scans` | Starts a scan (`202`, or `409` while one runs) |
| `DELETE /api/admin/scans` | Ends the running scan at its next file or batch |
| `GET /api/admin/scans` | The running scan's progress and the last scan's report |
| `GET /api/library/stats` | Totals and files per codec; needs only `library` |

Tag writing (`/api/tag-writes`) and renaming (`/api/moves`) are in [Tags and files](TAGS-AND-RENAMER.md), linked sources
(`/api/metadata`) in [Metadata](METADATA.md), and downloads (`/api/downloads`) in [Discovery](DISCOVERY.md).

## Reviews

When a scan is not sure, it asks. A review item holds the question, both sides as they are today, the evidence, the
confidence and the name of the rule that scored it.

| `kind` | Question | Accept | Reject |
|---|---|---|---|
| `merge_recordings` | Are these one song? | Merges them | Keeps them apart |
| `merge_releases` | Are these one edition? | Merges them | Keeps them apart |
| `group_editions` | Are these editions of one album? | Merges the two release groups | Keeps them apart |
| `merge_artists` | Are these one artist? | Merges them | Keeps them apart |
| `match_mb` | Which MusicBrainz release is this album? | Links the first of `candidates` | Refuses them all |
| `identify_file` | Is this file without tags that song? | Writes the tags in `writes` into it ([rule](TAGS-AND-RENAMER.md#files-without-tags)) | Leaves the file alone |

- Accepting `identify_file` answers `409` when the file has those tags by now, can't be written, or the library is
  read-only. The change is undone with `/api/tag-writes`, so the answer has no `event`.
- `decidable` says whether an item can be answered. Items of other kinds are listed and refuse an answer with `400`.
- A side that no longer exists has `now: null`. Deciding such an item expires it.
- Another candidate than the first is chosen with `POST /api/metadata/release/{id}/links`.
- A "no" is remembered: the question does not come back, until the event it wrote is undone.
- An answer carries the `event` it made, so a client can offer to undo it.
- `POST /api/reviews/batch` is one transaction. The first refusal rolls all of it back.

## History and undo

Every change to the library is an event: merges, splits, edits, credit rules, linked sources, tag writes, moved files and
"no" answers. An event names who made it, what it changed, and whether it was undone.

| `actor` | Who |
|---|---|
| `scan` | The scanner, reading files |
| `auto` | The matching rules, deciding alone |
| `user` | A person |
| `provider` | A metadata source |

- **Undo writes a new event** and puts back what the first one moved. After an undone merge the entity returns under its
  own id, and chorus never merges the pair by itself again.
- **Order matters.** A merge whose survivor was merged into something else later cannot be undone first. The refusal names
  the later event. An event that is undone already is refused too.
- **An entity's history follows it** through merges: it lists events under every id the entity ever had. This route does
  not redirect, so a merged-away id keeps its own history.
- People's own marks are not here. They have [a journal of their own](API-PER-USER.md#the-journal).

## Merging by hand

`POST /api/merges` takes two typed references:

```json
{"from": {"kind": "recording", "id": "<uuid>"}, "into": {"kind": "recording", "id": "<uuid>"}}
```

Recordings, releases, release groups, artists and genres can be merged. Two kinds in one request, or two ids that are one entity
already, are refused. The merged-away id keeps answering with a redirect to the survivor.

## Scans

A scan reads the enabled [library directories](API-ADMIN.md#library-directories), then links listens that wait for a song.

- One scan runs at a time, in the background. Its progress is pushed over [`/api/events`](SYNC.md) to curators.
- A file whose size and time did not change is not read again.
- A stopped scan keeps what it read and marks nothing missing. The next one goes on from there.
- A directory in which a scan finds no song at all, although the index has some for it, is taken for a disk that is not
  mounted: its songs are kept, and the server logs a warning. To drop a folder you emptied on purpose, remove it from the
  library directories.

| What starts a scan | Setting |
|---|---|
| The server's start | `--scan` |
| A change in a library directory | `--watch` (`CHORUS_WATCH`, on by default) |
| The clock | `scan_every_hours` in the [settings](SETTINGS.md) (off by default) |
| A person | `POST /api/admin/scans`, or `chorusd scan` |

### Watching the files

The server watches the library directories, so a download, a copy or a reorganised folder appears without a scan by hand.

**What counts as a change:** a file a scan reads (audio, lyrics, a playlist) that was closed after writing, moved in or
removed; and any folder created, moved or removed. A file still being written starts nothing, so a slow copy is read once
it is complete. Cover images are not indexed and do not count. Hidden entries and chorus's own playlist folder are
ignored. Links inside a library directory are not followed; a library directory may itself be a link.

| Limit | Value | Why |
|---|---|---|
| Quiet time before a scan | 3 s | Many changes make one scan |
| Longest wait | 15 min | A move between disks copies every file before it removes the first. A scan in the middle would take the copies for new files |
| Check of the watched folders | every 60 s | Finds a folder that was replaced and a disk that was mounted again |
| Stopping the server | 2 s for open answers, then 4 s for scan, watcher and jobs together | A container is killed 10 s after it was told to stop |

- **Scans never overlap.** A change during a scan leads to at most one more scan.
- **What the index has already is no change.** A song chorus downloaded is taken into the index by itself, with the folder made
  for it. Before a scan starts, the changed places are compared with the index (size and time); when nothing differs and
  nothing is gone, none runs.
- **Lost events are made up for.** When the kernel's event queue overflows, the directory is watched afresh and scanned.
- **A folder is recognised by device, inode and mount.** A disk that was mounted again keeps the first two, although every
  watch on it has died, so the mount decides.
- **An error proves nothing.** Only "it is not there" or "it is not a directory" ends a watch. A permission error or a
  network hiccup keeps it.

**Network file systems** (NFS, SMB) send no events for changes made on another machine. Set `scan_every_hours` there.

## Pushes to curators

| Message on `/api/events` | When |
|---|---|
| `{"type": "reviews", "open": 3}` | On connecting, and when the number of open questions changes |
| `{"type": "scan", "progress": …}` | At each stage and batch of a scan; `null` when it ends |
| `{"type": "downloads", …}` | While a song is downloaded, and when the list of downloads changes |

## Limitations

- A move between two disks that takes longer than 15 minutes can look like new files.
- On Linux before 6.8, a disk that is unmounted and mounted again within a minute may go unnoticed until the next scan.
- A disk taken out from inside a library directory does not start a scan. Its songs stay listed until the next one.
