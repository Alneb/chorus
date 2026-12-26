# Deployment

How to install, configure, back up and update a chorus server. For whoever runs the server; the people who listen start
with [Getting started](guide/GETTING-STARTED.md).

chorus is one program, `chorusd`, with one SQLite database and one key file. The container image also holds what it
needs around it: the web pages, `ffmpeg`, and the extractor that plays songs from streaming services.

- [Requirements](#requirements)
- [Docker or Podman](#docker-or-podman)
- [The first administrator](#the-first-administrator)
- [Volumes](#volumes)
- [HTTPS and a reverse proxy](#https-and-a-reverse-proxy)
- [Sign-in](#sign-in)
- [Apps behind a login gate](#apps-behind-a-login-gate)
- [Every option](#every-option)
- [What chorus sends to other services](#what-chorus-sends-to-other-services)
- [Backups](#backups)
- [Updating and going back](#updating-and-going-back)
- [Without Docker](#without-docker)
- [The desktop app](#the-desktop-app)

## Requirements
| | |
|---|---|
| System | Linux on x86-64 or 64-bit ARM |
| Processor | On ARM, any 64-bit one, such as a Raspberry Pi 4. On x86, for the published image, one with AVX2 (x86-64-v3: Intel since 2013, AMD since 2015). For an older one, build the image yourself with `docker build --build-arg TARGET_CPU=x86-64 -t chorus .` |
| Disk | Room for the caches: by default up to 25 GB of played streams, 2 GiB of converted songs and 512 MiB of pictures. All three can be made smaller |
| Address | An HTTPS address for browsers on other computers, see [HTTPS and a reverse proxy](#https-and-a-reverse-proxy) |

## Docker or Podman
| Tag of `ghcr.io/alneb/chorus` | What it is |
|---|---|
| `latest` | The last release |
| `X.Y.Z`, `X.Y` | That release, or the newest of that series |
| `edge` | The main branch, before it is released |

```yaml
# compose.yaml
services:
  chorus:
    image: ghcr.io/alneb/chorus:latest
    container_name: chorus
    restart: unless-stopped
    ports: ["4533:4533"]
    volumes:
      - chorus-data:/data
      - /path/to/music:/music
      - /path/to/libraries:/libraries   # the music of everybody else
    environment:
      CHORUS_PUBLIC_URL: https://music.example.org
volumes:
  chorus-data:
```

Start it with `docker compose up -d`. The same without compose:

```sh
docker run -d --name chorus --restart unless-stopped -p 4533:4533 \
  -v chorus-data:/data -v /path/to/music:/music -v /path/to/libraries:/libraries \
  -e CHORUS_PUBLIC_URL=https://music.example.org \
  ghcr.io/alneb/chorus:latest
```

With Podman, write `podman` for `docker`. A rootless container sees your files under other user ids, so chorus may not
be allowed to write to the music folder; `--userns=keep-id:uid=10001` makes chorus in the container the same user as you.

The image runs `chorusd serve --scan` as the unprivileged user id 10001, so every start reads the music folders for
changes. Only the first scan, of an empty library, keeps the server from answering. It sets `CHORUS_DB`, `CHORUS_LIBRARY`, `CHORUS_LISTEN`, `CHORUS_WEB`, `CHORUS_EXTRACT_ENV` and
`CHORUS_EXTRACT_SOURCE`; leave those as they are.

**The extractor's sandbox.** Outside a container the extractor runs under bubblewrap. Inside one, bubblewrap usually can't
start; chorus tries once, logs a warning and lets the container be the sandbox. `CHORUS_EXTRACT_SANDBOX=none` skips the
try and the warning.

## The first administrator
Accounts are made on the command line until there is an administrator:

```sh
docker exec -it chorus chorusd user add me --admin
docker exec -it chorus chorusd user passwd me
```

The second command asks for the password. With `--password-stdin` it reads it from standard input instead. Then open
chorus's address and sign in. [People](guide/PEOPLE.md) describes how to add everybody else in the browser.

## Volumes
| In the container | What it holds | Notes |
|---|---|---|
| `/data` | `chorus.db`, `server.key`, the caches, uploads of listening histories, and the extractor's updates | Must be writable. [Back it up](#backups) |
| `/music` | Your music | Read-only is enough for listening |

### Letting chorus write to the music folder
chorus writes to your music folders only for these:

- downloads to the server, and copies of audio CDs;
- tags you write into files, and files you move with **Tidy up**;
- playlist files: every playlist as `.m3u8` and `.xspf`, in `Playlists/` in the first folder of its owner's library (a guest's aren't written).

For those, the folder must be writable by user id 10001. If you want none of them, mount it with `:ro` and switch
on the read-only mode: `CHORUS_READ_ONLY_LIBRARY=true`. chorus then writes nothing there, and refuses to start if its
database, key or caches lie inside a music folder. Reading, and importing the playlist files that are there, goes on.

The mode stays on when you remove the variable. After a restart without it, an administrator turns off **Never write in
the music folders** under **Server → Settings**, or runs
`chorusd settings set library_read_only false --by <administrator>` and restarts.

To keep playlist files with a read-only music folder, leave the mode off and put them elsewhere:
`docker exec chorus mkdir -p /data/playlists`, then set **Folder for playlist files** to `/data/playlists`.

### Folders for everybody's music
Your own music is `/music`. Every other member gets [a library of their own](guide/PEOPLE.md#separate-libraries), in a
folder with their name. Mount a folder for those:

```sh
-v /path/to/libraries:/libraries
```

chorus makes `/libraries/<name>` when somebody first signs in. The folder must be writable for chorus's user. On btrfs or XFS,
put it on the same disk as `/music`: a song two people have then takes its room once. Without `/libraries`, their music goes
to `/data/libraries`.

### More music folders
Mount the folder into the container, for example `-v /mnt/more:/music2`, then add `/music2` under
**Server → Library → Music folders**. A folder that can't be reached during a scan, such as an unmounted disk, is skipped
and its songs are kept.

<a id="cd-drives"></a>
### CD drives
An audio CD put into a drive of the server is copied into the music folder by itself. In a container, chorus needs the
drive, what udev says about it, and the group that may read it:

```yaml
    devices: ["/dev/sr0:/dev/sr0"]
    volumes: ["/run/udev:/run/udev:ro"]
    group_add: ["11"] # the number in `stat -c %g /dev/sr0`
```

The music folder must be writable. A drive plugged in later needs a restart of the container. `CHORUS_COPY_CDS=false`
switches it off. Without Docker, install `cyanrip`.

### Noticing new files
chorus watches the music folders and scans a few seconds after the last change. Two cases need attention:

- **Many folders.** Each folder takes one inotify watch. When the log says "can't watch a library directory", raise the
  limit on the host: `sysctl fs.inotify.max_user_watches=524288`.
- **Network shares.** NFS and SMB don't report changes made on another machine. Set **Scan the library every … hours**
  under **Server → Settings**, or press **Scan now**.

## HTTPS and a reverse proxy
Browsers keep chorus's sign-in cookie only over HTTPS, or on the computer chorus itself runs on
(`http://127.0.0.1:4533`). To use the web app from anywhere else, put a reverse proxy with a certificate in front. The
apps sign in without that cookie and also accept an `http://` address.

1. Set `CHORUS_PUBLIC_URL` to the exact address people open, such as `https://music.example.org`. With another
   address, browsers are refused the live connection that carries playback between devices.
2. Give chorus an address of its own (`music.example.org`), not a folder of another site.
3. Pass `Authorization`, and the WebSocket upgrade for `/api/events` and `/jellyfin/socket`.
4. Allow large uploads: a listening history may be up to 1 GiB.
5. Set `CHORUS_FORWARDED_FOR_FROM` to the address the proxy connects from, so that limits on wrong passwords count
   each visitor and not the proxy. It takes single addresses, separated by commas, and no ranges.

Caddy needs one line, since it passes all of that by itself:

```
music.example.org {
    reverse_proxy 127.0.0.1:4533
}
```

nginx:

```nginx
map $http_upgrade $connection_upgrade { default upgrade; '' close; }

server {
    listen 443 ssl;
    server_name music.example.org;
    # ssl_certificate and ssl_certificate_key

    client_max_body_size 1g;

    location / {
        proxy_pass http://127.0.0.1:4533;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_buffering off;
        proxy_read_timeout 1h;
    }
}
```

## Sign-in
`CHORUS_AUTH_MODE` chooses how people sign in to the web pages. Apps always end up with a key of their own, in every
mode. [Authentication](design/AUTH.md) has the details.

| Mode | Who checks people | Needs |
|---|---|---|
| `local` (default) | chorus, with passwords | nothing |
| `oidc` | An OpenID Connect provider: Authelia, Authentik, Keycloak, Dex and others | `CHORUS_OIDC_ISSUER`, `CHORUS_PUBLIC_URL`, a client at the provider |
| `oidc-gated` | The same, when a login gate also stands in front of chorus | as `oidc`, and [the gate's exceptions](#apps-behind-a-login-gate) |
| `proxy-header` | A reverse proxy that sends the name in `Remote-User` | `CHORUS_TRUSTED_PROXIES` |

An option that doesn't belong to the mode stops the start, and the message names it.

### OpenID Connect
At the provider, register a client with the redirect address `https://music.example.org/auth/oidc/callback` and the
scopes `openid profile groups`. In Authelia:

```yaml
identity_providers:
  oidc:
    clients:
      - client_id: chorus
        client_name: chorus
        client_secret: '<the hash of the secret>'
        authorization_policy: two_factor
        redirect_uris: [https://music.example.org/auth/oidc/callback]
        scopes: [openid, profile, groups]
        consent_mode: pre-configured
        pre_configured_consent_duration: 1 year
```

For chorus, put the secret itself in a file that only chorus can read, and mount it:

```sh
CHORUS_AUTH_MODE=oidc
CHORUS_PUBLIC_URL=https://music.example.org
CHORUS_OIDC_ISSUER=https://auth.example.org
CHORUS_OIDC_CLIENT_SECRET_FILE=/run/secrets/chorus-oidc
```

- An account is made when somebody first signs in.
- chorus knows a person by the provider's `sub`, not by name. If a new person's name is already an account in chorus, the
  sign-in is refused. When that account is really theirs, start chorus once with `CHORUS_OIDC_LINK_EXISTING=true`.
- chorus starts while the provider is down, and retries in the background.

### Groups, friends and family
Groups at the provider can decide who may do what. Changes count at the person's next sign-in.

| Variable | People in that group |
|---|---|
| `CHORUS_OIDC_ADMIN_GROUP` | run the server. When set, whoever isn't in it stops being an administrator |
| `CHORUS_OIDC_MEMBER_GROUP` | are members: each has [a library of their own](design/LIBRARIES.md), unless you let them share one. Read only beside the guest group; without that, everybody is a member |
| `CHORUS_OIDC_GUEST_GROUP` | are [guests](guide/PEOPLE.md#guests): their library is empty, and they save no files on the server |
| `CHORUS_OIDC_ALLOWED_GROUP` | may sign in at all. Guests need to be in it too. Unset: everybody the provider lets in |

Without a guest group, everybody who signs in is a member. With one:

- Administrator counts more than guest, and guest more than member.
- A new person in none of the three starts as a guest. An account that exists already stays what it is.
- Everybody signs in again every 7 days, because that is when chorus hears that a group changed or that somebody is gone.
  Until they do, their browsers and apps wait, and then go on by themselves. `CHORUS_OIDC_SIGN_IN_AGAIN_DAYS` changes
  the number; 0 turns it off. While the provider can't be reached, nobody has to.

To stop somebody at once, use **Lock out…** under **Server → People & apps**.

**Changing the directory behind the provider** (for example Authelia from a users file to LLDAP) must keep each person's
`sub`. In Authelia, export the ids before and after with `authelia storage user identifiers export` and compare them. If a
`sub` did change, chorus refuses the sign-in because the name is taken; put the old id back with
`authelia storage user identifiers import`.

### A proxy header
```sh
CHORUS_AUTH_MODE=proxy-header
CHORUS_TRUSTED_PROXIES=172.18.0.2
```

chorus believes `Remote-User` only from those addresses. Each is a single address; ranges are refused. The proxy must
remove a `Remote-User` that a visitor sends. Accounts are not made by themselves: add each with `chorusd user add <name>`.
`CHORUS_PROXY_ADMIN_GROUP`, `CHORUS_PROXY_MEMBER_GROUP` and `CHORUS_PROXY_GUEST_GROUP` work as for OpenID Connect and
are read from `Remote-Groups` with every request.

## Apps behind a login gate
When a gate such as Authelia, Authentik or oauth2-proxy guards every path, apps can't get past its login page. There are
two ways through.

**The gate lets the apps' paths through.** chorus checks the keys and signatures on them itself, so the gate then guards
only the web pages:

| Path | For |
|---|---|
| `/api/`, `/stream/`, `/cover/`, `/artist-image` | chorus's own apps |
| `/rest/` | OpenSubsonic apps |
| `/jellyfin/` | Jellyfin apps |
| `/1/`, `/2.0/` | Scrobblers that send to chorus |

**The gate accepts a token in a header of its own.** Give that header to each chorus app when it signs in: under
**Custom headers** in the apps, or in the terminal app with
`chorus login https://music.example.org --gate 'X-Token-Header: <token>'` (or `CHORUS_GATE`). The app sends it with every
request. The gate must pass `Authorization` on untouched, because it carries the app's own key.

OpenSubsonic and Jellyfin apps generally need the first way.

## Every option
Each option can be given as a flag, as an environment variable, or in a settings file. A flag wins over the variable, and
the variable over the file. `chorusd serve --help` lists them too. An option whose default is `true` is turned off with
`false`, for example `CHORUS_LRCLIB=false`.

### A settings file
The names in the file are the flags' names without the dashes in front:

```toml
# chorusd.toml
db = "/var/lib/chorus/chorus.db"
root = "/path/to/music"
listen = "0.0.0.0:4533"
public-url = "https://music.example.org"
forwarded-for-from = ["172.18.0.2"]
```

chorus reads the file named by `--config` or `CHORUS_CONFIG`, otherwise a `chorusd.toml` in the current folder. It counts
for every command, so `chorusd user add …` finds the same database. An unknown name stops the start. If the file holds a
secret, keep it to yourself with `chmod 600`.

### The server and its files
| Flag | Variable | Default | What it does |
|---|---|---|---|
| `--config` | `CHORUS_CONFIG` | `chorusd.toml` here, if any | The settings file |
| `--db` | `CHORUS_DB` | `chorus.db` | The database |
| `--server-key` | `CHORUS_SERVER_KEY` | `server.key` beside the database | The key file |
| `--root` | `CHORUS_LIBRARY` | required | The first music folder, as an absolute path |
| `--listen` | `CHORUS_LISTEN` | `127.0.0.1:4533` | Address and port to listen on |
| `--public-url` | `CHORUS_PUBLIC_URL` | `http://127.0.0.1:4533` | The address people open |
| `--web` | `CHORUS_WEB` | none | Folder of the web app; without it chorus serves no pages |
| `--scan` | | off | Scan the music folders at the start; the server answers meanwhile, unless the library is still empty |
| `--watch` | `CHORUS_WATCH` | `true` | Scan when files change |
| `--read-only-library` | `CHORUS_READ_ONLY_LIBRARY` | off | Never write to a music folder |
| `--copy-cds` | `CHORUS_COPY_CDS` | `true` | Copy audio CDs put into a [drive of the server](#cd-drives) |
| `--cyanrip` | `CHORUS_CYANRIP` | `cyanrip` | The program that reads them |
| `--accuraterip` | `CHORUS_ACCURATERIP` | `true` | Compare the CDs the desktop app copies with other people's copies |
| `--playlist-sync-secs` | `CHORUS_PLAYLIST_SYNC_SECS` | `60` | Seconds between looks at the playlist files; 0 starts without them. First start only |
| `--jellyfin-discovery` | `CHORUS_JELLYFIN_DISCOVERY` | `false` | Let Jellyfin apps on the network find chorus (UDP port 7359). A container needs the host's network for it |
| | `RUST_LOG` | `info` | How much is logged, for example `debug` |

"First start only" means that the value is copied into the database at the first start. After that it is changed under
**Server → Settings**.

### Playback and caches
| Flag | Variable | Default | What it does |
|---|---|---|---|
| `--ffmpeg` | `CHORUS_FFMPEG` | `ffmpeg` | The program that converts songs |
| `--transcode-cache` | `CHORUS_TRANSCODE_CACHE` | `transcode-cache/` beside the database | Where converted songs are kept |
| `--transcode-cache-mib` | `CHORUS_TRANSCODE_CACHE_MIB` | `2048` | Its size. First start only |
| `--art-cache` | `CHORUS_ART_CACHE` | `art-cache/` beside the database | Where pictures are kept |
| `--art-cache-mib` | `CHORUS_ART_CACHE_MIB` | `512` | Its size. First start only |
| `--loudness` | `CHORUS_LOUDNESS` | `true` | Measure how loud each file is, so players can even it out |
| `--audio-checks` | `CHORUS_AUDIO_CHECKS` | `true` | Read each file's audio once, to know it again after it is moved and retagged |
| `--audio-check-secs` | `CHORUS_AUDIO_CHECK_SECS` | `900` | Seconds between looks for files not read yet |

### Signing in
| Flag | Variable | Default | What it does |
|---|---|---|---|
| `--auth-mode` | `CHORUS_AUTH_MODE` | `local` | `local`, `oidc`, `oidc-gated` or `proxy-header` |
| `--forwarded-for-from` | `CHORUS_FORWARDED_FOR_FROM` | none | Proxies whose `X-Forwarded-For` is believed |
| `--insecure-cookies` | | off | For development: cookies without HTTPS. Only when chorus listens on `127.0.0.1` or `::1` |
| `--oidc-issuer` | `CHORUS_OIDC_ISSUER` | none | The provider's address |
| `--oidc-client-id` | `CHORUS_OIDC_CLIENT_ID` | `chorus` | chorus's name at the provider |
| `--oidc-client-secret-file` | `CHORUS_OIDC_CLIENT_SECRET_FILE` | none | File with the client's secret; leave out for a public client |
| `--oidc-allowed-group` | `CHORUS_OIDC_ALLOWED_GROUP` | none | Only this group may sign in |
| `--oidc-admin-group` | `CHORUS_OIDC_ADMIN_GROUP` | none | This group administers |
| `--oidc-member-group` | `CHORUS_OIDC_MEMBER_GROUP` | none | This group are members, each with a library of their own |
| `--oidc-guest-group` | `CHORUS_OIDC_GUEST_GROUP` | none | This group are guests |
| `--oidc-sign-in-again-days` | `CHORUS_OIDC_SIGN_IN_AGAIN_DAYS` | `7` | With a guest group: days until everybody signs in again; 0 for never |
| `--oidc-link-existing` | `CHORUS_OIDC_LINK_EXISTING` | off | Join a first sign-in to the account of the same name |
| `--oidc-device-client-id` | `CHORUS_OIDC_DEVICE_CLIENT_ID` | `chorus-tui` | The public client the terminal app signs in with |
| `--trusted-proxy` | `CHORUS_TRUSTED_PROXIES` | none | `proxy-header` only: who may send `Remote-User` |
| `--proxy-admin-group` | `CHORUS_PROXY_ADMIN_GROUP` | none | `proxy-header` only: this group administers |
| `--proxy-member-group` | `CHORUS_PROXY_MEMBER_GROUP` | none | `proxy-header` only: this group are members, each with a library of their own |
| `--proxy-guest-group` | `CHORUS_PROXY_GUEST_GROUP` | none | `proxy-header` only: this group are guests |

### Songs from streaming services
| Flag | Variable | Default | What it does |
|---|---|---|---|
| `--discover` | `CHORUS_DISCOVER` | `true` | Search and play YouTube Music, Bandcamp, YouTube and SoundCloud |
| `--discover-pre-resolve` | `CHORUS_DISCOVER_PRE_RESOLVE` | `true` | Get a search's top song ready before it is played |
| `--ytm-native-search` | `CHORUS_YTM_NATIVE_SEARCH` | `true` | Search YouTube Music without the extractor, which is faster |
| `--extract-env` | `CHORUS_EXTRACT_ENV` | found by itself | The extractor's Python environment |
| `--extract-source` | `CHORUS_EXTRACT_SOURCE` | found by itself | The extractor's code |
| `--extract-js` | `CHORUS_EXTRACT_JS` | `deno,quickjs` | JavaScript runtimes to use, the preferred first |
| `--extract-sandbox` | `CHORUS_EXTRACT_SANDBOX` | `auto` | `auto`, `bwrap`, `systemd-run` or `none` |
| `--extract-memory-mib` | `CHORUS_EXTRACT_MEMORY_MIB` | `1536` | The most memory the extractor may use |
| `--extract-updates` | `CHORUS_EXTRACT_UPDATES` | `true` | Keep the extractor current: a daily look, tested before it is used |
| `--extract-index` | `CHORUS_EXTRACT_INDEX` | `https://pypi.org` | Where its updates come from |
| `--extract-uv` | `CHORUS_EXTRACT_UV` | `uv` on the path | The program that installs them |
| `--invidious` | `CHORUS_INVIDIOUS` | none | Invidious sites to get YouTube's songs through when YouTube refuses the server ([below](#invidious-sites)) |
| `--sponsorblock` | `CHORUS_SPONSORBLOCK` | `false` | Skip the parts of YouTube videos that aren't music |
| `--sponsorblock-url` | `CHORUS_SPONSORBLOCK_URL` | `https://sponsor.ajay.app` | The SponsorBlock server |

#### Invidious sites

[Invidious](https://invidious.io) is another front page for YouTube, which anybody can run. When YouTube refuses your
server, chorus can get a song through such a site instead. List the sites in the order to try them:

```sh
CHORUS_INVIDIOUS=https://invidious.example.org,https://yt.example.net
```

The flag takes the same list. In a settings file it is `invidious = ["https://invidious.example.org", "https://yt.example.net"]`.
An address must be `https` with a public name; chorus doesn't start with one that isn't. The option fills the list at the
first start only: after that you change the sites and their order under **Server → Settings**, at once. With an empty list
no site is asked.

- **A site sees what is played or downloaded through it**, and your server's address. It isn't told who listens.
- **Public sites are run by volunteers.** chorus asks them only for songs that people play or download, one after
  another: at most 6 a minute, and for downloads 3 a minute and 40 an hour. Read a site's rules before you list it, or run
  a site of your own.
- **Some sites switch their API off** or show a bot check. chorus then leaves that site alone for 12 hours and uses the
  next one. A site that doesn't answer is left alone for 2 minutes, then longer.

The Server page lists the sites under **Sources**, **Outside services**: whether each one answers, and until when it is
left alone. With [YouTube cookies](#youtube-cookies) as well, the sites are asked first.

#### YouTube cookies

YouTube sometimes asks a server to sign in "to confirm you're not a bot", and its songs don't play for a while. The cookies
of a YouTube account help then. chorus uses them only when YouTube refuses it without them, and only for what people play
or download. Use a spare account: YouTube can restrict it.

1. Open a private window in your browser and sign in to YouTube with the spare account.
2. Open `https://www.youtube.com/robots.txt` in the same tab, and close every other tab of that window.
3. Export the cookies of youtube.com with a browser extension that writes a `cookies.txt` file (Netscape format). It must
   be allowed to run in private windows.
4. Close the window without signing out. YouTube renews the cookies of an open session, and the exported ones would stop
   working; signing out ends them at once.
5. On the Server page, under **Sources**, **Stream sources**, choose **Upload…** and pick the file. Then delete your copy.

Without an extension: choose **Paste…** there instead, and follow the steps on the page.

The file is a secret: whoever has it can use the account. chorus keeps only its youtube.com and google.com lines, under
`extract/cache/youtube-cookies` in the data folder, where only its own account can read them. **Remove** deletes them. When
the page says that YouTube no longer accepts them, export new ones.

### Lyrics
| Flag | Variable | Default | What it does |
|---|---|---|---|
| `--lrclib` | `CHORUS_LRCLIB` | `true` | Fetch lyrics the files don't have |
| `--lrclib-url` | `CHORUS_LRCLIB_URL` | `https://lrclib.net` | The LRCLIB server |
| `--lrclib-interval-ms` | `CHORUS_LRCLIB_INTERVAL_MS` | `1000` | Time between requests; at least 1000 for lrclib.net |
| `--lrclib-sweep-secs` | `CHORUS_LRCLIB_SWEEP_SECS` | `600` | Seconds between background passes |
| `--genius` | `CHORUS_GENIUS` | `true` | Read lyrics nobody else has from the song's page at Genius, when somebody looks at the song |
| `--genius-token-file` | `CHORUS_GENIUS_TOKEN_FILE` | none | File with an access token for Genius's search, which finds more songs. Make one free at genius.com/api-clients |

### Information and pictures
| Flag | Variable | Default | What it does |
|---|---|---|---|
| `--musicbrainz` | `CHORUS_MUSICBRAINZ` | `true` | Look up albums, artists and unknown listens |
| `--musicbrainz-url` | `CHORUS_MUSICBRAINZ_URL` | `https://musicbrainz.org` | The MusicBrainz server |
| `--musicbrainz-contact` | `CHORUS_MUSICBRAINZ_CONTACT` | the project's page | The contact sent with each request |
| `--musicbrainz-interval-ms` | `CHORUS_MUSICBRAINZ_INTERVAL_MS` | `1000` | Time between requests; at least 1000 for musicbrainz.org |
| `--musicbrainz-sweep-secs` | `CHORUS_MUSICBRAINZ_SWEEP_SECS` | `600` | Seconds between background passes |
| `--wikidata` | `CHORUS_WIKIDATA` | `true` | Texts about artists and albums, and photos of artists |
| `--info-languages` | `CHORUS_INFO_LANGUAGES` | `en` | Languages of the texts, the preferred first: `en,es` |
| `--similar-artists` | `CHORUS_SIMILAR_ARTISTS` | `true` | Related artists, suggestions, new releases and an artist's best-known songs, from ListenBrainz; related artists from Last.fm, with its API account |
| `--cover-art-archive` | `CHORUS_COVER_ART_ARCHIVE` | on | Fetch covers that are missing. `false` turns it off whatever the setting says |
| `--fanart-key-file` | `CHORUS_FANART_KEY_FILE` | none | File with a fanart.tv key, for photos of artists |
| `--discogs-token-file` | `CHORUS_DISCOGS_TOKEN_FILE` | none | File with your Discogs token, to look things up there |
| `--fpcalc` | `CHORUS_FPCALC` | none | Chromaprint's `fpcalc`, to fingerprint files. The image doesn't have it |
| `--acoustid-key-file` | `CHORUS_ACOUSTID_KEY_FILE` | none | File with an AcoustID application key, to ask which song a file sounds like. Needs `--fpcalc` |
| `--acoustid-user-key-file` | `CHORUS_ACOUSTID_USER_KEY_FILE` | none | File with an AcoustID user key; the service requires it from 2027-01-01 |
| `--identify-untagged` | `CHORUS_IDENTIFY_UNTAGGED` | `false` | Ask AcoustID and Discogs about files without tags, without a person asking. Needs their keys |
| `--catalogue` | `CHORUS_CATALOGUE` | none | A prepared [catalogue file](design/CATALOGUE.md) |
| `--music-map` | `CHORUS_MUSIC_MAP` | `music-map.db` beside the catalogue file | A map of who is played by the same people, for [radios](design/RADIO.md#the-map-of-music). Without it a radio knows fewer artists |
| `--song-map` | `CHORUS_SONG_MAP` | `song-map.db` beside the map or the catalogue file | A file of which songs the same people play, for [songs to try](design/DISCOVERY.md#song-file) without a ListenBrainz account |

chorus uses Discogs' API but is not affiliated with, sponsored or endorsed by Discogs. 'Discogs' is a trademark of Zink
Media, LLC.

### Scrobbling
| Flag | Variable | Default | What it does |
|---|---|---|---|
| `--lastfm-api-key` | `CHORUS_LASTFM_API_KEY` | none | The server's Last.fm API key |
| `--lastfm-api-key-file` | `CHORUS_LASTFM_API_KEY_FILE` | none | The same from a file; not both |
| `--lastfm-secret-file` | `CHORUS_LASTFM_SECRET_FILE` | none | File with its shared secret |
| `--lastfm-url` | `CHORUS_LASTFM_URL` | `https://ws.audioscrobbler.com/2.0/` | The Last.fm service |
| `--lastfm-auth-url` | `CHORUS_LASTFM_AUTH_URL` | `https://www.last.fm/api/auth/` | Where people allow chorus |
| `--lb-url` | `CHORUS_LB_URL` | `https://api.listenbrainz.org` | The ListenBrainz service |
| `--outbox-interval-secs` | `CHORUS_OUTBOX_INTERVAL_SECS` | `30` | Seconds between tries to send waiting listens. First start only |

Last.fm needs one API account for the whole server. Create it at <https://www.last.fm/api/account/create>, then enter
the key and the shared secret in the browser under **Settings → Scrobbling & history**, or give them here. After that
everybody connects their own account. ListenBrainz needs nothing.

### Settings kept in the database
The rest is changed in the browser under **Server → Settings**, at once and with undo. On the command line,
`chorusd settings show` lists it and `chorusd settings set <name> <value> --by <administrator>` changes it from the next
start on.

| Name | Default | What it is |
|---|---|---|
| `library_read_only` | `false` | Never write in the music folders |
| `scan_every_hours` | `0` | Scan this often; 0 for only when files change |
| `stream_cache_gb` | `25` | Room for streamed songs |
| `transcode_cache_mib`, `art_cache_mib` | `2048`, `512` | Room for converted songs and for pictures |
| `download_dir`, `download_pattern`, `download_format` | chorus's own | Where downloads go, how they are named, their format |
| `playlist_files` | `true` | Keep every playlist as a file too |
| `playlist_dir` | `Playlists/` in each member's own library | Where those files are |
| `playlist_sync_secs` | `60` | Seconds between looks at them |
| `playlist_import_at_scan` | `true` | Import the playlist files a scan finds |
| `lyrics_lookup` | `true` | Look up lyrics the files don't have |
| `cover_lookup` | `true` | Look up covers that are missing |
| `people_lookup` | `false` | Read who took part in the albums out of Discogs' public file, once a month (some 11 GB are read, not kept) |
| `invidious_sites` | what `--invidious` says at the first start | [Invidious sites](#invidious-sites), one per line, in the order to ask them |
| `magazine_lookup` | `true` | Read the lists of the music magazines somebody chose, once a day |
| `outbox_interval_secs` | `30` | Seconds between tries to send waiting listens |

## What chorus sends to other services
No service is sent your listens unless somebody connects an account for that.

| Service | What it is sent | When |
|---|---|---|
| MusicBrainz | Artists, titles and recording codes of albums and of listens chorus can't place | By default |
| MusicBrainz, AccurateRip | Where the songs of an audio CD begin, which tells the disc | When a CD is copied |
| ListenBrainz | MusicBrainz ids of artists in the library, or played here at least five times, one per request; of artists that chosen music magazines praise, up to 25 together. Once a day, a request for the list of new releases | By default |
| Wikimedia (Wikidata, Wikipedia, Commons) | Ids of articles. For an artist without one, the artist's name with up to three album titles | By default |
| LRCLIB | Artist, title, album and length of songs without lyrics | By default |
| Genius | Artist and title of songs that are looked at and have no lyrics elsewhere | By default |
| YouTube Music, Bandcamp, YouTube, SoundCloud | What people search for and play there. When chorus looks for a stream of a song, its title and artist | By default |
| The Invidious sites you list | The ids of the YouTube videos people play or download through them | When listed, and only while YouTube refuses the server |
| PyPI | A request for new versions of the extractor | By default |
| Cover Art Archive | MusicBrainz ids of albums without a cover | By default |
| Deezer, Apple | Artist and title of suggested songs and albums without a cover | By default |
| fanart.tv | MusicBrainz ids of artists | With a key |
| Discogs | The artist and title somebody looks up; with `--identify-untagged`, the artist and album in the folders' names of files without tags | With a token |
| AcoustID | Fingerprints of songs somebody asks about; with `--identify-untagged`, of files without tags | With a key |
| SponsorBlock | The first characters of a hash of a video's id | When switched on |
| Music magazines, Bandcamp Daily among them | A request for the public list of reviews, once a day; for a Bandcamp column, its page | When somebody chose the magazine; an administrator can turn it off |
| Last.fm, ListenBrainz | The listens of the people who connected an account | When connected |

## Backups
Two files matter, both in `/data`:

- **`chorus.db`**: accounts, playlists, history, corrections. If `chorus.db-wal` exists beside it, it belongs to it.
- **`server.key`**: app passwords are derived from it, and connected scrobbling accounts are encrypted with it. Without it
  those apps and accounts must be set up again.

The caches fill again by themselves. chorus doesn't back up your music files.

**To make a backup**, stop chorus so that the files are complete, and pack them:

```sh
docker stop chorus
docker run --rm --volumes-from chorus --entrypoint sh ghcr.io/alneb/chorus:latest \
  -c 'cd /data && tar cf - chorus.db* server.key' > chorus-backup.tar
docker start chorus
```

A copy of `chorus.db` taken while chorus runs may be damaged. To copy it without stopping, use SQLite's own backup, for
example `sqlite3 chorus.db ".backup copy.db"`.

The backup contains keys. Keep it where only you can read it.

**To restore one**, stop chorus, remove the database that is there, and unpack:

```sh
docker stop chorus
docker run --rm -i --volumes-from chorus --entrypoint sh ghcr.io/alneb/chorus:latest \
  -c 'cd /data && rm -f chorus.db chorus.db-wal chorus.db-shm && tar xf -' < chorus-backup.tar
docker start chorus
```

Remove the old `-wal` and `-shm` files as shown: left beside another database, they can damage it. The apps notice the
older state and fetch their copy of the library again.

## Updating and going back
[Make a backup](#backups) first, then:

```sh
docker compose pull
docker compose up -d
```

A new version brings the database up to date when it starts. **An older version can't open a database that a newer one
has updated**: it stops and says that a newer version has used it. To go back, set the older version as the image's tag,
restore the backup you made before the update, and start. What happened since that backup is lost.

## Without Docker
Each [release](https://github.com/alneb/chorus/releases) has `chorusd-X.Y.Z-x86_64-linux.tar.gz` and `chorusd-X.Y.Z-aarch64-linux.tar.gz`,
which run on any x86-64 or 64-bit ARM processor, and `SHA256SUMS` to check it with. It holds the server only. You need besides:

- **`ffmpeg`**, installed on the system.
- **The web app**, built from the source of the same version with Node.js: `npm ci && npm run build` in `web/` makes
  `web/dist`. Without it, chorus serves apps but no pages.
- **For songs from streaming services**, the source's `extract/` folder, Python 3, `uv`, and `deno` or QuickJS (`qjs`).
  Without them that part is off. To make the extractor's environment:

  ```sh
  cd extract
  uv export --frozen --no-dev --no-emit-project -o /tmp/requirements.txt
  uv venv /var/lib/chorus/extract-env
  VIRTUAL_ENV=/var/lib/chorus/extract-env uv pip install --require-hashes -r /tmp/requirements.txt
  ```

Write a [settings file](#a-settings-file), for example `/etc/chorus/chorusd.toml`:

```toml
db = "/var/lib/chorus/chorus.db"
root = "/path/to/music"
web = "/opt/chorus/web/dist"
extract-env = "/var/lib/chorus/extract-env"
extract-source = "/opt/chorus/extract/src"
public-url = "https://music.example.org"
```

Make the first administrator and start, as the user chorus shall run as:

```sh
export CHORUS_CONFIG=/etc/chorus/chorusd.toml
chorusd user add me --admin
chorusd user passwd me
chorusd serve --scan
```

To start it with the system, put it in a systemd service:

```ini
[Unit]
Description=chorus
After=network-online.target
Wants=network-online.target

[Service]
User=chorus
Environment=CHORUS_CONFIG=/etc/chorus/chorusd.toml
ExecStart=/usr/local/bin/chorusd serve --scan
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

## The desktop app
Releases also carry the [desktop app](design/APP.md) for Linux on x86-64, as `.flatpak`, `.deb`, `.rpm` and `.AppImage`.

```sh
flatpak install --user ./chorus-X.Y.Z-x86_64.flatpak
flatpak run org.chorus.app
```

To update, install the next release's file the same way. `flatpak uninstall --user org.chorus.app` removes the app;
`--delete-data` also removes the sign-in and the music kept offline, which are in
`~/.var/app/org.chorus.app/data/org.chorus.app/`.

## Limitations
- The `edge` image is for x86-64 only; the releases are for ARM too.
- There is no desktop app for Windows or macOS [G-136].
- `flatpak update` doesn't find new releases of the desktop app [G-402].
- The Flatpak doesn't take over the data of an installed `.deb` or `.rpm`: you sign in and download again [G-405].
