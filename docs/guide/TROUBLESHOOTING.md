# Troubleshooting

What to check when something doesn't work. Most of it needs an administrator.

## Where to look first
- **Server**: the top of the page says **All is well.** or lists the problems, such as little space on a disk or a service
  that doesn't answer.
- **Server → Activity**: the last 500 warnings and errors, and what runs in the background.
- **The log**: `docker logs chorus`, or `journalctl -u chorus` for a systemd service. `RUST_LOG=debug` makes it say more.

## A scan finds nothing
| Check | How |
|---|---|
| Is it the right folder? | **Server → Library → Music folders** shows the path. In a container it must be the path inside, such as `/music` |
| Can chorus see the files? | `docker exec chorus ls /music`. If it is empty, the volume is wrong. If it says "Permission denied", let user id 10001 read the folder |
| Is SELinux in the way? | On Fedora and similar systems, add `:z` to the music volume. This relabels the folder's files |
| Is the folder paused? | Choose **Read it again** in its menu |
| Are they formats chorus reads? | See [The first scan](GETTING-STARTED.md#the-first-scan). WMA and DSD files are not read |
| What does the scan say? | The line below **Scan now** says how the last scan ended |

**New files don't appear.** Press **Scan now**. If that finds them, chorus isn't told about changes: see
[Noticing new files](../DEPLOY.md#noticing-new-files).

## Streams don't start
1. Try a file from your own library. If that doesn't play either, the problem isn't the streaming service.
2. Open **Server → Sources**. A service that failed too often is paused for a while and says until when.
3. On the same page, under **Stream sources**, press **Look for an update**. YouTube changes often, and chorus must
   follow. If somebody pressed **Stop updates…**, press **Allow updates**.
4. Look in the log for `stream providers are off`. It says what is missing. This is normal for a server installed
   without Docker until [the extractor is set up](../DEPLOY.md#without-docker).
5. Check that the server itself has internet access, and that an ad blocker for the whole network isn't blocking YouTube.

If only one song fails, open **About this song** and choose one under **Also on the streaming services** or **Other versions to stream**. A
guest who played 60 new songs within an hour has to wait.

## Songs don't play in one browser or app
- If the song starts elsewhere, look at the device button in the player: the music may be playing on another device.
- Choose another **Sound quality**, such as **Normal, 128 kbps**. If that works, the browser can't play the original
  format. If only the original works, `ffmpeg` is missing on the server.

## Covers are missing
chorus shows the cover you chose for an album. Without one it takes it from the files' tags first, then from a picture in the album's folder named `cover`,
`folder` or `front` (`.jpg`, `.jpeg`, `.png` or `.webp`).

- **One album:** choose **Correct it…** in its menu and **Choose a picture**.
- **Many albums:** an administrator can let chorus fetch them with `CHORUS_COVER_ART_ARCHIVE=true`, see
  [Information and pictures](../DEPLOY.md#information-and-pictures). It works for albums chorus found on MusicBrainz.
- **Photos of artists** come from Wikimedia, and later than the albums: a large library takes hours. Not every artist has
  one.
- **No covers at all behind a proxy or gate:** `/cover/` and `/artist-image` must reach chorus.

## The phone can't reach the server
| What the app says | What to check |
|---|---|
| No network | The phone's own connection |
| Your server doesn't answer | Open the same address in the phone's browser. At home it may need Wi-Fi, elsewhere a VPN |
| A login page is in the way | A gate guards the address, see [below](#a-login-page-is-in-the-way) |
| The server no longer knows this phone | The phone was removed, or its account was locked out. Sign in again |

If the browser on the phone can't open the address either:

- `127.0.0.1` and `localhost` mean the phone itself. Use the server's name or address.
- Without a certificate, write `http://` in front, and the port: `http://192.168.1.10:4533`.
- chorus started without Docker listens only on its own computer. Set `CHORUS_LISTEN=0.0.0.0:4533`.
- Check the server's firewall for port 4533.

## Signing in does not work
**The browser asks again after a correct password.** The address has no HTTPS. Browsers then don't keep chorus's sign-in,
except at `http://127.0.0.1:4533` on the server itself. See
[HTTPS and a reverse proxy](../DEPLOY.md#https-and-a-reverse-proxy).

**"too many failed logins".** After ten wrong passwords you have to wait up to ten minutes. If this happens to everybody
at once behind a proxy, set `CHORUS_FORWARDED_FOR_FROM`, so chorus can tell visitors apart.

**The page opens, but nothing updates by itself, and other devices don't appear.** Two causes are likely:

- `CHORUS_PUBLIC_URL` isn't exactly the address in the browser.
- The proxy doesn't pass WebSockets on.

**The sign-in service sends you back with an error:**

| Cause | What to do |
|---|---|
| The redirect address at the service is different | It must be `CHORUS_PUBLIC_URL` with `/auth/oidc/callback` behind it |
| An account with that name exists already | If it is the same person, start chorus once with `CHORUS_OIDC_LINK_EXISTING=true` |
| The person isn't in the allowed group | Add them to `CHORUS_OIDC_ALLOWED_GROUP`'s group |
| chorus can't reach the service | **Server → Sources** shows **The sign-in service**; the log says why |

**With `proxy-header`, nobody is signed in.** The proxy's address must be in `CHORUS_TRUSTED_PROXIES`, as a single
address, and the account must exist: `chorusd user add <name>`.

**Nobody can sign in as administrator.** Use the command line, see
[Forgotten passwords](PEOPLE.md#forgotten-passwords-lost-devices).

### A login page is in the way
The Android app takes you to the gate's login when you press **Open the login page**, and later under **Settings → Server
access**. For Authelia the app asks for your name and password itself; other gates show their web page.
You sign in there again when the gate forgets you. A security key needs Android 14 and a passkey app that lets chorus ask,
such as Authnkey. For every other app, let the apps' paths through the gate, or give the
app the gate's token under **Custom headers** when it signs in. [Apps behind a login gate](../DEPLOY.md#apps-behind-a-login-gate) has both.

## Another music app refuses the password
OpenSubsonic apps need an [app password](OTHER-APPS.md#app-passwords), not your account's. Jellyfin apps need
`/jellyfin` at the end of the address.

## Plays don't reach ListenBrainz or Last.fm
Open **Settings → Scrobbling & history**. The account says when it last worked and what waits.

- **Wants a new sign-in:** connect it again.
- **Listens wait:** press **Send again**. If they wait again, the service may be down.
- **Plays arrive twice:** another app sends them too. Switch that off there.

## Downloads, tags or moved files fail
chorus can't write to the music folder. See
[Letting chorus write to the music folder](../DEPLOY.md#letting-chorus-write-to-the-music-folder).

## The server doesn't start
The last lines of the log say why.

| Message is about | What to do |
|---|---|
| A migration that is missing | The database was opened by a newer version. Update chorus, or [go back](../DEPLOY.md#updating-and-going-back) with a backup |
| An unknown name in the settings file | Correct the name. The key for the music folder is `root` |
| An option that doesn't fit the sign-in mode | Remove it, or change `CHORUS_AUTH_MODE` |
| Files inside the library, in read-only mode | Move the database, key and caches out of the music folders |
| Nothing: the container stops at once with "Illegal instruction" | The processor is too old for the image, see [Requirements](../DEPLOY.md#requirements) |

## Restore a backup
Follow [Backups](../DEPLOY.md#backups). Restore `chorus.db` and `server.key` together, and remove the old
`chorus.db-wal` and `chorus.db-shm`. If only the database is left, chorus works, but app passwords and connected
scrobbling accounts must be made again.

## Report a problem
Look in [Known limitations](../GAPS.md), then open an issue at <https://github.com/alneb/chorus/issues>. Add the
version, which **Server** shows, and the lines of the log around the problem, without passwords and tokens. For a
security problem, follow [Security](../SECURITY.md).
