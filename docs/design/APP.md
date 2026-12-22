# The app: one Tauri crate for the phone and the desktop

_Status: being built (owner, 2026-12-13: "you continue working, including android"). Follows [WEB](WEB.md) §2 (one UI, two transports) and the phone test in `apps/phone-test` [G-341]._

## 1. What it is

`apps/chorus` is one Tauri 2 crate that builds the Android app and the Linux desktop app. Both show the web UI (`web/`, built once) and run `chorus-client-core` in the app's process:

| Concern | In the browser | In the app |
|---|---|---|
| API calls | `fetch` to the same origin | `fetch` replaced by `invoke("api")`: the core answers ([§3](#3-the-bridge)) |
| Sound | `<audio>` in the page | the core's player; the page sends commands and draws snapshots |
| Covers and media | relative URLs | `chorus-media://` URLs, fetched by the core with its key and cached ([§4](#4-covers)) |
| Live changes, Connect | a WebSocket from the page | the core's socket; its frames are passed to the page |
| Sign-in | the server's own pages | an app screen: server, optional login gate, then pairing or the IdP code |
| Keeps playing when hidden | no | Android: a foreground service holds the process; the core plays without the page |

The phone test showed the last row works in the emulator: five minutes of forced deep sleep without losing sound, with Android waking the page only once a minute. The hour on a real phone is the owner's acceptance test.

## 2. Prior art (surveyed 2026-12-13)

- **`tauri-plugin-media-session`**, **`tauri-plugin-music-notification-api`** and **`tauri-plugin-native-audio`** (Tauri 2 plugins). They give a media notification and lock-screen controls, and the last two also play through ExoPlayer/Media3. **Not taken:** their buttons reach JavaScript, and the page is exactly what Android suspends. Their players are not the core's player (the owner: "we need to use the core thats why we did it").
- **Android's Media3 `MediaSessionService`** guidance gives the shape we follow: a foreground service of type `mediaPlayback`, holding a media session, whose notification shows what plays. We use the framework's `android.media.session.MediaSession`, which needs no AndroidX dependency. Its callbacks call into Rust through JNI, so the lock screen works while the page sleeps.
- **The phone test's `PlaybackService.kt`** (ours): the wake lock, the Wi-Fi lock and the notification are reused. Tauri ends the process when its last window closes; the test's `prevent_exit` is kept.
- **openapi-fetch's `fetch` option**: the web client takes a custom `fetch`, so the screens don't change ([§3](#3-the-bridge)).

## 3. The bridge

The page's typed client (`web/src/lib/api/client.ts`) is made with `createClient({ fetch })`. In the app that `fetch` turns a `Request` into `invoke("api", { method, path, query, body })` and the answer back into a `Response`. Screens can't tell the difference.

In Rust, `bridge.rs` sorts each request into one of the kinds of [WEB](WEB.md) §2.1 by its route:

1. **local**: the GETs the mirror answers (the `MIRRORED` list of the parity test). They are tried online first, with the mirror answering when the server can't be reached. Later they may be answered from the mirror first.
2. **forwarded**: everything else goes to the server with the device key and the gate's header. Offline, it gets a `503` with a reason the page shows.
3. **queued** writes (the outbox) come in a second step. For now writes are forwarded.

`reads::answer(reads, path)` in client-core is the router for the first kind, and `flat::answer` for the flat album, artist and song pages ([MIRROR §Flat pages](MIRROR.md#flat-pages-session-020)). It answers only queries the mirror can follow (the album list without sorting or filters), so a sorted list offline is a 503 rather than a wrong order. A proxy's `502`–`504` for a GET counts as no answer too, since a gate in front stays up when chorus is down — unless its body is chorus's own `{"error": …}`: a 502 from chorus itself (a provider that failed) is an answer and goes to the page.

**Whether the server can be reached** is one answer for the whole app (`line.rs` in client-core), not each request's own discovery:

- Every answer of chorus says it can. A request without one, or with a proxy's 502 or a web page in its place, raises a doubt, and so do a lost event socket, a change of network (Android tells the app, the page's `online` and `offline` events too) and somebody opening the app.
- A watcher settles a doubt with one small request over a connection of its own: refused means away after a second look a second later, silence after 6 seconds. It asks again after 2, 4, 8 … 30 seconds until there is an answer.
- While the server is away a read isn't sent: the mirror answers at once, or the page gets its `503`. Changes that can wait are queued at once; other changes still try, so a wrong verdict refuses nothing.
- Back again, the kept connections are dropped, the event socket opens, the outboxes are sent, a sync runs, and the page asks again for what it shows.
- A slow connection is not an absent one. A read without the start of an answer after 3 seconds is asked over a new connection as well (a phone's old one may have died without a word), and any answer says the server is there. While other answers still begin the line is only slow, and nothing is asked twice. Nor are reads that take the server seconds by their nature (discovery, metadata, administration).

**What a page costs on a phone's connection** [G-449] is measured in [PERF](PERF.md#a-phones-connection). All requests share one HTTP/2 connection where the proxy in front speaks it (chorusd itself speaks HTTP/1.1), and JSON travels gzipped (`smaller.rs` in chorus-server; never sound or pictures, and never for another site's page, which could learn from the lengths). The bundle of reads a page opens with is handed to the page whole, so its largest answer decides when the page shows: nothing large belongs in it.

The page draws what this device has before any of this is known: the last person signed in, the last answers of the main pages, and "On this device" once the server is away.

Routes the browser alone uses (administration, the account pages) are forwarded like the rest. A device key's scopes already refuse what a device may not do.

## 4. Covers

`Cover.svelte` is the one place that draws a server picture. In the app, a relative URL (`/cover/…`, `/api/…`) becomes `chorus-media://localhost/<path>`; Android serves custom schemes as `http://chorus-media.localhost/<path>`. The Rust side fetches it with `Api::fetch_signed`, keeps it in the core's cover cache, and serves the cache when offline. The covers of everything kept on the device are fetched with the songs. Offline, a mirrored answer names its covers by unsigned URLs, which the cache also answers [G-026].

One cover therefore has several addresses: unsigned from the mirror, and signed anew each week by the server. `Cover.svelte` keeps the picture it shows when only the signature changes (`pictureOf`). Before, a page drawn from what is kept here and then from the server's answer loaded every cover on it twice, and each one blinked.

## 5. Signing in: the connect screen

Both apps have the same screen: `web/src/lib/AppSignIn.svelte` (the web UI as an app, desktop and Android) and `SignIn.kt` (Kotlin). It shows when no login is stored, one step to a screen, and offers every way in the server has and only those. The owner asked for it twice: "a special UI for connecting to the server, with all the login possibilities" (2026-12-13), and "login page in kotlin, including custom headers, just doing the normal authelia login, simple login, code login, etc all of those with a nice ui, in the web version too" (2026-12-22).

1. **Address.** `music.example.org` is taken as https; a machine of the house (`192.168.1.5:4533`, `nas.local`, `localhost`) as http; a typed scheme is kept (`login::address`). The core's `Server::offers` reads `GET /api/auth/methods`.
   - **Custom headers**, any number, are sent with every request (`gate.rs`: one `Name: value` to a line, checked, stored with the key, never logged). `Authorization` is refused, chorus's own key goes there.
   - **A login page in front.** If one answers instead of chorus, that is `LoginError::Gated`: a redirect to another origin, or an answer that isn't JSON (Authelia's 302 or 401 page). The headers then open by themselves, with a sentence saying why.
2. **Ways**, as rows; the first is the filled one (`web/src/lib/signing.ts`, tested):

   | Way | When it is offered | What happens |
   |---|---|---|
   | Name and password | auth mode `local` (`methods` holds `password`) | `POST /api/auth/token` makes a new device |
   | Sign in with the browser | always | the browser opens by itself on the identity provider's page when the server names an IdP device flow (RFC 8628, the ID token exchanged at chorusd), else on `<server>/pair` with the code filled in, which signs the person in first. The person logs in as usual and lets the device in |
   | With a code | always (pairing) | a code someone signed in enters at `<server>/pair`, for a device without a browser at hand |
   | Device key | always | a `chk_…` key made under Settings → Apps and devices, or by `chorusd device add`; `/api/me` answers `device_id` for it, so the app stores the device it belongs to |

   The device's name is editable. **Manage the server from it too** (web UI's app; the owner, 2026-12-13: "admin in apps too") asks for `admin`: granted to administrators only, and it can be taken back under Settings → Apps and devices.
3. **Waiting** (browser and code): the code in large type, the page, a countdown, and Back, which aborts the waiting task (`log_in_cancel`). The Kotlin app opens the page in a tab over itself and closes the tab once it is signed in.

Each login is written to a file of its own (`credentials.new.json`) and renamed over `credentials.json` only once the key has been checked. A failed or cancelled login therefore leaves the old one in place, and the app keeps exactly one login. The credentials file lives in the app's data folder; Android has no `~/.config`.

**Tested** (2026-12-13, the screen before its new design): the core's ways in `crates/chorus-client-core/tests/it/sign_in.rs`. These cover offers on a local server; a login page answering 200 HTML, 401 HTML and a cross-origin 302; a pasted key stored with its device; a wrong key and a wrong password refused with nothing stored; and a password making a new device. The screen was driven in the desktop app through tauri-driver: address, login page, ways, a pairing code and cancel, a wrong password, then the right one into the library.

**The stored login is waited for.** The window opens beside starting the core with the stored login,
and the page may ask who is signed in before that is done. The question then waits for it, and a
login that didn't start is tried again, then an error with a button to try again, never "signed
out": only a key the server refuses, or no stored login, leads to the connect screen.

## 6. Android specifics

- `PlaybackService` is a foreground service of type `mediaPlayback` that holds a `MediaSession`.
  - Play, pause, next, previous and seek call Rust through JNI (`Java_org_chorus_app_Native_*`). Rust calls back with the title, artist, cover, position and state.
  - The cover is a bitmap of at most 320 px in the session's metadata, made from the core's cached file: the system can fetch neither a signed URL nor anything offline. Owned and streamed songs take the same way.
  - Only what plays *here* is shown. When another device plays, or nothing is loaded, the session is stopped and its old title goes.
  - It starts when playback starts. It may leave the foreground after a pause of ten minutes, as Android's guidance says.
- On the desktop the same facts (client-core's `now`) go to MPRIS through client-core's `media-keys`, the cover as a `file://` URL [G-401].
- Settings → This device lists what is kept, pin by pin, with how many songs are here and their size. Song rows mark the songs that are here; without the server the others are dimmed, and a line says so.
- **On this device** (`/device`, `web/src/pages/Device.svelte`): what is kept, with its progress, what couldn't be downloaded (Try again), and every song that is here, by album or all, to search, sort and play. Without the server for four seconds it takes the home page's place, and the side bar and the phone's tabs leave out what needs the server. Its songs come from the mirror (`offline_songs`), only those not known yet.
- **Changes made without the server:** hearts, stars, ratings, hides and changes to playlists (made, renamed, put in order, songs in and out) join the core's outbox (`writes::Op::asked` recognises the page's request) and the page gets a 202. While anything waits, newer ones wait behind it, so an old change never lands on top of a newer one. Renames, deletes and moves still fail at once, as `MIRROR.md` says.
- Kept offline: the core's `offline` module (pins, and the smart cache, on by default with 2 GB: what played lately and what plays next, owned or streamed). Downloads run on Wi-Fi only unless the user says otherwise.
- The process outlives its window: the music goes on when the app is swiped away. Opened again, Android makes a new activity in the old process, and Tauri puts nothing in it by itself (a black screen until 0.0.8). `android::reopened` gives it a window, which finds the running core. Back on the first page puts the app in the background instead of closing its window.
- Distribution: a signed APK on GitHub releases. **One release key, the same for every build** (owner, 2026-12-13). Android installs an update only over an app signed with the same key, so a lost or changed key means uninstalling and losing the app's downloads.
  - The keystore is made once and backed up by the owner, and never goes in the repository.
  - CI signs with it (`.github/workflows/android.yml`: called by `release.yml` on a version tag, which publishes the APK with the other packages and stamps the tag's version into it (`CHORUS_APP_VERSION`: Android's version code comes from it, and an update must not have a lower one; `build.sh` makes it 100000 + major × 1000000 + minor × 1000 + patch, above what builds before the first release had); or by hand) from the repository secrets `ANDROID_KEYSTORE_BASE64` and `ANDROID_KEYSTORE_PASSWORD` (`ANDROID_KEY_ALIAS` when it is not `chorus`). Without them the run stops instead of signing with another key.
  - Making the key, once: `keytool -genkeypair -keystore chorus-release.jks -storetype PKCS12 -alias chorus -keyalg RSA -keysize 4096 -validity 36500`, then `base64 -w0 chorus-release.jks | gh secret set ANDROID_KEYSTORE_BASE64` and `gh secret set ANDROID_KEYSTORE_PASSWORD`.
  - Debug builds keep Android's debug key and a different app id (`org.chorus.app.debug`), so both can be installed at once.

## 7. Order of work

1. Gate header in client-core (done: `crate::gate`; the TUI's `chorus login --gate`).
2. `apps/chorus` on the desktop: the bridge, covers, sign-in and the core's player behind the web's `Player` interface. It is tested through `tauri-driver` (WebDriver on WebKitGTK) against a test server, with `CHORUS_AUDIO=silent` so nothing is heard.
   - Written: `bridge.rs` with offline answers from `reads::answer` (the parity test holds them equal to the server's), `media.rs`, `player.rs`, `sign_in.rs`; the page's `app.ts`, `CorePlayer`, `AppSignIn`.
3. Android: the service with its media session, built and played in the emulator.
4. Offline choices and downloads on the phone.
5. A signed release build, and the owner's hour with the screen off.

## 8. The desktop app as a Flatpak

The owner, 2026-12-14: "the desktop tauri app, that we should build as a flatpak in ci". The owner's desktop is Fedora with Flatpak apps. Every release now carries `chorus-X.Y.Z-x86_64.flatpak`, a single-file bundle, next to the .deb, .rpm and .AppImage. The files are in `apps/chorus/flatpak/`: the manifest `org.chorus.app.yml`, the launcher `org.chorus.app.desktop`, the AppStream metainfo template `org.chorus.app.metainfo.xml.in`, and `bundle.sh`, which CI and a desktop both run.

### 8.1 Prior art (surveyed 2026-12-14)

- **Tauri's own Flatpak guide** (v2.tauri.app/distribute/flatpak). It offers two manifests. One repackages the `.deb` Tauri builds (`ar -x`, `tar -xf data.tar.gz`, `install` into `/app`). The other builds from source inside flatpak-builder, with every crate and npm package vendored by `flatpak-cargo-generator.py` and `flatpak-node-generator`. It names `org.gnome.Platform//51` as the runtime that carries every library a Tauri app links. Its finish-args are Wayland, fallback X11, DRI and IPC. **Taken:** the `.deb` repackaging, the runtime and those four permissions.
- **Flathub's Tauri apps.** They split the same way. Pot (`com.pot_app.pot`) and similar apps repackage their release `.deb` or binary. Cinny (`in.cinny.Cinny`) builds from source with generated `cargo-sources.json` and `node-sources.json`, because Flathub wants to rebuild what it ships. The from-source manifests carry thousands of generated source entries, and those must be regenerated at every lock file change. **Not taken** for now (see §8.2).
- **flatpak/flatpak-github-actions** and Flathub's images (`ghcr.io/flathub-infra/flatpak-github-actions:gnome-NN`, tags up to `gnome-51`). These are a container with flatpak-builder, plus an action that builds and uploads a bundle. **Taken:** the image. **Not taken:** the action, as in Atlas: it runs on Node.js 20, which GitHub is retiring, and calling flatpak-builder from a script lets a desktop run the same command.
- **The owner's Atlas** (`~/Projects/atlas/packaging/flatpak`, `.github/workflows/packages.yml`). It packages binaries built on Ubuntu into the GNOME runtime with a `simple` module, and its CI job runs flatpak-builder in Flathub's image with `--install-deps-from=flathub --disable-rofiles-fuse`, then `flatpak build-bundle`. Atlas also publishes a signed OSTree repository on GitHub Pages (`flatpak-repo.yml`), so `flatpak update` brings each release. **Taken:** the job's shape, the arguments, the licence and icon layout, the `StartupWMClass` line. **Later:** the repository [G-402].

### 8.2 Repackaging the .deb, not building from source

The Flatpak is made from the `.deb` that the `desktop` job builds. The reasons:

- **One binary.** The .deb, the .rpm, the AppImage and the Flatpak all run the same build, made once with the tag's version. A second compile inside flatpak-builder would be a second binary to trust, and 20–40 minutes more CI.
- **No vendoring.** A from-source build needs the generated sources for `apps/chorus/Cargo.lock` (its own workspace) and `web/package-lock.json`, regenerated at every dependency change, or the build breaks offline. That is only worth paying for Flathub, which requires it [G-403].
- **It works across the glibc gap.** The .deb is built on Ubuntu 22.04 (glibc 2.35). GNOME 51 has glibc 2.44, and every library the binary needs (WebKitGTK 4.1, GTK 3, libsoup 3, ALSA, D-Bus). Checked: `ldd` of the binary inside the runtime finds them all.

`bsdtar` unpacks the .deb in the manifest: the SDK and the Platform both have it, and it reads the `ar` layer and any `data.tar.*` compression. `install deb/usr/bin/* /app/bin/chorus-app` fails if the .deb ever holds two programs, rather than picking one silently.

### 8.3 The app id: `org.chorus.app`

It is the same id as the Android app and Tauri's `identifier`. Tauri gives that identifier to GTK as the application id. The window's Wayland app id is therefore `org.chorus.app`, and it matches the launcher `org.chorus.app.desktop` with no extra setting. The dock shows the right icon and groups the window under it. The data folder is `~/.var/app/org.chorus.app/data/org.chorus.app/`.

Flathub would refuse the id, because it wants a reverse domain the publisher controls, such as `io.github.alneb.Chorus`. Renaming would change the GTK id, the data folder and the Android package together. That is decided only if chorus goes to Flathub [G-403].

### 8.4 Permissions

| Permission | Why |
|---|---|
| `--share=network` | the server, the login gate, the IdP |
| `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc` | the window; X11 only where there is no Wayland |
| `--device=dri` | WebKitGTK draws with the GPU |
| `--socket=pulseaudio` | the core's player: cpal opens ALSA, and the runtime's ALSA goes to PulseAudio or PipeWire |
| `--own-name=org.mpris.MediaPlayer2.chorus` | MPRIS for media keys. The desktop app registers as `chorus` through the core's `media-keys` feature [G-401] |

There is no file access and no Downloads folder. The login, the mirror, covers and music kept offline all live in Tauri's `app_data_dir`, which is inside the sandbox's own data folder. The system browser for sign-in opens through the OpenURI portal, which needs no permission. A login made by the .deb install (`~/.local/share/org.chorus.app`) is not seen by the Flatpak: it signs in once more [G-405].

### 8.5 CI and verification

`release.yml`'s `flatpak` job runs after `desktop`. In Flathub's `gnome-51` image it calls `bundle.sh` on the downloaded .deb. The script writes the metainfo with the version and date, runs `desktop-file-validate` and `appstreamcli validate`, then runs flatpak-builder and `flatpak build-bundle` (branch `stable`, the runtime from Flathub). The bundle is published, and listed in `SHA256SUMS`, as an optional file like the APK: if its job fails, the release still goes out and its text names the missing file. It becomes required after its first green run [G-400]. x86_64 only, like the desktop job [G-404].

**Checked locally (2026-12-14, session 025).** flatpak-builder 1.4 on Fedora 44 built the manifest unchanged except `sdk:`, which was set to the GNOME 51 Platform because the 51 SDK (2.5 GB) isn't installed here. The input was a .deb made with `dpkg-deb` from a stripped debug build of `chorus-app`. Both validators passed, and so did appstream compose and the export of the launcher, icon and metainfo. The bundle was 7.8 MB. Installed with `--user`, it showed the permissions above and `ldd` found every library. It started headless (GTK's Broadway backend, no window on the desktop): "chorus app starting", the sign-in page in WebKit, and its data in `~/.var/app/org.chorus.app/data/org.chorus.app/`. It was then uninstalled with its data. **Not checked:** the CI job itself, sound in the sandbox, and the real Tauri .deb's layout. The script fails loudly if the .deb has no `usr/bin/` program or more than one.

_Written in session-017 — 2026-12-13._
