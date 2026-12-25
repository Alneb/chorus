# Known limitations and planned work

This page lists what chorus does not do yet, or does only in part, for users who want to know its limits and for
developers who look for something to work on. The order of the larger items is in the [roadmap](ROADMAP.md); an entry
here is not a promise that it will be built.

The terminal app gets fixes and no new features ([CAPABILITIES](design/CAPABILITIES.md)). The entries about what it lacks
stay here as limits of the app, not as planned work.

Every entry has a permanent id, such as `G-101`, which the design pages and the source code refer to.

| Column | Meaning |
|---|---|
| Status | `partial`: usable, and the description says what is missing. `missing`: not available. `done`: closed |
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
`python3 docs/scripts/gaps.py --write`. When an entry is closed, change its status to `done` and move it to the last
table; ids are never reused.

## Open entries

### A: Foundation

The server, its store, sign-in, scrobbles and performance.

| Id | Status | Milestone | Area | Description | Page |
|---|---|---|---|---|---|
| G-029 | partial | M1 | A | At 100,000 tracks, peak memory has been measured above its 256 MiB budget. | [PERF](design/PERF.md) |
| G-063 | partial | M1 | A | Some comments in the database schema `0001_schema.sql` are out of date; editing a released migration would change its checksum. | [STORE](design/STORE.md) |
| G-084 | partial | M2 | A | An earlier text match is upgraded when a later listen brings a MusicBrainz id; this needs verification on large histories. | [SCROBBLES](design/SCROBBLES.md) |
| G-110 | partial | — | A | The code-quality report does not include test coverage. | [DEBT](reports/DEBT.md) |
| G-111 | partial | — | A | Known code-quality debt, such as long functions and copied blocks, is still being reduced. | [DEBT](reports/DEBT.md) |
| G-137 | done | M2 | A | Listens whose song comes into the library later, by a scan, a download or an edit, are linked to it after the next scan (`crates/chorus-services/src/scans.rs`). | [SCROBBLES](design/SCROBBLES.md) |
| G-233 | partial | M1 | A | Playback with Symfonium and to a real Chromecast has not been verified. | [SUBSONIC](design/SUBSONIC.md) |

### B: Discovery and streaming

Streaming providers, search beyond the library, suggestions and downloads.

