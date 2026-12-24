# Playing music

The queue, shuffle, mixes, lyrics, playing on several devices, and how chorus sounds and looks. For everybody who listens.

![The full-window player](../images/player.webp)

## The queue
When you play a song from an album, playlist or list, the rest of it follows. Songs you add yourself come before that.

| To | Do this |
|---|---|
| Hear something right after this song | **Play next** in its menu |
| Hear it after what you queued before | **Add to queue** in its menu |
| See what comes | Press **Next songs** in the web player, or **Queue** on Android |
| Change the order | Drag a song by its handle |
| Take a song out | Swipe it to the side, or use its menu |
| Empty what you queued | **Clear** beside **In your queue**; on Android **Clear what I queued** in the queue's menu |
| Keep the queue | **Save as a playlist** in the queue's menu |
| Go back to an earlier queue | **Earlier queues…** in the queue's menu |

To hear similar songs when the queue ends, switch on **Go on with similar songs when the queue ends** under
**Settings → Playing**. On Android it is **Go on when the queue ends**.

## Shuffle and repeat
Press **Shuffle** in the player to mix the queue, or on an album, artist or playlist to start it mixed. **Shuffle
everything** on the home page plays the whole library.

**When shuffling**, under **Settings → Playing**, says how:

| Web | Android | What it does |
|---|---|---|
| **Keep an artist's songs apart** | **Artists and albums kept apart** | Spreads songs of one artist or album |
| **Favourites more often** | **What you love and rate high, more often** | Prefers what you love and rate high |
| **Plain chance** | **Plain chance** | Every order is equally likely |

**Repeat** goes from off to everything to this song. Songs you keep out of shuffle are left out.

## Mixes
**To hear music like something**, choose **Start a mix** in the menu of a song, album or artist. The page of a genre has
**Play a mix**. A mix is made from your library.

## Lyrics
Press **Lyrics** in the player. When the lyrics have times, the current line is marked, and pressing a line plays from
there. Words in other scripts can have a line in Latin letters below them.

| To | Web | Android |
|---|---|---|
| Fix the timing | **Fix the timing** in the lyrics' menu | **Timing…** in the lyrics' menu |
| Choose another version | **Which words** in the lyrics' menu | **Other words…** in the lyrics' menu |
| Write or correct the words | **Edit the words** in the lyrics' menu, or **Write them yourself** | Not available |

What you write yourself only you see. The lines keep their times, and a new line gets one between its neighbours. Press
**Times** to see and change them: a line starts with `[mm:ss.xx]`, for example `[01:12.50]`.

Lyrics come from your files first, then from lyrics files beside them, then from LRCLIB, and last from Genius, whose words have no times.

## Play on another device
All your open chorus apps and browser tabs know of each other. **To move the music**, press the device button in the
player and choose one from the **Play on** list. It goes on there from the same place, with the same queue, and the device
you are holding becomes its remote control.

Other apps connected to chorus, such as a Jellyfin player, appear in the list while they play. You can pause and skip
there if the app allows it, but the queue can't move to them.

## Sleep timer
In the web app, open the menu of the song that plays, in the player, and choose **Sleep timer**. On Android it is in the
player's menu with three dots. The music stops after 15, 30, 45, 60 or 90 minutes, or **When this song ends**. The timer
belongs to the device you set it on.

## Sound
In the web app these are under **Settings → Playing**, in **Sound on this device**. On Android, open **Settings → Sound**.
They count for this device only.

| Setting | What it does |
|---|---|
| **Loudness** | **Every song about as loud** evens out quiet and loud songs |
| **Fade between songs** (Android: **Songs run into each other**) | Blends the end of a song into the next, for 2 to 12 seconds. Songs of one album in order are never blended |
| **Equalizer** | **More bass**, **More treble**, **Voices forward**, **Quiet listening**, or **Bright headphones, tamed** |
| **Speed** | From half to double speed |

**Sound quality** is chosen once for home and once for mobile data. **As the file is** sends the original. The others send
less data: **High** is 192 kbps, **Normal** 128 kbps and **Low** 64 kbps, in Opus. The MP3 choices are for players
without Opus. On Android the two are **On Wi-Fi** and **On mobile data** under **Streaming quality**. To set it for one
app, open **Settings → Apps & passwords** and choose **Sound quality…** in its menu.

## Themes and layouts
Open **Settings → Look**. Each browser and phone has its own look.

| Setting | Choices |
|---|---|
| **Colours** (Android: **Theme**) | Lamplight, Ember, Cherry, Rosewood, Iris, Dusk, Harbour, Reef, Pine, Moss, Fern, Citrus, Mono |
| **Light or dark** | **Dark**, **Light**, **Like the system** |
| **Style** (Android: **Layout**) | **Sheet**, a rounded page, or **Lines**, thin lines between the parts |
| **Layout** (web only) | **Three panes**, or **Player on top** |
| Colours from covers | The player and albums take a little of the cover's colour |
| **Home page** (Android only) | Which shelves the home page has, and in what order |

![A wide window](../images/wide.webp)

## Keys in the web app
Press `?` to see them all.

| Key | Does |
|---|---|
| Space | Play or pause |
| `N`, `P` | Next, previous song |
| ← → | Ten seconds back or forward |
| `-`, `+`, `M` | Quieter, louder, mute |
| `L`, `Y`, `Q` | Love this song, lyrics, next songs |
| `S`, `R` | Shuffle, repeat |
| `/`, Ctrl+K | Search, find anything |
| Ctrl+Z | Undo |

## On Android
- The app has a home-screen widget with the playback buttons.
- It works with Android Auto. The car shows **Home**, **Playlists**, **Albums** and **Artists**, and understands spoken
  requests.

## Limitations
- There are no internet radio stations [G-123] and no podcasts [G-124].
- The queue can't be moved to or from players that connect through the Jellyfin or Subsonic API [G-461].
