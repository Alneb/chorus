# Getting started

From an installed server to playing music in the browser and on your phone. To install the server first, see
[Deployment](../DEPLOY.md).

![The home page in the web app](../images/home.webp)

## Sign in for the first time
Open your server's address in a browser. Depending on how the server is set up, you either enter your **Username** and
**Password** and press **Sign in**, or you are sent to your sign-in service and come back.

The first account is made on the server's command line, see
[The first administrator](../DEPLOY.md#the-first-administrator). A browser on another computer needs an `https://`
address. If you can't stay signed in, see [Troubleshooting](TROUBLESHOOTING.md#signing-in-does-not-work).

## Add a music folder
A server usually starts with one music folder already set. To add another, as an administrator:

1. Open **Server** at the foot of the side bar, then **Library**.
2. Under **Music folders**, enter the folder's full path as the server sees it, for example `/music2`. In a container
   this is the path inside the container.
3. Press **Add folder**. The scan starts by itself.

The menu of a folder has **Rename…**, **Pause** and **Take out…**. Pausing keeps its songs in the library but stops
reading the folder.

## The first scan
A scan reads the tags of every file. **Server → Library** shows how far it is, and albums appear as they are read. You can
play music in the meantime.

- To scan by hand, press **Scan now**; to end a scan, press **Stop**.
- chorus notices new, changed and removed files by itself and scans again after a few seconds.
- chorus reads FLAC, MP3, Ogg Vorbis, Opus, Speex, M4A and AAC, WAV, AIFF, WavPack, Monkey's Audio and Musepack files.
- Lyrics files beside the songs (`.lrc`, `.elrc`, `.srt`, `.ttml`, `.txt`) and playlist files (`.m3u8`, `.xspf`, `.jspf`,
  `.nsp`, and Exportify's `.csv`) are read too.

After the scan, chorus looks for artists' photos, texts and missing lyrics in the background. For a large library that
takes hours.

## Connect a phone
**Android.** Install `chorus-kotlin.apk` from the [releases](https://github.com/alneb/chorus/releases). It needs Android 8
or newer. Then:

1. Enter your **Server address** and tap **Continue**. An address without a certificate needs `http://` in front.
2. Choose how to sign in. The app offers what your server allows:

| Way | What you do |
|---|---|
| **Sign in with the browser** | Sign in on the page that opens; the app goes on by itself |
| **Name and password** | Enter the name and password of your chorus account |
| **With a code** | The phone shows a code. On a device where you are signed in, open `/pair` on your server, enter the code and press **Approve** |
| **Device key** | Paste a key, which starts with `chk_` |

The app looks on GitHub once a day for a newer release, and says so on its home page and under **Settings**. Tap **Update**,
and Android asks before it installs. The first time you also have to allow chorus to install apps.

**iPhone and iPad.** There is no chorus app. Use the web app in the browser, or another music app, see
[Other apps](OTHER-APPS.md).

**Desktop.** The desktop app for Linux has the same pages as the web app, and can keep music offline. See
[The desktop app](../DEPLOY.md#the-desktop-app).

Every phone and app you connect is listed under **Settings → Apps & passwords**. If you lose one, press **Remove** in its
menu there and it can no longer sign in.

## Import your listening history
Bring in what you played before chorus, so that statistics and suggestions know it.

1. Open **Settings → Scrobbling & history** and go to **Bring in your history**.
2. Choose where the history comes from: Spotify, YouTube Music, ListenBrainz, Last.fm or Maloja. The page then says how
   to get the files.
3. Choose the files of the export and press **Import**.

On Android, open **Settings**, then **Bring in your listens**, and tap **Choose the files**.
[History and scrobbling](HISTORY-AND-SCROBBLING.md#import-a-history) says which files each service gives you.

## Where to go next
- [Your library](LIBRARY.md): find your way around, and make playlists.
- [Playing music](PLAYING.md): the queue, radio, lyrics, sound and themes.
- [People](PEOPLE.md): give family and friends an account.
- [Keeping it tidy](KEEPING-IT-TIDY.md): what to do about albums that look wrong.
