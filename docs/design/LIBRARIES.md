# Separate libraries

How several people on one server have a library each: what is apart, what is shared, and how it is enforced. It is for
administrators who want to give somebody a library, and for developers who add a query or an operation.

Every member has a library of their own, with a folder on the server. An administrator can have people share one instead.
The server's first account has the first library, the one in `CHORUS_LIBRARY`. A [guest](GUESTS.md) has no folder: their
library holds only what they love, save and list.

## What is apart

| Of each library alone | Shared by the server |
|---|---|
| Its folders and the files in them | Songs, albums and artists as entries, with their ids |
| Lists, counts, search, start page, statistics, radio | Covers, lyrics and texts that were fetched |
| Where downloads and uploads go, and how they are named | Corrections of names, which hold for everybody |
| Tidy up, tags, moving files | The stream providers and their cache |

- **A person's library holds what is theirs:** its files, the songs they love and the albums they save. A song that is only
  in a playlist or in the queue is in that alone.
- **A shuffle or a mix of the library** draws from exactly that: files, loved songs and saved albums, whether they stream
  or not. It never draws from another library.
- **A search** ranks the songs of all libraries alike: the best match comes first, whoever has the file.
  `mine=true` asks for one's own library only ("Only yours" on the web). A phone shows what its copy of the library lacks
  too, and finds only that copy while it is offline.
- **A radio** draws from every song that plays by the artists around its start. It doesn't look at whose they are.
- **Songs of another library aren't hidden.** They are in none of a person's own lists, since they aren't theirs. A search
  finds them, their album has them, a radio plays them, and an app that asks for one by its address gets it, as with
  any song that streams.
- **The app never says that somebody has a file.** Such a song plays as a stream: the file, converted, until a stream of a
  service is found ([DISCOVERY](DISCOVERY.md#playlist-songs-not-in-the-library)), and by the rules of
  [Guests](GUESTS.md#the-librarys-files) from then on. Until then it is shown as one of YouTube Music.
- No query has a rule for this. A reader's connection has a view of `copy` that shows one file of another library, of a
  song with nothing else to play, as a stream without a provider (`narrowed.rs`). `owned` stays false, so lists leave it out.
- **An administrator sees every folder**, its size and who uses it, and can read the files on the disk.
- Sharing a playlist shows all its songs to whom it is shared with.

## How one is made

Whoever is added, signs in for the first time through a sign-in service, or stops being a guest, gets their library with
their next request. Its folder has their name:

| The server has | The folder is made in |
|---|---|
| a folder `/libraries` | `/libraries` |
| none | `libraries`, beside the database |

- In Docker, mount a disk with room at `/libraries`. Without it the music goes to the volume of `/data`.
- A folder that holds something already is never taken: the new one is called “name (2)” then. To give somebody a folder with
  music in it, type its path when you add them, or choose **A library of their own…** in their menu.
- If the folder can't be made, **Server › People** says why. Until it is, they stream and save no files, and never see
  another library.

**To share a library**, choose **Share “…” with them…** in their menu under **Server › People**, add them as **Somebody who
shares your library**, or use `chorusd user add <name> --share`. Who shared the first library before version 0.0.27 goes on
sharing it.

A folder belongs to one library and can't lie inside a folder of another. Taking a library away leaves its files where they
are, and nobody may use it any more.

## Putting songs into another library

An administrator chooses **Put into another library…** in the menu of songs, an album, an artist or a playlist (web and
desktop), a library, and whether to copy or to move them.

- **Copy**: the songs go through the downloads, and are copied as described below.
- **Move**: their files leave the administrator's own library for the first folder of the other one, under the names they
  have, with their lyrics and with an album's covers and logs once all its songs go. chorus says first how many go and which
  can't, and why: a name taken there, a space limit, a folder it may not write in. The songs stay the same songs, with
  their listens and ratings. **Undo**, or **Put them back** under **Tidy up › Files**, brings them back. Only
  administrators are shown such a move.

## A limit on its space

**Server › People › Libraries**, in the library's menu: **Space limit…**, in GB. Once a library holds that much, uploads and CDs
sent to it are refused, and downloads wait until there is room. Nothing that is there is deleted. The first library has no
limit.

## Files that two libraries have

Asking for a song that another library has as a file copies that file instead of downloading it. On a disk that can
share space between files, such as btrfs or XFS, the two take the space of one. They are still two files: moving, tagging or
deleting one leaves the other as it was, and new tags give that file space of its own.

- A file that names its buyer is never copied. The song is downloaded instead, from a service that is looked for when no
  stream of it is known.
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

- `library` and `library_dir.library_id` say which folder is whose, and `user.library_id` whose library a person uses; NULL
  is somebody whose own is still to be made (`Libraries::made_for`).
- Each library has read connections of its own to the one database. Temporary views stand there in front of the tables
  that name files, so a query needs no condition of its own.
- `chorus_store::within` sets who asks. Every request but those of administration runs in it. A task that a request starts
  passes it on with `pass_on`.
- `crates/chorus-api/tests/it/own_library.rs` walks the OpenAPI document as a member whose neighbour has another library.
  An answer that names the neighbour's song fails the test, also for a new operation. A guest walks the same way.

## Limitations

- Songs are moved out of the library of the administrator who asks, not out of a third one [G-041].
- Who loved a moved song and has chorus keep every loved song gets it downloaded again.
- A space limit counts files as last scanned, so uploads of the last minute can go past it.
- Files that share their space on the disk each count in full.
