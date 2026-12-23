# The native Android app: Kotlin over the client core

_Status: built, in every release beside the present app (owner, 2026-12-15: "A kotlin app would be great maybe you can reuse code from other open source android players"; and "in android the UI still feels very web like it needs more work"). [G-448]_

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

Reused from the present app: the launcher icons, the web's glyph paths, the release key's handling, and the player's start-up as an adapted copy. What the system's player shows, its buttons and the device picker are one copy for both apps, in the client core's `now`.

## 5. How it behaves

- **Start.** With a login on the phone the library opens from the mirror; the server isn't waited for. A login that can't be *checked* (no network, a gate that doesn't answer) is still a login. Only a server that refuses the key asks for a new sign-in, as a line over the library.
- **Sign-in.** The same ways as [APP §5](APP.md#5-signing-in-the-connect-screen): address, gate token when a login page answers, then identity provider, password, pairing or device key.
- **Offline.** The same screens. After four seconds without the server a line says so, and songs that aren't on the phone are dimmed.
- **Background.** A foreground service of type `mediaPlayback` holds the process, with a wake lock and a Wi-Fi lock only while this phone plays. It leaves after ten minutes of pause, and soon after the queue has ended. Media notifications need no notification permission.
- **Audio focus.** A call pauses and gives back; another player pauses for good; pulled headphones pause.
- **Another device plays.** The notification shows its song and name, and the session's volume is remote: the phone's volume keys turn that device.
- **The queue.** Songs to come are dragged by a handle. The drop is sent as "after this song" or "before that one" (`Arrange`), not as a number, so a queue that moved meanwhile isn't scrambled. While a row is under the finger, news waits.

## 6. Beside the present app

It installs as `org.chorus.android`, named "Chorus" like the other, beside `org.chorus.app`, under the same release key. The login isn't carried over: Android keeps apps' data apart. The person signs in once more, and the server lists the phone as a second device. When this app replaces the other it takes the id `org.chorus.app`, so it installs as an update; whether the other's stored login can then be read is decided with that step.

## 7. Building

`bash apps/android/build.sh [--release] [--check] aarch64 [x86_64]`. `.github/workflows/android-kotlin.yml` checks the bridge, runs Kotlin's tests and lint, and keeps a debug APK; started by hand with `signed` it builds under the release key ([APP §6](APP.md)). Every release carries it as `chorus-kotlin.apk` (id `org.chorus.android`), beside the other app's `chorus.apk` (`org.chorus.app`): both install side by side.

## 8. What was tried

On the emulator (Android 15, x86_64, 2026-12-17), against a test server: sign-in with a password; the library, an album, search, both themes; playing, seeking, swiping to the next song; a song dragged in the queue; the notification, the media keys; playback moved to a second device, its volume turned by the phone's keys with the app open and hidden; airplane mode, then the app killed and started again: still signed in, the library there, a kept song played.

Untried [G-448]: a real phone, with its sound, its battery and an hour with the screen off; the identity provider, pairing and a login page in front; a library of thousands of albums; phones older than Android 15.

Since 2026-12-22 a script uses the app on an emulator for each build (`apps/android/walk/run.sh IMAGE APK`, on GitHub): it signs in, plays, reads words, marks songs, makes a playlist and a folder, opens every page and plays a kept song offline, and fails when a step or the app does. Three emulators share its steps. Every screen's picture is in the run's `android-walk-*` artifacts.

## 9. Steps

1. **First version**: sign-in, the library, pages, search, the player, the queue, the service. **Built.**
2. The rest of daily use: putting a playlist's songs in another order, selecting several songs, downloads with progress, the artist's page in full. **Built.**
3. What the web adds: Discover, stats, finding and adding songs, radio. Administration stays on the web. **Built**, see §10.
4. The shared parts moved into the client core; the release workflow (**built**); then, once it is proven on real phones [G-448], the id `org.chorus.app` and the end of the WebView app on Android.

## 10. Parity with the web

Every feature of the capability matrix ([CAPABILITIES.md](CAPABILITIES.md)) that the web has, and what the Kotlin app does about it
(owner, 2026-12-18: "a real test that measures the differences between kotlin and web"). An Android cell names the functions that
do it: a Kotlin `fun` in `apps/android/app` or a Rust `fn` in `apps/android/core`, and `docs/scripts/android_parity.py` checks that
they exist. `—` is missing, names with a gap are partial, and "web only" says why the phone leaves it to the web. The script writes
[the report](../reports/ANDROID-PARITY.md), and `debt.py` keeps the number missing from rising.

| Feature | Android | Gaps | What is left |
|---|---|---|---|
| Love / hate a song | `love`, `hate` |  |  |
| Rate a song, album or artist (a song's rating wins over love/hate) | `rate` |  |  |
| This device's stream quality | `settings`, `change_setting` |  |  |
| Resumable listen imports | `imports`, `import_listens` |  |  |
| Hand a playlist over | `hand_over` |  |  |
| Browse albums and their editions | `albums`, `page`, `editions` |  |  |
| Artist pages (discography, credits) | `page`, `popular`, `elsewhere`, `related`, `wrote` |  |  |
| A song's details, its copies and its other versions at the providers | `details`, `choose_copy`, `versions` |  |  |
| Library totals (files per codec) | `totals` |  |  |
| A random mix (the user's shuffler over the library) | `play` |  |  |
| A mix around a song, album or artist | `mix` |  |  |
| The whole library shuffled, as ids, for a queue as long as the library | `play` |  |  |
| A sorted library as ids, so a song played from it queues the whole list | `songs`, `play` |  |  |
| Browse by genre | `heaps`, `gather` |  |  |
| Browse by composer (the files' tags) | `heaps`, `gather` |  |  |
| Browse by year and decade | `heaps`, `sort` |  |  |
| Albums some of whose songs have no file here | `holed_albums`, `own_edition` |  |  |
| Search the library | `search` |  |  |
| Search the stream providers (YouTube Music, YouTube) through the server | `search_streams` |  |  |
| Play, love or playlist a stream found by a search (the server gives it a track) | `play_listed`, `place_listed` |  |  |
| Discover home: new releases, artists for you, albums you don't have, songs to try, songs to rediscover; "not interested" | `discover`, `dismiss` |  |  |
| Open an album or artist in full (every track, missing albums too), find a song's stream, save an album | `far_album`, `far_artist`, `whole_album`, `save_far` |  |  |
| Own a streamed song: its file comes into the library | `own`, `fetches`, `retry_fetch`, `forget_fetch`, `clear_fetches` |  |  |
| An album or a playlist as one archive | web only: a ZIP is for a computer; the phone keeps songs by itself |  |  |
| Download folder, name pattern preview and format | web only: administration stays on the web |  |  |
| How a playing stream is loading (resolving, bytes, buffering, failure reason) | `loading` |  |  |
| Artists related to an artist (bands, members, those who share people, similar) | `related` |  |  |
| Waveform in the position bar | `waveform` |  |  |
| Skip the parts of a stream that aren't music (SponsorBlock) | `start` |  |  |
| Play a track (its preferred copy, a signed stream URL) | `play` |  |  |
| Play one chosen copy of a song | `choose_copy` |  |  |
| Cover art | `cover` |  |  |
| Artist and album information | `about` |  |  |
| Lyrics (synced when the file has timings) | `words` |  |  |
| Look a song's lyrics up now (LRCLIB, on demand) | `words` |  |  |
| Move a song's lines sooner or later; pick a version of its words | `say_words` |  |  |
| Write a song's words, or correct them, for oneself | web only: long texts are written at a keyboard; the phone shows them |  |  |
| A year or a month told back, with a picture to share | `recap` |  |  |
| Choose an artist's picture, and take it back | web only: editing the library stays on the web |  |  |
| Where each value came from: every source's claims and the links (sources explorer) | web only: curating the library stays on the web |  |  |
| Open a source's own record (a MusicBrainz release with its tracks, a catalogue album) | web only: curating the library stays on the web |  |  |
| Link a song, album, edition or artist to a source's record by hand | web only: curating the library stays on the web |  |  |
| "This match is wrong": unlink from a source for good | web only: curating the library stays on the web |  |  |
| "Use this value": a source's claim becomes the field's manual edit | web only: curating the library stays on the web |  |  |
| The metadata sources: on/off and what each has said | web only: curating the library stays on the web |  |  |
| Find the right release: ask a source now, candidates judged against ours | web only: curating the library stays on the web |  |  |
| Which recording does a song sound like (AcoustID, on demand) | web only: curating the library stays on the web |  |  |
| Record a listen (scrobble) | `play` |  |  |
| Listen history (browse, what plays now, delete a listen) | `history`, `sounding`, `forget_listen` |  |  |
| Recently and most played albums and songs | `home`, `read_heard` |  |  |
| How often one song or artist was played, first and last | `played` |  |  |
| Most played artists, and listening statistics | `statistics` |  |  |
| Fix listen links (unlinked, suspicious, link, unlink, re-resolve) | web only: curating the library stays on the web |  |  |
| Names and lyrics in other scripts, with their Latin reading | `latin` |  |  |
| The shared queue and Chorus Connect (play here, move playback, remote control) | `queue`, `play_on`, `arrange`, `jump`, `unqueue` |  |  |
| Another app's player (what it plays now; pause, next, volume from here) | `steer_app` |  |  |
| The queues left before, to go back to | `past_queues`, `go_back_to` |  |  |
| Browse playlists | `playlists` |  |  |
| Create, rename, copy or delete a playlist | `make_playlist`, `rename_playlist`, `copy_playlist`, `delete_playlist` |  |  |
| Smart playlists: rules fill a playlist | `make_smart_playlist`, `playlist_rules`, `preview_rules`, `change_rules` |  |  |
| A playlist's entries (add, remove, move, match an unmatched entry; love every song) | `add_to_playlist`, `take_out`, `move_in_playlist`, `seek_entry`, `pick_entry`, `love_playlist` |  |  |
| A playlist's history and undo | `playlist_changes`, `undo_playlist_change` |  |  |
| Share a playlist (members by user name) | `members`, `share`, `unshare` |  |  |
| Playlist folders | `folders`, `make_folder`, `rename_folder`, `delete_folder`, `put_in_folder` |  |  |
| Bring back a deleted playlist | `deleted_playlists`, `restore_playlist` |  |  |
| Restore a deleted imported playlist | `deleted_playlists`, `restore_playlist` |  |  |
| Import a folder of playlist files; write playlist files now (admin) | web only: administration stays on the web |  |  |
| Star an album or artist | `star` |  |  |
| Hide a song, album or artist (exclusions) | `hide` |  |  |
| My journal of likes, ratings, stars and hides, with undo | `my_changes`, `undo_my_change` |  |  |
| Choose which copy plays (copy pins and copy rules) | `choose_copy`, `copy_rules`, `set_copy_rule`, `drop_copy_rule` |  |  |
| My settings (stream quality per network, show hidden, download what is loved, ListenBrainz's playlists) | `settings`, `change_setting`, `metered` |  |  |
| My scrobble accounts: see them | `scrobblers` |  |  |
| Alerts (an account needing credentials) | `alerts` |  |  |
| My scrobble accounts: link, switch on or off, retry, remove | `link_listenbrainz`, `link_lastfm`, `finish_lastfm`, `switch_scrobbler`, `retry_scrobbler`, `remove_scrobbler` |  |  |
| My devices, app passwords, password and "log out everywhere"; letting a device manage the server | `sign_out`, `webPage` |  | the server lets only a signed-in browser do the rest: the phone opens its page |
| Review inbox (merge suggestions, batch decisions) | web only: curating the library stays on the web |  |  |
| Library history and undo | web only: curating the library stays on the web |  |  |
| Write the library's values into the files' tags (preview, write, take back) | web only: curating the library stays on the web |  |  |
| Put the files where the naming rules say (rules, preview, move, take back) | web only: curating the library stays on the web |  |  |
| Edit the library (artist, album, edition, song, copy; move a track) | web only: curating the library stays on the web |  |  |
| Merge and split (songs, editions, albums) | web only: curating the library stays on the web |  |  |
| Credit rules (how artist credits are split) | web only: curating the library stays on the web |  |  |
| Library scans (start one, see its progress, end it) | web only: administration stays on the web |  |  |
| Users (create, admin, curator, guest, disable, delete, bring back, password, log out) | web only: administration stays on the web |  |  |
| Every user's devices (admin) | web only: administration stays on the web |  |  |
| The extractor's automatic updates: status, history, hold, check now (admin) | web only: administration stays on the web |  |  |
| The server at a glance: overview with problems, storage and caches (empty one), outside services' health, recent warnings and errors (admin; SERVER-PAGE.md) | web only: administration stays on the web |  |  |
| Background jobs and every user's scrobble accounts (admin) | web only: administration stays on the web |  |  |
| What the server does by itself: each job, how it last went, run it now, stop it (admin) | web only: administration stays on the web |  |  |
| Server settings, with undo (admin) | web only: administration stays on the web |  |  |
| Library folders (admin) | web only: administration stays on the web |  |  |

## 11. What other players do that this one doesn't

Owner, 2026-12-22: "get inspired by other android music players and finamp in particular for features". Read that day: Finamp's
README and release notes up to 1.0.2, and the feature lists of Auxio and Gramophone. Left out is what this app has: a home page,
lyrics, crossfade, loudness, an equalizer, a sleep timer, the queue kept over a restart, remote control, an automatic offline mode.

In this order, each shipped by itself:

| # | What | Seen in | Here |
|---|---|---|---|
| 1 | The player and an album's page take their colours from the cover | Finamp | **built**: `tint` in the core keeps text readable; the panel stays one solid colour |
| 2 | An album of several discs says so, and one disc can be played | Finamp, Auxio | **built** |
| 3 | Swipe a row to put the song next | Finamp | **built**: to the right plays next, to the left goes to the end of the queue |
| 4 | Lists: only the loved ones, grid or lines, a letter to jump to | Finamp, Auxio | **built**: every list has its orders, each turned round by a second tap; a heart filter; albums as covers or lines; letters along the edge of a list of 24 rows or more |
| 5 | Android Auto, and carrying on from the lock screen after a restart | Finamp, Auxio | **built**: a car sees Home, Playlists, Albums and Artists, long lists by letter, and "play …" by voice (`core/src/car.rs`); the lock screen and a headset button go on with the queue after the app is gone. Tried on an emulator, not in a car |
| 6 | Music that goes on when the queue ends | Finamp ("radio") | **built**: the server adds 25 songs like the last one when that one starts (`keep_playing`), so every app has it; the switch is at the queue's foot and in the settings |
| 7 | Queues played before, to go back to | Finamp | **built**: the server remembers the last 20 of each person (`past_queue`), listed under "Played before" in the queue |
| 8 | A home page whose shelves can be chosen and ordered | Finamp | **built**: Settings, "Home page"; kept on the phone (`ui/Shelves.kt`) |
| 9 | Speed; a short fade on pause [G-255] | Finamp | the fade is **built**, for every app with the shared player: 150 ms down on a pause, 30 ms up on going on (`engine.rs`). Speed: **built** in the sound settings, 0.5× to 2× at the same pitch (`audio/stretch.rs`), and in the browser |
| 10 | A widget; a black theme | Auxio, Finamp | **built**: the theme Mono, dark, is black; the widget (`Widget.kt`) shows what plays and has its buttons, in the app's colours |
