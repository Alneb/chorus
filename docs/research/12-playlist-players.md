# 12. Playlist files in Spotify and other players

The question (decisions_owner.md, "A5 playlists: imports and players"): the owner will import the old playlists, delete the originals, and use only chorus' generated files. They asked: "make sure Spotify recognizes the playlists and they play the local files, as well as other players".

This file answers three things:

1. What Spotify can do with playlist files and local files, as of December 2026.
2. How other players read what chorus writes.
3. What chorus should change, and how the owner can test it by hand.

Research date: 2026-12-09. Most forum pages show no post dates. Where a date is missing, it says so. "Unverified" means no primary source confirmed the claim.

## What chorus writes today

Read from `crates/chorus-services/src/playlist_files/{m3u8,xspf,sync}.rs`.

- There are two files per playlist: `Playlists/<owner>/<folders>/<name>.m3u8` and `.xspf`, in the library root.
- Locations are relative to the playlist file: `"../".repeat(depth)` + the library path. For example, `Playlists/owner/Night bus.m3u8` points at `../../Sync/Artist/Album/01 x.opus`.
- The file a location points to is the recording's best copy. `Sync/` copies win, then the highest bitrate (`chorus-store/src/playlist_mirror.rs`). So a recording that has no `Sync/` copy points into `ORIGINALS/`, `SORT/` or `Discover/`. Those trees are not on the phones.
- **M3U8**: UTF-8, no BOM, LF line endings. It starts with `#EXTM3U` and `#PLAYLIST:<title>`. Each entry is written like this:

  ```text
  #EXTINF:<secs>,Artist - Title
  #EXTALB:<album>
  #EXTCHORUS:entry=…;recording=…;mbid=…;isrc=…
  ../../Sync/Artist/Album/01 x.opus
  ```

  An entry with nothing to play still gets `#EXTINF` and `#EXTALB`. Its `#EXTCHORUS` line ends in `;nolocation`, and it has no path line.
- **XSPF**: the `<location>` is a percent-encoded relative URI with no scheme (`../../Sync/Artist%20Name/…`). Each track also carries `<identifier>` (the MusicBrainz recording URL), `<title>`, `<creator>`, `<album>`, `<duration>`, and `<meta rel="https://chorus.invalid/ns/…">`.
- An unmatched entry keeps the `location` hint it was imported with. For an imported M3U, that string was relative to the *old* playlist file, not the new one. **Check this:** the import may already re-base it; I did not trace that path.

## 1. Spotify

### Short answer

**Spotify cannot be made to read chorus' playlist files, and it cannot play this library's local files.** Both halves fail independently:

1. No Spotify client imports a playlist file (M3U, M3U8, XSPF or any other), and the Web API cannot put a local file into a playlist.
2. Spotify's local-files feature does not play Opus or Ogg Vorbis. The library is mostly Opus and Vorbis.

What *is* possible: chorus can create a Spotify playlist of the **matching Spotify catalogue tracks**, through the Web API. Spotify would then stream its own copies, not the local files.

### Evidence

