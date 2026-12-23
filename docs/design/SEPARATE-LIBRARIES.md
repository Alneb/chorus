# Separate libraries: a proposal

**Status: a proposal, nothing is built.** Gap [G-041]. The owner's words (2026-12-23): "I would like each user to
have in principle a different local library". Today every member sees every music folder; only guests see none
([GUESTS](GUESTS.md)).

## The idea
A **library is a set of music folders**, and each folder says who sees it. A member's library is what is in their
folders, plus the streams they saved. The rows of artists, albums and songs stay shared by everybody, as now: a song
two people have is one song with two files, so names, covers, lyrics and matches are found once. What changes is
who is shown which rows.

One table does it: `user_library_dir(user_id, dir_id, may_change)`. `may_change` says who may add, edit and delete there. A
folder can be one person's or several people's ("Family").

**Nothing changes for the owner's library.** On the day this arrives every folder is given to everybody who sees it now.
No file moves, no song gets another id, no list loses a song. Libraries become separate only when somebody
takes a folder away from a person, or adds one for a single person.

## What each member sees
| Where | Rule |
|---|---|
| Lists (artists, albums, songs, genres, composers), home page | Songs with a file in one of their folders, and streams they saved themselves |
| An album two people have in part | Each sees their own songs of it as files; the missing ones show as holes, as now |
| Search | Their library first, then the providers. Somebody else's file is never named: the song appears as a stream |
| Artist pages | Albums from their folders are "here", the others are listed as from the providers. Biography, picture and links are shared |
| Statistics | Their own plays, as now. "Not played yet" and the totals count their library alone |
| Copies of a song, "which files play" | Only copies in their folders |
| Playing | Their own file, else a stream. See question 2 |
| Shared playlists | Everybody sees all entries; a song somebody has no file of streams for them |
| Loves, ratings, history, queue | Personal already. A loved song whose folder was taken away stays loved, and streams |
| Subsonic and Jellyfin apps, the phone's copy of the library | The same rule, or they would show around it |
| Live updates | Only of rows they see. Given or losing a folder, their devices read the library again |

## Downloads, edits and merges
- **Whose folder a download goes to.** Each person has a download folder: one of theirs with `may_change`. Without one they can't
  download to the server. If the song is in somebody else's folder already, it is copied from there, not fetched again,
  and each keeps a file of their own.
- **Deleting** removes the files in one's own folders. The song stays for whoever else has it.
- **Editing.** Names and covers are shared rows, so a correction reaches everybody who has the song. Who may curate stays a
  right of the account, and the history says who changed what. Tags are written only into files of folders one may
  change; another person's files keep theirs until they write them.
- **Merging and splitting** change the shared rows for everybody, as now. The dialog says when others have the songs too, without
  saying who.
- **Tidying** (duplicates, holes, moving files) looks at one's own folders. The same song in two people's folders is
  not a duplicate.
- **Copy rules and choices** are personal already.

## Admins
An admin manages folders and people: sees every folder's path, size and state, and who has it. The music pages show an admin
their own library, like anybody. "Everybody's music" is a choice on the tidying pages and in the log, because somebody
has to repair a folder that nobody watches. This also fits the owner's admin account that plays nothing: it gets no
folder and still manages all.

## How folders are given
On the Server page, a folder has "Who sees it": everybody (the default for folders there now), or people
ticked by name, each with "may change it". Adding a person asks the same question once: the shared folders, a folder of their own
(chorus makes `<music>/<name>`), or both. A group at the sign-in service could give a folder later; it isn't needed for a family.

A folder inside another belongs to the inner one's people. One folder is still scanned once, whoever sees it.

## What makes it large
- `owned` is one mark for the whole server: "some file of this is here". It is read in about 60 files of the store. It
  has to become "here for this person". Working that out at every read is slow for 100,000 songs, so the proposal is a table
  `user_owned(user_id, kind, row_id)`, kept by the same code that sets `owned` now, and only for people who
  don't see everything. For everybody else the queries stay as they are, and as fast.
- Every query that lists or counts, the full copy that apps keep, and the search index have to respect it. One
  forgotten query is a leak. So a test, like the guests' one, asks every operation as a member without
  folders and compares the answer with that of an empty server.
- An id tells the time a row was made (see GUESTS). Between members of a family this is accepted.

## Steps
Sizes are for one agent, with tests: S is a day, M two or three days, L about a week.

1. **S** The table, the default "everybody sees every folder", "Who sees it" on the Server page and in `chorusd dir`. Not
   offered to anybody before step 3 is done, because it wouldn't hide anything.
2. **L** `user_owned`, and all reads of the store through one "what this person sees", with the test that asks every operation.
3. **M** Full copies, live updates, search, Subsonic and Jellyfin. After this step libraries are separate.
4. **M** Downloads per person: their folder, copying from another folder, deleting only one's own.
5. **M** Editing, tags, merging and tidying within one's own folders; "Everybody's music" for admins.
6. **S** A folder made with a new account; moving songs from a shared folder into a person's own.

About four weeks in all. Steps 1 to 3 are useful by themselves; none can be left half done in a release.

**A smaller way**, if only privacy from guests and one other listener matters: keep one library, and make the others guests. They
have everything but the library and downloads, and it is built. A member who wants files of their own is what makes the
work above necessary.

## Questions for the owner
1. **Is a folder the right unit**, or should single songs be private too? *Recommended: folders.* Single songs would mean a mark
   on each file and a decision at each download.
2. **When somebody else has the file, does it play for a member as "a stream"**, the way it does for guests? *Recommended:
   yes, in the original quality, and called "on this server".* It saves questions to YouTube and hides nothing
   that matters in a family. The other answer, a provider's stream always, is stricter and costs more.
3. **Do corrections reach everybody?** *Recommended: yes.* Otherwise each person needs names of their own for every song, which
   doubles the size of this work and loses the sense of one well-kept library.
4. **Which folders are shared at the start?** *Recommended: all, as now,* and then the owner takes back what is private.
5. **Where do new people's folders go**: in the music folder under their name, or anywhere? *Recommended: `<music>/<name>` offered, any path
   allowed.*
6. **When two people download the same song, one file or two?** *Recommended: two* (a hard link on the same disk, so it takes
   no room). With one file, deleting it would take it from the other.
7. **Does a limit per person matter** (gigabytes in their folder)? *Recommended: not at first.*
8. **When an account is deleted, what becomes of its folder?** *Recommended: the files stay on the disk and an admin
   decides;* chorus never deletes a person's music by itself.
