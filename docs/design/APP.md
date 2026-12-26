# The desktop app and the Android app with the web interface

`apps/chorus` is one Tauri 2 crate that builds the desktop app for Linux and an Android app. Both show the web interface
([WEB](WEB.md)) over `chorus-client-core`. This page is for whoever builds, packages or changes them. The native Android
app is a different one: [ANDROID](ANDROID.md).

## 1. What it is

The web interface is built once and runs in a web view. What the browser does by itself, the core does here.

| Concern | In the browser | In the app |
|---|---|---|
| API calls | `fetch` to the server | the core answers ([§3](#3-the-bridge)) |
| Sound | `<audio>` in the page | the core's player; the page sends commands and draws snapshots |
| Covers | relative URLs | `chorus-media://` URLs, answered from the core's cache ([§4](#4-covers)) |
| Live changes, Connect | a WebSocket of the page | the core's socket; its messages are passed on |
| Signing in | the server's pages | a screen of the app ([§5](#5-signing-in-the-connect-screen)) |
| Playing while hidden | up to the browser | Android: a foreground service holds the process, and the core plays without the page |

**Why the core plays:** Android suspends a web view in the background, so sound must not depend on it.

## 2. Settings for testing

| Variable | Values | Effect |
|---|---|---|
| `CHORUS_AUDIO` | `device` (default), `silent`, `none` | where the sound goes |
| `CHORUS_LOG` | a `tracing` filter, such as `info` | what goes to `app.log` in the app's data folder |

## 3. The bridge

The page's typed client takes a `fetch` of its own. In the app that `fetch` hands the request to the command `api`
(`bridge.rs`), and turns the answer back into a `Response`. A screen can't tell the difference.

| Request | With the server | Without it |
|---|---|---|
| A read the mirror has | the server's answer; for library pages the mirror's after 400 ms | the mirror's answer |
| A change that may wait | sent | queued, and answered with 202 |
| Anything else | sent | 503 with a reason the page shows |

- **A sorted or filtered list** the mirror can't put in the right order is a 503, not a wrong list.
- **The table of every operation** is the [offline plan](CLIENT-CORE.md#the-offline-plan); a test compares it with the
  code.
- **While a change waits, newer ones wait behind it,** so an old change can't land on top of a newer one.
- **A proxy's 502 to 504** counts as no answer, because a proxy stays up when chorus is down. An error with chorus's own
  body, `{"error": …}`, is an answer and goes to the page.
- **Several reads in one request** (`POST /api/batch`) are answered one by one from the mirror when the server is away.

Whether the server can be reached is one answer for the whole app:
[CLIENT-CORE](CLIENT-CORE.md#whether-the-server-can-be-reached). The page is told when the server returns, and asks
again for what it shows.

The page draws what this device has before any of this is known: the last person signed in and the last answers of the
main pages.

JSON is compressed, and requests share one HTTP/2 connection where the proxy in front of chorus speaks it.
[PERF](PERF.md#a-phones-connection) says why this matters on a phone.

## 4. Covers

`Cover.svelte` is the one place that draws a picture from the server. In the app a relative URL becomes
`chorus-media://localhost/<path>`, or `http://chorus-media.localhost/<path>` on Android. The core fetches the picture
with its key and keeps it.

A cover has several addresses, because the server signs them anew. The page keeps the picture it shows when only the
signature changes, so covers don't blink.

## 5. Signing in: the connect screen

Both Android apps and the desktop app have the same steps: `AppSignIn.svelte` here and `SignIn.kt` in the Kotlin app.
[AUTH](AUTH.md) describes the logins themselves.

1. **Address.** `music.example.org` is taken as https. A local address (`192.168.1.5:4533`, `nas.local`, `localhost`) is
   taken as http. A scheme you type is kept.
2. **A way to sign in.** The app shows those the server offers.
3. **Waiting,** for the browser and the code: the code in large type, the page to open, a countdown and Back.

| Way | Offered | What happens |
|---|---|---|
| Name and password | when the server has password logins | the app becomes a new device |
| Sign in with the browser | always | the identity provider's page or `<server>/pair` opens; you sign in and let the device in |
| With a code | always | you enter the code at `<server>/pair` on another device |
| Device key | always | you paste a `chk_…` key made in Settings or with `chorusd device add` |

You can change the device's name. An administrator can also let the device manage the server, and take that back in
Settings.

**A login page in front of the server.** If something else answers instead of chorus, the app offers its own login for an
Authelia, and custom headers for any other. They are sent with every request and stored with the key. `Authorization` is refused, because chorus's own key
goes there.

The Kotlin app can also open the login page itself. Once chorus answers behind it, the app sends the page's cookies as a
`Cookie` header, so no token is needed. When the page forgets the phone, a line over every page leads back to it. Both ways
can be changed after signing in, under **Settings → Server access** (`Gate.kt`, `App::pass_gate`); what plays goes on. That page says how the phone reaches
its server. **Sign out** there forgets the page's cookies on this phone (`App::drop_gate`); the login page itself isn't told.

In front of an Authelia the app needs no page: it asks for the name, the password and the second step itself
(`AutheliaLogin.kt`), by the library in `apps/android/authelia`, which other apps can use too (its README). It finds Authelia
by where the gate sends a browser. **Use the web page** is there for what the library can't do, and any other gate gets the
page at once.

The desktop app does the same with `crates/authelia-login`, a library that other programs can use too (its README): name and
password, then a security key on USB with its PIN and a touch, or a code (`GateLogin.svelte`, `apps/chorus/src/gate.rs`).
**Why its own login:** WebKitGTK has no WebAuthn, so no page in the app's window can ask for a key. **Use a token instead**
opens the custom headers. When the login is over, the line that says the app is offline has a **Sign in** button; what plays
goes on. The key library's log stays at `info` whatever `CHORUS_LOG` says, because below that it holds hashes of the PIN.

On the phone, passkeys and security keys work on that page as in a browser, and in the app's own login the same way: the app may name a page's address to Android's credential
manager (`CREDENTIAL_MANAGER_SET_ORIGIN`), and only the login shown is ever named. The person's passkey app must accept that
from chorus. Authnkey accepts it from any app; one that keeps a list of browsers, such as Google's, refuses.

**After that login nobody is asked again.** The app goes through chorus's own sign-in with the session it just got, approves
its own code as that person and ends the browser session (`sign_in_here.rs`). A login page may give its sites a lesser cookie
than it keeps for itself: porter does, and signs in to apps only with its own. So the app also sends the page the cookies it
set for its own address (`LoginPage`). They go to that address only, are never stored with the login and never reach chorus.
Where the page wants more, such as another account or a PIN, `<server>/pair` opens in the app with the code filled in.

**Why not the phone's browser there.** The gate asks for its cookie on every request, and an app can't read a browser's
cookies. A sign-in in the browser would give the app a chorus key that the gate then stops. Where no gate is in the way (at
home, over a VPN, or in the modes without one), **Sign in with the browser** uses the session the browser has: one press on
Approve, no code to type. The press stays: without it, a link somebody sends could let their device into your account.

**The stored login.** A new login replaces the old one only once the server has accepted its key. Only a key the server
refuses leads back to this screen; a server that can't be reached doesn't.

## 6. Android

### Playing

`PlaybackService` is a foreground service of type `mediaPlayback` with a `MediaSession`. The buttons on the lock screen
and in the notification call the core directly, so they work while the page sleeps.

- Only what plays on this phone is shown.
- After a pause of ten minutes the service may leave the foreground.
- The music goes on when you swipe the app away.
- Back on the first page puts the app in the background.

### Music on this device

Settings, "This device", lists what is kept with its size. The page "On this device" shows its progress, what failed,
and every song that is here. Without the server it takes the home page's place, and the menu leaves out what needs the
server. [MIRROR](MIRROR.md#using-chorus-offline) says what works offline.

### Building

```sh
bash apps/chorus/build.sh [--release] [aarch64] [x86_64]
```

| Variable | Meaning |
|---|---|
| `ANDROID_HOME`, `JAVA_HOME` | the Android SDK, and a JDK 17 or 21 |
| `CHORUS_KEYSTORE`, `CHORUS_KEYSTORE_PASSWORD` | the key that signs a release |
| `CHORUS_KEY_ALIAS` | the key's name in the keystore (default `chorus`) |
| `CHORUS_APP_VERSION` | the version the app gets |

Android's version code is 100000 + major × 1000000 + minor × 1000 + patch. An update must not have a lower one.

A debug build has the id `org.chorus.app.debug` and installs beside a release.

### Signing

Android installs an update only when it has the same signature as the installed app. Keep one release key for good, with
a backup outside the repository. A lost key means that every user has to uninstall the app and loses what it kept.

To make the key and hand it to the release workflow:

```sh
keytool -genkeypair -keystore chorus-release.jks -storetype PKCS12 -alias chorus \
  -keyalg RSA -keysize 4096 -validity 36500
base64 -w0 chorus-release.jks | gh secret set ANDROID_KEYSTORE_BASE64
gh secret set ANDROID_KEYSTORE_PASSWORD
```

Set `ANDROID_KEY_ALIAS` too when the alias isn't `chorus`. Without these secrets `.github/workflows/android.yml` stops
rather than sign with another key.

## 7. The desktop

- **Media keys** and the desktop's player controls work through MPRIS, with the cover. Shuffle, repeat, the volume and
  the place in the song can be set there, and a click on the player brings the window to the front.
- **Data** (the login, the mirror, covers and kept music) is in the app's data folder, `~/.local/share/org.chorus.app/`.
- **Packages.** Each release has a `.deb`, an `.rpm`, an AppImage and a Flatpak, for x86_64.

## 8. The desktop app as a Flatpak

Each release has `chorus-X.Y.Z-x86_64.flatpak`, a bundle in one file. The runtime comes from Flathub.

```sh
flatpak install --user chorus-X.Y.Z-x86_64.flatpak
```

### 8.1 Files

They are in `apps/chorus/flatpak/`.

| File | Content |
|---|---|
| `org.chorus.app.yml` | the manifest, on the GNOME 51 runtime |
| `org.chorus.app.desktop` | the launcher |
| `org.chorus.app.metainfo.xml.in` | the description for software centres |
| `bundle.sh` | checks the files and builds the bundle |

### 8.2 Building

```sh
bash apps/chorus/flatpak/bundle.sh <chorus .deb> <version> <out .flatpak>
```

The Flatpak repackages the `.deb` of the same release. **Why:** every package then runs the same binary, and the build
needs no generated lists of cargo and npm sources.

### 8.3 Application id

The id is `org.chorus.app`, the same as Tauri's identifier. GTK gives it to the window, so the desktop finds the right
icon and launcher. The data is in `~/.var/app/org.chorus.app/data/org.chorus.app/`.

### 8.4 Permissions

| Permission | Why |
|---|---|
| `--share=network` | the server, a login page in front of it, the identity provider |
| `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc` | the window; X11 only where there is no Wayland |
| `--device=dri` | WebKitGTK draws with the GPU |
| `--socket=pulseaudio` | sound, through PulseAudio or PipeWire |
| `--own-name=org.mpris.MediaPlayer2.chorus` | media keys and player controls |

The app has no access to your files. Links open in your browser through a portal, which needs no permission.

## Limitations

- The desktop app's login with a security key has not been tried with a real key yet. In the Flatpak it can't reach one:
  that needs a permission for all devices. A code works.
- The desktop app can't use a passkey in place of the name and password.
- The Flatpak doesn't update itself: there is no repository, so you install each release's bundle [G-402]. It isn't on
  Flathub [G-403].
- The desktop app is built for x86_64 only [G-404].
- The Flatpak has its own data folder. Moving to it from the `.deb` or `.rpm` means signing in and downloading kept
  music again [G-405].
- On a phone's connection, covers appear shortly after their page [G-449].
