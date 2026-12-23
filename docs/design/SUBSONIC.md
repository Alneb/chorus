# OpenSubsonic adapter (chorus-subsonic), M1 first cut

_Built in session 001 (2026-12-08) after the owner chose "OpenSubsonic first". The library stays **strictly read-only** in M1 (the owner's decision)._

## What works
| Method | Notes |
|---|---|
| `ping`, `getLicense`, `getMusicFolders` | one virtual folder, "Music", by design (below) |
| `getOpenSubsonicExtensions` | no auth needed (spec). Advertises `apiKeyAuthentication` v1 |
| `getArtists`, `getArtist` | ID3 model. Indexed by letter, ignoring articles (The/El/La/Los/Las/Le/Les/Il/Die); non-letters under `#` |
| `getIndexes`, `getMusicDirectory` | G-243, for clients that browse folders only (DSub, Ultrasonic): the library as folders, artists by letter → an artist's albums → an album's songs, with the ID3 calls' ids; never the disk's directories (below). `lastModified` is the time of the last library change; with `ifModifiedSince` at or after it, no letters are sent |
| `getAlbum`, `getSong`, `getAlbumList2` | album lists: `newest`, `recent` and `frequent` (the last and the most played, G-116), `alphabeticalByName`, `alphabeticalByArtist`, `random` (a new shuffle at `offset` 0; later pages go on with it, for ten minutes), `starred`, `highest` (the albums one rated, the best first), `byGenre`, `byYear`. Another type is a clear error |
| `search3` | FTS5 (see STORE.md §Search): every word must match as a prefix, accents ignored. **An empty query returns everything**, paged, which is how Symfonium syncs |
| `getRandomSongs` | G-246, session 016: `size` (default 10, at most 500) songs picked by the user's shuffler (Settings) over the library, within `fromYear`/`toYear` (bounds leave out undated releases); songs hidden from shuffle never appear, and weighted never picks a hated one. `musicFolderId` changes nothing (one folder). `genre` (any spelling) keeps to its songs; one the library lacks answers none. The native `GET /api/library/random-tracks` is the same service call |
| `getGenres`, `getSongsByGenre` | G-245, session 017: every genre with its counts; a genre's songs (`count` default 10, at most 500; `offset`). Songs and albums carry `genre` and `genres` ([GENRES](GENRES.md)) |
| `getAlbumList`, `search2`, `search` | the older non-ID3 forms (G-244, session 016), answered by the same reads: albums come as directories (`isDir`, `title`, `parent` = the album artist, as on Navidrome); `search2` takes `search3`'s parameters; `search` (1.0) lists songs as `match`, searching `any` or `artist`+`album`+`title` together, paged by `count`/`offset`; `totalHits` is offset plus the page (chorus doesn't count the whole result); `newerThan` is ignored |
| `stream` | the original (`ServeFile`: Range → 206, conditional requests), or an ffmpeg transcode when `maxBitRate`/`format` ask for it (see Transcoding). `timeOffset` supported (extension `transcodeOffset`) |
| `getTranscodeDecision`, `getTranscodeStream` | OpenSubsonic `transcoding` (advertised, v1) [G-251]: the app posts what it can play, chorus says whether the song plays as it is, and otherwise which Opus or MP3 it makes of it, by the app's own order and limits. Where the listener's stream quality asks for a transcode the song never counts as directly playable, since `stream` would not send the original |
| `download` | always the original file |
| `getArtistInfo(2)`, `getAlbumInfo(2)` | G-247, session 017: `biography` or `notes` (ending with the page and licence it came from) and `musicBrainzId`; an album's or song's id names its artist or album. Image URLs in three sizes, signed [G-333]; `similarArtist` names up to `count` (20) near artists the library has, bands and members first [G-181]; `includeNotPresent` changes nothing ([ARTIST-INFO](ARTIST-INFO.md)) |
| `getSimilarSongs(2)`, `getTopSongs` | G-248, 2026-12-22: the mix around an artist, album or song ([SHUFFLE](SHUFFLE.md) §A mix around something), without the song itself; an artist's songs the user played most. `count` default 50, at most 500. An artist the user never played has no top songs: chorus has no charts of its own |
| `getCoverArt` | an artist's id gives their portrait, when one was fetched; else: the embedded front cover of the album's tracks, else another embedded picture, else the folder's `cover|folder|front.{jpg,jpeg,png,webp}`, served from the server's art cache; `size` gives a JPEG thumbnail rounded up to 64/128/256/512/1024 px (never upscaled); `Cache-Control: public, max-age=86400`. See design/COVER-ART.md |
| `scrobble` | `submission=true` (default): a listen of each `id`, at `time` (ms) or one track length before now, linked to the track at once; `submission=false`: "now playing" only. Repeats are deduplicated. See [SCROBBLES.md](SCROBBLES.md) |
| `reportPlayback`, `getNowPlaying` | G-249, 2026-12-22: OpenSubsonic's `playbackReport` (advertised, v1). An app says where it is in its song; chorus makes play events of that and counts the listen itself, as for Jellyfin's apps. With `ignoreScrobble=true` it only sets what is playing. `getNowPlaying` lists the caller's own song and never anybody else's: what one listens to is private in chorus |
| `star`, `unstar` | `id` (songs) = love / clear the love (a hate set elsewhere is kept), `albumId`, `artistId` = stars; repeatable; every id checked first. Needs the `playlists` scope. Loves reach ListenBrainz and Last.fm through the outbox. See [SCROBBLES.md §Likes and deletes](SCROBBLES.md#likes-and-deletes) |
| `getStarred2`, `getStarred` | starred artists, albums, songs (same payload, `starred2` / `starred`) |
| `getLyricsBySongId` | OpenSubsonic `songLyrics` (advertised, v1 and v2: `enhanced=true` adds `kind` and word times): `lyricsList.structuredLyrics[]`, best version first (original before translations, synced before plain, the owner's files before LRCLIB), `lang` `und` when unknown, `line[{start?, value}]`; an instrumental verdict is left out (an empty list says the same). See [LYRICS.md](LYRICS.md) §7 |
| `getLyrics` | classic: `artist` + `title` → the best version of the best-ranked song whose title and artist match (case ignored) as plain text (`value`); no match, an empty `lyrics` |
| `getUser`, `getUsers` | G-250: the caller's own user, with the device's scopes as roles; every user for a device with the `admin` scope (none has it by default). See Users below |
| `startScan`, `getScanStatus` | G-218, session 017: the native API's library scan (one at a time, whoever asks; `startScan` while one runs answers its state). `scanStatus` has `scanning`, `count` (files handled in the running stage; between scans, the files the last one saw) and `lastScan` (also sent by Navidrome and gonic). Needs the `curate` scope, which no Subsonic app has by default: without it, error 50 |
| `getPlayQueue`, `savePlayQueue`, `getPlayQueueByIndex`, `savePlayQueueByIndex` | G-153, session 017: chorus's two-layer queue (context + the person's queue, design/SHUFFLE.md) flattened into one list: the context already played, now, the person's queue, the rest of the context. Saving **the same list** moves only now (a jump) and the position, so apps that save every few seconds to keep the position don't flatten the layers; saving **another list** makes it the context, in the app's order with shuffle off, and empties the person's queue (its songs are in the list); no `id` clears the queue. OpenSubsonic's `indexBasedQueue` (listed in `getOpenSubsonicExtensions`) adds the `ByIndex` forms, whose `currentIndex` tells a song queued twice apart. `changed` is the queue's last edit or position save; `changedBy` is always `chorus` (the server doesn't keep which app saved). **What Subsonic loses:** the layer split, the context's name and source, the shuffle algorithm, seed and un-shuffle, repeat, the history, and entry ids. Needs the `playlists` scope (as the native queue) |
| `starred` field | an ISO date on every song, album and artist listed anywhere, when starred (how Symfonium and Feishin show hearts) |

Unknown methods answer **HTTP 404** with a Subsonic error saying "`<name>` is not implemented by chorus yet".

**Streamed songs and albums** are in searches, among starred things, in `recent` and `frequent`, and on an artist's or
album's own page. The full lists (`getArtists`, `getAlbumList2`, `getRandomSongs`, `search3` without words) hold what is
here. A stream's `suffix` and `contentType` are what its service sends, and its `size` is 0: nobody knows it before it is
fetched. A playlist's `coverArt` changes with the playlist, because apps keep a picture by its id.

## Design
- **One route,** `/rest/{method}` (with or without `.view`), dispatching on a `Method` enum. Adding a method means adding a variant and its arm.
- **Ids carry their kind:** `ar-N`, `al-N`, `tr-N`, parsed back into typed `Id<Artist|Release|Track>`.
  An album id given where a song is expected is "not found" (code 70), never a lookup of the wrong table.
- **Payloads are written once** as `Serialize` structs. The XML form is derived generically from the same JSON value (scalars → attributes, objects/arrays → child elements, `value` → text).
  `f=jsonp` sends the JSON as a call of `callback`, which must be a plain name. XML is the default when `f` is missing (protocol default). Characters XML forbids (control codes in messy tags) are dropped.
- **Errors** answer HTTP 200 with `status="failed"` and a code (spec): 10 missing parameter, 40 wrong credentials, 42/43/44 OpenSubsonic auth errors, 70 not found, 0 generic.
- **A "song" is a track** (a recording on a release). It plays its best file: the highest bitrate, then the lowest id.
- **Paths:** only paths from the index are served, joined by `LibRoot::join`, so a request can't name a file outside the library.

## Transcoding (`chorus-services::transcode`)
- **Not the library rule.** "Never re-encode lossy" guards files written *into the library*. A stream transcode is temporary, lives in chorus's data dir and is never written beside the music.
- **`decide(source codec, source kbps, format, maxBitRate)`:**
  - `raw` → the original;
  - a requested `opus`/`ogg`/`mp3` → the original if it's already that format and within the limit, else a transcode to it;
  - only `maxBitRate` → Opus when the source is lossless or above the limit;
  - unknown formats are ignored (falling back beats failing playback);
  - defaults: Opus 128k, MP3 192k; clamped to 32–320.
- **Cache:**
  - keyed by blake3(path, size, mtime, format, kbps), so an edited file never gets a stale transcode;
  - a live transcode streams to the client *and* into `<key>.part`, renamed into place only when ffmpeg exits successfully, so a cut-off never poisons the cache;
  - cached entries are served with Range;
  - LRU trim to `--transcode-cache-mib` (default 2048) after each new entry; hits refresh the mtime;
  - `timeOffset` streams aren't cached;
  - if the client leaves and nothing is being cached, ffmpeg is stopped.
- **Measured (real library, release, loopback):**
  - live Opus 96k: headers in 1 ms, the 3:07 track done in 2.06 s (~90× real time);
  - the repeat is byte-identical from the cache in 3.7 ms, and Range works on it (206);
  - `format=mp3&timeOffset=60` gives exactly the remaining 127 s;
  - the original first byte in 0.7 ms.
- **Options:** `--transcode-cache` (default `transcode-cache/` next to the DB), `--transcode-cache-mib`, `--ffmpeg`.

## Auth
Device credentials and per-method scopes: see [AUTH.md](AUTH.md). (The first cut's single-password login is gone.)

## Run it
```
DB=~/.local/share/chorus/chorus.db
./target/release/chorusd --db $DB user add owner --admin
./target/release/chorusd --db $DB device add --name "Symfonium on the phone"   # prints API key + app password
./target/release/chorusd --db $DB serve --root ~/Music --listen 0.0.0.0:4533 --scan
```
Point Symfonium or Feishin at `http://<host>:4533`, user `owner`, the device's app password (or its API key).

Players that are web pages (Feishin's web version) may be served from any address: `/rest` and `/jellyfin`
allow it (CORS), since they take a key in the request and never the browser's session. `/api`, `/auth` and
`/1` don't. Checked with Feishin 1.17.0 on 2026-12-22: login, lists, search, playing, seeking, scrobbles.
[G-233]

## Measured on the real library (loopback, release build, 2026-12-08)
- `getArtists`: 454 artists in 32 index letters, **2.3 ms**.
- `search3` with an empty query (the whole library: 825 albums, 454 artists, 2,731 songs): **48–68 ms**.
- `stream` with `Range: bytes=0-1023` → 206 with `content-range: bytes 0-1023/4251381`.
- `getCoverArt` → a 640×640 PNG.
- ~~One search logged as a sqlx slow statement (1.85 s, LIKE stopgap)~~ → **fixed with FTS5** (migration 0002).
  On the real library:
  - `angel` 15 ms, `simon bridge` 4 ms, `lagrima` (finds "Lágrima") 4 ms, `king gizz shang` 2 ms;
  - a single letter `m` 65 ms (1-letter prefixes aren't indexed; add `prefix='1 2 3'` if that matters);
  - the full empty-query sync 85 ms; no slow statements.
- ~~Index letters keep accented capitals separate~~ → fixed: NFD base letter, so "Ángel Stanich" is under A.

## Tests
- Unit: auth (token/salt against an independent `md5sum`, `enc:`, API key, conflicts), XML encoding, ids, the artist index, ISO dates.
- `tests/http.rs`: in-process HTTP over a real store and files.
  Covers ping, a wrong password, the album list, the album page, an empty-query search, a Range stream (206, 100 bytes), cover art, a typed-id mismatch (70), an unknown method (404), and the XML default.


## Users
`createUser`, `updateUser`, `deleteUser` and `changePassword` are not served, by design: managing
people and passwords needs a browser session, never a device's key (AUTH.md), and a Subsonic app only
has such a key. An app's password is derived from its device, so there is no account password an app
could change for itself either. The web app's Server page and `chorusd user` manage people
(chorus disables an account rather than deleting it).

## One music folder, by design (session 010)
`getMusicFolders` answers one folder even with several library directories. Chorus merges a
song's copies across directories (one album can have its FLAC in one and its Opus in another),
and the copy rules pick which copy plays, so a Subsonic folder filter has no clean meaning: it
would split albums the library shows as one. Directories are also storage, not identity (the
files will be reorganised on disk). `musicFolderId` is therefore ignored. Per-user folder access
(a later `user_library_dir` table) is the case that would revisit this: then the folder list
becomes "what this person may see", still one entry per person.
