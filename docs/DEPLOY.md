# Deploying chorus

chorus is one binary, `chorusd`, with one SQLite database and one key file. This page covers the
container image and the settings a real installation needs. Every flag also has an environment
variable (`chorusd serve --help` lists them).

## The container image

Images are published to `ghcr.io/alneb/chorus`: `edge` follows `main`; releases are tagged
`X.Y.Z`, `X.Y` and `latest`. Or build it yourself: `docker build -t chorus .`.

```yaml
# compose.yaml
services:
  chorus:
    image: ghcr.io/alneb/chorus:edge
    restart: unless-stopped
    ports: ["4533:4533"]
    volumes:
      - chorus-data:/data          # chorus.db, server.key, transcode cache, playlist folder
      - /path/to/music:/music:ro   # the library; chorus never writes to it (see below)
    environment:
      CHORUS_PUBLIC_URL: https://music.example.org
volumes:
  chorus-data:
```

The image targets **x86-64-v3** CPUs (AVX2: Intel since 2013, AMD since 2015, Intel N100 and the
like). For an older CPU, build it yourself with `docker build --build-arg TARGET_CPU=x86-64 .`.
ARM images are not published yet.

Without a container: every release (`.github/workflows/release.yml`, on a tag `vX.Y.Z`) also carries
`chorusd-X.Y.Z-x86_64-linux.tar.gz` (generic x86-64, no AVX2 needed), an aarch64 build when that
runner succeeded, and `SHA256SUMS`. `ffmpeg` must be installed on the host.

```sh
tar xzf chorusd-*-x86_64-linux.tar.gz && cd chorusd-*/
./chorusd --db chorus.db user add me --admin
./chorusd --db chorus.db user passwd me
./chorusd --db chorus.db serve --root /path/to/music --scan
```

The image is Debian 13 (trixie) with ffmpeg 7.1. It runs `chorusd serve --scan` as an unprivileged
user (uid 10001) with
`CHORUS_DB=/data/chorus.db`, `CHORUS_LIBRARY=/music` and `CHORUS_LISTEN=0.0.0.0:4533`.

**Back up `/data`.** `server.key` next to the database derives every app password and signed URL:
without it, every device must be paired again.

## A settings file

Any flag can be written down instead, in a TOML file with the flag's name as the key:

```toml
# chorusd.toml
db = "/var/lib/chorus/chorus.db"
library = "/path/to/music"
listen = "0.0.0.0:4533"
public-url = "https://music.example.org"
trusted-proxy = ["10.0.0.0/8"]
```

`chorusd --config /etc/chorus/chorusd.toml serve` reads it (or `CHORUS_CONFIG`); without either, a
`chorusd.toml` in the current folder is read. It counts for every command, so `chorusd user add …` finds the
same database. A flag wins over its environment variable, and that over the file: in the container the
image's three variables above stay as they are. An unknown name stops the start and is named. Keep the file
to yourself (`chmod 600`) when it holds a secret.

## The desktop app

Each release also carries the desktop app (`apps/chorus`, [design/APP.md](design/APP.md)) for Linux x86_64.
It comes as a `.deb`, an `.rpm`, an `.AppImage` and a Flatpak bundle, `chorus-X.Y.Z-x86_64.flatpak`. On a
distribution with Flatpak (Fedora, for one), the Flatpak is the simplest choice:

```sh
flatpak install --user ./chorus-X.Y.Z-x86_64.flatpak   # also fetches GNOME 51 from Flathub if it is missing
flatpak run org.chorus.app                             # or "Chorus" in the app grid
```

- **Updating.** Install the next release's bundle the same way. A bundle is not a repository, so
  `flatpak update` doesn't find new releases yet [G-402].
- **Removing.** `flatpak uninstall --user org.chorus.app`. Add `--delete-data` to also remove the
  login and the music kept offline.
- **Where it keeps its data.** `~/.var/app/org.chorus.app/data/org.chorus.app/` (the login, the
  library copy, covers, offline music, `app.log`).
- **Switching from the .deb or .rpm.** The Flatpak doesn't see their data folder
  (`~/.local/share/org.chorus.app`), so you sign in once more and downloads start again [G-405].

