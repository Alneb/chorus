# Other apps

How to use music players that aren't chorus's own. chorus speaks two languages they know: OpenSubsonic and Jellyfin. For
everybody who shares the library; guests play music with chorus's own apps only. An app that
only reports what you hear works for everybody
([Let other apps send plays to chorus](HISTORY-AND-SCROBBLING.md#let-other-apps-send-plays-to-chorus)).

## Which kind to choose
| | OpenSubsonic apps | Jellyfin apps |
|---|---|---|
| Examples | Symfonium, Feishin | Finamp, Feishin |
| Address | `https://music.example.org` | `https://music.example.org/jellyfin` |
| Sign in with | Your user name and an app password | Quick Connect, or your own name and password |

In place of `music.example.org`, use your server's address.

## App passwords
An app password belongs to one app. You can remove it without changing anything else, and it works with every
[sign-in method](PEOPLE.md#sign-in-methods). Your account's password doesn't work in OpenSubsonic apps.

1. In the web app, open **Settings → Apps & passwords** and go to **Connect another app**.
2. Enter a name for the app and choose **Music app**.
3. Press **Make a password**. chorus shows the **Server**, the **User** and the **Password** to enter in the app.

**To see it again**, choose **Show its password** in the app's menu on the same page. **To disconnect the app**, choose
**Remove**.

## Connect an OpenSubsonic app
Add a server of the type Subsonic or OpenSubsonic, and enter the three values. If the app asks for an API key instead, use
the key that `chorusd device add` prints on the server's command line.

## Connect Finamp or another Jellyfin app
1. In the app, add a server with the address `https://music.example.org/jellyfin`.
2. Choose **Quick Connect**. The app shows a code.
3. In a browser where you are signed in to chorus, open `/pair` on your server, enter the code and press **Approve**.

If the app only offers a name and password, use those of your chorus account. That works only when chorus itself checks
passwords, not with a sign-in service. The app then appears under **Settings → Apps & passwords**, where you can remove
it.

## What works
| | OpenSubsonic | Jellyfin |
|---|---|---|
| Browse and search | yes | yes |
| Play, and convert to save data | yes, Opus or MP3 | yes, Opus or MP3 |
| Offline copies kept by the app | yes | yes |
| Covers and lyrics | yes | yes |
| Love songs | yes, as stars | yes, as favourites |
| Rate songs | yes | |
| Playlists, also changing them | yes | yes |
| Similar songs and mixes | yes | yes |
| Plays count in chorus, and go to your scrobbling accounts | yes, switch on scrobbling in the app | yes |
| Shown under **Play on** while playing | yes | yes, with buttons if the app allows it |
| Go on with your queue in the other app, and back | if the app can save and load the queue | yes, if the app allows it |

What is different from chorus's own apps:

- **Streamed songs** appear in searches of your library, loves, playlists and on an artist's or album's page. The full
  lists show files only. Songs of the streaming services follow your own in a search and play like them.
- **Data.** chorus can't tell which network an OpenSubsonic app is on, and sends the quality chosen for mobile data. To
  change it for an app, choose **Sound quality…** in its menu under **Settings → Apps & passwords**.
- **The library.** These apps can't delete songs, correct the library or manage the server.
- **Double scrobbles.** Switch off direct Last.fm and ListenBrainz scrobbling in the app if chorus sends your plays there.

## Move your queue
Open **Play on** in the player.

- **To the app:** choose it. It plays the current song from the same place and the next 99 songs; chorus pauses.
- **Back to chorus:** choose the app while it plays, then **Go on in chorus**. The app pauses.

In Finamp, switch on **PlayOn** and keep the app open.

## Behind a login gate
If a login page protects your server's address, these apps can't pass it. An administrator lets `/rest/` and `/jellyfin/`
through, see [Apps behind a login gate](../DEPLOY.md#apps-behind-a-login-gate).

## Scrobblers
Apps that only report what you play elsewhere are described in
[Let other apps send plays to chorus](HISTORY-AND-SCROBBLING.md#let-other-apps-send-plays-to-chorus).

## For developers
[OpenSubsonic](../design/SUBSONIC.md) and [Jellyfin](../design/JELLYFIN.md) list what each API supports.

## Limitations
- Searches find songs of the streaming services, but not their albums and artists [G-179].
- OpenSubsonic: there are no public shares [G-031], no jukebox [G-122], no radio stations [G-123] and no podcasts
  [G-124].
- Jellyfin: songs of the streaming services have not been tried with Finamp itself yet [G-179]. Moving the queue has not been tried with Finamp itself yet [G-461].