| Claim | Source | Date |
|---|---|---|
| "You can't import m3u local files into Spotify and the app can't automatically sort them into playlists." (Spotify community reply) | https://community.spotify.com/t5/Your-Library/Easily-crate-playlist-with-local-files-or-import-m3u/td-p/5435274 | No date shown; the thread id puts it around 2022 (inferred) |
| The official Local Files help page covers only showing and playing files on desktop, Android and iOS. It names no formats and has no playlist-file import. | https://support.spotify.com/us/article/local-files/ | Checked 2026-12-09 |
| Web API: "You can't add local files" (Add Items to Playlist). A `spotify:local:` URI returns `400` on every URI endpoint. Local files are only *read* back with `is_local: true`. They can be removed by position and reordered, but never added. | https://developer.spotify.com/documentation/web-api/concepts/playlists | Checked 2026-12-09 |
| ".opus files are not officially supported by Spotify at this time." (moderator) | https://community.spotify.com/t5/Desktop-Windows/Play-OPUS-files-on-desktop-app/td-p/6583483 | No date shown |
| Local FLAC was marked "Implemented" on 2022-07-19, with no platforms named. Users say Linux still ignores `.flac`. | https://community.spotify.com/t5/Implemented-Ideas/Music-Local-FLAC-Playback/idc-p/6892818/highlight/true | 2022-07-19 |
| A user who reverse-engineered the Linux client says it only scans `.mp3`, `.m4a` and `.mp4`. Reports from 2024–2025 say Linux still has no local FLAC (client 1.2.63, Fedora 42). | https://community.spotify.com/t5/Desktop-Linux/Local-flac-files-do-not-appear-in-my-library-on-Linux/m-p/6935016/highlight/true | 2024–2025 posts (unofficial) |
| Ogg Vorbis: there is no official statement. Users report `.ogg` never appears as a local file. | https://community.spotify.com/t5/Desktop-Windows/Local-files-don-t-appear-on-my-desktop-app/m-p/5081447 | No date shown (unverified) |
| Drag and drop of local files into playlists "is not supported in the new version" (staff, years old). A newer "Live Idea" asks for it back on Mac. | https://community.spotify.com/forum/en/discussion/7090217/drag-and-drop-local-files-into-a-playlist | No date shown |
| Android: the "Show audio files from this device" toggle adds a Local Files list. Files must be longer than 20 s. Spotify reads no playlist files. | https://community.spotify.com/t5/Android/Local-files-for-Android/td-p/5303232 | No date shown |
| iOS: files go into a `Spotify` folder in the Files app, then show under Local Files. No formats are listed. | https://community.spotify.com/t5/iOS-iPhone-iPad/iOS-Local-Files-Easier-import-with-the-Files-app/m-p/5913969/highlight/true | 2024–2025 (inferred) |
| "Import your music" launched in November 2025. It is powered by TuneMyMusic, mobile only, and imports *from other streaming services* (Apple Music, YouTube Music, Tidal and others), not from files. | https://techcrunch.com/2025/11/20/spotifys-latest-feature-lets-you-transfer-playlists-from-other-services/ · https://www.macrumors.com/2025/11/27/spotify-transfer-playlists-tool-other-services/ | 2025-11-20 and 2025-11-27 |
| Web API Development Mode changed in February 2026: the app owner needs Premium, there is one dev client per developer, and at most 5 users. Endpoints moved to `POST /me/playlists` and `POST /playlists/{id}/items`. Search's `limit` dropped to 10 at most. | https://developer.spotify.com/blog/2026-02-06-update-on-developer-access-and-platform-security · https://developer.spotify.com/documentation/web-api/tutorials/february-2026-migration-guide | 2026-02-06; applied to existing apps from 2026-03-09 |

