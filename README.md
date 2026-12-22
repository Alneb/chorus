<p align="center"><img src="web/public/icon-192.png" width="112" alt=""></p>
<h1 align="center">chorus</h1>
<p align="center"><b>Your own music service.</b><br>
One server for the music you own, the music you stream and everything you have listened to.</p>

<p align="center">
<a href="https://github.com/Alneb/chorus/actions/workflows/ci.yml"><img src="https://github.com/Alneb/chorus/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
<a href="https://github.com/Alneb/chorus/releases"><img src="https://img.shields.io/github/v/release/Alneb/chorus" alt="Latest release"></a>
<a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0--or--later-blue.svg" alt="License: AGPL-3.0-or-later"></a>
</p>

![The web app: an album open, with the player and the library's places above it](docs/images/album.png)

chorus runs on your own machine. It puts your files and streams from YouTube Music, YouTube, SoundCloud
and Bandcamp into one library, keeps your listening history, and plays it all in its own apps or in any
OpenSubsonic or Jellyfin player.

> **Early days.** It runs every day on its author's home server, and small releases come often. Expect
> rough edges, most of all on Android. What comes next is in the [roadmap](docs/ROADMAP.md).

## What it does

- **One library.** An album, artist or song has one page, whether you have the file, stream it, or both.
- **Discovery.** Suggestions from what you play, new releases by artists you like, mixes, and a queue that goes on.
- **Downloads.** Love a song to download it, or complete an album you half own with one button.
- **History.** Scrobblers send to chorus, and chorus forwards to ListenBrainz and Last.fm. It imports years
  of listening from both, and from Spotify, YouTube Music and Maloja.
- **Clean metadata.** MusicBrainz, covers, genres and synced lyrics. It asks only when it is in real
  doubt, and every correction can be undone.
- **Several devices, several people.** Move the music from the phone to the computer while it plays.
  Everybody has their own likes, playlists and history.
- **Offline.** The Android app keeps songs, albums and playlists on the phone.

<table>
<tr>
<td width="60%"><img src="docs/images/player.png" alt="The full player: a large cover and what plays next, in the cover's colour"></td>
<td width="20%"><img src="docs/images/phone-home.png" alt="The home page on a phone"></td>
<td width="20%"><img src="docs/images/phone-player.png" alt="The player on a phone"></td>
</tr>
</table>

<sub>The albums and artists in these pictures are invented.</sub>

## The apps

| App | How to get it |
|---|---|
| **Web** | Served by the server: open `http://<host>:4533` |
| **Android** | `chorus-kotlin.apk` from the [releases](https://github.com/Alneb/chorus/releases) |
| **Linux desktop** | `.flatpak`, `.deb`, `.rpm` or `.AppImage` from the [releases](https://github.com/Alneb/chorus/releases) |
| **Terminal** | `chorus-*.tar.gz` from the [releases](https://github.com/Alneb/chorus/releases); it gets fixes, no new features |
| **OpenSubsonic players** (Symfonium, Feishin, Tempus…) | Server `http://<host>:4533`, with a password made in Settings → Devices |
| **Jellyfin players** (Finamp…) | Server `http://<host>:4533/jellyfin`, then [Quick Connect](docs/design/JELLYFIN.md) |

## Quick start

```sh
docker run -d --name chorus -p 4533:4533 \
  -v chorus-data:/data \
  -v /path/to/music:/music:ro \
  ghcr.io/alneb/chorus:latest

# the first administrator, with a password
docker exec -it chorus chorusd user add me --admin
docker exec -it chorus chorusd user passwd me
```

Open `http://<host>:4533` and sign in. Settings → Scrobbling connects ListenBrainz and Last.fm; Settings →
Devices adds phones and makes the passwords of other music apps.

`:latest` is the last release, `:X.Y.Z` a given one, and `:edge` follows the main branch.
[docs/DEPLOY.md](docs/DEPLOY.md) has the rest: sign-in through an identity provider (OIDC), a reverse
proxy, writable music folders for downloads, playlist files, and running it without Docker.

## Documentation

- [Deployment](docs/DEPLOY.md) and [security](docs/SECURITY.md)
- [How it is built](docs/ARCHITECTURE.md), and the [index](docs/INDEX.md) of every design document
- The [native API](docs/design/API.md) and the [OpenSubsonic](docs/design/SUBSONIC.md) one
- [Contributing](docs/CONTRIBUTING.md): building from source, the checks, how a release is made
- [Roadmap](docs/ROADMAP.md) and [known gaps](docs/GAPS.md)

## License

[AGPL-3.0-or-later](LICENSE). What chorus borrows from other projects is credited in [CREDITS](docs/CREDITS.md).
