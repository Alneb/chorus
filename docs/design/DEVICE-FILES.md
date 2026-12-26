# Files on the device: downloads, cache and local folders

Status: built in the core and the desktop app (branch `work/43-device-files`); Android next. For developers of the apps. Asked for by the owner on 2026-12-26: keep what was downloaded on
purpose apart from the cache, limit only the cache, store downloads as plain tagged files, and play files of a local
folder, on the phone and the desktop.

## What there is
`chorus-client-core/src/offline.rs` already tells two kinds apart: a file some **pin** wants is never evicted, the rest is the
**smart cache** within a budget (2 GB by default). But:

- (before this) both lie in one private folder as `<track>.audio`, so no other app can play them, and they go when the app is removed;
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

1. **Which song it is** (`own_files.rs known_as`). By title and artist (the album's artist counts too), and the length: within
   2 s, or 5 s on an album of the same name. A file that could be two different songs is neither, because a wrong song is
   worse than a stream. A match plays in place of streaming, at every place that song has in the library, also offline.
   Our own id, the MusicBrainz id and the ISRC in the tags are not used yet: the mirror doesn't carry them.
2. **No match.** The song plays at once by its own tags, also the first time and with no server. Its ids are worked out from
   its names and its length (`OwnSong::track`, `recording`), so they are the same on every device. The server gives it a
   track (`POST /api/own-songs`, at most 100 at once), as it does for a CD in a computer's drive, and the ids of the device
   lead to that track as a merged song's do (`also_known`): it stands under "On this device", queues, is loved, counts as a
   play. No list of the library shows it, and other devices can't play it. The path is never sent.
   The server refuses a play, an edit of the queue or a love of a song it doesn't know, and what it refuses is lost. So a
   song it wasn't told of waits in the mirror (`own_song`), and whatever sends one of those three names its songs to the
   server first (`own_files/strangers.rs introduce`). It is asked again every two minutes until it answers.
   A file without tags goes by its name, "Artist - Title". One that names no artist isn't played, and the page counts it.
3. **Nothing is uploaded** and no file is changed. "Add to the server" stays a separate act.
4. **Listens** of these files count and are sent as others are.

A guest gets all of this: the files are their own and stay on their device.

## Platforms
- **Android** 11 and later let an app write its own audio files by path into the phone's Music folder, and read the other
  music there once the person allows it (`READ_MEDIA_AUDIO`), so the core works with paths there too. Older ones keep the
  private folder.
- **Desktop** uses paths. Downloads go to `Music/chorus`. The folder with the person's own music is picked in the system's
  window, and read at the start, when asked, and once an hour; only changed files are read again. Links are not followed,
  hidden folders are skipped, and so is chorus's own.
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