How a local file sits in a Spotify playlist: it is a `spotify:local:{artist}:{album}:{title}:{seconds}` URI. It points at tags and a duration, not at a path (librespot `spotify_uri.rs`, https://docs.rs/crate/librespot-core/0.8.0/source/src/spotify_uri.rs, MIT). A device plays it when it has a local file with matching tags. The only way to create such an entry is by hand: add a source folder in desktop Settings → Local Files, then right-click → Add to playlist.

### Prior art (open source)

| Project | Licence | What it does | Local files? |
|---|---|---|---|
| tospotify (radujica), https://github.com/radujica/tospotify | GPL-3.0 | Creates or updates a Spotify playlist from an extended UTF-8 M3U/M3U8. It searches the catalogue for each entry. Last release 0.3.4, 2024-03-29. | No: catalogue matches only |
| mpratt/m3u-to-spotify | Unverified | Reads ID3 tags of the MP3s in an M3U and searches Spotify | No. MP3 only. |
| clamm/stooge, futuresharks/spotify-m3u-import | Unverified | Same idea; spotify-m3u-import was last pushed in 2016 | No |
| ListenBrainz playlist export: `POST /1/playlist/{mbid}/export/spotify`, https://listenbrainz.readthedocs.io/en/latest/users/api/playlist.html | GPL-2.0-or-later (server) | Exports an LB playlist to the user's linked Spotify account. It maps MBIDs through its Spotify metadata index. | No. It silently drops about 20–22 % of tracks (forum analysis, 2026-04-12: https://community.metabrainz.org/t/improving-spotify-export-coverage-via-musicbrainz-url-relationships/814649). |
| rspotify, https://github.com/ramsayleung/rspotify | MIT | Rust Web API client. Issue #550 tracks the February 2026 changes. | n/a (a library) |
| Soundiiz, TuneMyMusic, PlaylistGo | Proprietary services | Upload an M3U and match it against the catalogue | No |

Nobody can make Spotify playlists of local files from an M3U. The API forbids it, so every tool above matches against the catalogue instead.

### What chorus can do for Spotify

| Option | Plays what | Cost | Verdict |
|---|---|---|---|
| A. Write files where Spotify looks | Nothing: Spotify reads no playlist files | — | Impossible |
| B. Transcode MP3/M4A copies into a Spotify source folder, then build each playlist by hand in desktop | Local copies (by tags) | A second lossy tree, plus manual work for every playlist and every change | Possible, but it defeats "chorus' files are the truth". Not recommended. |
| C. `chorusd playlist push spotify`: create or update a Spotify playlist from catalogue matches through the Web API | Spotify's streamed copies | The owner registers a Development Mode app (Premium needed since February 2026) and does OAuth once. Matching goes ISRC first (`isrc:` search), then artist + title + duration. Misses are reported, never silently dropped. | **Recommended**, as a one-way export, if the owner wants Spotify at all |
| D. Push the playlist to ListenBrainz (chorus has MBIDs), then use LB's "Export to Spotify" | Spotify's streamed copies | No Spotify app of our own. Loses about 20 % silently. | A zero-code stopgap |

Option C belongs with the external-services work, not A5. It never touches the local files; Spotify stays a mirror.

**Ask the owner:** do they really need Spotify, or is it the habit of "the app on my phone"? If the goal is "my playlists on my phone with my files", Android players that read M3U8 meet it today, Spotify does not, and option C only gives Spotify's own copies.

## 2. Other players

Sources: parser source code (master branches, read 2026-12-09), official docs and forums, as listed under the tables. Licences are in brackets.

### Desktop and servers

| Player | M3U8 encoding / BOM | `../` paths | `#EXTINF`, unknown `#`, `#PLAYLIST` | XSPF with relative %-encoded URIs | Rewrites the file? |
|---|---|---|---|---|---|
| VLC (LGPL-2.1+) | `.m3u8` or BOM: strict UTF-8. Otherwise UTF-8 if valid, else Latin-1. BOM skipped. | Yes | Uses duration and "Artist - Title". Ignores unknown lines. **`#PLAYLIST` sets the name.** | Yes, resolved against the playlist URL | No |
| foobar2000 (proprietary) | Writes `.m3u8` *with* a BOM. Forum reports say it needs the BOM for non-ASCII paths (unverified for v2). `.m3u` is read as ANSI. | Yes (unverified) | Unverified | Only with foo_xspf_1 (BSD-3, last push 2023-05-03) | No (export only) |
| MusicBee (proprietary) | Unverified | Reads them. "Use relative paths" is off by default. | Unverified | No evidence of support | **Yes**, if its library playlist format is M3U: rewrites with absolute paths (forum, unverified) |
| Strawberry (GPL-3) | Detects UTF-8. Saves `.m3u` as Latin-1. | Yes | Reads `#EXTINF` only if line 1 is `#EXTM3U`. Ignores unknown lines and `#PLAYLIST`. | Yes: decodes and resolves against the folder | Export only. Its "Automatic" path mode writes **absolute** paths when the relative one starts with `../`. |
| Clementine (GPL-3) | Auto-detects | Yes | As Strawberry | Yes | Export only |
| Rhythmbox / totem-pl-parser (LGPL-2+) | UTF-8 if valid, else Latin-1. **A BOM corrupts line 1.** | Yes | Takes only the title after the comma. Skips unknown lines. **Keeps the *first* of two `#EXTINF` lines** (see below). | Yes, `totem_pl_parser_resolve_uri` | Imports into its own store (unverified) |
| mpv (GPL-2+/LGPL-2.1+) | Skips BOM, guesses charset | Yes | Takes the title after the comma | **No** | No |
| Navidrome (GPL-3) | `.m3u` and `.m3u8` treated alike. Strips BOM, no Latin-1 fallback. | Yes. The target must be inside a library, or the entry is dropped with a warning. | **Ignores `#EXTINF`.** `#PLAYLIST` is the name on first import. | **No** (`.m3u`, `.m3u8`, `.nsp` only) | Never. Imports are read-only in Navidrome. |
| Jellyfin (GPL-2) + PlaylistsNET (MIT, unverified) | Charset detection | Yes. NFC, then NFD retry. | Paths only. The name is the file name. | **No** (m3u, m3u8, pls, wpl, zpl) | **Yes.** Any add, remove, move, rename or share rewrites the `.m3u8` (`PlaylistManager.SavePlaylistFile`). It drops `#PLAYLIST`, `#EXTCHORUS` and fileless entries. |

Opus and Ogg Vorbis play in all of them (through libav, GStreamer or ffmpeg; foobar2000 natively since 1.1.14).

Sources: VLC `modules/demux/playlist/{m3u,xspf}.c` (github.com/videolan/vlc); Strawberry `src/playlistparsers/{m3u,xspf}parser.cpp`; Clementine `src/playlistparsers/m3uparser.cpp`; totem-pl-parser `plparse/totem-pl-parser-lines.c`, `-xspf.c`; mpv `demux/demux_playlist.c`; Navidrome `core/playlists/parse_m3u.go`, `scanner/phase_4_playlists.go`, https://navidrome.org/docs/usage/configuration/options/; Jellyfin `Emby.Server.Implementations/Playlists/PlaylistManager.cs`, `MediaBrowser.Providers/Playlists/PlaylistItemsProvider.cs`; PlaylistsNET `M3uContent.cs`; foobar2000 BOM threads https://hydrogenaudio.org/index.php/topic,127239.0.html (2025-01) and https://hydrogenaudio.org/index.php/topic,93905.0.html (2012–2023); foo_xspf_1 https://github.com/Chocobo1/foo_xspf_1; MusicBee forum topics 3935, 28606 and 22167 (getmusicbee.com, refused automated fetches, so unverified).

### Android

| Player | Formats | Import | `../` and matching | Writes back | Opus/Ogg |
|---|---|---|---|---|---|
| MediaStore / MediaProvider, Android 11+ (Apache-2.0) | m3u, **m3u8**, pls, wpl, **xspf** | Auto-scans every external volume (not internal) | Resolves against the playlist's folder, then canonicalises (`../` works). Exact `_data` match, then falls back to a **unique** file name. | Rewrites the file as `#EXTM3U` + bare relative paths when an app edits it through MediaStore | Yes (Opus from Android 5) |
| Poweramp (proprietary) | m3u/m3u8 | Auto-scans scanned folders (forum) | Matches by file name + first parent folder only (forum, unverified) | **Yes, immediately.** Relative vs absolute on save is disputed. Our comment lines are likely dropped (unverified). | Yes (unverified) |
| Musicolet (proprietary) | M3U; no XSPF (2021 report) | Manual import (unverified) | Old report: no relative paths (unverified) | Unknown | Likely (unverified) |
| Symfonium (proprietary) | M3U, PLS; "will enable m3u8 too" (2023-10-17) | Auto in "By folders / SD card" mode; manual from the file browser. In "Android" mode it uses MediaStore. | Relative to the playlist; SAF mode: "only relative paths are supported for now". Loose matching by default, with a strict option. | **Read-only**: edit the file, then re-sync | Yes (unverified) |
| Tempo / Tempus (GPL-3.0), Substreamer (proprietary) | None: playlists come from the Subsonic server API | — | — | Edits go to the server | Through ExoPlayer, or the server transcodes |
| Spotify Android | No playlist files | — | — | — | `.opus` not supported |

MediaStore details (AOSP `main`):

- `MimeUtils.isPlaylistMimeType` decides what is a playlist. `frameworks/base/mime/java-res/android.mime.types` maps `m3u m3u8` to `audio/x-mpegurl`, so `.m3u8` counts as a playlist.
- `M3uPlaylistPersister.read` skips every `#` line, reads UTF-8 with no BOM handling, and handles CRLF.
- **`XspfPlaylistPersister` takes `<location>` as-is, with no percent-decoding.** So chorus' encoded XSPF entries match nothing on Android.
- `MediaStore.Audio.Playlists` is deprecated since API 31. Google says "M3U files can be used as an alternative".
- Source files: https://android.googlesource.com/platform/packages/providers/MediaProvider/+/refs/heads/main/src/com/android/providers/media/util/MimeUtils.java, `…/playlist/*PlaylistPersister.java`, `…/MediaProvider.java` (`resolvePlaylistMembersInternal`); https://developer.android.com/reference/android/provider/MediaStore.Audio.Playlists
- Player sources: Poweramp forum threads 27830, 21412 and 29868, and kb r47 (forum.powerampapp.com, which refused automated fetches, so snippets only); Symfonium https://docs.symfonium.app/wiki/providers/import-sync-media-providers-playlists/, https://support.symfonium.app/t/m3u-playlist-import-how-to/2605, https://support.symfonium.app/t/m3u-playlist-in-saf-mode-relative-path/2718; Musicolet https://github.com/Taiko2k/Tauon/discussions/639 (2021-12); Tempus https://github.com/eddyizm/tempus.

### Gotchas, collected

| Gotcha | Who | What to do |
|---|---|---|
| A fileless `#EXTINF` followed by another `#EXTINF` and then a path | totem-pl-parser (Rhythmbox) keeps the **first** one, so the missing entry's title lands on the next real file. Strawberry and Clementine carry some fields over. | Write no `#EXTINF` for entries without a location |
| BOM | totem breaks on one. foobar2000 may need one for non-ASCII (unverified). Everyone else copes either way. | Keep no BOM. Offer a per-output BOM switch only if the owner uses foobar2000. |
| `.m3u` vs `.m3u8` | Strawberry saves `.m3u` as Latin-1. foobar2000 reads `.m3u` as ANSI. Symfonium file mode listed only `.m3u` in 2023. | Keep `.m3u8`. Test Symfonium before adding a `.m3u` twin. |
| CRLF | Every parser read tolerates it | Keep LF |
| `%`, `#`, `?` in file names | VLC's source warns these "may be misread" in M3U paths | FAT-safe names already drop `?`. Check whether `#` and `%` should also go in `SafeName` (unverified risk). |
| XSPF reach | Only VLC, Strawberry, Clementine, Rhythmbox (foobar2000 with a component). Not Navidrome, Jellyfin, mpv, or most Android players. MediaStore reads it but does not decode it. | M3U8 is the format that matters. Keep XSPF out of folders that phones scan. |
| Two formats side by side on a phone | MediaStore imports both `.m3u8` and `.xspf`, so apps would show each playlist twice (inferred from the persister list) | Per-device output: M3U8 only |
| Paths into `ORIGINALS/`, `SORT/`, `Discover/` | Not present on phones or in `~/Music` | Per-device output: make those entries fileless |
| Layout | `../../Sync/…` resolves only where the library root is mirrored. On the phone and in `~/Music`, `Sync/` *is* the root, so no player there can resolve the library-root files. | Add a copy whose paths are relative to `Sync/` (below) |
| Case | MediaStore's exact match is case-sensitive, with only a unique-name fallback. Navidrome and Jellyfin retry case and normalisation variants. | Write the exact on-disk names (chorus does) |
| Players that rewrite our files | Jellyfin (always), MusicBee (M3U mode), Poweramp (on edit), MediaStore (on API edit). They drop `#EXTCHORUS`. | The two-way sync must expect this: entries come back without ids and re-match by path. Better: make device copies one-way (below). |
| Path depth and length | No depth limit found in any reader. FAT has a path-length limit. | chorus' UTF-16 budget in `LibPath::build` already covers it |

## 3. Recommendations

### Changes to the existing files (`Playlists/<owner>/…`)

1. **Fileless entries: drop `#EXTINF` and `#EXTALB`.** Keep the hints in the `#EXTCHORUS:` line instead, for example `…;nolocation;title=…;artist=…;album=…;dur=…`, with `;` and `=` escaped. The reader then still restores them. This fixes the totem mis-attachment and any similar parser.
2. **Unmatched entries with an imported location:** write the location only if it was re-based to the new file and the file exists. Otherwise write the entry as fileless. A stale `../Tracks/…` line from the old file is worse than none.
3. Keep: UTF-8, no BOM, LF, `#EXTM3U`, `#PLAYLIST` (VLC and Navidrome use it), `Artist - Title` in `#EXTINF`, and the `.m3u8` extension.
4. XSPF: keep it as is (percent-encoded is correct per RFC 3986 and works in the desktop players that read XSPF). Do not "fix" it for Android; leave XSPF out of the phone copy instead.

### A new per-device output: `Sync/Playlists/`

The phones and the laptop's `~/Music` hold only the *contents* of `Sync/`. So the library-root playlists cannot resolve there. Add a one-way, M3U8-only copy inside the synced tree:

- **Where:** `Sync/Playlists/<name>.m3u8`. It is flat: a folder path becomes part of the name, like `Moods - Late.m3u8`, so a player's playlist list stays a single list. If the owner wants it, add an owner prefix for other users.
- **Paths:** relative to the copy, `../Artist/Album/01 x.opus`.
  - MediaStore canonicalises `../`.
  - Poweramp matches on folder + name.
  - Symfonium wants relative paths.
  - VLC, Strawberry and Rhythmbox on `~/Music/Playlists/` resolve `../` too.
  - Navidrome would also import these if it scans `Sync/`. Set its `PlaylistsPath` so that each playlist is imported only once.
- **Contents:** only entries whose best copy is under `Sync/` get a path line. All others are fileless (rule 1 above).
- **Format:** M3U8 only. This avoids duplicate playlists in MediaStore, and XSPF is not decoded there anyway.
- **Direction: one-way (chorus → device).** chorus overwrites the copy on every change and never reads it back. Poweramp, MediaStore and Jellyfin edits would otherwise come back with absolute paths and no ids. Phone edits are lost by design. Say so in the docs.
- **FAT-safe names:** build the file name with `SafeName`, like audio paths, and keep it inside the path budget.
- **Check with the organiser:** `Sync/` is a managed tree. The organiser and the audio scanner must ignore `Sync/Playlists/` (a new `Tree`-like reserved name, or a rule that `.m3u8` is never audio).

This is a new output, not a change to A5's mirror. It needs its own decision. A better name would be an owner-configured list of "device profiles" (root = `Sync/`, format = M3U8, direction = out), so a second profile (for example a `.m3u` twin, or a BOM for foobar2000) is configuration, not code.

### Questions for the owner

1. **Spotify:** is a catalogue copy of each playlist in Spotify (option C, streamed tracks, Premium developer app) worth having? Or was the wish really "my playlists play my files on my phone"? Spotify cannot do the latter for Opus and Ogg at all.
2. **Phone edits:** is one-way acceptable (edits on the phone are overwritten), or should phone edits flow back to chorus? Two-way needs per-player handling of absolute paths and lost ids.
3. **Which players do you actually use** on the phone and on the laptop? The test plan below can then shrink to those.

## Test plan (by hand)

Prepare one test playlist in chorus with:

- (a) a plain ASCII track;
- (b) a track whose path has spaces, accents and an apostrophe (for example `Sigur Rós/…/Svefn-g-englar.opus`);
- (c) an Ogg Vorbis track;
- (d) an entry with no file;
- (e) a track whose only copy is outside `Sync/`.

Run the sync. Then check each player:

| # | Where | Steps | Pass |
|---|---|---|---|
| 1 | Laptop, VLC | Open `Playlists/<owner>/Test.m3u8`, then `Test.xspf`, from the library root | (a)–(c) play. (d) is absent. The title shows `#PLAYLIST`. (b) plays from both files. |
| 2 | Laptop, Strawberry or Rhythmbox (whichever the owner uses) | Load `~/Music/Playlists/Test.m3u8` (the new copy) | (a)–(c) play. In Rhythmbox, check that (d)'s title does **not** appear on the next track. (e) is absent. |
| 3 | Laptop, mpv | `mpv ~/Music/Playlists/Test.m3u8` | Plays (a)–(c) in order |
| 4 | Phone, after the sync tool runs | Open the system Files app and check that `Music/Playlists/Test.m3u8` arrived. Then open Poweramp, Symfonium or Musicolet and rescan. | One "Test" playlist (not two). (a)–(c) play, including the accented name. |
| 5 | Phone | Edit the playlist in the player, then run the chorus sync | The phone file is overwritten by chorus' version (one-way). Nothing breaks in chorus. |
| 6 | Navidrome or Jellyfin, if used | Rescan | The playlist appears once, with (a)–(c). In Jellyfin, do not edit it: Jellyfin rewrites the file. |
| 7 | Spotify desktop | Add `~/Music` as a Local Files source | Expect the Opus and Ogg files **not** to appear. This confirms section 1. |

Record the results (player, version, pass or fail) in the session log. Turn each failure into a regression test fixture in `playlist_files`.

_Updated in session-006 — 2026-12-09 (new)._

## What chorus took (session 006, after the owner's answers)
- **Spotify:** nothing. The owner is leaving Spotify; the word in their request meant **Jellyfin**. A Spotify-CSV → YouTube Music matcher is planned for phase B instead (ROADMAP B).
- **Phone copy (`Sync/Playlists/`):** not built. The owner plans for chorus clients to download their own tracks to each device. Device playlists belong to that offline sync (decisions_owner.md). [G-073]
- **Built:**
  - An entry with no file has no `#EXTINF`/`#EXTALB`. Its text moves into `#EXTCHORUS` (`title=`, `artist=`, `album=`, `ms=`, percent-escaped). This is the Rhythmbox fix.
  - Stored locations no longer depend on the file they came from: library-relative inside the library, absolute outside it, URLs as written. They are re-based for every file written. This fixes the stale locations.
  - **Rewrites by Jellyfin (and MusicBee, Poweramp):** lines without our ids pair by identity, then by the recording they match, so entries keep their ids. When a mirror comes back with none of our ids, entries with nothing to play are kept where they were, because the other player dropped them, not the user. Test: the Jellyfin step in `files_mirror_the_db_and_outside_edits_come_back`.
- **Players to check by hand first** (the owner's): VLC, mpv, foobar2000, Strawberry, Rhythmbox, Tauon, and Jellyfin while it is still running.

_Updated in session-006 — 2026-12-09 (what chorus took)._
_Updated in session-012 — 2026-12-10 (gap registry ids; stale "not built" items corrected)._