| Id | Status | Milestone | Area | Description | Page |
|---|---|---|---|---|---|
| G-007 | partial | M8 | B | Remote copies stream, but a part of a stream and a copy on a disc cannot be played: `/stream/copies/{id}` answers 404 for them. A part of a local file plays. | [API-LIBRARY-MODEL](design/API-LIBRARY-MODEL.md) |
| G-162 | partial | M8 | B | YouTube Music's moods, charts and new releases are not used. | [DISCOVERY](design/DISCOVERY.md) |
| G-170 | partial | M8 | B | A song with an ISRC is also looked for by the names the catalogue file has for it. A saved album's songs are told apart by its whole track list, a song played from an album's page also by its place there, and a song of a playlist or of the history by its title and length there. How often that is right on a real library has not been counted again. | [DISCOVERY](design/DISCOVERY.md) |
| G-171 | done | M8 | B | A public test set of 52 songs checks the quality of the stream search automatically. | [DISCOVERY](design/DISCOVERY.md) |
| G-175 | partial | M8 | B | Songs can be requested for download, but there are no captures, and neither missing songs nor wanted albums are requested by themselves. | [DISCOVERY](design/DISCOVERY.md) |
| G-179 | partial | M8 | B | Subsonic and Jellyfin apps find and open albums and artists of the streaming providers, but can love or rate only their songs. Not tried with Finamp itself. | [SUBSONIC](design/SUBSONIC.md) |
| G-180 | done | M8 | B | ListenBrainz's weekly playlists come as soon as they are turned on. Its Weekly Exploration stands in when its recommendations don't answer. | [DISCOVERY](design/DISCOVERY.md) |
| G-181 | done | M9 | B | Related artists come from MusicBrainz, ListenBrainz, the catalogue's shared credits, Last.fm (with an API account) and the YouTube Music pages that are read anyway. | [DISCOVERY](design/DISCOVERY.md) |
| G-183 | done | M9 | B | Mixes and suggestions learn from skips and from what the radio learned. The radio and the songs to try have a control between familiar and new. | [TASTE-MODEL](design/TASTE-MODEL.md) |
| G-185 | missing | M7 | B | Songs heard in other apps cannot be captured into chorus. | [DISCOVERY](design/DISCOVERY.md) |
| G-186 | partial | M8 | B | The terminal app's Discover view has search only: no shelves, no reasons and no feedback on suggestions. | [TUI](design/TUI.md) |
| G-219 | partial | M8 | B | A person connects their Bandcamp account and what they bought comes into their library (`crates/chorus-services/src/bandcamp.rs`, `web/src/pages/Bandcamp.svelte`). Not tried with a real account yet. | [DISCOVERY](design/DISCOVERY.md#bandcamp-purchases) |
| G-315 | partial | M8 | B | The demo script starts the server with every stream source on, but this has not been verified. | [TUI](design/TUI.md) |
| G-318 | done | M8 | B | A playlist's songs that stay unrecognised are counted and shown by cause (`web/src/lib/unsure.ts`, `Gap::why` in `crates/chorus-client-core/src/library/lists.rs`). | [DISCOVERY](design/DISCOVERY.md) |
| G-362 | partial | M8 | B | A streamed song whose provider names no album goes onto the album its listens or playlists name (`crates/chorus-store/src/heard_album.rs`). One that nothing stored names an album for is a single until the album that lists it is opened. | [DISCOVERY](design/DISCOVERY.md) |
| G-378 | done | M8 | B | Suggested songs are looked up when the day's list is made, so they start without a search (`Whole::ready` in `crates/chorus-services/src/whole/pictures.rs`). | [DISCOVERY](design/DISCOVERY.md) |
| G-381 | done | M8 | B | A song's page lists its streams by what they are: the same recording, other versions by the artist, covers by others. | [DISCOVERY](design/DISCOVERY.md) |
| G-384 | done | M8 | B | Looking up a song of an artist with very many tracks in the catalogue file asks the word index first. | [CATALOGUE](design/CATALOGUE.md) |
| G-385 | done | M8 | B | Of several entries of the catalogue file that fit a song, the one on our album is taken, not the most popular. | [CATALOGUE](design/CATALOGUE.md) |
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
| G-067 | done | M3 | C | The client's local copy finds the album of a song by an index. | [MIRROR](design/MIRROR.md) |
| G-068 | done | M3 | C | Every test suite starts the same in-process server (`crates/chorus-api/src/testutil.rs`). | [TUI](design/TUI.md) |
| G-070 | missing | M3 | C | The columns of the terminal app's queue cannot be configured. | [TUI](design/TUI.md) |
| G-091 | partial | M3 | C | Lines of lyrics cannot be selected and copied in the terminal app. | [TUI](design/TUI.md) |
| G-133 | partial | M3 | C | The terminal app cannot edit the library or arrange playlists in folders. | [TUI](design/TUI.md) |
| G-319 | partial | M3 | C | The terminal app's search does not show results from streaming providers. | [TUI](design/TUI.md) |
| G-367 | missing | M6 | C | The terminal app does not show Latin readings of names and lyrics in other scripts. | [CAPABILITIES](design/CAPABILITIES.md) |
| G-372 | done | M6 | C | Loved songs that could not be identified stand in their place among the others (`web/src/pages/Loved.svelte`). | [WEB](design/WEB.md) |
| G-375 | done | M8 | C | A love given by a MusicBrainz id only gets its title and artist from MusicBrainz, and a stream of the song is looked for (`crates/chorus-services/src/scrobble/loves_by_id.rs`). | [DISCOVERY](design/DISCOVERY.md) |

### D: Web app

The web app, which is also the interface of the desktop app.

| Id | Status | Milestone | Area | Description | Page |
|---|---|---|---|---|---|
| G-001 | done | M1 | D | A deleted user can be restored for 30 days and is then erased by a daily job; every table that names a user is checked for it (`crates/chorus-store/src/leaving.rs`). | [API-ADMIN](design/API-ADMIN.md) |
| G-086 | partial | M6 | D | The terminal app does not show listening statistics; the web app and the Android app do. | [TUI](design/TUI.md) |
| G-343 | missing | M4 | D | There is no automated report that runs the same scenarios on every client. | [WEB](design/WEB.md) |

### E: Library quality

Metadata, identification, lyrics, covers, tags and files.

| Id | Status | Milestone | Area | Description | Page |
|---|---|---|---|---|---|
| G-035 | done | M5 | E | Each user has a list of music to get: albums whole or in better quality, new albums of the artists they follow, and where to buy them. | [DISCOVERY](design/DISCOVERY.md) |
| G-057 | partial | M4 | E | A release's videos are not known: nothing fills the table for them. | [STORE](design/STORE.md) |
| G-060 | partial | M1 | E | A CUE sheet divides an album in one file into its songs. Lyrics without times that a file or its lyrics file holds for the whole album are given to none of them. A playlist file does not name the audio file for them. The streams inside one video or disc file (`copy.stream_index`) are not told apart. | [STORE](design/STORE.md) |
| G-097 | partial | M4 | E | LRCLIB and Genius are the only online lyrics sources; Musixmatch, NetEase and QQ Music are not supported. | [LYRICS](design/LYRICS.md) |
| G-134 | partial | M5 | E | Files without tags are identified in the background from all sources, as a proposal to accept. Covers and genres are not written into the file: chorus shows the sources' own once the song is known. It is not tried on a real library yet. | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-198 | missing | M3 | E | The terminal app has no tag editor, no preview of tag writes and no reorganise screen. | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-229 | missing | M5 | E | Identification does not use learned confidence scores or a language model. | [IDENTITY](design/IDENTITY.md) |
| G-230 | missing | M5 | E | Soulseek is not supported as a source of lossless files. | [ROADMAP](ROADMAP.md) |
| G-484 | done | M9 | B | A radio of new music starts from the listener's whole taste, without a song to begin with. | [RADIO](design/RADIO.md) |
| G-235 | partial | M4 | E | Matching the library with MusicBrainz works, but its coverage has not been verified on a large real library. | [METADATA](design/METADATA.md) |
| G-306 | missing | M4 | E | Some identification rules are still outside the `chorus-metadata` crate, and some lookups have caches of their own. | [METADATA](design/METADATA.md) |
| G-308 | partial | M4 | E | The metadata quality report exists as a script; results for a reference library are not published. | [METADATA](design/METADATA.md) |

### F: Later

Everything that is not scheduled, and the desktop, Android and Jellyfin work.

| Id | Status | Milestone | Area | Description | Page |
|---|---|---|---|---|---|
| G-030 | done | M1 | F | Subsonic apps can keep a place in a song (`crates/chorus-subsonic/src/bookmarks.rs`). | [SUBSONIC](design/SUBSONIC.md) |
| G-031 | missing | M14 | F | Public share links (`createShare`) are not supported. | [SUBSONIC](design/SUBSONIC.md) |
| G-036 | missing | M9 | F | Mixes do not use audio analysis or embeddings of the songs' sound. | [DISCOVERY](design/DISCOVERY.md) |
| G-037 | done | M10 | F | Discover shows what the artists a user likes announced for the next three months (`crates/chorus-services/src/releases.rs`). | [DISCOVERY](design/DISCOVERY.md) |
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
| G-488 | done | M12 | F | Music is uploaded into one's library in every app: files, folders and ZIP archives, with covers and lyrics (`crates/chorus-services/src/uploads.rs`, `web/src/lib/uploads.ts`, `apps/android/app/src/main/kotlin/org/chorus/android/Uploads.kt`). | [DISCOVERY](design/DISCOVERY.md) |
| G-486 | done | M14 | F | A page shows one's music as a map: artists as places, areas, time, what lies next to them, and plays from any place. The server makes it, the web and the phone show it. | [TASTE-MAP](design/TASTE-MAP.md) |
| G-487 | done | M14 | F | Album and song pages name who played, produced and recorded them, by Discogs' public file, read once a month when a setting says so. The web and the phone show it. | [METADATA](design/METADATA.md#94-discogs) |
| G-489 | done | M14 | F | A song's page tells the story of the song: the article about the work it performs, from Wikipedia. The web and the phone show it. | [ARTIST-INFO](design/ARTIST-INFO.md#the-story-of-a-song) |
| G-404 | missing | M12 | F | The desktop app is built for x86-64 only; an ARM build is not planned. | [APP](design/APP.md) |
| G-405 | missing | M12 | F | Changing from the `.deb` or `.rpm` package to the Flatpak does not carry over the sign-in and the offline music. | [APP](design/APP.md) |
| G-442 | partial | M1 | F | Guest accounts have not been tested in the desktop app. In the browser and on the phone they are, the phone on an emulator. | [GUESTS](design/GUESTS.md) |
| G-448 | partial | M11 | F | The Kotlin app has not yet replaced the older Android app, because it needs more testing on real phones. | [ANDROID](design/ANDROID.md) |
| G-449 | partial | M11 | F | Speed and offline behaviour of the Android apps need more testing on real phones. | [PERF](design/PERF.md) |
| G-450 | partial | M8 | F | Apps can look up streams at YouTube by themselves, but this was not tried on many devices and networks. | [CLIENT-LOOKUPS](design/CLIENT-LOOKUPS.md) |
| G-461 | partial | M14 | F | Remote control of Finamp and moving the queue to and from it have not been tried with the app itself. | [JELLYFIN](design/JELLYFIN.md) |
| G-476 | partial | M14 | F | The artist page finds whole concerts on YouTube when asked, in the browser, the desktop app and the Android app, as sound. Missing: the user's own videos. | [DISCOVERY](design/DISCOVERY.md) |

## Closed entries

The descriptions say how chorus behaves now, or why the entry was closed.

| Id | Status | Milestone | Area | Description | Page |
|---|---|---|---|---|---|
| G-307 | done | M8 | B | A song marked as explicit has an E beside it, from its streaming service or its file's tags (`crates/chorus-store/migrations/0089_explicit.sql`). Which version a found song is, is read from its own title, so no list of versions is needed. | [METADATA](design/METADATA.md) |
| G-004 | done | M5 | E | A running scan can be cancelled, and each kind of background work keeps its own records, so it goes on after a restart; one general jobs table would add nothing. | [API-ADMIN](design/API-ADMIN.md) |
| G-014 | done | M6 | D | The queue names its songs by id, so the answer to an edit stays small; clients read the songs 64 at a time, or from their own copy. | [CONNECT](design/CONNECT.md) |
| G-018 | done | M4 | E | How artists belong together comes from MusicBrainz and by hand, and a radio can play the whole family (`crates/chorus-store/src/relate.rs`). | [IDENTITY](design/IDENTITY.md) |
| G-019 | done | M4 | E | Works, covers and versions are linked, and a song's page shows its remixes, edits, samples and medleys (`crates/chorus-store/src/versions.rs`). | [IDENTITY](design/IDENTITY.md) |
| G-161 | done | M8 | B | A new extractor must play a song of YouTube, SoundCloud and Bandcamp, and not take much longer than the running one, before it replaces it. | [DISCOVERY](design/DISCOVERY.md) |
| G-173 | done | M8 | B | The links between the library and the catalogue file were measured on a large real library: none of those that could be checked was wrong. | [CATALOGUE](design/CATALOGUE.md) |
| G-002 | done | M2 | D | Import progress survives a server restart, and an interrupted import resumes. | [API-ADMIN](design/API-ADMIN.md) |
| G-003 | done | M1 | D | The summary of the last scan's identification step is stored with the scan. | [API-CURATION](design/API-CURATION.md) |
| G-005 | done | M1 | A | Unmatched playlist entries are matched again after scans and merges, and expired sessions are purged. | [API](design/API.md) |
| G-006 | done | M1 | A | Users and devices have public ids; accounts can be disabled; per-user settings, copy pins and edition pins are stored. | [API-PER-USER](design/API-PER-USER.md) |
| G-009 | done | M3 | C | Queue edits made offline survive a crash of the client. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-010 | done | M3 | C | Loudness is measured on the server (EBU R128) and applied as ReplayGain by the players. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-013 | done | M1 | C | The server reads its start-up options from a settings file (`chorusd --config`). | [DEPLOY](DEPLOY.md) |
| G-016 | done | M3 | C | The volume is part of the player state that Connect shares between devices. | [CONNECT](design/CONNECT.md) |
| G-017 | done | M4 | E | Files have audio hashes and fingerprints, so a file that was moved and retagged at once is recognised. | [FINGERPRINTS](design/FINGERPRINTS.md) |
| G-020 | done | M5 | E | An edition's facts are decided by all of its files together rather than by the first file. | [IDENTITY](design/IDENTITY.md) |
| G-021 | done | M4 | E | One artist entry can be split into two artists with the same name, album by album. | [MANUAL-EDITS](design/MANUAL-EDITS.md) |
| G-022 | done | M5 | E | Files and streams filed under the same track (one song in two formats) can be split apart. | [MANUAL-EDITS](design/MANUAL-EDITS.md) |
| G-023 | done | M1 | D | A playlist's history includes renames and member changes, which its owner can take back. | [MANUAL-EDITS](design/MANUAL-EDITS.md) |
| G-024 | done | M6 | D | After splitting a song, the web app lists the likes, ratings and entries that stayed with the original. | [MANUAL-EDITS](design/MANUAL-EDITS.md) |
| G-025 | done | M3 | C | Playlists can be created, renamed and reordered offline. | [MIRROR](design/MIRROR.md) |
| G-026 | done | M12 | F | The desktop app serves covers and kept music from its local copy, without signed server URLs. | [MIRROR](design/MIRROR.md) |
| G-027 | done | M3 | C | Offline search covers playlists and the user's own lists, and tolerates typing errors. | [MIRROR](design/MIRROR.md) |
| G-028 | done | M1 | A | Build-level performance options (PGO, `target-cpu`, other allocators) were measured and are not used. | [PERF](design/PERF.md) |
| G-032 | done | M8 | A | The schema stores remote copies: one per stream, with its provider and provenance. | [STORE](design/STORE.md) |
| G-033 | done | M6 | D | Clients show alerts, such as a scrobble account that needs new credentials. | [SCROBBLES](design/SCROBBLES.md) |
| G-034 | done | M4 | C | A user can shift the timing of a song's lyrics. | [LYRICS](design/LYRICS.md) |
| G-038 | done | M14 | A | The schema can represent DJ mixes and mashups, including segments of remote copies. | [STORE](design/STORE.md) |
| G-043 | done | M1 | D | Entries of the change log older than 60 days are removed, except for the newest 50,000. | [STORE](design/STORE.md) |
| G-044 | done | M1 | A | Deleting a user is safe in the schema: ids are never reused and playlists always have an owner. | [STORE](design/STORE.md) |
| G-046 | done | M2 | A | A love given before a song was identified is sent to ListenBrainz once the listen is linked. | [SCROBBLES](design/SCROBBLES.md) |
| G-048 | done | M2 | F | A listen deleted while it is being delivered is deleted at ListenBrainz afterwards. | [SCROBBLES](design/SCROBBLES.md) |
| G-049 | done | M2 | A | A deleted listen is remembered, so a repeated submission or import does not bring it back. | [SCROBBLES](design/SCROBBLES.md) |
| G-050 | done | M2 | D | Scrobble accounts and history imports are managed on the web app's settings page. | [SCROBBLES](design/SCROBBLES.md) |
| G-051 | done | M2 | A | Songs without a MusicBrainz id can be loved on ListenBrainz through their MessyBrainz id. | [SCROBBLES](design/SCROBBLES.md) |
| G-052 | done | M2 | A | Stars survive a rescan, because missing songs are hidden rather than deleted. | [SCROBBLES](design/SCROBBLES.md) |
| G-053 | done | M2 | A | A Subsonic rating of 5 counts as a love and a rating of 1 as a hate. | [SCROBBLES](design/SCROBBLES.md) |
| G-054 | done | M2 | A | MusicBrainz lookups are on by default and can be switched off (`--musicbrainz false`). | [SCROBBLES](design/SCROBBLES.md) |
| G-055 | done | M2 | A | A rejected Last.fm application key pauses all Last.fm deliveries and alerts the administrators. | [SCROBBLES](design/SCROBBLES.md) |
| G-056 | done | M6 | D | The statistics show how often songs are skipped, and which ones the most. | [SINKS-IMPORTS](design/SINKS-IMPORTS.md) |
| G-058 | done | M1 | A | A file's library directory is part of its type in the code, so it cannot be left out. | [STORE](design/STORE.md) |
| G-059 | done | M1 | E | Vinyl-style track numbers (`A1`) and the release type and media tags of more formats are read. | [STORE](design/STORE.md) |
| G-061 | done | M1 | A | The ids of deleted tracks and copies are kept, so clients learn that they are gone. | [STORE](design/STORE.md) |
| G-062 | done | M5 | E | Every kind of question that chorus asks in the review inbox can be decided there; the kinds that nothing ever asked are gone from the code. | [STORE](design/STORE.md) |
| G-065 | done | M3 | C | The terminal app uses one sync loop, that of the shared session. | [TUI](design/TUI.md) |
| G-066 | done | M3 | C | The kinds of document in the client's local copy are a typed enum. | [TUI](design/TUI.md) |
| G-073 | done | M11 | F | Playlists can be downloaded to a phone and stay up to date there, including songs added later. | [ANDROID](design/ANDROID.md) |
| G-074 | done | M1 | A | In read-only library mode chorus writes nothing under the library. | [SETTINGS](design/SETTINGS.md) |
| G-075 | done | M1 | A | API adapters reach the store only through the service layer, and a test enforces it. | [ARCHITECTURE](ARCHITECTURE.md) |
| G-076 | done | M3 | A | A test ensures that the terminal app depends only on the shared client crates. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-077 | done | M3 | A | Every API operation the shared client calls has a test that it decodes the successful answer. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-078 | done | M3 | A | What works offline is documented and enforced by a test. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-079 | done | M3 | C | The terminal app has a cover panel, a player bar, pop-ups and touch support. | [TUI](design/TUI.md) |
| G-080 | done | M2 | A | Imported listens are forwarded to scrobble accounts only when the import asks for it. | [SCROBBLES](design/SCROBBLES.md) |
| G-081 | done | M2 | A | The thresholds for matching listens to songs were tuned on real listening histories. | [SCROBBLES](design/SCROBBLES.md) |
| G-082 | done | M2 | A | Songs that were played but are not in the library are listed, and their loves reach ListenBrainz. | [SCROBBLES](design/SCROBBLES.md) |
| G-083 | done | M2 | A | Matching a listen by its text uses an index of normalised titles. | [SCROBBLES](design/SCROBBLES.md) |
| G-085 | done | M2 | A | Listens with `feat.` credits or typographic apostrophes in the title are matched. | [SCROBBLES](design/SCROBBLES.md) |
| G-087 | done | M2 | D | The server's own Last.fm API key can be set on the Server page. | [SCROBBLES](design/SCROBBLES.md) |
| G-088 | done | M1 | A | The performance budgets are measured on demand and do not block a build. | [PERF](design/PERF.md) |
| G-089 | done | M1 | A | Playlist files found by a scan are imported by the server for the oldest enabled administrator. | [SETTINGS](design/SETTINGS.md) |
| G-090 | done | M3 | C | The terminal app uses the server's ranked search when it is online. | [TUI](design/TUI.md) |
| G-092 | done | M6 | D | Cache budgets and the scan schedule are server settings with a page in the web app. | [SETTINGS](design/SETTINGS.md) |
| G-072 | done | M5 | E | Measured on 88,610 songs of the catalogue: of the remasters that belong to their original, 99 % are joined with it, and no wrong join by name and length was found. | [IDENTITY](design/IDENTITY.md) |
| G-093 | done | M4 | E | A user can choose which lyrics are shown first or add their own; `songLyrics` version 2 is served. | [LYRICS](design/LYRICS.md) |
| G-094 | done | M4 | E | Lyrics are also read from `.txt`, `.elrc`, `.ttml` and `.srt` files beside the song. | [LYRICS](design/LYRICS.md) |
| G-095 | done | M4 | E | ID3 `SYLT` lyrics timed in MPEG frames are read. | [LYRICS](design/LYRICS.md) |
| G-096 | done | M6 | D | Lyrics lookups at LRCLIB can be switched off on the settings page. | [LYRICS](design/LYRICS.md) |
| G-101 | done | M6 | D | A cover's address changes when the picture does, so no app keeps showing the old one. | [COVER-ART](design/COVER-ART.md) |
| G-102 | done | M4 | F | Artist pictures and missing covers come from the Cover Art Archive, fanart.tv and Wikidata. | [COVER-ART](design/COVER-ART.md) |
| G-112 | done | — | A | A checked matrix shows each feature in every layer: API, Subsonic, shared client and apps. | [CAPABILITIES](design/CAPABILITIES.md) |
| G-114 | done | M3 | C | Songs can be crossfaded. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-115 | done | M3 | C | The players have a sleep timer. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-116 | done | M6 | C | Recently played and most played albums and songs are listed. | [API-PER-USER](design/API-PER-USER.md) |
| G-117 | done | M6 | C | Smart playlists fill themselves from rules, and Navidrome's `.nsp` files are read. | [STORE](design/STORE.md) |
| G-118 | done | M3 | C | Lists can be sorted in the web app and the Android app. | [WEB](design/WEB.md) |
| G-119 | done | M6 | D | The library can be browsed by composer. | [WEB](design/WEB.md) |
| G-120 | done | M6 | D | The library can be browsed by year and decade. | [WEB](design/WEB.md) |
| G-121 | done | M3 | C | The playback speed can be set from half to double in the web player and the Android app. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-125 | done | M3 | C | The players have an equaliser with presets. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-126 | done | M3 | C | Recent listens are not kept offline, by design: the history is read from the server. | [MIRROR](design/MIRROR.md) |
| G-127 | done | M3 | C | The first sync always copies the full catalogue, by design. | [MIRROR](design/MIRROR.md) |
| G-128 | done | — | A | Build times and build sizes are limited by one test binary per crate and automatic pruning. | [CONTRIBUTING](CONTRIBUTING.md) |
| G-129 | done | M1 | A | A playlist can be handed over to another user. | [API-PER-USER](design/API-PER-USER.md) |
| G-130 | done | M1 | A | Read-only library mode can be locked by a start-up flag, and the settings page shows the lock. | [SETTINGS](design/SETTINGS.md) |
| G-131 | done | M6 | D | The web app shows the setting lock, the transfer of playlist ownership and the listens an import left out. | [SETTINGS](design/SETTINGS.md) |
| G-132 | done | M3 | C | The terminal app shows the review inbox and the journal, with undo. | [TUI](design/TUI.md) |
| G-138 | done | M2 | A | Maloja's combined artist names (`Main • Feature`) are separated on import. | [SINKS-IMPORTS](design/SINKS-IMPORTS.md) |
| G-140 | done | M6 | D | The browsers of one user are registered as one device on their first play. | [SCROBBLES](design/SCROBBLES.md) |
| G-142 | done | M8 | B | The design of discovery and streaming is documented. | [DISCOVERY](design/DISCOVERY.md) |
| G-143 | done | M2 | A | A star rating decides love and hate: 5 stars love a song, 1 star hates it, anything between clears both. | [SCROBBLES](design/SCROBBLES.md) |
| G-150 | done | M3 | C | There are three shuffle algorithms: random, spread and weighted. | [SHUFFLE](design/SHUFFLE.md) |
| G-151 | done | M3 | C | The state of the shuffle is part of the shared queue. | [SHUFFLE](design/SHUFFLE.md) |
| G-153 | done | M1 | C | Subsonic's saved play queue maps onto the shared queue. | [SHUFFLE](design/SHUFFLE.md) |
| G-154 | done | M3 | C | The terminal app shows queued songs and the rest of the album or playlist as separate sections. | [SHUFFLE](design/SHUFFLE.md) |
| G-155 | done | M6 | D | The web app has shuffle controls and shows the queue in two parts. | [SHUFFLE](design/SHUFFLE.md) |
| G-156 | done | M3 | C | `chorusd shuffle-metrics` measures how well the shuffle algorithms spread artists and albums. | [SHUFFLE](design/SHUFFLE.md) |
| G-157 | done | M3 | C | Songs, albums and artists can be rated in the terminal app. | [TUI](design/TUI.md) |
| G-158 | done | M3 | C | Listening histories can be imported from the terminal app. | [TUI](design/TUI.md) |
| G-160 | done | M8 | B | A sandboxed helper process runs yt-dlp and ytmusicapi under the server's supervision. | [DISCOVERY](design/DISCOVERY.md) |
| G-163 | done | M8 | B | Bandcamp can be searched, browsed by artist and streamed. | [DISCOVERY](design/DISCOVERY.md) |
| G-164 | done | M8 | B | SoundCloud's albums and artists can be searched and opened. | [DISCOVERY](design/DISCOVERY.md) |
| G-165 | done | M8 | B | A song found at a provider becomes a catalogue entry when it is played, liked or added to a playlist. | [DISCOVERY](design/DISCOVERY.md) |
| G-166 | done | M8 | B | Remote songs stream through the server with seeking, and expired addresses are resolved again. | [DISCOVERY](design/DISCOVERY.md) |
| G-167 | done | M8 | B | Streams are cached up to a size limit, the least recently used first to go. | [DISCOVERY](design/DISCOVERY.md) |
| G-168 | done | M8 | B | A streamed song can be downloaded into the library as a tagged file. | [DISCOVERY](design/DISCOVERY.md) |
| G-169 | done | M8 | B | Search shows the library and the providers in one list, with each song, album and artist once. | [DISCOVERY](design/DISCOVERY.md) |
| G-172 | done | M8 | B | A script outside the server prepares the optional catalogue file. | [CATALOGUE](design/CATALOGUE.md) |
| G-174 | done | M8 | B | A Spotify playlist exported as CSV is imported like any other playlist file. | [DISCOVERY](design/DISCOVERY.md) |
| G-176 | done | M8 | B | Missing songs of an album are listed, and so are the albums that are here only in lossy files; a lossless file made from a lossy one is not recognised. | [DISCOVERY](design/DISCOVERY.md) |
| G-177 | done | M8 | B | Songs that were played but are not in the library find a stream when they are played. | [DISCOVERY](design/DISCOVERY.md) |
| G-178 | done | M8 | B | Playlist files keep remote songs with their provider's address. | [DISCOVERY](design/DISCOVERY.md) |
| G-182 | done | M10 | B | A release radar lists new releases of the artists a user follows. | [DISCOVERY](design/DISCOVERY.md) |
| G-184 | done | M9 | B | Artists and songs are suggested by listeners with similar taste, without any account where the server has a song file, and albums by the music magazines a user chooses, Bandcamp Daily among them. | [DISCOVERY](design/DISCOVERY.md) |
| G-187 | done | M6 | D | The web app has Discover, the merged search, missing songs of an album and downloads. | [WEB](design/WEB.md) |
| G-189 | done | M8 | B | The health of the stream providers and the extractor is visible to clients. | [DISCOVERY](design/DISCOVERY.md) |
| G-135 | done | M5 | E | The library can be reorganised by rules, and lossy files whose song is here in a lossless file too are listed, so that they can be deleted. | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-139 | done | M2 | F | A song linked to a listen by hand serves everybody here who heard the same text, as long as those who chose agree. | [SCROBBLES](design/SCROBBLES.md) |
| G-191 | done | M5 | E | Every safety check of the tag writer has a test: a copy that sounds different, a file written meanwhile, a change nobody asked for, links, closed folders and permissions. | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-192 | done | M5 | E | A tag write can be undone as a whole, or for some of its files. | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-194 | done | M5 | E | Files that would exchange names with each other are moved: one of them steps aside first. | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-195 | done | M5 | E | A scan recognises files that were moved outside chorus and keeps their history. | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-196 | done | M1 | A | Writing playlist files can be switched off, and a changed playlist is written at once. | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-193 | done | M5 | E | Naming rules have filters, and several sets can be saved under names. | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-199 | done | M6 | E | The web app writes one set of values to many files, and has a table to edit the tags of each file. | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-200 | done | M6 | D | The web app browses albums, editions, artists and songs, and searches the library. | [CAPABILITIES](design/CAPABILITIES.md) |
| G-201 | done | M6 | D | The web app plays music, shows lyrics, records listens and controls other devices. | [CAPABILITIES](design/CAPABILITIES.md) |
| G-202 | done | M6 | D | Playlists are fully managed in the web app, including members, folders and history. | [CAPABILITIES](design/CAPABILITIES.md) |
| G-203 | done | M6 | D | Loves, ratings, hidden items and the choice of copy are managed in the web app. | [CAPABILITIES](design/CAPABILITIES.md) |
| G-204 | done | M6 | D | The web app has the review inbox, the library history with undo, and editing of songs, albums and artists. | [CAPABILITIES](design/CAPABILITIES.md) |
| G-205 | done | M6 | D | The web app has account settings: devices, app passwords, password and sound quality. | [CAPABILITIES](design/CAPABILITIES.md) |
| G-206 | done | M6 | D | The web app has a Server page for users, devices, library folders and background jobs. | [CAPABILITIES](design/CAPABILITIES.md) |
| G-210 | done | M3 | C | Albums and artists can be starred in the terminal app. | [TUI](design/TUI.md) |
| G-211 | done | M3 | C | Songs, albums and artists can be hidden in the terminal app. | [TUI](design/TUI.md) |
| G-212 | done | M3 | C | The terminal app can choose which copy of a song plays. | [TUI](design/TUI.md) |
| G-213 | done | M3 | C | One chosen copy of a song can be played once, without changing the preferred copy. | [CAPABILITIES](design/CAPABILITIES.md) |
| G-214 | done | M3 | C | The terminal app shows library totals. | [TUI](design/TUI.md) |
| G-215 | done | M3 | C | Scrobble accounts can be managed in the terminal app. | [CAPABILITIES](design/CAPABILITIES.md) |
| G-216 | done | M3 | C | A library scan can be started and followed in the terminal app. | [TUI](design/TUI.md) |
| G-217 | done | M3 | C | Deleted imported playlists can be restored in the terminal app. | [TUI](design/TUI.md) |
| G-218 | done | M1 | A | Subsonic apps can start a scan and read its state. | [SUBSONIC](design/SUBSONIC.md) |
| G-220 | done | M3 | C | A client can ask the server to look up missing synced lyrics of a song. | [LYRICS](design/LYRICS.md) |
| G-221 | done | M3 | C | Lyrics in the terminal app are clickable and can be moved through with the keyboard. | [LYRICS](design/LYRICS.md) |
| G-222 | done | M3 | C | The terminal app's Now view and help are laid out from the current keys. | [TUI](design/TUI.md) |
| G-223 | done | M1 | A | All outside services, their keys and their limits are documented. | [SERVICES](design/SERVICES.md) |
| G-225 | done | M3 | C | What clients share is in the shared client library, and the desktop and Android apps are built on it. The terminal app keeps its screens, keys and popups, and small helpers that only those use. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-226 | done | M3 | C | The terminal app's library can be filtered and sorted. | [TUI](design/TUI.md) |
| G-227 | done | M2 | A | A YouTube Music listening history is imported from a Google Takeout export. | [SINKS-IMPORTS](design/SINKS-IMPORTS.md) |
| G-228 | done | M6 | D | The statistics include a yearly recap. | [SCROBBLES](design/SCROBBLES.md) |
| G-231 | done | M6 | D | The server serves the web app itself (`--web`). | [WEB](design/WEB.md) |
| G-232 | done | M1 | A | The findings of a performance review of scans, playlists and transcodes are resolved. | [PERF](design/PERF.md) |
| G-234 | done | M2 | A | Last.fm accounts without a Pro subscription are supported: scrobbles are sent and the restricted calls are not retried. | [SINKS-IMPORTS](design/SINKS-IMPORTS.md) |
| G-236 | done | — | A | A script measures the cohesion of each source file. | [COHESION](reports/COHESION.md) |
| G-237 | done | — | A | A script finds copied code. | [DUPLICATES](reports/DUPLICATES.md) |
| G-238 | done | — | A | A script finds files that change together. | [COUPLING](reports/COUPLING.md) |
| G-239 | done | — | A | A script reports the age and history of the entries on this page. | [GAPS-BURNDOWN](reports/GAPS-BURNDOWN.md) |
| G-240 | done | — | A | A script finds public functions that nothing uses. | [UNUSED](reports/UNUSED.md) |
| G-241 | done | — | A | A script measures the complexity of each function. | [COMPLEXITY](reports/COMPLEXITY.md) |
| G-242 | done | M1 | A | Subsonic's `tokenInfo` is supported. | [SUBSONIC](design/SUBSONIC.md) |
| G-243 | done | M1 | E | Subsonic apps can browse by folder. | [SUBSONIC](design/SUBSONIC.md) |
| G-244 | done | M1 | A | Subsonic's older list and search methods (`getAlbumList`, `search`, `search2`) are supported. | [SUBSONIC](design/SUBSONIC.md) |
| G-245 | done | M4 | E | The library can be browsed by genre, also in Subsonic apps. | [GENRES](design/GENRES.md) |
| G-246 | done | M1 | A | Subsonic's `getRandomSongs` and a native random mix are supported. | [SUBSONIC](design/SUBSONIC.md) |
| G-247 | done | M4 | E | Artists and albums have a description, pictures, links and similar artists. | [ARTIST-INFO](design/ARTIST-INFO.md) |
| G-248 | done | M9 | F | An artist nobody has played yet has top songs in Subsonic apps: from the map of music, or from ListenBrainz, which is asked once in the background. | [SUBSONIC](design/SUBSONIC.md) |
| G-249 | done | M1 | F | Subsonic's `getNowPlaying` and playback reports are supported. | [SUBSONIC](design/SUBSONIC.md) |
| G-250 | done | M1 | A | Subsonic's user methods are supported. | [SUBSONIC](design/SUBSONIC.md) |
| G-251 | done | M1 | F | The OpenSubsonic extensions for transcode offset and transcoding decisions are supported. | [SUBSONIC](design/SUBSONIC.md) |
| G-252 | done | M1 | F | An album or a playlist can be downloaded as one ZIP archive. | [SUBSONIC](design/SUBSONIC.md) |
| G-253 | done | M4 | E | The library folders are watched, and changed files are scanned. | [API-CURATION](design/API-CURATION.md) |
| G-255 | done | M3 | C | The apps have a sleep timer, an equaliser and a playback speed. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-256 | done | M8 | B | Segments of a video that are not music can be skipped with SponsorBlock. | [DISCOVERY](design/DISCOVERY.md) |
| G-257 | done | M8 | B | A listen keeps where it was played, and passes it on to ListenBrainz. | [SCROBBLES](design/SCROBBLES.md) |
| G-258 | done | M3 | C | The terminal app has a page with all the facts of a song. | [TUI](design/TUI.md) |
| G-259 | done | M3 | C | A random mix can be started in the terminal app. | [CAPABILITIES](design/CAPABILITIES.md) |
| G-300 | done | M4 | E | The metadata rules live in one crate, and the source adapters in another. | [METADATA](design/METADATA.md) |
| G-301 | done | M4 | E | One set of examples checks the name normalisation in Rust and in Python. | [METADATA](design/METADATA.md) |
| G-303 | done | M4 | E | The API shows every source's value for a field, and lets a curator choose one. | [METADATA](design/METADATA.md) |
| G-304 | done | M3 | E | The terminal app shows where values came from, and looks a release up. | [METADATA](design/METADATA.md) |
| G-305 | done | M6 | D | The web app compares releases from different sources side by side. | [METADATA](design/METADATA.md) |
| G-310 | done | M8 | B | A stream that one user keeps does not appear in the library of the others. | [DISCOVERY](design/DISCOVERY.md) |
| G-311 | done | M8 | B | Streamed songs keep the provider's cover. | [DISCOVERY](design/DISCOVERY.md) |
| G-312 | done | M8 | B | Streamed songs that nobody played, marked or kept are deleted after 30 days. | [DISCOVERY](design/DISCOVERY.md) |
| G-313 | done | M8 | B | Additions such as "(Official Video)" are removed from the titles of streamed videos. | [DISCOVERY](design/DISCOVERY.md) |
| G-314 | done | M8 | B | Discover opens on shelves of suggestions, with search as one part of it. | [DISCOVERY](design/DISCOVERY.md) |
| G-316 | done | M3 | C | In the terminal app a search box takes the keyboard only when the user asks for it. | [TUI](design/TUI.md) |
| G-317 | done | M8 | B | YouTube links in imported playlists play. | [DISCOVERY](design/DISCOVERY.md) |
| G-320 | done | M3 | C | Every list in the terminal app has a sort menu. | [TUI](design/TUI.md) |
| G-321 | done | M3 | C | The terminal app shows the format, bitrate and source of songs. | [TUI](design/TUI.md) |
| G-330 | done | M4 | E | Bandcamp's tags and, with an API account whose owner has Last.fm Pro, Last.fm's count for genres. | [GENRES](design/GENRES.md) |
| G-331 | done | M4 | E | Genres can be corrected by hand: a genre itself, and those of an artist, an album or a song. | [GENRES](design/GENRES.md) |
| G-332 | done | M6 | D | Genres and composers can be browsed offline. | [GENRES](design/GENRES.md) |
| G-333 | done | M4 | E | Subsonic's artist and album information includes image addresses. | [ARTIST-INFO](design/ARTIST-INFO.md) |
| G-334 | done | M4 | F | Kept source records are refreshed when they grow old. | [ARTIST-INFO](design/ARTIST-INFO.md) |
| G-335 | done | M4 | F | An artist's picture is read from `artist.jpg` in the artist's folder, or chosen in the web app; an album's cover is chosen there too. | [COVER-ART](design/COVER-ART.md) |
| G-336 | done | M5 | E | A file moved from one library directory to another is recognised. | [FINGERPRINTS](design/FINGERPRINTS.md) |
| G-337 | done | M12 | F | One table says how the apps answer each API operation without the server, and a test compares it with the code. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-338 | done | M4 | D | The web app has its own player in the browser. | [WEB](design/WEB.md) |
| G-339 | done | M4 | D | The browser shows lists, lyrics and times by the same rules as the other clients. | [WEB](design/WEB.md) |
| G-344 | done | M4 | D | The player shows a waveform of the song. | [STYLE](design/STYLE.md) |
| G-360 | done | M4 | B | A scan reads the tags of each file once. | [PERF](design/PERF.md) |
| G-361 | done | M8 | B | The loudness of streams is levelled from their second play on. | [DISCOVERY](design/DISCOVERY.md) |
| G-363 | done | M4 | B | A song whose file is gone stays a song and can play from a provider. | [DISCOVERY](design/DISCOVERY.md) |
| G-366 | done | M8 | B | Albums and artists open in full, including what is not in the library. | [DISCOVERY](design/DISCOVERY.md) |
| G-369 | done | M8 | B | Every row that names a song, owned or streamed, refers to the same catalogue entry. | [DISCOVERY](design/DISCOVERY.md) |
| G-370 | done | M8 | B | An uncertain match is kept with its alternatives. | [DISCOVERY](design/DISCOVERY.md) |
| G-371 | done | M6 | C | The web app has a page of loved songs. | [WEB](design/WEB.md) |
| G-373 | done | M8 | B | An album or artist that is not in the library has a page with the same actions as one that is. | [WEB](design/WEB.md) |
| G-374 | done | M8 | C | Search lists the songs of the library and of the providers together. | [WEB](design/WEB.md) |
| G-376 | done | M8 | B | What is playing now links to its song, album and artist. | [WEB](design/WEB.md) |
| G-379 | done | M1 | A | The terminal app's sign-in through an identity provider also brings the user's groups. | [AUTH](design/AUTH.md) |
| G-380 | done | M6 | D | A phone can control other devices and take playback back. | [CONNECT](design/CONNECT.md) |
| G-382 | done | M5 | E | A stream filed alone is no longer asked about beside an album of its name, unless it is about as long as a song there. Two whole albums of one artist and name without a song in common stay a question, as nothing tells which it is. | [IDENTITY](design/IDENTITY.md) |
| G-383 | done | M3 | B | Dead connections are noticed, and a transfer to a device that does not start is reported. | [CONNECT](design/CONNECT.md) |
| G-386 | done | M6 | C | Discover names the services that did not answer in one line. | [WEB](design/WEB.md) |
| G-388 | done | M8 | C | The pictures of suggested artists and albums are fetched ahead. | [COVER-ART](design/COVER-ART.md) |
| G-390 | done | M6 | D | A listen names the device it was played on. | [WEB](design/WEB.md) |
| G-391 | done | M6 | D | A listen says whether it was skipped and how much of it was heard. | [WEB](design/WEB.md) |
| G-392 | done | M6 | D | Albums, the history, loved songs, device music and downloads have their own sort orders. | [WEB](design/WEB.md) |
| G-393 | done | M6 | D | Songs can be sorted by plays and by rating. | [WEB](design/WEB.md) |
| G-394 | done | M6 | D | The large library lists can be sorted by year, length, plays and rating. | [WEB](design/WEB.md) |
| G-395 | done | M6 | D | An album page keeps the chosen order when it includes songs that are not in the library. | [WEB](design/WEB.md) |
| G-396 | done | M6 | D | Rows show that a song has both a file and a stream, and which service has it. | [WEB](design/WEB.md) |
| G-397 | done | M6 | D | The web app's phone layout supports swipe gestures. | [WEB](design/WEB.md) |
| G-398 | done | M6 | D | The phone layout has the device picker and shows where music is playing. | [WEB](design/WEB.md) |
| G-399 | done | M6 | D | The history can be sorted as a whole. | [WEB](design/WEB.md) |
| G-400 | done | M12 | F | The Flatpak package of the desktop app is built with every release. | [APP](design/APP.md) |
| G-401 | done | M12 | F | The desktop app supports MPRIS and the media keys. | [APP](design/APP.md) |
| G-406 | done | M4 | E | An album without a cover gives no cover address, so apps do not ask for one that is not there; outside pictures stand in when their source is on. | [COVER-ART](design/COVER-ART.md) |
| G-407 | done | M4 | E | A picture embedded in a file that changed is found with the file's next scan, like its tags: at once while folders are watched, and after chorus's own changes. | [COVER-ART](design/COVER-ART.md) |
| G-387 | done | M8 | B | Suggestions don't use the catalogue's audio features, on purpose: measured on 250 listeners, they hardly say which of an artist's songs somebody plays. | [TASTE-MODEL](design/TASTE-MODEL.md) |
| G-408 | done | M8 | B | A stuck extractor process is replaced, and unreadable log output or titles do no harm. | [DISCOVERY](design/DISCOVERY.md) |
| G-410 | done | M4 | E | A scan of an empty library directory, such as an unmounted disk, does not mark its files as missing. | [API-CURATION](design/API-CURATION.md) |
| G-411 | done | M6 | D | The web app shows which service a copy came from. | [IDENTITY](design/IDENTITY.md) |
| G-412 | done | M4 | E | The service is not guessed, by design, for files another program downloaded into a folder that names none: their tags seldom say it. It can be set by hand. | [IDENTITY](design/IDENTITY.md) |
| G-413 | done | M5 | E | The service a copy came from can be corrected. | [STORE](design/STORE.md) |
| G-421 | done | M4 | D | The players show the progress and the failures of a loading stream. | [DISCOVERY](design/DISCOVERY.md) |
| G-422 | done | M8 | B | All albums of an artist can be downloaded in one step. | [DISCOVERY](design/DISCOVERY.md) |
| G-423 | done | M4 | E | The file names of downloads include the disc number for every disc of an album. | [DISCOVERY](design/DISCOVERY.md) |
| G-430 | done | M4 | E | A file that is still being copied is not scanned until it is complete. | [API-CURATION](design/API-CURATION.md) |
| G-431 | done | M4 | E | A disk mounted inside a library directory is noticed. | [API-CURATION](design/API-CURATION.md) |
| G-440 | done | M4 | E | A picture that could not be fetched for a moment is not remembered as missing. | [COVER-ART](design/COVER-ART.md) |
| G-441 | done | M4 | E | A rejected review question can be undone. | [API-CURATION](design/API-CURATION.md) |
| G-443 | done | M4 | E | Columns and a table that nothing ever wrote are gone from the schema (`crates/chorus-store/migrations/0064_unused_columns.sql`). | [STORE](design/STORE.md) |
| G-444 | done | M6 | D | The browser's player skips the segments of a video that are not music. | [DISCOVERY](design/DISCOVERY.md) |
| G-445 | done | M4 | E | The artist of an album can be changed. | [MANUAL-EDITS](design/MANUAL-EDITS.md) |
| G-446 | done | M6 | D | The artist page shows popular songs, the discography and related artists. | [WEB](design/WEB.md) |
| G-447 | done | M4 | E | Discogs can be used as a metadata source. | [SERVICES](design/SERVICES.md) |
| G-451 | done | M1 | A | The search index is rebuilt less often while the library is changing. | [SEARCH](design/SEARCH.md) |
| G-452 | done | M6 | D | The web app's pages are tested in a real browser. | [WEB](design/WEB.md) |
| G-453 | done | M1 | A | The code of the apps is included in the code-quality measurements. | [DEBT](reports/DEBT.md) |
| G-454 | done | M1 | A | A sync fetches many changed pages in one request. | [SYNC](design/SYNC.md) |
| G-455 | done | M1 | A | A dead event connection and a server upgrade are noticed by the web app. | [SYNC](design/SYNC.md) |
| G-456 | done | M1 | A | Background jobs run in one runtime, with their state and controls on the Server page. | [SERVER-PAGE](design/SERVER-PAGE.md) |
| G-457 | done | M2 | A | A scrobble service that asks to wait is left alone for as long as it says. | [SCROBBLES](design/SCROBBLES.md) |
| G-458 | done | M1 | A | Skipping quickly through songs loads only the last one, and playback stops after several songs that fail. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-459 | done | M14 | F | Finamp and other Jellyfin apps can play from chorus. | [JELLYFIN](design/JELLYFIN.md) |
| G-460 | done | M14 | F | HLS streams of the Jellyfin API come in short pieces, so jumping in a converted song need not wait for the whole. | [JELLYFIN](design/JELLYFIN.md) |
| G-462 | done | M14 | F | Jellyfin apps can find the server on the local network (`--jellyfin-discovery`). | [JELLYFIN](design/JELLYFIN.md) |
| G-470 | done | M1 | A | All loved songs are kept offline, however many there are. | [MIRROR](design/MIRROR.md) |
| G-471 | done | M1 | A | A playlist created offline can be deleted before it reaches the server. | [MIRROR](design/MIRROR.md) |
| G-472 | done | M1 | A | A server that moves to another address keeps its clients' offline data. | [MIRROR](design/MIRROR.md) |
| G-473 | done | M1 | A | A change that the server keeps failing on does not block the changes after it. | [MIRROR](design/MIRROR.md) |
| G-474 | done | M1 | A | A remote seek that arrives late does not affect the next song. | [CONNECT](design/CONNECT.md) |
| G-475 | done | M1 | A | Plays from a device whose clock is wrong are corrected instead of refused. | [CLIENT-CORE](design/CLIENT-CORE.md) |
| G-477 | done | M1 | A | Replaced queues can be opened again, from the queue's menu. | [CONNECT](design/CONNECT.md) |
| G-478 | done | M5 | A | A device's offline copy is compared with the server once a day, and what differs is fetched again. | [MIRROR](design/MIRROR.md) |
| G-197 | done | M5 | E | `chorusd tags` shows, previews, writes and takes back the tags of files from the server's shell. | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-479 | done | M8 | E | Two uploads with the same artist and title but very different lengths are kept apart. | [IDENTITY](design/IDENTITY.md) |
| G-480 | done | M8 | E | A file belongs to a recording, so a single and its album share one file. | [IDENTITY](design/IDENTITY.md) |
| G-481 | done | M8 | B | A streamed song is fetched once however many ask for it, outlasts a short failure of the service's file server, and is transcoded from the server's own fetch. | [DISCOVERY](design/DISCOVERY.md) |
| G-482 | done | M9 | B | Every play keeps where it came from (by hand, list, shuffle, radio, suggestion), and `chorusd play-origins` tells how those went. | [SCROBBLES](design/SCROBBLES.md) |
| G-042 | done | M1 | F | Entries of people's own journals (loves, stars, ratings, exclusions) that can no longer be undone are dropped after a year. | [STORE](design/STORE.md) |
| G-368 | done | M6 | C | Artists, albums, songs and composers in other scripts are sorted by their Latin form: a given sort name or romanised name, else a reading, on the server and in the clients' own lists alike. | [METADATA](design/METADATA.md) |
| G-302 | done | M4 | E | What the sources said is estimated at half a gigabyte for 100,000 songs, about 5.5 KB a song, with everything identified; `docs/scripts/claim-weight.py` works it out from the schema or measures a real database. | [METADATA](design/METADATA.md) |
| G-342 | done | M4 | D | The web app has a layout for wide screens and one for phones; every page, menu and dialog was looked at 390 px wide. | [STYLE](design/STYLE.md) |
| G-224 | done | M3 | C | "Shuffle everything" plays every song of the library once before any comes again, also with more than 10,000 songs. | [SHUFFLE](design/SHUFFLE.md) |
| G-190 | done | M5 | E | Tags and covers are written to files with an APE tag too: Monkey's Audio, WavPack and Musepack (`crates/chorus-services/src/library_files/ape.rs`). | [TAGS-AND-RENAMER](design/TAGS-AND-RENAMER.md) |
| G-015 | done | M3 | C | The queue is shuffled by several algorithms, on the server and in the apps, with and without a connection. | [SHUFFLE](design/SHUFFLE.md) |
| G-152 | done | M3 | C | A shuffle made offline knows whose the songs are, what was said of them, and what was heard and skipped (`GET /api/listens/counts`, asked twice a day). | [SHUFFLE](design/SHUFFLE.md) |
| G-483 | done | M5 | E | An audio CD put into a drive of the server is copied into the library by itself: checked against other people's copies, named by MusicBrainz, and shown on the Server page. | [DISCOVERY](design/DISCOVERY.md) |
| G-113 | done | M3 | C | The queue keeps songs added by the user apart from the playing album or playlist; every client says what the rest comes from ("Next from Morning"), the browser too. | [CONNECT](design/CONNECT.md) |

## Totals

<!-- gaps:status:begin (generated by docs/scripts/gaps.py --write) -->

| Area | done | partial | missing | total |
|---|---:|---:|---:|---:|
| A: foundation | 66 | 6 | 0 | 72 |
| B: discovery and streaming | 52 | 9 | 2 | 63 |
| C: terminal app and shared client | 60 | 6 | 3 | 69 |
| D: web app | 51 | 1 | 1 | 53 |
| E: library quality | 53 | 6 | 4 | 63 |
| F: later | 24 | 12 | 17 | 53 |
| **all** | 306 | 40 | 27 | 373 |

| Milestone | done | partial | missing | total |
|---|---:|---:|---:|---:|
| M1 | 47 | 6 | 2 | 55 |
| M2 | 23 | 1 | 1 | 25 |
| M3 | 53 | 6 | 2 | 61 |
| M4 | 40 | 4 | 2 | 46 |
| M5 | 19 | 1 | 2 | 22 |
| M6 | 46 | 1 | 1 | 48 |
| M7 | 0 | 0 | 1 | 1 |
| M8 | 49 | 10 | 2 | 61 |
| M9 | 6 | 1 | 1 | 8 |
| M10 | 2 | 0 | 0 | 2 |
| M11 | 1 | 3 | 0 | 4 |
| M12 | 5 | 2 | 5 | 12 |
| M14 | 7 | 2 | 4 | 13 |
| none (cross-cutting) | 8 | 3 | 4 | 15 |

<!-- gaps:status:end -->