The Flatpak needs only the network, the display, the GPU and sound. It has no access to your files
([APP §8.4](design/APP.md#84-permissions)).

## First steps

```sh
docker exec -it chorus chorusd user add me --admin
docker exec -it chorus chorusd user passwd me             # for --auth-mode local
docker exec -it chorus chorusd device add --user me --name "Phone" --kind subsonic_app
```

`device add` prints the device's API key once and, for a Subsonic app, its app password: use
that password (not your account password) in the app.

## A read-only library

chorus reads the music. The one thing it writes there is the playlist mirror: every playlist as
M3U8 + XSPF files, by default in `Playlists/` inside the first library folder. Two ways to keep
the library untouched:

**Read-only library mode** (nothing at all is written under a library folder):

```sh
# docker run … -e CHORUS_READ_ONLY_LIBRARY=true …   (or chorusd serve --read-only-library)
```

The flag sets the `library_read_only` setting at every start. In this mode the mirror neither
writes nor moves files, `chorusd playlist sync` refuses, and the server refuses to start if its
database, server key, transcode cache or import spool lies inside a library folder. Turning it off
again is explicit: drop the flag and run `chorusd settings set library_read_only false --by <admin>`.
Details: [design/SETTINGS.md](design/SETTINGS.md) §Slice 5.

**Or a writable playlist folder outside the music**, keeping the mirror:

```sh
docker exec chorus mkdir -p /data/playlists
docker exec chorus chorusd settings set playlist_dir /data/playlists
```

Changing the playlist folder later moves the existing playlist files there. Song paths inside the
files are always relative to the file.

**Playlist files already in the library** (`.m3u8`, `.xspf`, `.jspf`, Navidrome's smart `.nsp`, and
Spotify playlists as [Exportify](https://exportify.net) saves them, `.csv`) are imported after every
scan as the oldest enabled admin's playlists, in either case: importing only reads. Turn that off
with `chorusd settings set playlist_import_at_scan false --by <admin>`. To write no playlist files at
all: `chorusd settings set playlist_files false --by <admin>`.

More library folders: `chorusd dir add /music2 --label "Second disk"` (mount it into the
container first). A folder that is unreachable at scan time (an unmounted disk) is skipped and its
songs are kept.

## Keeping up with the files

Every start scans the library (`--scan`; the image's default command), and a person can scan from
Settings → Server → Music folders → "Scan now" (`chorusd scan` also works). Between those, the
server watches the folders: a song, lyric or playlist file written, moved or removed (or a folder
moved in or out) starts one scan after a few seconds of quiet, so a download, a copy or a
reorganisation is picked up without touching the server. Scans never overlap. A disk mounted again
under a library folder is watched again within a minute. Turn the watcher off with `--watch false`
(`CHORUS_WATCH=false`).

The watcher needs one inotify watch per folder. Older kernels allow 8,192 per user (newer ones scale
the limit with memory); when the log says it "can't watch a library directory", raise
`fs.inotify.max_user_watches` on the host (`sysctl fs.inotify.max_user_watches=524288`; a container
shares the host's limit). Network shares (NFS, SMB) send no events for changes made on
another machine: scan by hand there.

## Authentication

`--auth-mode` (`CHORUS_AUTH_MODE`) chooses how people sign in; details in
[design/AUTH.md](design/AUTH.md) §Deployment modes.

| Mode | Who signs people in | Needs |
|---|---|---|
| `local` (default) | chorus, with passwords (`chorusd user passwd`) | nothing |
| `oidc` | an OpenID Connect provider (Authelia, Authentik, Keycloak, Dex…) | `--oidc-issuer`, `--public-url`, a client id and secret file |
| `oidc-gated` | the same, with chorus behind a forward-auth gate; app routes stay open to device keys | as `oidc` |
| `proxy-header` | a trusted reverse proxy sending `Remote-User` | `--trusted-proxy` |

`--oidc-allowed-group` and `--oidc-admin-group` map provider groups to access and admin rights.
Behind a reverse proxy, pass its address with `--forwarded-for-from` so login limits see the real
client address. Serve chorus over HTTPS; `--insecure-cookies` is for local development only.

### Apps behind a login gate

When a forward-auth gate (Authelia, Authentik, oauth2-proxy…) stands in front of every path,
apps can't pass its login page. There are two ways through:

- **The gate lets app routes through** (`/api/`, `/rest/`, `/jellyfin/`, `/stream/`, `/cover/`): chorus checks
  their device keys and signatures itself, so the gate guards only the web pages.
- **The gate accepts an app token** in a header of its own (an app-token gate, an API gateway).
  Give that header (or several, one to a line) to each app when it logs in: `chorus login https://music.example.org --gate
  'X-Token-Header: <token>'` (or `CHORUS_GATE`), or the app's sign-in screen. It is stored with the
  device key and sent beside it on every request: the API, the event socket, streams, covers and
  downloads. chorus's own `Authorization` header still carries the device key, so the gate must
  pass that one on untouched.

Subsonic apps can do neither; they need the first way, or a gate that takes the token as their
Basic login.

## Scrobbling

People link their own ListenBrainz and Last.fm accounts (`chorusd sink …` or the API). Last.fm
also needs an API account for the installation: create one at
<https://www.last.fm/api/account/create>, then enter its key and shared secret in Settings → Scrobbling (as an
administrator; nothing needs restarting), or pass `--lastfm-api-key` (or
`--lastfm-api-key-file`, so the key stays out of the service's definition) and
`--lastfm-secret-file` (a file holding the shared secret). Settings explains it to people while it is missing. Without it, Last.fm deliveries wait;
ListenBrainz is unaffected. Details: [design/SCROBBLES.md](design/SCROBBLES.md).

MusicBrainz lookups for listens the library can't match are **on by default** (the owner's
answer to SCROBBLES.md question 17): they send the artist and title to MusicBrainz, one request a
second. Turn them off with `--musicbrainz false` (`CHORUS_MUSICBRAINZ=false`). Requests
name the project's public address as their contact, as MusicBrainz and ListenBrainz ask;
`--musicbrainz-contact` names a URL of your installation to MusicBrainz instead.

**Similar artists are on by default.** For "related artists" and the Discover home, chorus asks
ListenBrainz (`labs.api.listenbrainz.org`) which artists are similar. Each request carries one MusicBrainz
artist id: of an artist in the library, or of one that people on this server have played at least five
times. No user names, listens, counts, times or tokens are sent, but ListenBrainz can see that this
server asks about these artists. Once a day it also asks for the list of everything that came out, which says nothing about anybody. `--similar-artists false` (`CHORUS_SIMILAR_ARTISTS=false`) turns it off.

**Artists' photos and texts are on by default**, from Wikimedia (Wikidata, Wikipedia, Commons). It is
sent the ids of the Wikidata items MusicBrainz names; for an artist MusicBrainz doesn't name yet, the
artist's name and up to three of their album titles from your library; then the article's title and the
picture's file name. The page of an artist or album you don't have shows such a text too: MusicBrainz is
then sent the page's address, or the artist's name with up to three album titles of the page. `--wikidata false` (`CHORUS_WIKIDATA=false`) turns it off. `--info-languages en,es`
(`CHORUS_INFO_LANGUAGES`) sets the languages of the texts.

Two more sources can fill in covers and portraits. Both are off by default, because
they send ids of what is in your library to another service:

- `--cover-art-archive` (`CHORUS_COVER_ART_ARCHIVE=true`): covers for albums without one.
- `--fanart-key-file` (`CHORUS_FANART_KEY_FILE`): a file holding a fanart.tv API key, for portraits.
- `--discogs-token-file` (`CHORUS_DISCOGS_TOKEN_FILE`): a file holding your own Discogs token (Settings, Developers on discogs.com), to look albums and artists up there by hand. The title and artist you look up are sent. What it answers is shown and not kept; only the link you choose is. This application uses Discogs' API but is not affiliated with, sponsored or endorsed by Discogs. 'Discogs' is a trademark of Zink Media, LLC.
- `--audio-checks` (`CHORUS_AUDIO_CHECKS`, default on): reads every file once in the background for a checksum of its audio, so a file moved and retagged is recognised. Reads only.
- `--fpcalc` (`CHORUS_FPCALC`): Chromaprint's `fpcalc`, to fingerprint files too.
- `--acoustid-key-file`, `--acoustid-user-key-file` (`CHORUS_ACOUSTID_KEY_FILE`, `CHORUS_ACOUSTID_USER_KEY_FILE`): files holding AcoustID keys, to ask which recording a song sounds like. Needs `--fpcalc`; the second key is required by the service from 2027-01-01.

They use the same contact. `chorusd metadata gather` runs them once by hand.

## The extractor's sandbox

Outside a container, the extractor (YouTube Music, YouTube) runs under bubblewrap. Inside one,
bubblewrap can't mount `/proc`, so chorus tries it once at start, logs a warning and runs the
extractor without it: the container is then the sandbox. `--extract-sandbox none`
(`CHORUS_EXTRACT_SANDBOX=none`) skips the try and the warning.

## Transcoding

`ffmpeg` (in the image) transcodes when a client asks for another format or bitrate. Results are
cached under `/data/transcode-cache` (`--transcode-cache`, budget `--transcode-cache-mib`,
default 2048).
