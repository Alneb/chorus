# Separate libraries

How several people on one server have a library each: what is apart, what is shared, and how it is enforced. It is for
administrators who want to give somebody a library, and for developers who add a query or an operation.

A server starts with one library, which all members share. An administrator can give a member a library of their own under
People on the Server page. A [guest](GUESTS.md) has an empty library without a folder.

## What is apart

| Of each library alone | Shared by the server |
|---|---|
| Its folders and the files in them | Songs, albums and artists as entries, with their ids |
| Lists, counts, search, start page, statistics, radio | Covers, lyrics and texts that were fetched |
| Where downloads and uploads go, and how they are named | Corrections of names, which hold for everybody |
| Tidy up, tags, moving files | The stream providers and their cache |

- A member sees the files of their library, and the songs they love, save, queue or put into playlists.
- A song that only another library has plays for them as a stream, once one is found
  ([DISCOVERY](DISCOVERY.md#playlist-songs-not-in-the-library)). The app never says that somebody has it.
- **An administrator sees every folder**, its size and who uses it, and can read the files on the disk.
- Sharing a playlist shows all its songs to whom it is shared with.

## Making one

1. Open **Server › People**. Add somebody as **Somebody with a library of their own**, or choose **A library of their
   own…** in a member's menu.
2. Confirm the folder. chorus suggests one beside the first library's folder, and makes it.
3. In Docker, that folder must be on a volume, or the files are lost with the container. chorus refuses one that isn't.

A folder belongs to one library and can't lie inside a folder of another. Taking a library away leaves its files where they
are, and nobody may use it any more.

## Putting songs into another library

An administrator chooses **Put into another library…** in the menu of songs, an album, an artist or a playlist (web and
desktop). The songs go through the downloads, and are copied as described below.

## A limit on its space

**Server › People › Libraries**, in the library's menu: **Space limit…**, in GB. Once a library holds that much, uploads and CDs
sent to it are refused, and downloads wait until there is room. Nothing that is there is deleted. The first library has no
limit.

## Files that two libraries have

Asking for a song that another library has as a file copies that file instead of downloading it. On a disk that can
share space between files, such as btrfs or XFS, the two take the space of one. They are still two files: moving, tagging or
deleting one leaves the other as it was, and new tags give that file space of its own.

- A file that names its buyer is never copied. The song is downloaded instead.
- An upload that another library has to the last byte shares its space too.
- The download ends at once, which hints that somebody has the file.

## Who may add files

| Account | Adds to |
|---|---|
| Member with a library of their own | their library |
| Member who shares one | that library, with the right to curate |
| Guest | nothing |

A CD in a drive of the server goes into the first library. One copied with the desktop app goes
into the library of who copies it.

## In code

- `library` and `library_dir.library_id` say which folder is whose, and `user.library_id` whose library a person uses.
- Each library has read connections of its own to the one database. Temporary views stand there in front of the tables
  that name files, so a query needs no condition of its own.
- `chorus_store::within` sets who asks. Every request but those of administration runs in it. A task that a request starts
  passes it on with `pass_on`.
- `crates/chorus-api/tests/it/own_library.rs` walks the OpenAPI document as a member whose neighbour has another library.
  An answer that names the neighbour's song fails the test, also for a new operation. A guest walks the same way.

## Limitations

- Putting songs into another library copies them. chorus deletes no files, so to move songs, delete them from the first
  library's folder yourself afterwards; the next scan notices [G-041].
- A space limit counts files as last scanned, so uploads of the last minute can go past it.
- Files that share their space on the disk each count in full.
