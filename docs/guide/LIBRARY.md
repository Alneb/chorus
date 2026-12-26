# Your library

How to browse albums, artists, songs and playlists, and how to find something. For everybody who shares the library; what
a guest sees is described in [People](PEOPLE.md#guests).

## Browse
In the web app, **Your library** in the side bar has **Albums**, **Artists**, **Songs**, **Loved songs**, **Genres**,
**Composers** and **Playlists**. On a phone, open the **Library** tab. The Android app also lists **Decades**.

![Albums in the web app](../images/albums.webp)

Each list can be sorted, for example by title, artist, year, or what is newly added. You can also narrow it:

| To see | In the web app | On Android |
|---|---|---|
| Everything | **All** | **Everything** |
| Only what is a file on the server | **On the server** | **On the server** |
| Only what plays without a connection | **On this device** (desktop app) | **On this phone** |

The heart on Android shows only what you love.

**An album** shows its songs, its **Editions** if there are several, and more by the same artist. Songs that chorus knows
are missing from it stand in their places and play as streams.

**An artist** shows the discography, with what you have and what you don't. **Only yours** hides the rest.
**Also on** lists your songs they are named on that stand on other people's albums, such as a guest singer's.
**Related artists** come from ListenBrainz and from the songs artists share.

**A song's own page** opens with **About this song** in its menu. It lists the credits, the albums the song is on, other
versions, and the files it can play from.

**To see an artist's page**, choose **Go to the artist** there. A song by several artists asks which one.

## The menu of a song, album or artist
Right-click it, or press the button with three dots. On a phone, use that button. The main actions are:

| Action | What it does |
|---|---|
| **Love** | Puts a song in **Loved songs** and makes shuffles and radios prefer it |
| **Never play this song again**, **Never play** the artist **again** | Plays it only when you choose it yourself. See [below](#never-play-it-again) |
| The stars in the menu | Gives it up to five stars. Five stars also love a song. One star hates it: ListenBrainz is told, and shuffles, radios and smart playlists leave it out. **No longer hated**, under **More…**, takes that back |
| **Start radio** | See [Radio](PLAYING.md#radio) |
| **Download to the server** | See [Downloads](DOWNLOADS-AND-OFFLINE.md). Only for people who may tidy the library |
| **Correct it…** | See [Keeping it tidy](KEEPING-IT-TIDY.md) (web only) |

<a id="never-play-it-again"></a>
### Never play it again
The menu of every song has two lines for this, in a list, in the queue, in a radio and in the player:

- **Never play this song again** keeps the song out of shuffles, radios and mixes.
- **Never play** the artist **again** does that with all their songs, and they are no longer suggested. If a song has several
  artists, the menu asks which one. Songs where they are only a guest still play.

An artist's own menu has the second line, an album's **Never play this album again**. Songs still to come leave the queue at
once, but not those you queued yourself. What you turned away still plays when you pick it, and in a playlist that plays in
its own order.

**To take it back**, press **Undo** in the message, or choose **Play … again** in the same menu. All the songs and artists
you turned away are listed at the top of **History → What it learned**. In the Android app, **Settings → Never played again**
leads there. Albums are under **Loved and rated**.

**To act on several songs**, choose **Pick several** in the menu, under **More…**, and select them. In the web app you can also click a song
and hold Ctrl or Shift for more, drag songs onto a playlist in the side bar, and copy and paste them with Ctrl+C and
Ctrl+V.

## Where a song comes from: file or stream
A song in chorus is either a **file** in the server's music folders or a **stream** from YouTube Music, SoundCloud,
Bandcamp or YouTube. Both stand side by side: you can love a stream, put it in a playlist and scrobble it like a file.

- **To keep an album you don't have**, open it from search and press **Save the album**. It is then in **Albums**, and
  plays from the streaming services.
- **To turn a stream into a file**, choose **Download to the server** in its menu.
- **To see what a song plays from**, open **About this song** and look at **Plays from**.

When a song has several files, chorus takes the best one. To change that for everything, open **Settings → Playing** and
**When a song has several files**. The choices are **The best one**, **Lossless files first**, **The smallest file** and
**A stream, not my files**, and mobile data can have its own. For one song, press **Always play this** beside the file
on its page; **Let chorus choose** undoes it.

## An album in one file
When a CUE sheet (`.cue`) lies beside a long file, chorus shows and plays the songs in it one by one. Edit the sheet and
scan again, and the songs follow. Timed lyrics for the whole file (`Album.lrc` beside `Album.flac`) are divided among the
songs too. chorus never writes tags into such a file and never renames it.

## One song on a single and on an album
The same recording is often on a single, an album and a compilation. chorus treats it as one song that stands on several
albums. Its plays, love and rating are the same wherever you find it, and one file is enough for all of them: if
you have only the single's file, the album plays it too. **On these albums** on the song's page lists them.

If chorus put two different recordings together, such as a live version and the studio one, open **Correct it…** and
choose **That is another recording**.

## Look further on Discogs

If your server has a Discogs token, an artist's or album's page has a link to Discogs under **About**. It opens inside
chorus: an album's editions, their labels, pressings and credits, an artist's other records. Every name leads to its own
page. Nothing of it is kept, so it needs a connection.

## Music you want

**Library → Wanted** is your own list of music to get.

- **Add to Wanted**, in an album's menu, puts the album there. When all of its songs are here already, it is wanted in
  better quality.
- **Want their new albums**, in an artist's menu, brings the albums they put out from now on to the list.
- **Buy** opens the album at Bandcamp, Qobuz or Discogs. chorus buys nothing itself.

An album moves to **Here now** by itself once the library has it as you wanted it. **Clear** empties that part.

## Upload your own music
**To upload music**, open **Downloads** and press **Upload music** or **Upload a folder**, on the web, the desktop or
Android. In the web app you can also drop files on the window, or press **Upload** above your albums, artists or songs.

- Songs, whole folders and ZIP archives work, for example an album as Bandcamp sends it. Covers and lyrics beside the songs
  come along.
- chorus files the songs by their tags and doesn't change them. A file that is here already isn't kept twice.
- On Android the upload goes on after a lost connection and when the app is closed. In a browser, keep the page open.

Guests can't upload. In a shared library it takes the right to
[tidy the library](PEOPLE.md#what-each-person-may-do).

## Audio CDs

Put an audio CD into the server's drive. chorus copies it in lossless quality, names it and adds it to the library, then
the disc comes out. **Server → Library → Audio CDs** shows how far it is.

- **checked** means that the copy is exactly the same as other people's.
- When a song may have a fault, the disc stays in. Clean it, press **Copy again** and put it in once more.
- A disc nobody knows is called "Audio CD" with the day. **Name it at MusicBrainz**, then **Copy again**, or change its
  names yourself.

Whoever runs the server has to [give chorus the drive](../DEPLOY.md#cd-drives) once.

## Playlists
**To make a playlist**, press **New playlist** beside **Playlists** in the side bar, or choose
**Add to a playlist…** in any menu.

The mark with the lines beside it sorts the side bar and the Playlists page: by name, last song added, when it was made,
number of songs or owner. Choose the same order again to turn it round.

**To change the order**, drag the songs. If you sorted the list by something else, **Save this order** makes that the
playlist's order.

**To keep a playlist at the top**, choose **Pin to the top** in its menu; **Unpin** takes it back. Pinned playlists come
first in every order, on the web and in the Android app, even when they lie in a folder. Only you see your pins.

**To undo a change**, open the playlist's menu and choose **Undo a change…**. On Android this is **Changes**.

**To rename, copy or delete it**, use the same menu: **Rename…**, **Save a copy…**, **Delete…**.

### Smart playlists
A smart playlist fills itself by rules, for example every loved song from before 1990 that you haven't played for a year.

1. Press **New playlist**, then **New smart playlist…**.
2. Choose whether songs must meet all of the rules or any of them.
3. Press **Add a rule** for each condition. Rules can ask about the artist, album, title, genre, composer, year, your love
   and stars, how often and when you played it, when it came to chorus, its length, where it is, and its quality.
4. Choose the order and, if you like, the largest number of songs. Press **Save**.

To change it later, choose **Change its rules…** in its menu.

### Folders
**New folder** is in the same menu as **New playlist**. To move a playlist, choose **Put in a folder…** in its menu.
**Show in folders** and **Show as one list** in the side bar switch between the two views.

### Share a playlist
1. Choose **Share…** in the playlist's menu.
2. Enter the other person's **User name** and press **Share**. They can listen to it.
3. To let them add and remove songs, choose **Let them change it** in the menu beside their name.

**Make it their playlist…** gives it away, and **Stop sharing** ends it. Both people need an account on your server and
neither may be a guest.

### Restore a deleted playlist
A deleted playlist is kept for 30 days. At the end of the **Playlists** page, open **Deleted playlists** and press
**Bring it back**.

### Playlists from elsewhere
**To bring your playlists from Spotify, YouTube or another service**, press **New playlist** on the **Playlists** page
(on Android **New**) and choose **Import playlists…**. Say where they come from, and follow the short instructions there
to get the file. Then choose the file, tick the playlists you want, and press **Import**. Guests can do this too.

| From | The file |
|---|---|
| Spotify | The zip of [Exportify](https://exportify.net), at once; or Spotify's own "Account data", which takes days |
| YouTube, YouTube Music | The zip of [Google Takeout](https://takeout.google.com): only **YouTube and YouTube Music**, and of it only **history** and **playlists**, with the history as **JSON**. For one public or unlisted playlist its link is enough |
| Apple Music, Deezer, Tidal and others | The `.csv` of a converter such as TuneMyMusic or Soundiiz |
| Another player | `.m3u8`, `.xspf` or `.jspf` |

Songs that aren't in the library are looked for in the next hours, and stream. Spotify's own file also holds what you heard
in the last year, and Google's your whole history at YouTube Music: chorus offers to bring that in too.

**An administrator** can also put playlist files in a music folder: chorus reads `.m3u8`, `.xspf`, `.jspf`, `.csv` and
Navidrome's `.nsp` with every scan. They become playlists of the server's first administrator.

- Songs that chorus isn't sure about play as its best guess and are marked with a question mark. Press it to say that the
  guess is right, or to choose another song.
- The buttons above the songs in the web app, and **Songs to check** in a playlist's menu on Android, list the guesses
  and the songs that are missing by why, such as "no service has". **Choose the song…** in the web app settles one.
- If you deleted a playlist that came from a music folder, the next scan doesn't bring it back. **Deleted imports** on the
  **Playlists** page can let it come back.

### Playlists and ListenBrainz
**To keep a playlist at ListenBrainz too**, connect your account first
([Connect ListenBrainz](HISTORY-AND-SCROBBLING.md#connect-listenbrainz)). Then choose **Keep on ListenBrainz…** in the
playlist's menu and press **Put it there**. chorus sends what you change later by itself.

- Only you see it there, unless you tick **Anyone may see it there**.
- Songs without a MusicBrainz id can't go there. The panel says how many are left out.
- **Take it off…** asks whether the copy at ListenBrainz stays.

**To follow somebody's public ListenBrainz playlist**, press **New playlist** (on Android **New**), choose **Follow a
ListenBrainz playlist…** and paste the address of its page. It appears among your playlists and is read again twice a day.
Only its maker changes its songs; to change them yourself, choose **Save a copy…** in its menu.

In the other direction, chorus keeps every playlist as a file, so other programs can read it. An administrator switches
that under **Server → Settings** with **Keep every playlist as a file too**.

## What you bought on Bandcamp
Connect your account once, and the albums you own there stand in your library, marked **Bandcamp**. They stream right
away, and guests can do this too.

- **On Android:** open **Settings → Bandcamp** and sign in on Bandcamp's own page.
- **In the web app:** open **Settings**, find **Bandcamp** and follow the three steps there, on a computer. They copy your
  sign-in from the browser.

**To have an album as files**, choose **Download** in its menu: it comes from Bandcamp in full quality. Tick **Download
what I buy from now on** to have that done by itself. Guests have no folder on the server, so they only stream.

- What you buy later appears within half a day.
- To take an album out of the library, take its heart away. Purchases you hid at Bandcamp don't appear.
- **Disconnect** makes chorus forget the sign-in. The albums stay.

## Search
Press **Search**, or `/` in the web app, and type. Results from your library come first, then those of the streaming
services. **Only yours** leaves the services out.

- The start of a word is enough, in any order: `dam alb` finds Damon Albarn.
- Accents and capitals don't matter.
- A link to a song, album or artist of YouTube Music or Bandcamp, or to a YouTube video, finds what it leads to. On the
  phone, **Share** in another app and choose chorus.
- A link to a Spotify song finds that song, if your server has the catalogue file and the file has the song.
- Before you type, the page suggests artists, new releases, albums and songs you may like.

In the web app, Ctrl+K opens a small window that finds music and pages from anywhere.

## Limitations
- The songs of an album in one file are not evened out in loudness, and get no lyrics from files [G-060].
- Playlists can't be shared by a public link [G-031].
