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

Groups at the provider can give access and rights; [Friends and family](#friends-and-family-with-lldap-and-authelia)
has the steps.
Behind a reverse proxy, pass its address with `--forwarded-for-from` so login limits see the real
client address. Serve chorus over HTTPS; `--insecure-cookies` is for local development only.

### Friends and family, with LLDAP and Authelia

chorus reads groups from the sign-in service and needs no directory of its own: LLDAP holds people and groups,
Authelia signs people in and names their groups to chorus.

| Setting | Members of that group | Example |
|---|---|---|
| `CHORUS_OIDC_ADMIN_GROUP` | run the server and share the library | `chorus-admin` |
| `CHORUS_OIDC_MEMBER_GROUP` | share the library | `chorus-member` |
| `CHORUS_OIDC_GUEST_GROUP` | are guests: they stream and never see the library ([GUESTS](design/GUESTS.md)) | `chorus-guest` |
| `CHORUS_OIDC_ALLOWED_GROUP` | may sign in at all; unset: everybody the service lets in | |

**The guest group is what turns this on.** Without it, all is as before: everybody who signs in and isn't an
administrator shares the library. With it, groups are read at each sign-in: admin counts more than guest, and guest
more than member. **A new person in none of the three starts as a guest.** An account that is there already and in
none of them stays what it is.

The steps:

1. **LLDAP.** Make the groups `chorus-admin`, `chorus-member` and `chorus-guest`. Put your own accounts into the first
   two: once an admin group is set, whoever isn't in it stops being an administrator at their next sign-in.
2. **Authelia, people.** Point `authentication_backend.ldap` at LLDAP (`implementation: 'lldap'`), with a service
   account that may read people and groups. If you had a users file before, read
   [Moving to LLDAP](#moving-authelia-from-a-users-file-to-lldap) first.
3. **Authelia, chorus.** The client needs the `groups` scope; chorus asks for `openid profile groups`. Nothing more:
   what Authelia (4.39 and later) leaves out of the ID token, chorus reads from its userinfo endpoint.

   ```yaml
   identity_providers:
     oidc:
       clients:
         - client_id: chorus
           client_name: chorus
           client_secret: '<the hash of the secret>'
           authorization_policy: two_factor      # or one_factor, or a policy of yours that denies others
           redirect_uris: [https://music.example.org/auth/oidc/callback]
           scopes: [openid, profile, groups]
           consent_mode: pre-configured          # asks once, then remembers the answer
           pre_configured_consent_duration: 1 year
   ```
4. **chorus.** Add the settings and restart:

   ```sh
   CHORUS_OIDC_ADMIN_GROUP=chorus-admin
   CHORUS_OIDC_MEMBER_GROUP=chorus-member
   CHORUS_OIDC_GUEST_GROUP=chorus-guest
   ```
5. **Look.** Sign out and in with your own account. Settings → Server → People says "by their group at the sign-in
   service" beside everybody whose rights a group decided.

**To add a friend:** make their account in LLDAP, put it into `chorus-guest`, and send them chorus's address. Their
account in chorus appears when they first sign in. If other people have accounts in your LLDAP who should not use
chorus at all, deny them in Authelia's policy for this client, or put everybody who may into one more group and name
it in `CHORUS_OIDC_ALLOWED_GROUP`: guests need to be in it, too.

**When a group changes, or somebody is removed.** chorus hears of it when the person signs in; a sign-in counts at
once for all their browsers, apps and app tokens. So with a guest group **everybody signs in anew every 7 days**
(`CHORUS_OIDC_SIGN_IN_AGAIN_DAYS`; 0 turns it off). After that their browsers and apps wait. Signing in in a browser
lets the same ones go on; nothing needs setting up again. If Authelia still remembers the person, it is one click.
Somebody removed from LLDAP can't sign in any more, so everything of theirs stops after 7 days at the latest. To stop
somebody **now**: People → Lock out, or Make them a guest (that one lasts if their group says the same).

**While Authelia is down nobody is asked to sign in**, and whoever was waiting goes on, within 5 minutes. chorus asks
Authelia itself whether it answers. Once it does, whoever is due is asked, again within 5 minutes. So somebody you
removed could come back for the length of an outage: lock out on the People page whom you want out in any case; that
holds always. If Authelia answers but LLDAP behind it doesn't, chorus can't see that, and who is due waits until
LLDAP is back.

Accounts chorus made itself (`chorusd user add`) and that never signed in through Authelia are not touched by any of
this.

**Mode `proxy-header`** has the same groups as `--proxy-admin-group`, `--proxy-member-group` and
`--proxy-guest-group`, read from `Remote-Groups` with every request. The proxy makes no accounts, so make a friend's
with `chorusd user add <name>` and `chorusd user guest <name>` before you give them the address. Apps don't come through the
proxy and nobody signs in again there: lock out by hand whom you remove.

#### Moving Authelia from a users file to LLDAP

chorus knows a person by the `sub` Authelia sends, not by name. Authelia keeps it in **its own database**, as a random
id for each user name. It therefore stays the same when people move to LLDAP, if the database is kept and the user
name is spelt the same, capitals included. This is read from Authelia's source (4.39.28); its documentation
only promises that `iss` and `sub` stay. Before inviting anybody:

1. Save the ids: `authelia storage user identifiers export --file before.yml`.
2. Switch to LLDAP and sign in to chorus with each account that was there before.
3. Export again and compare: no name you had may have a second line. In chorus, People must show no new account.

If an id did change, chorus does not give the account to the new one: with the same name the sign-in is refused, and
the log says that the name is taken. Then put the old id back (`authelia storage user identifiers import`).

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
