# Downloads and offline use

How to turn streamed songs into files on the server, and how to keep music on your phone or computer for when there is no
connection. Keeping music on a device is for everybody; downloading to the server is for
administrators and people who [may tidy the library](PEOPLE.md#what-each-person-may-do).

There are two kinds of download, and they are independent:

| | To the server | To this phone or computer |
|---|---|---|
| What it is for | Owning the song as a file, for everybody who shares the library | Playing without a connection |
| Which songs | Streamed songs | Any song |
| Where you start it | Web, desktop and Android | Android and the desktop app |

## Download to the server
**To download a song, album or playlist**, choose **Download to the server** in its menu. For an album or playlist, only
the songs that aren't files yet are fetched. In the web app an album also has a button with an arrow: press it to
download, or right-click it to choose the format.

**To download everything of an artist**, choose **Download all their albums…** in the artist's menu (web only).

**To download each song you love by itself**, switch on **Download a song to the server when I love it** under
**Settings → Playing**. On Android it is **Download what I love** under **Settings → More settings**.

**To follow the downloads**, open **Downloads**. In the web app it is an icon at the foot of the side bar.
On Android, open **Downloads** in the **Library** tab and choose **The server**.

| Part | What is there |
|---|---|
| **Downloading now** | How far each song is |
| **Waiting** | What comes next; **Cancel all** empties it |
| **Failed** | Each says why; **Try all again** or **Clear** |
| **In the library** | What arrived; **Show their files** shows where |

A downloaded song keeps its plays, love and place in playlists.

### Where downloads go
An administrator chooses this under **Server → Settings**:

| Setting | What it does |
|---|---|
| **Folder for downloaded songs** | A folder inside one of the music folders |
| **Where each download goes** | The pattern for folders and file names |
| **Format for downloads** | **Best available** keeps the sound as the service sends it. **Opus**, **M4A (AAC)** and **MP3** convert it |

If the page says "Waiting: the music folders are read-only (Server settings).", see
[Letting chorus write to the music folder](../DEPLOY.md#letting-chorus-write-to-the-music-folder).

## Keep music on an Android phone
**To keep an album, artist or playlist**, open it and tap the arrow, or choose **Download to this phone** in its menu.
Kept playlists follow their changes: a song added later is fetched too. An album comes whole, also the songs of it nobody
played yet: your server looks for them, and each comes when it is found.

The arrow becomes a ring that fills as the songs arrive, and so does **Downloads** in the **Library** tab. A line at the
bottom says when everything is there. A song that couldn't be fetched has a small cross; **Try again** on its album's
page or under **Downloads** fetches it once more.

**To see what is on the phone**, open **Downloads** in the **Library** tab and choose **This phone**.
**Shuffle what is here** plays it. The page has two parts: **Downloaded** is what you chose, has no limit and stays until you
remove it. **Cache** is what chorus keeps by itself, up to a limit; its songs are listed at the end of the page. The options:

| Option | What it does |
|---|---|
| **Keep every loved song** | Fetches all loved songs, and new ones as you love them |
| **Keep what plays** | Keeps songs you played lately and the next ones; the oldest make room |
| **Room for them** | How much space **Keep what plays** may take |
| **Empty the cache** | Deletes what was kept by itself. The song that plays, the next ones and your downloads stay |
| **Quality of new downloads** | The quality of what is fetched from now on |

Downloads to the phone run on any network, including mobile data.

**To free space**, choose **Remove from this phone**. The music stays in your library.

On Android 11 and later, what you download are plain files with their tags and cover, in the folder `Music/chorus`. Other apps
can play them, and they stay when you sign out. On older versions they stay inside the app.

### Play music that is already on your phone
Open **Settings → Local files**. Press **Pick a folder…**, allow chorus to read your
music, and choose the folder. Songs in it that are in your library too then play from there instead of being streamed, also
without a connection. The others are listed under **On this device** and play too, only from this phone. You need no
connection for that, not even the first time: what you heard is counted when there is one again. No file is changed or sent
anywhere. **Read again** finds new files at once.

## Keep music on a computer
The desktop app does the same. A browser can't. In the menu of an album, artist or playlist, choose **To this device…**.
Under **Settings → Playing**, **Music on this device** has **Download every song I love**, **Keep recent songs**,
**Room for recent songs**, **Empty the cache** and **Quality of new downloads**.

What you download are plain files with their tags and cover, in the folder `chorus` of your music folder:
`Artist/Album (Year)/1-02 Title.opus`. **Open the folder** in the settings shows them. Any player can play them, and they
stay when you sign out. What chorus keeps by itself stays inside the app.

### Play music that is already on your computer
1. In the desktop app, open **Settings → Playing** and go to **Music already on this computer**.
2. Press **Pick a folder…** and choose the folder with your music.

chorus reads the tags of the files and says how many of them are songs of your library. Those play from your computer
instead of being streamed, also without a connection, and count as listens as always. No file is changed or sent anywhere.
The others are under **On this device** in **Downloads**: they play like any song, only from this computer. A file with
no artist in its tags or its name isn't played.

New files are found within the hour, or at once with **Read it again**. **Don’t use it any more** leaves the files as they are.

## Offline mode on an Android phone
**Settings → This phone → Offline mode** stops chorus from using any network, also on Wi-Fi. What you downloaded and what is in the
cache plays; the rest is pale. Your hearts, playlists and listens are kept and sent when you turn it off. It stays on when
the phone restarts. If a stream plays while you turn it on, the part that is already coming may still arrive.

## What works offline
The Android and desktop apps keep a copy of the library's lists, so you can open them without a connection.

| Without a connection | |
|---|---|
| Play what is kept on the device | Yes |
| Browse albums, artists, songs and playlists, and search the library | Yes |
| Love songs, change playlists, count plays | Yes; it is sent when the server answers again |
| Play songs that aren't kept, search the streaming services, download to the server | No |
| Move the music to another device | No |

While the server is away, the Android app chooses **On this phone** in your library by itself, so that you see what
plays.

## Save files to your computer
**To get the files themselves**, choose **Save its files (ZIP)** in the menu of an album or playlist in the web app.
