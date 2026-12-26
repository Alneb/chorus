<p align="center"><img src="web/public/icon-192.png" width="112" alt=""></p>
<h1 align="center">chorus</h1>
<p align="center"><b>Your own music service.</b><br>
One server for the music you own, the music you stream and everything you have listened to.</p>

<p align="center">
<a href="https://github.com/Alneb/chorus/actions/workflows/ci.yml"><img src="https://github.com/Alneb/chorus/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
<a href="https://github.com/Alneb/chorus/releases"><img src="https://img.shields.io/github/v/release/Alneb/chorus" alt="Latest release"></a>
<a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--or--later-blue.svg" alt="License: AGPL-3.0-or-later"></a>
</p>

![The home page of the web app: albums to go back to, the month's most played songs, the week in bars and the queue](docs/images/home.webp)

chorus runs on your own machine. It puts your files and streams from YouTube Music, YouTube, SoundCloud
and Bandcamp into one library, keeps your listening history, and plays it all in its own apps or in any
OpenSubsonic or Jellyfin player.

## What it does

- **One library.** An album, artist or song has one page, whether you have the file, stream it, or both.
- **Discovery.** Suggestions from what you play, new releases by artists you like, and mixes.
- **Radio.** Start one from any song, album, artist or playlist. It learns from what you skip, and shows what it has
  learned so that you can change it.
- **Downloads.** Love a song to download it, or complete an album you half own with one button.
- **History.** Scrobblers send to chorus, and chorus forwards to ListenBrainz and Last.fm. It imports years
  of listening from both, and from Spotify, YouTube Music and Maloja, and counts what is in two of them once.
- **Bring your playlists.** From Spotify's or YouTube's own download, other services' files, or a YouTube playlist's link.
- **Your Bandcamp.** The albums you bought stand in your library, stream at once, and download in full quality.
- **Clean metadata.** MusicBrainz, covers, genres and synced lyrics. It asks only when it is in real
  doubt, and every correction can be undone.
- **Several devices, several people.** Move the music from the phone to the computer while it plays.
  Everybody has their own likes, playlists and history, and a guest sees nothing of your library.
- **Statistics.** Your weeks, months and years, and when you last played any song or artist.
- **Offline.** The Android app keeps songs, albums and playlists on the phone, and your whole library can be browsed there.
- **Your files stay yours.** Tags are written and files moved only when you ask, with a preview and an undo.

## How it looks

Thirteen themes, light and dark, with a rounded page or thin lines, and the player below or on top.

<table>
<tr>
<td width="50%"><img src="docs/images/album.webp" alt="An album, in the theme Harbour"></td>
<td width="50%"><img src="docs/images/player.webp" alt="The full player with synced lyrics, in the theme Iris"></td>
</tr>
<tr>
<td width="50%"><img src="docs/images/albums.webp" alt="The albums, in the theme Citrus by day"></td>
<td width="50%"><img src="docs/images/statistics.webp" alt="The statistics of a month, in the theme Pine with thin lines"></td>
</tr>
<tr>
<td width="50%"><img src="docs/images/wide.webp" alt="An album with the player on top, in the theme Cherry"></td>
<td width="50%"><img src="docs/images/songs.webp" alt="The songs, in the theme Reef by day"></td>
</tr>
</table>

The Android app:

<table>
<tr>
<td width="20%"><img src="docs/images/phone-home.webp" alt="Home on the phone"></td>
<td width="20%"><img src="docs/images/phone-player.webp" alt="The player on the phone, in the theme Harbour"></td>
<td width="20%"><img src="docs/images/phone-lyrics.webp" alt="Synced lyrics on the phone"></td>
<td width="20%"><img src="docs/images/phone-album.webp" alt="An album on the phone, in the theme Citrus by day"></td>
<td width="20%"><img src="docs/images/phone-lines.webp" alt="An album on the phone, in the theme Fern with thin lines"></td>
</tr>
</table>

<sub>The albums and artists in these pictures are invented.</sub>

## The apps

| App | How to get it |
|---|---|
| **Web** | Served by the server, at its address |
| **Android** | `chorus-kotlin.apk` from the [releases](https://github.com/Alneb/chorus/releases) |
| **Linux desktop** | `.flatpak`, `.deb`, `.rpm` or `.AppImage` from the [releases](https://github.com/Alneb/chorus/releases) |
| **Terminal** | `chorus-*.tar.gz` from the [releases](https://github.com/Alneb/chorus/releases); it gets fixes, no new features |
| **OpenSubsonic players** (Symfonium, Feishin, Tempus…) | Your server's address, with a password made in Settings → Apps & passwords |
| **Jellyfin players** (Finamp…) | Your server's address with `/jellyfin` at the end, then [Quick Connect](docs/design/JELLYFIN.md) |

## Quick start

```sh
docker run -d --name chorus --restart unless-stopped -p 4533:4533 \
  -v chorus-data:/data \
  -v /path/to/music:/music \
  ghcr.io/alneb/chorus:latest

# the first administrator, with a password
docker exec -it chorus chorusd user add me --admin
docker exec -it chorus chorusd user passwd me
```

On the same computer, open `http://localhost:4533` and sign in. From other devices, open chorus through HTTPS: browsers
keep its sign-in only there. [Deployment](docs/DEPLOY.md#https-and-a-reverse-proxy) shows how, with Caddy or nginx.

Then **Settings → Scrobbling & history** connects ListenBrainz and Last.fm, and **Settings → Apps & passwords** adds phones
and makes passwords for other music apps. Add `:ro` to the music folder if chorus should never write to it; downloads into
the library, tag writing and playlist files need it writable.

`:latest` is the last release, `:X.Y.Z` a given one, and `:edge` follows the main branch.

## Documentation

- **Use it:** [Getting started](docs/guide/GETTING-STARTED.md), [the library](docs/guide/LIBRARY.md),
  [playing](docs/guide/PLAYING.md), [offline](docs/guide/DOWNLOADS-AND-OFFLINE.md), [other apps](docs/guide/OTHER-APPS.md) and
  [troubleshooting](docs/guide/TROUBLESHOOTING.md)
- **Run it:** [Deployment](docs/DEPLOY.md), [security](docs/SECURITY.md) and [known limitations](docs/GAPS.md)
- **Build on it:** [API](docs/design/API.md), [architecture](docs/ARCHITECTURE.md) and [contributing](docs/CONTRIBUTING.md)
- [Everything](docs/INDEX.md), and the [roadmap](docs/ROADMAP.md)

## License

[AGPL-3.0-or-later](LICENSE). What chorus borrows from other projects is credited in [CREDITS](docs/CREDITS.md).
