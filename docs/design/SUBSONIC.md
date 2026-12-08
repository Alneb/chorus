# OpenSubsonic adapter (chorus-subsonic), M1 first cut

_Built in session 001 (2026-12-08) after the owner chose "OpenSubsonic first". The library stays **strictly read-only** in M1 (the owner's decision)._

## What works
| Method | Notes |
|---|---|
| `ping`, `getLicense`, `getMusicFolders` | one folder, "Music" |
| `getOpenSubsonicExtensions` | no auth needed (spec). Advertises `apiKeyAuthentication` v1 |
| `getArtists`, `getArtist` | ID3 model. Indexed by letter, ignoring articles (The/El/La/Los/Las/Le/Les/Il/Die); non-letters under `#` |
| `getAlbum`, `getSong`, `getAlbumList2` | album lists: `newest`/`recent`, `alphabeticalByName`, `alphabeticalByArtist`, `random`. Other types return a clear error (they need listens, ratings, genres: M2+) |
| `search3` | FTS5 (see STORE.md §Search): every word must match as a prefix, accents ignored. **An empty query returns everything**, paged, which is how Symfonium syncs |
| `stream`, `download` | the original file, through tower-http `ServeFile` (Range → 206, conditional requests). No transcoding yet: `maxBitRate`/`format` are ignored |
| `getCoverArt` | the album folder's `cover|folder|front.{jpg,jpeg,png,webp}`; `Cache-Control: public, max-age=86400`. `size` is ignored (thumbnails come with the art pipeline) |
| `scrobble` | accepted and answered OK; recorded from M2 |

Unknown methods answer **HTTP 404** with a Subsonic error saying "`<name>` is not implemented by chorus yet".

## Design
- **One route,** `/rest/{method}` (with or without `.view`), dispatching on a `Method` enum. Adding a method means adding a variant and its arm.
- **Ids carry their kind:** `ar-N`, `al-N`, `tr-N`, parsed back into typed `Id<Artist|Release|Track>`.
  An album id given where a song is expected is "not found" (code 70), never a lookup of the wrong table.
- **Payloads are written once** as `Serialize` structs. The XML form is derived generically from the same JSON value (scalars → attributes, objects/arrays → child elements, `value` → text).
  XML is the default when `f` is missing (protocol default). Characters XML forbids (control codes in messy tags) are dropped.
- **Errors** answer HTTP 200 with `status="failed"` and a code (spec): 10 missing parameter, 40 wrong credentials, 42/43/44 OpenSubsonic auth errors, 70 not found, 0 generic.
- **A "song" is a track** (a recording on a release). It plays its best file: the highest bitrate, then the lowest id.
- **Paths:** only paths from the index are served, joined by `LibRoot::join`, so a request can't name a file outside the library.

## Temporary auth (replaced later in M1 by chorus's device tokens + scoped API keys)
- One user. **The password is read from a file** (`--password-file`), never from the command line; an optional API key file.
- Accepted: `apiKey`, `u`+`t`+`s` (md5(password+salt), either hex case), `u`+`p` (clear or `enc:hex`). Exactly one mechanism per request.
- Comparisons are constant-time.
- **Keep `--listen` on loopback/LAN until real auth lands.** MD5 token auth is the protocol's, not a choice.

## Run it
```
printf 'a-password\n' > ~/.config/chorus/subsonic-password   # chmod 600
./target/release/chorusd --db ~/.local/share/chorus/chorus.db serve \
    --root ~/Music --listen 127.0.0.1:4533 \
    --password-file ~/.config/chorus/subsonic-password --scan
```
Point Symfonium or Feishin at `http://<host>:4533`, user `owner`.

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

_Updated in [session-001](../memory/sessions/session-001-2026-12-08.md) — 2026-12-08._
