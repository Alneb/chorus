# The Android app in Kotlin

`apps/android` is a native Android app: Kotlin and Jetpack Compose over `chorus-client-core`. This page is for its
developers. It describes the parts, how the app behaves and what it covers of the web interface.

A second Android app, [APP](APP.md), shows the web interface in a web view. Both use the same core. Each release has
both, and they install side by side.

| App | File in a release | Application id |
|---|---|---|
| This one | `chorus-kotlin.apk` | `org.chorus.android` |
| The web interface as an app | `chorus.apk` | `org.chorus.app` |

Android keeps the data of apps apart, so each has its own sign-in and appears on the server as a device of its own.

## 1. What the app needs

- Android 8.0 (API 26) or later.
- A chorus server to sign in to.

It asks for these permissions:

| Permission | Why |
|---|---|
| `INTERNET`, `ACCESS_NETWORK_STATE` | the server; to know at once when the network goes or returns |
| `WAKE_LOCK`, `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_MEDIA_PLAYBACK` | playing with the screen off |
| `RUN_USER_INITIATED_JOBS` | downloads that go on after the app is closed |
| `POST_NOTIFICATIONS` | the progress of downloads |

Android's backup is off, so the stored key never leaves the phone.

## 2. Who does what

| Concern | Owner | Why |
|---|---|---|
| Library, search, sync | the core's mirror ([MIRROR](MIRROR.md)), read into memory | the lists are there before the first frame, online or not |
| Queue, shuffle, Connect | the core ([CONNECT](CONNECT.md)) | one set of rules on every device |
| Sound | the core's player (cpal over AAudio) | gapless playback, loudness and offline files are already there |
| Hearts, plays and edits made offline | the core's outboxes | nothing is lost or written twice |
| Media session, notification, audio focus, volume keys | `PlaybackService.kt` | only Android code can |
| Screens, gestures, themes | Compose | native behaviour, with the colours and type of [STYLE](STYLE.md) |
| Pictures in memory | Coil; the files come from the core's cover cache | one cache on disk |

**Why not Media3:** it would bring its own queue and player beside the core's, and the two would have to be kept in
step.

## 3. The parts

`apps/android` is its own Rust workspace and Gradle project.

