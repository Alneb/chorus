# Native API

The HTTP API chorus's own apps use, and the conventions every route of it keeps. It is for anyone who writes a client.

The complete, machine-readable contract is [openapi.json](../api/openapi.json); a running server serves the same
document at `GET /api/openapi.json`. This page explains what the document cannot, and points to the page of each area.

| Area | Page |
|---|---|
| Albums, editions, recordings, copies, artist profiles | [Library model](API-LIBRARY-MODEL.md) |
| Stars, ratings, exclusions, copy pins and rules, a person's settings | [Per person](API-PER-USER.md) |
| Reviews, merges, history, scans | [Curation](API-CURATION.md) |
| Accounts, devices, scrobble accounts, imports, server administration | [Accounts and administration](API-ADMIN.md) |
| Signing in | [Authentication](AUTH.md) |
| Keeping a local copy, live pushes | [Sync](SYNC.md) |
| Listens, likes, links | [Scrobbles](SCROBBLES.md) |
| Queue and remote control | [Connect](CONNECT.md) |
| Discovery and streaming | [Discovery](DISCOVERY.md) |
| How the document and the TypeScript types are made | [OpenAPI](OPENAPI.md) |

Apps written for other servers use the [OpenSubsonic](SUBSONIC.md) or [Jellyfin](JELLYFIN.md) API instead.

## Conventions

### Credentials and scopes

A request carries one of:

- `Authorization: Bearer chk_…`, a device's API key;
- the `__Host-chorus_session` cookie of a browser session;
- the user header of a trusted proxy, in `proxy-header` mode.

Each operation in `openapi.json` names the scope a device key needs: `library`, `stream`, `playlists`, `scrobble`,
`capture`, `curate` or `admin`. A session may do whatever its user may. Operations marked for a session only refuse
every device key. `GET /api/me` answers who is calling, whether they are an administrator, a curator or a guest, and
through what.

```sh
curl -H "Authorization: Bearer $CHORUS_KEY" 'https://music.example.org/api/library/albums?order=name&limit=20'
```

### Ids

Every id in a path, a query or a body is a public UUID. Internal row numbers are refused with `400`. An entity that was
merged into another keeps answering under its old id with `308`, a `Location` header naming the survivor's URL (query
string included), and the body `{"error":"merged","into":"<uuid>"}`.

### Lists

| Parameter | Meaning |
|---|---|
| `limit` | Rows per page: 50 by default, 500 at most. Search: 20 per kind by default, 200 at most |
| `offset` | Rows to skip, for a list a person scrolls |
| `after` | Keyset paging in id order: `0` for the first page, then the `next` of the page before. Not together with `offset` or `order` (`400`) |

**Why two ways:** keyset paging never skips a row when something is deleted during the walk, so it suits a full copy.
Clients that mirror the library use the snapshot routes described in [Sync](SYNC.md).

### Errors

An error body is `{"error": "…"}`: what went wrong and, where possible, how to fix it.

| Status | Meaning |
|---|---|
| `400` | A malformed id, an unknown value, or a change that is refused; the text says why |
| `401` | No credential, an invalid one, or a bad or expired signed URL |
| `403` | The credential lacks the scope, or the person lacks the role |
| `404` | No such thing, or it belongs to somebody else |
| `409` | It conflicts with the present state (a scan runs already, a setting is locked) |
| `429` | Too many attempts to sign in |
| `502` | A service chorus asked on your behalf failed; the text names it and says why, and until when if that is known |

A `502` to `504` without that body is a proxy's: chorus itself is down.

A queue edit made on an old version answers `409` with the current queue in the body; one with unknown songs answers
`422` and names them.

## Browsing the library

These routes give the flat view: albums, artists and tracks as lists. An album in them is one edition, and its id is a
release id. The view with every edition, medium and copy is in [Library model](API-LIBRARY-MODEL.md).

