# The native API (chorus-api), first library routes

_M1, session 001 (2026-12-08). Auth is in [AUTH.md](AUTH.md); playback rules in [SUBSONIC.md](SUBSONIC.md) §Transcoding._

## Routes
| Route | Auth | Returns |
|---|---|---|
| `GET /api/me` | `Authed<LibraryScope>` | user, admin, via (`session`/`device`/`proxy`), device name |
| `GET /api/library/artists?offset&limit` or `?after&limit` | library | `Page<ArtistDto>`: alphabetical by `offset`; with `after` (an id, `0` first), keyset paging in id order with `next` for the following page (full copies: deletions mid-walk can't skip rows). `after` with `offset`/`order` is a 400 |
| `GET /api/library/artists/{id}` | library | `{artist, albums}` |
| `GET /api/library/albums?order=newest\|name\|artist\|random&offset&limit` or `?after&limit` | library | `Page<AlbumDto>` (keyset with `after`, as for artists) |
| `GET /api/library/tracks?offset&limit` or `?after&limit` | library | `Page<TrackDto>` by id (keyset with `after`; `order` is a 400) |
| `GET /api/library/albums/{id}` | library | `{album, tracks}` |
| `GET /api/genres` | library | every genre with its song and album counts ([GENRES](GENRES.md)) |
| `GET /api/genres/{id}/tracks`, `/albums` | library | a genre's songs or albums, paged (`offset`, `limit`) |
| `GET /api/library/artists/{id}/info`, `GET /api/library/release-groups/{id}/info` | library | the text, links and (artists) portrait the metadata sources gave, each with its source ([ARTIST-INFO](ARTIST-INFO.md)) |
| `GET /artist-image/{id}?s&exp&sig` | signed | the portrait that `info` gives the URL of; `size` as for `/cover` |
| `GET /api/library/shuffled?size&from_year&to_year&genre&seed` | library | `{algorithm, seed, tracks: [id]}`: the same mix over the whole library, ids only, as long as a queue can be (10,000) |
| `GET /api/library/track-ids?order&offset` | library | `{tracks: [id]}`: the library in one order as ids, for a queue longer than the rows a page has read |
| `POST /api/batch` `{"get": ["/api/…", …]}` | library | many reads at once: up to 64 paths of this API, each answered exactly as if asked alone (its own scope, status and body). `application/x-ndjson`, one `{i, status, body}` line per path, each sent when it is ready, in any order. Media, the event socket and another batch are refused per line. The web UI bundles every page's reads this way, so a gate that counts requests sees one |
| `GET /api/library/random-tracks?size&from_year&to_year&genre&seed` | library | `{algorithm, seed, items: [TrackDto]}`: a random mix by the caller's shuffler (Settings; spread by default) over the library, `size` default 50, at most 500; never a song hidden from shuffle, never a hated one when weighted; `seed` repeats a mix while the library is unchanged [G-246] |
| `GET /api/library/tracks/{id}` | library | `TrackDto` (carries its `recording` id since M3: likes and `Recording`/`Assets` changes name recordings) |
| `GET /api/search?q&limit` | library | `{artists, albums, tracks}` (FTS5: word prefixes, accents ignored) |
| `GET /api/likes?limit` | playlists | `[LikeDto]` newest first (library recordings and unlinked text likes) |
| `PUT /api/likes/{recording}` `{"feeling":"love"\|"hate"}`, `DELETE /api/likes/{recording}` | playlists | `{recording, before, feeling, changed}`; mirrored to LB feedback / Last.fm love (SCROBBLES.md §Likes and deletes) |
| `DELETE /api/listens/{id}` | scrobble | `{id, deleting_at, kept_at}`: LB is asked to delete it if it had it; Last.fm keeps it (no delete API) |
| `GET /api/listens?limit` | scrobble | `[ListenDto]` newest first, each with its text `key` and linked `recording` |
| `GET /api/listens/albums?by=recent\|most&days&limit&offset`, `GET /api/listens/songs?…` | scrobble | `[{album or track, plays, last_at}]`: what one played, the last or the most played first [G-116]. A song on several albums counts for one: an album before a single, the oldest first |
| `GET /api/listens/artists?…` | scrobble | The same for artists, `[{artist, plays, last_at}]`: everybody a song credits counts |
| `GET /api/listens/stats?days&utc_offset_minutes` | scrobble | What the listens add up to [G-086]: `listens, songs, artists, heard_ms`, `over_time` (by day up to 92 days, else by month, silent ones included) and `by_hour` (24 numbers), on the caller's clock. One fixed offset: across a clock change the hours are off by one |
| `GET /api/listens/unlinked?limit&offset` | scrobble | `{total, items: [UnlinkedDto]}`: texts with no recording, most listened first, with MusicBrainz's cached answer (SCROBBLES.md §Link management) |
| `GET /api/listens/suspicious?below=0.9&limit` | scrobble | `[SuspectDto]`: automatic links whose text scores below `below` against their recording, worst first, with the score and why |
| `PUT /api/listens/links/{key}` `{"recording": id}`, `DELETE /api/listens/links/{key}?keep=true` | scrobble | `{key, recording, before, listens, likes}`: link by hand (never overwritten) or unlink (kept unlinked by default); listens and likes follow and are logged for `/api/sync` |
| `POST /api/listens/resolve` | scrobble | `{linked, musicbrainz}`: the library resolver now; wakes the MusicBrainz sweep if the server runs one |
| `GET /stream/{track}?s&exp&sig[&format&max_kbps&offset]` | **signed URL**, no headers | audio (Range on files; chunked on live transcodes) |
| `GET /cover/{album}?s&exp&sig[&size]` | signed URL | the album's cover from the art cache (embedded front cover first, then the folder image; `size`: a JPEG thumbnail, design/COVER-ART.md), cacheable for a day |
| `GET /auth/oidc/login`, `/auth/oidc/callback`, `POST /auth/logout` | n/a | AUTH.md |

- **Limits:** `limit` defaults to 50 and is capped at 500; search caps at 200.
- **Errors** are JSON `{"error": "…how to fix it…"}`: 401 (no or invalid credential, or a bad signed URL), 403 (a missing scope), 404, 400.

## Signed URLs
- Every `TrackDto.stream_url` and `AlbumDto.cover_url` is a relative URL signed for the caller. A device signs as `d<id>`; a session or proxy user signs as `u<id>`.
- They are valid for **6 hours** (`URL_TTL_MS`), so a player, Chromecast or Android Auto can fetch them with no headers.
- `format`, `max_kbps` and `offset` are appended unsigned: changing them only changes the transcode, never which track.
- **Checked against the signer's current state:**
  - a revoked device, or one without `stream`, is refused even before expiry;
  - a user-signed URL survives logout until it expires (that's why the lifetime is short).
- `None` for callers without the `stream` scope.

## One playback implementation
- `chorus-services::playback::plan(store, root, transcoder, track, wish)` decides original vs transcode and returns an HTTP-free `Planned`.
- `art::cover(store, art, album, size)` (via `Library::cover`) chooses the cover and returns its art cache entry (design/COVER-ART.md).
- The `http` feature of chorus-services adds `playback::http::{respond, cover}`, the only conversion to axum responses.
- Both OpenSubsonic (`stream`, `download`, `getCoverArt`) and the native `/stream`, `/cover` use it. Before this, Subsonic had its own copy.

## Performance (real library, release, loopback)
| Request | Time |
|---|---|
| `albums?limit=500` (warm) | 8–10 ms |
| `albums?limit=50` | 2.5 ms |
| Subsonic `getAlbumList2` 500 | 9–11 ms |
| `search3 simon` | 7 ms |
| **First request after start-up** | **1.05 s → 6.4 ms** |

**The fix:**
- the read pool now opens all its connections at start (`min_connections = max`);
- `chorusd serve` runs `Store::warm()` (totals, an album page, a search: 36 ms) before listening.

The SQL itself took 15 ms in the sqlite3 shell; the cost was lazy connection setup and cold pages.

## Tests
- `tests/library.rs` walks the whole path:
  - an album list, then an album page, then signed stream and cover URLs fetched with no credentials (Range → 206);
  - tampering with the track, the signature or the expiry → 401;
  - search;
  - revoking the device → its URL and its key → 401.
- `tests/auth.rs` covers bearer keys, sessions, scopes, logout and the gate.
- **Live:** on the real library, a signed stream with no credentials returned the full 4.25 MB file; `format=opus&max_kbps=64` gave `audio/ogg`; the signed cover returned `image/png`.

## Next
- ~~OpenAPI (utoipa) for these DTOs, then generated TypeScript (branded ids) and Kotlin clients~~: done (TypeScript), see [OPENAPI.md](OPENAPI.md); Kotlin is an open question there.
- ~~`GET /api/sync?since=` and a WebSocket for live pushes~~: done, see [SYNC.md](SYNC.md). Next: Chorus Connect.

_Updated in session-001 and session-002 — 2026-12-08._
_Updated in session-004 — 2026-12-08 (likes and listen deletes)._
_Updated in session-004 — 2026-12-09 (link management routes)._
_Updated in session-004 — 2026-12-09 (TrackDto.recording for client-core)._
_Updated in session-004 — 2026-12-09 (keyset paging)._
_Updated in session-012 — 2026-12-10 (covers: embedded art, the art cache, `size`)._
_Updated in session-016 — 2026-12-11 (random-tracks: G-246)._
_Updated after session-017 — 2026-12-12 (genre routes)._
_Updated after session-017 — 2026-12-12 (info and portrait routes)._
