# Files on the device: downloads, cache and local folders

Status: design, nothing built. For developers of the apps. Asked for by the owner on 2026-12-26: keep what was downloaded on
purpose apart from the cache, limit only the cache, store downloads as plain tagged files, and play files of a local
folder, on the phone and the desktop.

## What there is
`chorus-client-core/src/offline.rs` already tells two kinds apart: a file some **pin** wants is never evicted, the rest is the
**smart cache** within a budget (2 GB by default). But:

- both lie in one private folder as `<track>.audio`, so no other app can play them, and they go when the app is removed;
- they carry no tags of ours, and downloads are Opus at one of three bitrates;
- the Downloads page shows them together, the cache only as one number;
- nothing reads files that were on the device before.

## Downloads and cache apart
| | Downloaded | Cache |
|---|---|---|
| Why it is there | somebody chose it | it played, or plays next |
| Limit | none, only a warning when the disk is nearly full | the budget |
| Where | a folder the person can open | the app's private folder |
| Name | `Artist/Album (Year)/01 Title.opus` | `<track>.audio` |
| Tags | title, artists, album, number, year, genre, cover, words, MusicBrainz ids | none needed |

The page gets two parts with their own size, and "Empty" for the cache alone. A cached song that gets chosen is moved over and
tagged, not fetched again. One that is no longer chosen is **deleted from the folder only by the person's own act**, never by a sync.

The tags are written on the device after the download (lofty, which the server uses), into a part file that is then renamed, so a
half-written file is never seen. A changed tag on the server rewrites the file's tags, and moves it if its name changed.

## Local folders
The person picks a folder. The app reads tags, length and size, and remembers them until a file changes.

1. **Which song it is.** In this order: our own id in the tag, the MusicBrainz recording id, the ISRC, then artist, title and
   length by the rules the server uses (IDENTITY.md). A sure match plays the local file in place of streaming.
2. **No match.** The song still shows and plays from its own tags, on this device only.
3. **Nothing is uploaded** and no file is changed. "Add to the server" stays a separate act.
4. **Listens** of these files count and are sent as others are; a song the server doesn't know is sent by its names.

A guest gets all of this: the files are their own and stay on their device.

## Platforms
- **Android** gives no plain paths outside the app's folder. A picked folder comes through the storage access framework
  as documents, which the core reads and writes through a file descriptor from Kotlin. Whether that is fast enough for
  thousands of files is to be measured; the media index is the alternative for reading.
- **Desktop** uses paths: `~/Music/chorus` unless another folder is picked, watched with `notify`.
- **A browser** has neither.

## To look at first
Prior art to be read before building: Symfonium (local folders beside servers), Auxio and Gramophone (folders on Android), Strawberry
and beets (matching and file names). Not studied yet; credits go to CREDITS.md.

## Order of work
1. Two parts on the Downloads page, each with its size. Small; needs no new storage.
2. Plain tagged files on the desktop, then on Android.
3. Local folders on the desktop, then on Android.

## Open
- Whether a chosen download may be the original file (FLAC) and not only Opus.
- Two devices of one person with different local files: a queue sent to the other device must fall back to the stream.
- What signing out does with the downloads folder. Proposed: the files stay, and the app says so.