| Part | Content |
|---|---|
| `core/` | the bridge: one UniFFI object, `Chorus`, with records made for the screens |
| `bindgen/` | writes the Kotlin interface from the built library, so the two can't disagree |
| `app/` | the Kotlin app: `Model.kt` (the core's news as flows), `PlaybackService.kt`, and the screens in `ui/` |
| `authelia/` | a library that knows nothing of chorus: Authelia's login for any app ([README](../../apps/android/authelia/README.md)) |
| `walk/` | a script that uses the app on an emulator |

Kotlin hands ids back to the core and knows no rules. Reads answer at once from memory, and what may wait is `suspend`.
Edits of the queue go through one ordered channel, so two quick drags can't swap.

## 4. Building

```sh
bash apps/android/build.sh [--release] [--check] aarch64 [x86_64]
```

The script builds the Rust library, writes the Kotlin interface and runs Gradle. The workflow
`.github/workflows/android-kotlin.yml` checks the bridge, runs the Kotlin tests and lint, and keeps a debug APK. Release
builds use the same signing key as the other app ([APP §6](APP.md#6-android)).

## 5. How it behaves

**Start.** The library opens from the mirror without waiting for the server. A login that can't be checked, because
there is no network, is still a login. Only a server that refuses the key asks for a new sign-in, as a line over the
library.

**Sign-in.** The ways are those of [APP §5](APP.md#5-signing-in-the-connect-screen).

**Playing in the background.** `PlaybackService` is a foreground service of type `mediaPlayback`.

| Situation | What happens |
|---|---|
| This phone plays | a wake lock and a Wi-Fi lock are held, the wake lock until 4 hours after the last change of what plays |
| A song simply plays on | nothing is told to the screens: they move the position on by themselves, and hear of it when it strays by more than 0.15 s |
| Paused for 10 minutes | the service leaves the foreground |
| The queue has ended | the service leaves the foreground after 15 seconds |
| A phone call | playback pauses, and goes on afterwards |
| Another player starts | playback pauses for good |
| The headphones are pulled out | playback pauses |

**Another device plays.** The notification shows that device's song and name, and the phone's volume keys turn its
volume.

**The queue.** You drag songs by a handle. The drop is sent as "after this song" or "before that one", not as a number,
so a queue that changed meanwhile isn't scrambled.

**After a restart.** The lock screen and a headset button can go on with the queue when the app is gone.

## 6. Features of the phone

| Feature | Detail |
|---|---|
| Android Auto | Home, Playlists, Albums and Artists, long lists by letter, and "play …" by voice, "… by …" too: from the library, else from the streaming services |
| Widget | shows what plays, else the song the queue goes on with; with its buttons |
| Home | What was played is kept on the phone and shown at once. The server is asked again when another song sounds, or after ten minutes, and then only for the newest listens; once a day for all of it |
| Update | Once a day the app asks GitHub which release is the latest, and the server says its own (`GET /api/me`): an older app says so on the home page and in the settings, and on “Update” gets the APK from that GitHub release, tagged with a `v` or without, checks it against SHA256SUMS and gives it to Android’s installer |
| Your own music | “Upload music” under Downloads → The server, or shared from another app, goes into your library, with the lyrics chosen beside it. “Upload a folder” takes all the folders in it, each an album with its cover; a ZIP is unpacked first. While the server is away uploading rests, and goes on by itself. What waits goes on after Android ended the app, and is forgotten at sign-out |
| Icon, held | offers Search, with the keyboard open, and Shuffle everything |
| Swiping a row | to the right plays the song next, to the left adds it to the end of the queue |
| Lists | orders that a second tap turns round, a heart filter, albums as covers or lines, letters along the edge of long lists |
| Discs | an album of several discs says so, and one disc can be played |
| Playing on | when the queue ends, the server adds 25 similar songs; the switch is in the queue and in Settings |
| Earlier queues | the server remembers your last 20 queues; the queue's menu has the way back to one |
| Home page | you choose its shelves and their order; the choice stays on the phone |
| Sound | speed from 0.5× to 2× at the same pitch, crossfade, loudness and equaliser |
| Look | the themes of [STYLE](STYLE.md); the player and album pages take colour from the cover; Mono in dark is black |

## 7. Offline

The screens are the same without the server. A line says so, and songs that aren't on the phone are dimmed. The library
has a filter for its albums, artists and songs: everything, "On the server" or "On this phone", the last of which is
chosen by itself while the server is away. "Shuffle everything" on Home plays the part chosen. Playlists and the search
don't follow it: every playlist is always listed. A guest has no files, so "On the server" isn't offered to them.

You keep albums, artists, playlists, songs or your loved songs on the phone. Downloads run as an Android job on any
network, with a notification, and go on after the app is closed; without the server Android tries again, later each time,
and at once when the app is opened. The Downloads screen lists each thing kept with its
progress and size, what failed and why, the free space, and the limit for songs that are kept by themselves.

What is kept, in which quality and for how long is the core's: see [MIRROR](MIRROR.md#using-chorus-offline).

## 8. Testing

`apps/android/walk/run.sh IMAGE APK` drives the app on an emulator against a test server. Beside its pictures,
`app.log` holds what the app logged, with how long each start took. It signs in, plays, marks songs, makes a
playlist and a folder, opens every page and plays a kept song offline. It fails when a step or the app does. The
workflow keeps a picture of every screen.

## 9. Libraries

| Library | Licence | Use |
|---|---|---|
| [UniFFI](https://github.com/mozilla/uniffi-rs) | MPL-2.0 | the bridge between Kotlin and Rust |
| [Coil](https://github.com/coil-kt/coil) | Apache-2.0 | pictures |
| [Reorderable](https://github.com/Calvin-LL/Reorderable) | Apache-2.0 | dragging rows in a list |

## 10. Parity with the web

This table holds every feature of the capability matrix ([CAPABILITIES](CAPABILITIES.md)) that the web has, and what
the Kotlin app does about it. `docs/scripts/android_parity.py` checks it and writes
[the report](../reports/ANDROID-PARITY.md).

- An Android cell names the functions that do it: a Kotlin `fun` in `apps/android/app` or a Rust `fn` in
  `apps/android/core`.
- `—` is missing. Names with a gap are partial.
- "web only" says why the phone leaves the feature to the web.

| Feature | Android | Gaps | What is left |
|---|---|---|---|
| Love / hate a song | `love`, `hate` |  |  |
| Rate a song, album or artist (a song's rating wins over love/hate) | `rate` |  |  |
| This device's stream quality | `settings`, `change_setting` |  |  |
| Resumable listen imports | `imports`, `import_listens` |  |  |
| Hand a playlist over | `hand_over` |  |  |
| Browse albums and their editions | `albums`, `page`, `editions` |  |  |
| Artist pages (discography, credits) | `page`, `popular`, `elsewhere`, `discography`, `related`, `ties`, `wrote` |  |  |
| A song's details, its copies and its other versions at the providers | `details`, `told`, `choose_copy`, `versions` |  |  |
| Library totals (files per codec) | `totals` |  |  |
| A random mix (the user's shuffler over the library) | `play` |  |  |
| A radio around a song, album, artist or playlist, its controls and its end | `start_radio`, `something_new`, `radio`, `turn_radio`, `stop_radio` |  |  |
| What the radio learned, and changing it | `taste`, `say_artist`, `forget_artist`, `recall_artist`, `forget_taste`, `say_genre`, `bring_back` |  |  |
| The whole library shuffled, as ids, for a queue as long as the library | `play` |  |  |
| Browse by genre | `heaps`, `gather` |  |  |
| Browse by composer (the files' tags) | `heaps`, `gather` |  |  |
| The albums on a label, from an album that names it | `on_label` |  |  |
| The albums of a series, from an album that is in it | `gather` |  |  |
| Browse by year and decade | `heaps`, `sort` |  |  |
| Albums some of whose songs have no file here | `holed_albums`, `own_edition` |  |  |
| Music to get: albums wanted whole or in better quality, artists to follow, where to buy | `wanted`, `want`, `forget_wanted`, `unfollow_artist` |  |  |
| Albums that are here in lossy files alone | web only: tidying the library stays on the web |  |  |
| Lossy files whose song is here in a lossless file too | web only: tidying the library stays on the web |  |  |
| Search the library | `search` |  |  |
| Search the stream providers (YouTube Music, YouTube) through the server | `search_streams` |  |  |
| Play, love or playlist a stream found by a search (the server gives it a track) | `play_listed`, `place_listed` |  |  |
| Play the audio CD in the computer's own drive | web only: a phone has no drive; the desktop app shows the web pages |  |  |
| Copy the audio CD in the computer's own drive into the library | web only: a phone has no drive; the desktop app shows the web pages |  |  |
| Upload music from a computer or phone into one's library, with covers and lyrics | `begin_upload`, `send_upload`, `add` |  |  |
| Bring what one bought on Bandcamp into one's library, see one's wishlist there, and what an artist wrote on an album's page | `bandcamp`, `signed_in_at_bandcamp`, `connect_bandcamp`, `set_bandcamp`, `disconnect_bandcamp`, `fetch_purchase`, `bandcamp_albums`, `bandcamp_notes`, `bandcamp_notes_far` |  |  |
| Discover home: new releases, artists for you, albums you don't have, albums magazines praise, songs to try, songs to rediscover; "not interested" | `discover`, `dismiss` |  | An article opens on the web only |
| Open an album or artist in full (every track, missing albums too), find a song's stream, save an album | `far_album`, `far_artist`, `whole_album`, `save_far` |  |  |
| Own a streamed song: its file comes into the library | `own`, `own_far`, `ownEvery`, `arriving`, `fetches`, `retry_fetch`, `forget_fetch`, `clear_fetches` |  |  |
| An album or a playlist as one archive, a song as its file | web only: a ZIP is for a computer; the phone keeps songs by itself |  |  |
| Download folder, name pattern preview and format | web only: administration stays on the web |  |  |
| How a playing stream is loading (resolving, bytes, buffering, failure reason) | `loading` |  |  |
| The songs of the library an artist is named on that stand on other people's albums | `also_on` |  |  |
| Artists related to an artist (bands, members, those who share people, similar) | `related` |  |  |
| Waveform in the position bar | `waveform` |  |  |
| Skip the parts of a stream that aren't music (SponsorBlock) | `start` |  |  |
| Play a track (its preferred copy, a signed stream URL) | `play` |  |  |
| Play one chosen copy of a song | `choose_copy` |  |  |
| Cover art | `cover` |  |  |
| The story of a song | `about` |  |  |
| Artist and album information | `about` |  |  |
| Discogs' pages of an album, an edition, an artist or a label | `discogs`, `discogs_list` |  |  |
| Lyrics (synced when the file has timings) | `words` |  |  |
| Look a song's lyrics up now (LRCLIB, on demand) | `words` |  |  |
| Move a song's lines sooner or later; pick a version of its words | `say_words` |  |  |
| Write a song's words, or correct them, for oneself | web only: long texts are written at a keyboard; the phone shows them |  |  |
| A year or a month told back, with a picture to share | `recap` |  |  |
| A year told as a story, screen by screen, with pictures to share (Wrapped) | `wrapped`, `WrappedStory` |  |  |
| Choose an artist's picture, and take it back | `choose_picture`, `unchoose_picture` |  |  |
| Choose an album's cover, and take it back | `choose_picture`, `unchoose_picture` |  |  |
| Where each value came from: every source's claims and the links (sources explorer) | `correcting` (what the sources disagree on, and what it is matched with) |  |  |
| Open a source's own record (a MusicBrainz release with its tracks, a catalogue album) | web only: curating the library stays on the web |  |  |
| Link a song, album, edition or artist to a source's record by hand | web only: curating the library stays on the web |  |  |
| "This match is wrong": unlink from a source for good | `not_this_match`, `take_back_corrections` |  |  |
| "Use this value": a source's claim becomes the field's manual edit | `use_claim` |  |  |
| The metadata sources: on/off and what each has said | web only: curating the library stays on the web |  |  |
| Find the right release: ask a source now, candidates judged against ours | web only: curating the library stays on the web |  |  |
| Which recording does a song sound like (AcoustID, on demand) | web only: curating the library stays on the web |  |  |
| Record a listen (scrobble) | `play` |  |  |
| Listen history (browse, what plays now, delete a listen) | `history`, `sounding`, `forget_listen`, `listen_is`, `listen_is_not`, `listen_was`, `choosable` |  |  |
| Recently and most played albums and songs | `home`, `read_heard`, `most_of` |  |  |
| How often one song or artist was played, first and last | `played` |  |  |
| Most played artists, and listening statistics | `statistics` |  |  |
| One's music as a map: artists as places, areas, plays by year, the day's suggestions among them | `taste_map` |  |  |
| Who took part in an album and its songs, by Discogs' public file | `took_part` |  |  |
| Fix listen links (unlinked, suspicious, link, unlink, re-resolve) | `listen_is`, `listen_is_not`, `listen_was` (one listen, from its menu; guests too); the lists of doubtful ones web only: for a big screen |  |  |
| Names and lyrics in other scripts, with their Latin reading | `latin` |  |  |
| The shared queue and Chorus Connect (play here, move playback, remote control) | `queue`, `play_on`, `arrange`, `jump`, `unqueue` |  |  |
| Another app's player (what it plays now; pause, next, volume from here; the queue there and back) | `steer_app`, `hand_app`, `take_app` |  |  |
| The queues left before, to go back to | `past_queues`, `go_back_to` |  |  |
| Browse playlists | `playlists` |  |  |
| Create, rename, copy or delete a playlist | `make_playlist`, `rename_playlist`, `copy_playlist`, `delete_playlist` |  |  |
| Smart playlists: rules fill a playlist | `make_smart_playlist`, `playlist_rules`, `preview_rules`, `change_rules` |  |  |
| A playlist's entries (add, remove, move, match an unmatched entry; love every song) | `add_to_playlist`, `take_out`, `move_in_playlist`, `seek_entry`, `guess_offers`, `pick_entry`, `love_playlist` |  |  |
| Keep a playlist at ListenBrainz, and follow one of there | `put_on_listenbrainz`, `take_off_listenbrainz`, `follow_playlist` |  |  |
| A playlist's history and undo | `playlist_changes`, `undo_playlist_change` |  |  |
| Share a playlist (members by user name) | `members`, `share`, `unshare` |  |  |
| Pin a playlist to the top of one's own lists | `pin_playlist` |  |  |
| Playlist folders | `folders`, `make_folder`, `rename_folder`, `delete_folder`, `put_in_folder` |  |  |
| Bring one's playlists from another service's export, chosen from a list | `playlist_sources`, `look_at_export`, `look_at_playlist_link`, `bring_playlist` |  |  |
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
| My scrobble accounts: link, switch on or off, retry, remove | `link_listenbrainz`, `link_lastfm`, `finish_lastfm`, `switch_scrobbler`, `retry_scrobbler`, `remove_scrobbler`, `past_listens`, `send_past_listens` |  |  |
| Download my data (history, playlists, what I love) as one ZIP | `own_data` |  |  |
| My devices, app passwords, password and "log out everywhere"; letting a device manage the server | `sign_out`, `webPage` |  | the server lets only a signed-in browser do the rest: the phone opens its page |
| Review inbox (merge suggestions, batch decisions) | web only: curating the library stays on the web |  |  |
| Library history and undo | web only: curating the library stays on the web |  |  |
| Write the library's values into the files' tags (preview, write, take back) | web only: curating the library stays on the web |  |  |
| Put the files where the naming rules say (rules, preview, move, take back) | web only: curating the library stays on the web |  |  |
| Edit the library (artist, album, edition, song, copy; move a track) | `correct` (names, artists of an album, kinds and genres of a song, album or artist; editions, copies and moving tracks stay on the web) |  |  |
| What genres a song or an album has, to correct them | `correcting` |  |  |
| Rename a genre, hide it, show it again | web only: curating the library stays on the web |  |  |
| Merge and split (songs, editions, albums, artists; genres are only merged) | web only: curating the library stays on the web |  |  |
| Credit rules (how artist credits are split) | web only: curating the library stays on the web |  |  |
| Library scans (start one, see its progress, end it) | `server_now`, `scan` (Settings, Server; for who may correct the library) |  |  |
| Users (create, admin, curator, guest, disable, delete, bring back, password, log out) | web only: administration stays on the web |  |  |
| Every user's devices (admin) | web only: administration stays on the web |  |  |
| The extractor's automatic updates: status, history, hold, check now (admin) | web only: administration stays on the web |  |  |
| YouTube cookies for when YouTube refuses the server: upload, remove (admin) | `youtube_account`, `signed_in_at_youtube`, `connect_youtube`, `disconnect_youtube` (Settings: a sign-in on Google’s own page) |  |  |
| The server at a glance: overview with problems, storage and caches (empty one), outside services' health, recent warnings and errors (admin; SERVER-PAGE.md) | `server_now` (what needs looking at, for who manages the server); the rest web only: administration stays on the web |  |  |
| Which outside services work, now and over the last day (numbers and errors for administrators) | `services` (Settings, Outside services) |  |  |
| Tell that something went wrong (the apps do it by themselves too), and what was told (admin) | `report`, `crashed`, and by themselves; reading them is web only: administration stays on the web |  |  |
| Background jobs and every user's scrobble accounts (admin) | web only: administration stays on the web |  |  |
| The server's CD drives and the audio CDs it copied: how far, how well, copy one again (admin) | web only: administration stays on the web |  |  |
| What the server does by itself: each job, how it last went, run it now, stop it (admin) | web only: administration stays on the web |  |  |
| Server settings, with undo (admin) | web only: administration stays on the web |  |  |
| Libraries, one's own for a person (admin) | web only: administration stays on the web |  |  |
| Library folders (admin) | web only: administration stays on the web |  |  |

## 11. The web's menus and small parts, one by one

What the matrix doesn't name: the entries of the web's menus (`web/src/lib/actions/model.ts`, `foundMenu.ts`) and parts
of its pages. The entries that have the same name on both aren't listed. Android is the name there, `—` when it is
missing, or "web only" with the reason.

| On the web | Android | What is left |
|---|---|---|
| Copy link | Copy link |  |
| Download all their albums… | Download all their albums |  |
| The menu of what isn't in the library | the same, on the page and by holding a cover or a line |  |
| Make it their playlist… | Sharing, on the person: hand it over |  |
| Undo a change… | Changes, on the playlist's page |  |
| Label | About, on the album's page |  |
| Rate | the stars in the menu |  |
| Never play this again, Never play this artist again | the same, with the artist's name |  |
| More…: what is done seldom, one step in | the same |  |
| Hate this song | the same |  |
| Copy, Paste songs | web only: for a keyboard; Pick several, then Add to a playlist, does it on the phone |  |
| Save its files (ZIP), Save its file | web only: a ZIP is for a computer; the phone keeps songs by itself |  |
| Correct it… | `Correct it`, for who may |  |
| Edit the tags in the files… | web only: curating the library stays on the web |  |
| Put into another library… | web only: administration stays on the web |  |
| Tidy up | web only: curating the library stays on the web |  |
| Hidden genres | web only: curating the library stays on the web |  |
| Say which song it is… (a listen no song is linked to) | “Choose the song…” in the listen's menu; one with a song has “It was another song…” |  |
| Tidy folders (playlists) | the same, under “Folders” |  |
| “Nothing is written so, this comes close” over a search | the same |  |

## 12. On a television

The same APK runs on Android TV, Google TV and Fire TV (those with Fire OS; the newest sticks run Vega OS, which takes no
Android apps). The app sees by itself that it is on one (`ui/Tv.kt`, `onTv`), and then:
- its parts stand at the left instead of under the page, with the settings below them; nothing stands at the picture's
  edges, which televisions cut;
- what the remote is on has a frame. A new page takes the remote with it, Back puts it where it was, and the open player, queue or lyrics hold it
  until Back;
- the player shows the cover at the left, the song and its buttons at the right. On the position bar, left and right go
  ten seconds back and on;
- everything is 15 % larger, and dark unless a look is chosen in the settings;
- holding the middle button opens a menu, as a finger does; the remote's play, pause and skip buttons work everywhere;
- one signs in with a code, approved on a device that is signed in already.

Televisions often run apps in 32 bits, whatever their processor: the APK holds the core for `armeabi-v7a` too.

`apps/android/walk/tv.py` uses it with nothing but a remote's buttons, on an emulator as large as a television, and
photographs every page. A place the remote can't reach, or a frame that is nowhere, fails it.

## Limitations

- The app is tested on emulators. Long playback with the screen off hasn't been verified on real phones [G-448].