| Route | Answer |
|---|---|
| `GET /api/library/albums` | Albums, each by its default edition. `order`: `newest` (default), `name`, `artist`, `random`; `from` and `to` choose years; `saved` lists loved albums without a file; `all` adds saved albums to those with files |
| `GET /api/library/artists`, `/tracks` | Artists by name, tracks in id order |
| `GET /api/library/albums/{id}`, `/artists/{id}`, `/tracks/{id}` | One of them, an album with its tracks and an artist with their albums |
| `GET /api/library/track-ids` | The library's songs in one order, ids only, for a queue longer than the page on screen |
| `GET /api/library/years`, `/holes`, `/stats` | The years there are albums from; albums with only a few songs missing; totals and files per codec |
| `GET /api/genres`, `/api/genres/{id}/albums`, `/tracks` | [Genres](GENRES.md) and what is in them |
| `PATCH /api/genres/{id}`, `GET /api/genres/hidden` | Rename or hide a genre, and the hidden ones. For curators |
| `GET /api/genres/index?version` | Every genre with its song and album ids, for browsing offline; `genres` is `null` while `version` is current |
| `GET /api/composers`, `/api/composers/{id}/tracks` | Who wrote the library's songs, and those songs |
| `GET /api/labels/albums?name` | The albums on a [label](STORE.md#labels), the latest first. In any spelling; empty for an unknown one |
| `GET /api/search?q&limit` | Artists, albums, tracks and lyrics together ([Search](SEARCH.md)) |

### Mixes

| Route | Answer |
|---|---|
| `GET /api/library/random-tracks` | A random mix by the caller's shuffle setting: 50 songs by default, 500 at most |
| `GET /api/library/shuffled` | The same over the whole library, ids only, up to the 10,000 songs a queue holds; `size` of them |
| `GET /api/library/mix-around?item` | A mix around a song, an album, an artist or a genre |

### The radio

| Route | Answer |
|---|---|
| `POST /api/radio` | The first songs of a radio around a song, album, artist, playlist or genre, to play as a queue |
| `GET`, `PUT`, `DELETE /api/radio` | The radio the queue plays, with why each song comes; turn its controls; stop it |
| `GET /api/taste` | What the caller's plays say of artists and genres, and what they hid |
| `DELETE /api/taste` | Start again with everything that was learned or set; the history and what was hidden stay |
| `PUT`, `DELETE /api/taste/artists/{id}` | More or less of an artist (`recall`: what was forgotten counts again); start again with them |
| `PUT /api/taste/genres` | More or less of a genre |

How it works is in [Radio](RADIO.md). Of the mixes, the first two take `from_year`, `to_year` and `genre`; all three take `seed`, which repeats a mix while the library is
unchanged. Songs hidden from shuffle are never in them. The rules are in [Shuffle](SHUFFLE.md).

## Many reads at once

`POST /api/batch` with `{"get": ["/api/…", …]}` answers up to 64 paths of this API in one request. Each path is answered
exactly as if it were asked alone, with its own scope check, status and body.

The answer is `application/x-ndjson`: one line `{"i": 0, "status": 200, "body": …}` per path, sent when it is ready and in
any order. `i` is the path's place in the request. Eight run at a time, and the answers together are at most 8 MiB. Media,
the event socket and another batch are refused, each on its own line.

**Why:** a page opens with a dozen reads, and a gateway in front of the server that limits requests then counts one.

## Signed URLs

Every stream, cover and artist picture URL the API hands out is relative and signed for the caller. A player, a cast
receiver or a car head unit can therefore fetch it without any header.

| Route | Serves |
|---|---|
| `GET /stream/{track}` | The track's audio, by the copy the caller's rules choose |
| `GET /stream/copies/{copy}` | One chosen copy |
| `GET /cover/{album}`, `/cover/playlist/{id}` | A cover; `size` asks for a thumbnail ([Cover art](COVER-ART.md)) |
| `GET /cover/found/{token}` | The picture of something the library does not have |
| `GET /artist-image/{artist}` | An artist's portrait |

| Parameter | Meaning |
|---|---|
| `s`, `exp`, `sig` | The signer (`d…` a device, `u…` a user), the expiry in Unix milliseconds, the signature |
| `format`, `max_kbps`, `offset` | Convert to `opus` or `mp3`, cap the bit rate, start this many seconds in. Not signed: they change the encoding, never which song |
| `network` | `wifi` or `mobile`: which of the caller's [copy rules](COPY-RULES.md) apply |

- A stream URL is valid for 6 hours.
- It is checked against the signer's present state: a revoked device, or one without the `stream` scope, is refused before
  the expiry. A URL signed for a user ends when that user is logged out everywhere.
- A signature is for one resource. It never opens another track, copy or cover.
- `stream_url` is `null` for a caller without the `stream` scope.

Original files answer `Range` requests. Audio converted on the fly is sent chunked, without a length.

Every adapter plays through the same code (`chorus_services::playback`), so a song sounds the same whichever API asked
for it.

## Downloads

| Route | Answer |
|---|---|
| `GET /api/library/albums/{id}/archive` | An album's original files as one ZIP, made while it is sent |
| `GET /api/playlists/{id}/archive` | The same for a playlist |

An archive has no length and no `Range`. Songs that only stream are left out.
