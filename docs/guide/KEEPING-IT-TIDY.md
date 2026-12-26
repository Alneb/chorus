# Keeping it tidy

How to answer chorus's questions about your music, correct what is wrong, find missing songs, and change tags and files.
For administrators and people who may tidy the library. All of this is in the web app and the desktop app; Android only
lists missing songs.

chorus never changes your files by itself. A correction changes what chorus shows, until you write it into the files.

## Tidy up
Open **Tidy up** at the foot of the side bar. If it isn't there, ask an administrator for
[**May tidy the library**](PEOPLE.md#what-each-person-may-do).

| Tab | What it is for |
|---|---|
| **To decide** | Questions chorus can't answer alone |
| **Changes** | What was changed, by people and by chorus, with **Undo** |
| **Albums** | Albums you have in part, those you have in lossy files only, and lossy files you no longer need because the same song is there in a lossless one |
| **Artist names** | Names that stand for several artists |
| **Files** | Tags of many songs, and moving files |
| **Sources** | What the outside sources know of the library |

### Answer the questions
**To decide** asks, for example, whether two entries are one album, one artist or the same song, or whether an album is
the one MusicBrainz knows. Each side says where it comes from: your files, a streaming service or MusicBrainz. Where
chorus has a good guess it suggests an answer and says why. **More about it** compares the two in detail. **Not now**
leaves it for later. The keys `Y`, `N` and `L` answer yes, no and later.

You can take back a yes under **Changes**. A no is final: chorus doesn't ask again.

### Find missing songs
**Albums with songs missing** lists the albums most of which you have, with what each one lacks. Press **Download** to fetch those
songs from the streaming services. On Android, the list is under **Downloads → The server → Missing songs**.

### Split names of several artists
When a tag says "A & B" and chorus takes it for one artist, open **Artist names**. Enter the name as it is in the tags,
then the artists it stands for, one on each line, and press **Add**.

## Correct an album, artist, song or genre
Choose **Correct it…** in its menu, or on a genre's page. Which parts the page has depends on what you opened:

| Part | What you can do |
|---|---|
| **Details** | Change titles, names, dates and other facts |
| **Picture** | For an album or an artist: **Choose a picture** of your own, or **Take it back** |
| **Belongs with** | Say which artists an artist belongs with: **Add an artist**, then choose what they are to each other (a member, a former name…) |
| **Editions** | Press **Another album** beside one that doesn't belong |
| **Songs** | Press **That is another recording** when a song isn't the one on the other albums |
| **Hide it from everybody** | Take a song or a genre out of the lists without deleting a file. Hidden genres are at the end of **Genres**, with **Show again** |
| **Files and streams** | See what it plays from. Press **That is another song** beside a file or stream that plays the wrong one, and say what it is |
| **What the sources say** | Take a fact from an outside source with **Use this**, or choose the right entry with **Look it up…** |
| **Tags in the files** | See [below](#write-tags-into-the-files) |
| **Changes** | What was changed here, with **Undo** |

Your corrections win over the files' tags and the outside sources, and stay after a new scan.

### Merge two that are the same
1. Open **Correct it…** for one of them.
2. Under **The same album twice?** (or artist, song or genre), find the other one.
3. Press **Make them one**, and confirm.

Plays, loves and playlist entries come together. To separate them again, undo it under **Changes**.

## Write tags into the files
The tags in your files stay as they are until you write to them. You see every change before it is made.

**For one album or song**, choose **Correct it…** and go to **Tags in the files**. This writes what chorus shows,
corrections included. **Which tags** narrows it, or adds more: tick **The album’s cover** to put it into the files that
have no picture, and **Also over a picture the file has** to put it into all of them. The old pictures are kept, so you
can take that back too.

**For many files at once**, open **Tidy up → Files → Tags of many songs** and pick them there: search for an artist or an
album, or open the folders and press **Pick** beside one. **Every file of the library** is there too. Songs you selected in a
list come here with **Edit the tags in the files…** from their menu. Then choose what to write:

- **What chorus knows** writes the names, numbers and dates chorus shows, for all of them.
- **The same into all** writes one album, year or genre into every file.
- **Each file its own** shows a table of what each file says now, where you change single cells, for up to 300 files. You
  can paste a list of titles down a column, or a part of a spreadsheet. **Number them 1, 2, 3…** gives the files their track
  numbers in the order of their names.

1. Press **See what would change**. Each file is listed with its old and new values. Nothing has been written yet.
2. Press **Write into … files**.
3. To undo it, press **Take it back**. Later you find the same button under **Tidy up → Files → Written into files**.

Files that can't be written stay as they are, and each says why.

## Move and rename files
chorus can put your files in tidy folders with tidy names, by rules you can change.

1. Open **Tidy up → Files** and go to **Where files belong**.
2. Press **See what would move**. Every file is listed with where it is and where it would go. Nothing has been moved yet.
3. Press **Move … files**.
4. To undo it, press **Put them back**, now or later under **Moved before**.

No file is ever written over. Lyrics and pictures that belong to a song move with it. Plays, loves and playlists stay with
their songs.

### The rules
Without rules of your own, chorus moves only what it downloaded itself, and files in top folders named `Spotify` and
`YTMusic`. Open **The rules** to change that. They are read from the top, and the first one that fits a file decides:

```
when type is soundtrack:
    path Soundtracks/{album}[ ({year})]/{track:02} {title}
when root in ["Rips"]:
    keep
when always:
    path {albumartist}/[{year} - ]{album}/{track:02} {title}
```

| Part | Meaning |
|---|---|
| `keep` | The file stays where it is |
| `as downloads` | It goes where a download would go |
| `path …` | It goes there. The ending, such as `.flac`, is added |
| `[…]` | Left out when a field inside is unknown |
| `{albumartist:first}` | The letter an artist is sorted under: `B` for The Beatles, `#` for 2 Many DJs |
| `{albumartist:sort}` | `Beatles, The` |

**What the rules can say** on that page lists every condition and field. Mistakes are shown while you type.
**See what would move** tries your rules out; an administrator can keep them with **Use these from now on**.
An administrator can also save rules under a name. Press the name to put them back in the editor.
**Start from chorus's own** goes back to the built-in ones.

## When files are deleted or moved by hand
You may change files outside chorus. A moved file is recognised and keeps its plays and loves. If a whole music folder
can't be reached, its songs are kept until it is back.

## Read-only music folders
If chorus may not write to the music folders, tags can't be written and files can't be moved. See
[Letting chorus write to the music folder](../DEPLOY.md#letting-chorus-write-to-the-music-folder).
