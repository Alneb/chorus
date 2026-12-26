# Known limitations and planned work

This page lists what chorus does not do yet, or does only in part, for users who want to know its limits and for
developers who look for something to work on. The order of the larger items is in the [roadmap](ROADMAP.md); an entry
here is not a promise that it will be built.

The terminal app gets fixes and no new features ([CAPABILITIES](design/CAPABILITIES.md)). The entries about what it lacks
stay here as limits of the app, not as planned work.

Every entry has a permanent id, such as `G-101`, which the design pages and the source code refer to.

| Column | Meaning |
|---|---|
| Status | `partial`: usable, and the description says what is missing. `missing`: not available |
| Milestone | The part of the product, from the table below, or `—` when it concerns the whole project |
| Area | The section the entry is listed in, `A` to `F` |
| Page | The page that describes the subject |

| Milestone | Part | Milestone | Part |
|---|---|---|---|
| M1 | Server, sign-in, Subsonic | M8 | Discovery and streaming |
| M2 | Scrobbles | M9 | Radio and suggestions |
| M3 | Shared client and terminal app | M10 | Release radar |
| M4 | Metadata and lyrics | M11 | Android |
| M5 | Tags, files and acquisition | M12 | Desktop |
| M6 | Web app | M13 | Audio CDs |
| M7 | Capture from other apps | M14 | Other additions, such as the Jellyfin API |

To add an entry, take the next free number, put `[G-NNN]` beside the statement in the design page, and run
`python3 docs/scripts/gaps.py --check`. When an entry is closed, change its status to `done` and move it to
[Closed entries](GAPS-CLOSED.md); ids are never reused.

## Open entries

### A: Foundation

The server, its store, sign-in, scrobbles and performance.

| Id | Status | Milestone | Area | Description | Page |
|---|---|---|---|---|---|
| G-029 | partial | M1 | A | At 100,000 tracks, peak memory has been measured above its 256 MiB budget. | [PERF](design/PERF.md) |
| G-063 | partial | M1 | A | Some comments in the database schema `0001_schema.sql` are out of date; editing a released migration would change its checksum. | [STORE](design/STORE.md) |
| G-084 | partial | M2 | A | An earlier text match is upgraded when a later listen brings a MusicBrainz id; this needs verification on large histories. | [SCROBBLES](design/SCROBBLES.md) |
| G-110 | partial | — | A | The code-quality report does not include test coverage. | [CONTRIBUTING](CONTRIBUTING.md) |
| G-111 | partial | — | A | Known code-quality debt, such as long functions and copied blocks, is still being reduced. | [CONTRIBUTING](CONTRIBUTING.md) |
| G-233 | partial | M1 | A | Playback with Symfonium and to a real Chromecast has not been verified. | [SUBSONIC](design/SUBSONIC.md) |

### B: Discovery and streaming

Streaming providers, search beyond the library, suggestions and downloads.

