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

`reads::answer(reads, path)` in client-core is the router for the first kind. It answers only queries the mirror can follow (the album list without sorting or filters), so a sorted list offline is a 503 rather than a wrong order. A proxy's `502`–`504` for a GET counts as no answer too, since a gate in front stays up when chorus is down.

Routes the browser alone uses (administration, the account pages) are forwarded like the rest. A device key's scopes already refuse what a device may not do.

## 4. Covers

`Cover.svelte` is the one place that draws a server picture. In the app, a relative URL (`/cover/…`, `/api/…`) becomes `chorus-media://localhost/<path>`; Android serves custom schemes as `http://chorus-media.localhost/<path>`. The Rust side fetches it with `Api::fetch_signed`, keeps it in the core's cover cache, and serves the cache when offline [G-026].

## 5. Signing in: the connect screen

An app-only screen (`web/src/lib/AppSignIn.svelte`), shown when no login is stored. It offers every way in the server has, and only those. The owner asked for it on 2026-12-13: "a special UI for connecting to the server, with all the login possibilities".

1. **Address.** `music.example.org` is taken as https; a typed `http://` is kept. The core's `Server::offers` reads `GET /api/auth/methods`.
   - **A login page in front.** If a login page answers instead of chorus, that is `LoginError::Gated`: a redirect to another origin, or an answer that isn't JSON (Authelia's 302 or 401 page). The screen then asks for the gate's token header (`X-Latchkey-Token: lk_…`) and tries again with it. A "behind a login page" button opens that field up front too.
2. **Ways**, as a radio list:

   | Way | When it is offered | What happens |
   |---|---|---|
   | Sign in at `<IdP host>` | the server names an IdP device flow (modes `oidc`, `oidc-gated`) | RFC 8628 at the IdP, the ID token exchanged at chorusd |
   | Password | auth mode `local` (`methods` holds `password`) | `POST /api/auth/token` makes a new device |
   | Approve from a signed-in device | always (pairing) | a code someone signed in enters at `<server>/pair` |
   | Device key | always | a `chk_…` key made under Settings → Apps and devices, or by `chorusd device add`. `/api/me` now answers `device_id` for a device key, so the app stores the device the key belongs to |

   The device's name is editable; the default is "chorus app on `<host>`", or "chorus on a phone" on Android. **Also manage the server**, a checkbox, asks for `admin` (the owner, 2026-12-13: "admin in apps too"). It is granted to administrators only. The app then shows the Server page, since `/api/me`'s `manage` is true. It can be taken back under Settings → Apps and devices.
3. **Code** (IdP and pairing): the code in large type (click to copy), the page, **Open the page** (the system browser, via `tauri-plugin-opener`; `verification_uri_complete` when the server gives one), a countdown, and **Cancel**. Cancel aborts the waiting task (`log_in_cancel`).

Each login is written to a file of its own (`credentials.new.json`) and renamed over `credentials.json` only once the key has been checked. A failed or cancelled login therefore leaves the old one in place, and the app keeps exactly one login. The credentials file lives in the app's data folder; Android has no `~/.config`.

**Tested** (2026-12-13): the core's ways in `crates/chorus-client-core/tests/it/sign_in.rs`. These cover offers on a local server; a login page answering 200 HTML, 401 HTML and a cross-origin 302; a pasted key stored with its device; a wrong key and a wrong password refused with nothing stored; and a password making a new device. The screen was driven in the desktop app through tauri-driver: address, login page, ways, a pairing code and cancel, a wrong password, then the right one into the library.

## 6. Android specifics

- `PlaybackService` is a foreground service of type `mediaPlayback` that holds a `MediaSession`.
  - Play, pause, next, previous and seek call Rust through JNI (`Java_org_chorus_app_Native_*`). Rust calls back with the title, artist, cover, position and state.
  - It starts when playback starts. It may leave the foreground after a pause of ten minutes, as Android's guidance says.
- Kept offline: the core's `offline` module (pins, and the smart cache, on by default with 2 GB: what played lately and what plays next, owned or streamed). Downloads run on Wi-Fi only unless the user says otherwise.
- Distribution: a signed APK on GitHub releases. **One release key, the same for every build** (owner, 2026-12-13). Android installs an update only over an app signed with the same key, so a lost or changed key means uninstalling and losing the app's downloads.
  - The keystore is made once and backed up by the owner, and never goes in the repository.
  - CI signs with it (`.github/workflows/android.yml`: called by `release.yml` on a version tag, which publishes the APK with the other packages and stamps the tag's version into it (`CHORUS_APP_VERSION`: Android's version code comes from it, and an update must have a higher one); or by hand) from the repository secrets `ANDROID_KEYSTORE_BASE64` and `ANDROID_KEYSTORE_PASSWORD` (`ANDROID_KEY_ALIAS` when it is not `chorus`). Without them the run stops instead of signing with another key.
  - Making the key, once: `keytool -genkeypair -keystore chorus-release.jks -storetype PKCS12 -alias chorus -keyalg RSA -keysize 4096 -validity 36500`, then `base64 -w0 chorus-release.jks | gh secret set ANDROID_KEYSTORE_BASE64` and `gh secret set ANDROID_KEYSTORE_PASSWORD`.
  - Debug builds keep Android's debug key and a different app id (`org.chorus.app.debug`), so both can be installed at once.

## 7. Order of work

1. Gate header in client-core (done: `crate::gate`; the TUI's `chorus login --gate`).
2. `apps/chorus` on the desktop: the bridge, covers, sign-in and the core's player behind the web's `Player` interface. It is tested through `tauri-driver` (WebDriver on WebKitGTK) against a test server, with `CHORUS_AUDIO=silent` so nothing is heard.
   - Written: `bridge.rs` with offline answers from `reads::answer` (the parity test holds them equal to the server's), `media.rs`, `player.rs`, `sign_in.rs`; the page's `app.ts`, `CorePlayer`, `AppSignIn`.
3. Android: the service with its media session, built and played in the emulator.
4. Offline choices and downloads on the phone.
5. A signed release build, and the owner's hour with the screen off.

_Written in session-017 — 2026-12-13._

_Updated after session-017 — 2026-12-13 (the connect screen: every way in)._

_Updated in session-018 — 2026-12-14 (CI signs the APK)._

_Updated in [session-020](../memory/sessions/session-020-2026-12-14.md) — 2026-12-14 (the APK released by release.yml with the tag's version)._
