# The native Android app: Kotlin over the client core

_Status: first version built, beside the present app (owner, 2026-12-15: "A kotlin app would be great maybe you can reuse code from other open source android players"; and "in android the UI still feels very web like it needs more work"). [G-448]_

## 1. Why, and what stays

The present phone app ([APP](APP.md)) shows the web UI in a WebView. Its sound, offline music and Connect come from `chorus-client-core` and work; what feels slow or foreign is the page: lists, covers, gestures, the start. So only the page is replaced. `apps/android` draws with Jetpack Compose and leaves everything else to the same core.

## 2. Who does what

| Concern | Owner | Why |
|---|---|---|
| Library, search, sync | the core's mirror ([MIRROR](MIRROR.md)), read into memory | the lists are there before the first frame, online or not |
| Queue, shuffle, Connect | the core ([CONNECT](CONNECT.md)) | one set of rules on every device |
| Sound | the core's player (cpal over AAudio) | below |
| Hearts, plays, edits made offline | the core's outbox | nothing is lost, and nothing is written twice |
| Media session, notification, audio focus, volume keys | `PlaybackService.kt` | only Android code can |
| Screens, gestures, themes | Compose | native behaviour; [STYLE](STYLE.md)'s colours and type |
| Pictures in memory | Coil; the files come from the core's cover cache | one cache on disk |

**The core plays, not Media3.** Media3 would bring its own queue and player beside the core's, and the two would have to be kept in step: the queue, gapless, ReplayGain, offline files, play events and Connect all live in the core's player. That player has already run through Android's deep sleep ([APP §1](APP.md#1-what-it-is)). What Media3 does better, the system's side, is little code over the framework's own `MediaSession`.

## 3. Prior art (licences checked 2026-12-16)

| Project | Licence | Taken |
|---|---|---|
| [Metrolist](https://github.com/MetrolistGroup/Metrolist), [InnerTune](https://github.com/z-huang/InnerTune) | GPL-3.0 | how a Compose player is laid out: the sheet that follows the finger, the queue over it. No code |
| [Findroid](https://github.com/jarnedemeulemeester/findroid), [Finamp](https://github.com/jmshrv/finamp) | GPL-3.0, MPL-2.0 | read for offline and sign-in. No code |
| [Reorderable](https://github.com/Calvin-LL/Reorderable) | Apache-2.0 | a dependency: rows dragged in a lazy list (Metrolist uses it too) |
| [Coil](https://github.com/coil-kt/coil) | Apache-2.0 | a dependency: pictures |
| [UniFFI](https://github.com/mozilla/uniffi-rs) | MPL-2.0 | a dependency: the bridge |

GPL-3.0 code may be combined with ours. Their screens stand on Media3 and their own databases, so there was little to lift out; the libraries they use were worth more.

## 4. The parts

`apps/android` is its own Rust workspace and Gradle project, so UniFFI stays out of the server's lock file and gate.

- `core/` (`chorus-android`, a `.so`): the bridge. One object, `Chorus`, with records made for the screens (`views.rs`). Kotlin hands ids back and knows no rules. Reads answer at once from memory; what may wait is `suspend`; news comes through a `Listener`. Queue edits go through one ordered channel, so two quick drags can't swap.
- `bindgen/`: writes the Kotlin interface from the built library (`gen/`, not committed), so the two can't disagree.
- `app/`: `Model.kt` (the core's news as flows), `PlaybackService.kt`, `ui/` (one file a screen, its own small navigation).
- `build.sh`: Rust, bindgen, Gradle, in that order.

Reused from the present app: the launcher icons, the web's glyph paths, the release key's handling, and `now.rs` and the player's start-up as adapted copies. Those two belong in the client core once both apps can share them.

## 5. How it behaves

- **Start.** With a login on the phone the library opens from the mirror; the server isn't waited for. A login that can't be *checked* (no network, a gate that doesn't answer) is still a login. Only a server that refuses the key asks for a new sign-in, as a line over the library.
- **Sign-in.** The same ways as [APP §5](APP.md#5-signing-in-the-connect-screen): address, gate token when a login page answers, then identity provider, password, pairing or device key.
- **Offline.** The same screens. After four seconds without the server a line says so, and songs that aren't on the phone are dimmed.
- **Background.** A foreground service of type `mediaPlayback` holds the process, with a wake lock and a Wi-Fi lock only while this phone plays. It leaves after ten minutes of pause, and soon after the queue has ended. Media notifications need no notification permission.
- **Audio focus.** A call pauses and gives back; another player pauses for good; pulled headphones pause.
- **Another device plays.** The notification shows its song and name, and the session's volume is remote: the phone's volume keys turn that device.
- **The queue.** Songs to come are dragged by a handle. The drop is sent as "after this song" or "before that one" (`Arrange`), not as a number, so a queue that moved meanwhile isn't scrambled. While a row is under the finger, news waits.

## 6. Beside the present app

It installs as `org.chorus.android` ("Chorus new"), beside `org.chorus.app`, under the same release key. The login isn't carried over: Android keeps apps' data apart. The person signs in once more, and the server lists the phone as a second device. When this app replaces the other it takes the id `org.chorus.app`, so it installs as an update; whether the other's stored login can then be read is decided with that step.

## 7. Building

`bash apps/android/build.sh [--release] [--check] aarch64 [x86_64]`. `.github/workflows/android-kotlin.yml` checks the bridge, runs Kotlin's tests and lint, and keeps a debug APK; started by hand with `signed` it builds under the release key ([APP §6](APP.md)). No release carries it yet.

## 8. What was tried

On the emulator (Android 15, x86_64, 2026-12-17), against a test server: sign-in with a password; the library, an album, search, both themes; playing, seeking, swiping to the next song; a song dragged in the queue; the notification, the media keys; playback moved to a second device, its volume turned by the phone's keys with the app open and hidden; airplane mode, then the app killed and started again: still signed in, the library there, a kept song played.

Untried [G-448]: a real phone, with its sound, its battery and an hour with the screen off; the identity provider, pairing and a login page in front; a library of thousands of albums; phones older than Android 15.

## 9. Steps

1. **First version**: sign-in, the library, pages, search, the player, the queue, the service.
2. The rest of daily use: putting a playlist's songs in another order, selecting several songs, downloads with progress, the artist's page in full.
3. What the web adds: Discover, stats, finding and adding songs, radio. Administration stays on the web.
4. The shared parts moved into the client core; the release workflow; then the id `org.chorus.app` and the end of the WebView app on Android.