| Id | Status | Milestone | Area | Description | Page |
|---|---|---|---|---|---|
| G-007 | partial | M8 | B | Remote copies stream, but a part of a stream and a copy on a disc cannot be played: `/stream/copies/{id}` answers 404 for them. A part of a local file plays. | [API-LIBRARY-MODEL](design/API-LIBRARY-MODEL.md) |
| G-162 | partial | M8 | B | YouTube Music's moods, charts and new releases are not used. | [DISCOVERY](design/DISCOVERY.md) |
| G-170 | partial | M8 | B | A song with an ISRC is also looked for by the names the catalogue file has for it. A saved album's songs are told apart by its whole track list, a song played from an album's page also by its place there, and a song of a playlist or of the history by its title and length there. How often that is right on a real library has not been counted again. | [DISCOVERY](design/DISCOVERY.md) |
| G-175 | partial | M8 | B | Songs can be requested for download, but there are no captures, and neither missing songs nor wanted albums are requested by themselves. | [DISCOVERY](design/DISCOVERY.md) |
| G-179 | partial | M8 | B | Subsonic and Jellyfin apps find and open albums and artists of the streaming providers, but can love or rate only their songs. Not tried with Finamp itself. | [SUBSONIC](design/SUBSONIC.md) |
| G-185 | missing | M7 | B | Songs heard in other apps cannot be captured into chorus. | [DISCOVERY](design/DISCOVERY.md) |
| G-186 | partial | M8 | B | The terminal app's Discover view has search only: no shelves, no reasons and no feedback on suggestions. | [TUI](design/TUI.md) |
| G-219 | partial | M8 | B | A person connects their Bandcamp account and what they bought comes into their library (`crates/chorus-services/src/bandcamp.rs`, `web/src/pages/Bandcamp.svelte`). Not tried with a real account yet. | [DISCOVERY](design/DISCOVERY.md#bandcamp-purchases) |
| G-315 | partial | M8 | B | The demo script starts the server with every stream source on, but this has not been verified. | [TUI](design/TUI.md) |
| G-362 | partial | M8 | B | A streamed song whose provider names no album goes onto the album its listens or playlists name (`crates/chorus-store/src/heard_album.rs`). One that nothing stored names an album for is a single until the album that lists it is opened. | [DISCOVERY](design/DISCOVERY.md) |
| G-420 | missing | M8 | B | The terminal app has no Downloads screen. | [TUI](design/TUI.md) |

### C: Terminal app and shared client

The terminal app, and the client library that all apps share: playback, the queue and offline use. The terminal app
receives fixes only, so entries about its screens are not planned.

| Id | Status | Milestone | Area | Description | Page |
|---|---|---|---|---|---|
| G-008 | missing | M1 | C | The identity provider's device flow has not been tested against Authelia. | [AUTH](design/AUTH.md) |
| G-011 | partial | M3 | C | Reopening the sound output when the device changes needs testing with more hardware. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-012 | partial | M3 | C | Pins, the smart cache and downloads exist in the shared client library, but the terminal app has no screens for them. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-064 | partial | M3 | C | The terminal app has no visualiser and no command palette. | [TUI](design/TUI.md) |
| G-070 | missing | M3 | C | The columns of the terminal app's queue cannot be configured. | [TUI](design/TUI.md) |
| G-091 | partial | M3 | C | Lines of lyrics cannot be selected and copied in the terminal app. | [TUI](design/TUI.md) |
| G-133 | partial | M3 | C | The terminal app cannot edit the library or arrange playlists in folders. | [TUI](design/TUI.md) |
| G-319 | partial | M3 | C | The terminal app's search does not show results from streaming providers. | [TUI](design/TUI.md) |
| G-367 | missing | M6 | C | The terminal app does not show Latin readings of names and lyrics in other scripts. | [CAPABILITIES](design/CAPABILITIES.md) |

### D: Web app

The web app, which is also the interface of the desktop app.

| Id | Status | Milestone | Area | Description | Page |
|---|---|---|---|---|---|
| G-086 | partial | M6 | D | The terminal app does not show listening statistics; the web app and the Android app do. | [TUI](design/TUI.md) |
| G-343 | missing | M4 | D | There is no automated report that runs the same scenarios on every client. | [WEB](design/WEB.md) |

### E: Library quality

Metadata, identification, lyrics, covers, tags and files.

| Id | Status | Milestone | Area | Description | Page |
|---|---|---|---|---|---|
| G-057 | partial | M4 | E | A release's videos are not known: nothing fills the table for them. | [STORE](design/STORE.md) |
| G-060 | partial | M1 | E | A CUE sheet divides an album in one file into its songs. Lyrics without times that a file or its lyrics file holds for the whole album are given to none of them. A playlist file does not name the audio file for them. The streams inside one video or disc file (`copy.stream_index`) are not told apart. | [STORE](design/STORE.md) |
| G-097 | partial | M4 | E | LRCLIB and Genius are the only online lyrics sources; Musixmatch, NetEase and QQ Music are not supported. | [LYRICS](design/LYRICS.md) |
| G-134 | partial | M5 | E | Files without tags are identified in the background from all sources, as a proposal to accept. Covers and genres are not written into the file: chorus shows the sources' own once the song is known. It is not tried on a real library yet. | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-198 | missing | M3 | E | The terminal app has no tag editor, no preview of tag writes and no reorganise screen. | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-229 | missing | M5 | E | Identification does not use learned confidence scores or a language model. | [IDENTITY](design/IDENTITY.md) |
| G-230 | missing | M5 | E | Soulseek is not supported as a source of lossless files. | [ROADMAP](ROADMAP.md) |
| G-235 | partial | M4 | E | Matching the library with MusicBrainz works, but its coverage has not been verified on a large real library. | [METADATA](design/METADATA.md) |
| G-306 | missing | M4 | E | Some identification rules are still outside the `chorus-metadata` crate, and some lookups have caches of their own. | [METADATA](design/METADATA.md) |
| G-308 | partial | M4 | E | The metadata quality report exists as a script; results for a reference library are not published. | [METADATA](design/METADATA.md) |

### F: Later

Everything that is not scheduled, and the desktop, Android and Jellyfin work.

| Id | Status | Milestone | Area | Description | Page |
|---|---|---|---|---|---|
| G-031 | missing | M14 | F | Public share links (`createShare`) are not supported. | [SUBSONIC](design/SUBSONIC.md) |
| G-036 | missing | M9 | F | Mixes do not use audio analysis or embeddings of the songs' sound. | [DISCOVERY](design/DISCOVERY.md) |
| G-039 | missing | M14 | F | Concerts and setlists are not modelled. | [ROADMAP](ROADMAP.md) |
| G-040 | missing | — | F | Servers cannot federate with each other; this is not planned. | [ROADMAP](ROADMAP.md) |
| G-041 | partial | M1 | F | Members can have a library of their own. An administrator can copy or move songs into another library. Missing: moving them out of a third one. | [LIBRARIES](design/LIBRARIES.md) |
| G-045 | missing | — | F | Library folders must be local paths; web and WebDAV locations are not supported. | [STORE](design/STORE.md) |
| G-047 | missing | M2 | F | Audioscrobbler 1.2 and browser sign-in for Last.fm clients are not served. | [SCROBBLES](design/SCROBBLES.md) |
| G-069 | partial | M9 | F | On the web and the phone a playlist can be kept at ListenBrainz, and a public ListenBrainz playlist followed. This was not tried against the real ListenBrainz, and the terminal app only shows a followed one. | [SINKS-IMPORTS](design/SINKS-IMPORTS.md) |
| G-071 | missing | M12 | F | The desktop app does not implement the MPRIS `TrackList` and `Playlists` interfaces. | [APP](design/APP.md) |
| G-122 | missing | M1 | F | Subsonic's jukebox mode, in which the server itself plays the sound, is not supported. | [SUBSONIC](design/SUBSONIC.md) |
| G-123 | missing | — | F | Internet radio stations are not supported. | [ROADMAP](ROADMAP.md) |
| G-124 | missing | — | F | Podcasts are not supported. | [ROADMAP](ROADMAP.md) |
| G-136 | partial | — | F | There are no Windows or macOS builds. | [APP](design/APP.md) |
| G-141 | missing | M14 | F | Concert videos in the library cannot be played. | [ROADMAP](ROADMAP.md) |
| G-188 | missing | M8 | F | A YouTube Music account cannot be connected. | [DISCOVERY](design/DISCOVERY.md) |
| G-254 | missing | M14 | F | UPnP/DLNA and Sonos players are not supported. | [ROADMAP](ROADMAP.md) |
| G-340 | partial | M12 | F | The desktop app is released for Linux; details of its integration with the desktop are not complete. | [APP](design/APP.md) |
| G-341 | partial | M11 | F | The older Android app (the web app in a native shell) is slower and less complete offline than the Kotlin app. | [APP](design/APP.md) |
| G-402 | missing | M12 | F | There is no Flatpak repository, so the Flatpak package does not update itself. | [APP](design/APP.md) |
| G-403 | missing | M12 | F | The desktop app is not on Flathub. | [APP](design/APP.md) |
| G-485 | partial | M12 | F | The desktop app plays the CD in the computer's own drive and copies it to the server. Not tried with a real drive yet. | [ROADMAP](ROADMAP.md) |
| G-404 | missing | M12 | F | The desktop app is built for x86-64 only; an ARM build is not planned. | [APP](design/APP.md) |
| G-405 | missing | M12 | F | Changing from the `.deb` or `.rpm` package to the Flatpak does not carry over the sign-in and the offline music. | [APP](design/APP.md) |
| G-442 | partial | M1 | F | Guest accounts have not been tested in the desktop app. In the browser and on the phone they are, the phone on an emulator. | [GUESTS](design/GUESTS.md) |
| G-448 | partial | M11 | F | The Kotlin app has not yet replaced the older Android app, because it needs more testing on real phones. | [ANDROID](design/ANDROID.md) |
| G-449 | partial | M11 | F | Speed and offline behaviour of the Android apps need more testing on real phones. | [PERF](design/PERF.md) |
| G-450 | partial | M8 | F | Apps can look up streams at YouTube by themselves, but this was not tried on many devices and networks. | [CLIENT-LOOKUPS](design/CLIENT-LOOKUPS.md) |
| G-461 | partial | M14 | F | Remote control of Finamp and moving the queue to and from it have not been tried with the app itself. | [JELLYFIN](design/JELLYFIN.md) |
| G-476 | partial | M14 | F | The artist page finds whole concerts on YouTube when asked, in the browser, the desktop app and the Android app, as sound. Missing: the user's own videos. | [DISCOVERY](design/DISCOVERY.md) |
