# History and scrobbling

What chorus records of your listening, the statistics it makes of it, and how to exchange it with ListenBrainz, Last.fm
and other apps. For everybody with an account.

## Your history
Open **History**. **Played** lists what you heard, the newest first, from every app connected to chorus.

A play counts when you heard at least half of the song, or four minutes of it. Songs of 30 seconds or less never count.

**To remove a play**, open its menu and choose **Delete this listen**.
ListenBrainz is asked to delete it too. Last.fm can't delete plays for other programs, so take it out there by hand.

**To find a play**, type words of its title, artist or album. Words in "quotes" must stand together: `"M-Clan"`.

**Loved and rated** lists what you loved, hated, rated and never want to hear again.

## What the radio learned
**History → What it learned** shows which artists and genres a [radio](PLAYING.md#radio) plays more or less for you, and
how many of their songs you heard and skipped lately.

- **Find** an artist or a genre by name with the field at the top.
- **More**, **By my plays** and **Less** set it yourself. **Forget** starts again with an artist; the plays stay. Both offer
  **Undo** right after.
- **Start again with everything…**, at the end of the page, forgets all it learned and all you set there.
- What it learns only nudges: a radio plays an artist at most twice as often because of it, or half as often.
- Press **12 heard** to see those plays, on Android **See these plays** in the artist's menu. A song skipped early isn't in
  the history.
- **Never played again** lists the songs and artists [you turned away](LIBRARY.md#never-play-it-again). **Play again** lets
  them come back.

Every account learns for itself.

## Statistics and Your year
**History → Statistics** shows your most played artists, albums and songs, and when you listen, for a **Week**, **Month**,
**Year** or **All time**. **Bands with the same members together** counts a band and its members' other bands as one.

![Statistics in the web app](../images/statistics.webp)

**Your year** sums up one year, or one month of it: what you played most, and what was **New to you**. It has
its own tab in **History**. **Share as a picture** makes an image of it.

## Songs chorus couldn't place
A play from an import or another app arrives as a name. When chorus can't tell which song that is, it is listed under
**History → To check** (web only).

- **Is this the same song?** lists plays chorus linked itself and has a doubt about. **Same song** keeps the link,
  **Another song** takes it off.
- For a **Best guess**, answer **Yes**, or **Another** to choose a different song.
- For one that is **Not found**, press **Choose the song**.
- **Not this one** keeps the play without a song. **Look again** asks MusicBrainz once more.

To correct a single play, choose **Say which song it is…** in its menu.

Your answer also places the same name for the others on your server, unless they chose something else. They don't see who
answered.

## Connect ListenBrainz
chorus then sends each play and love there.

1. Copy your user token from your settings on [listenbrainz.org](https://listenbrainz.org/settings/).
2. In the web app, open **Settings → Scrobbling & history**, enter the token under ListenBrainz and press **Connect**. On
   Android, open **Settings → Scrobbling** and tap **Link ListenBrainz**.

For a ListenBrainz-compatible server of your own, use **It is another server than listenbrainz.org** in the web app.

**Bring in the playlists ListenBrainz makes for me**, under **Settings → Playing**, adds its weekly playlists to yours. On
Android it is **ListenBrainz's weekly playlists** under **More settings**.

To keep a playlist of yours at ListenBrainz too, or to follow somebody else's, see
[Playlists and ListenBrainz](LIBRARY.md#playlists-and-listenbrainz).

## Connect Last.fm
The server needs an API account of its own first. An administrator does this once: open **Settings → Scrobbling &
history**, follow the link to Last.fm, enter the **API key** and the **Shared secret**, and press **Save**. Then everybody
connects their own account:

1. Press **Connect Last.fm**, on Android **Link Last.fm**.
2. Allow chorus on the page that opens.
3. Come back and press **I allowed it**, on Android **I approved it**.

## Manage a connected account
In **Settings → Scrobbling & history**, each account shows when it last worked and what waits.

| Button | What it does |
|---|---|
| **Pause**, **Turn on** | Stops and resumes sending; plays wait in between |
| **Send again** (Android: **Send now**) | Tries at once to send what waits |
| **Disconnect** (Android: **Remove**) | Forgets the account. What still waits is not sent; what was sent stays there |

If the service is down, plays wait and are sent later.

## Import a history
Open **Settings → Scrobbling & history**, go to **Bring in your history** and choose the service: the page says step by
step how to get the files from it. Choose them and press **Import**. On Android: **Settings → Bring in your listens → Choose the files**.

| Service | What to give chorus |
|---|---|
| ListenBrainz | The `.zip` of your export |
| Last.fm | The answers of Last.fm's `user.getRecentTracks` as JSON, which export tools save |
| Spotify | The `.zip` of the **extended streaming history**, from Spotify's privacy page. It can take 30 days to come. The **account data** comes within days, but holds only the last year |
| YouTube Music | The `.zip` from takeout.google.com with **YouTube and YouTube Music**, only the **history** (and **playlists**, to [import those](LIBRARY.md#playlists-from-elsewhere) from the same file), best as JSON. Leave out **videos**, which can be many gigabytes |
| Maloja | The `.json` export |

- Importing the same file twice, or files that overlap, adds nothing twice.
- Spotify plays under 15 seconds, podcasts and audiobooks are left out.
- What you import stays in chorus. To have it at ListenBrainz too, choose **Send past listens…** in the ⋯ menu of
  your account there when the import is done. It says how many would go, and isn't there when nothing would. What came
  from ListenBrainz stays out; only an account that is empty is offered those too.
- An upload may be up to 1 GiB. Larger ones can be imported on the server with
  `chorusd import <service> <user> <files>`.

## Taking your data with you
**Settings → Scrobbling & history → Download your data** (on Android **Settings → Download your data**) saves one zip with
your whole listening history, your playlists and the songs, albums and artists you love. Guests can do this too.

- The history is in the format of ListenBrainz's own export.
- Each playlist is there as `.xspf` for music players, and as `.csv` for services that convert playlists.
- It holds no music files, passwords or keys.
- Another chorus takes the whole zip under **Import playlists…**, with the history in it.

## Let other apps send plays to chorus
A phone's or browser's scrobbler can report to chorus what you hear in other apps, and chorus passes it on. First make a
key: open **Settings → Apps & passwords**, go to **Connect another app**, enter a name, choose **Scrobbler**, and copy the
key. It is shown once.

| App | What to enter |
|---|---|
| Pano Scrobbler (Android) | Add a custom ListenBrainz server. Address `https://music.example.org/`, token: the key |
| Web Scrobbler (browsers) | In its ListenBrainz options, address `https://music.example.org/1/submit-listens`, token: the key |
| multi-scrobbler | A ListenBrainz client with the address `https://music.example.org/`, the key as token, and your chorus name as user name |
| Apps that speak Last.fm's protocol | Address `https://music.example.org/2.0/`, your chorus user name, and the key as password |

Replace the address with your server's. Then disconnect ListenBrainz and Last.fm in that app: otherwise every play reaches
them twice.

Pano Scrobbler also shows your history, loves, charts and listening activity from chorus, only to you. Two things don't
come from chorus:

- Covers are the Cover Art Archive's, so an album MusicBrainz doesn't know has none.
- Artist pictures come from the source set in Pano itself.

Music apps that play from chorus, such as OpenSubsonic and Jellyfin apps, need no key for this. Switch on scrobbling to
the server in the app.

## Limitations
- The old Audioscrobbler 1.2 protocol isn't supported [G-047].
