# API: what belongs to one person

The routes for what a person keeps for themselves: likes, stars, ratings, exclusions, copy choices, settings and the
journal of their own changes. It is for client developers; the general conventions are in [API](API.md).

## Rules

- **The caller's own rows only.** No route takes a user. Nobody can read or change another person's marks, administrators
  included.
- **One scope.** Every route here needs `playlists`, except the settings and alerts, which need `library`. Scrobbler keys
  have neither.
- **Safe to repeat.** `PUT` sets and `DELETE` clears one target named in the path. Both answer what the mark is now and
  whether it `changed`, so a client may retry and never has to read again.
- **Every change reaches the person's other devices** through [Sync](SYNC.md).

## Routes

| Route | Body or query | Answer |
|---|---|---|
| `GET /api/likes` | `limit` (500 by default, 10,000 at most), `offset`, `brief` | Loved and hated songs, newest first. `brief=true` leaves the songs' details out |
| `PUT`, `DELETE /api/likes/{recording}` | `{"feeling": "love"}` or `"hate"` | `{recording, before, feeling, changed}` |
| `GET /api/stars` | | `[{target, starred_at}]`, newest first |
| `PUT`, `DELETE /api/stars/{kind}/{id}` | | `{target, starred, changed}` |
| `GET /api/ratings` | | `[{target, stars, rated_at}]` |
| `PUT`, `DELETE /api/ratings/{kind}/{id}` | `{"stars": 1}` to `5` | `{target, stars, changed}` |
| `GET /api/exclusions` | `scope` | `[{scope, target}]` |
| `PUT`, `DELETE /api/exclusions/{kind}/{id}` | `scope` | `{scope, target, excluded, changed}` |
| `GET /api/copy-pins`, `PUT`, `DELETE /api/copy-pins/{recording}` | the copy, and the edition it is pinned for | The pinned copies |
| `GET`, `PUT /api/copy-rules`, `DELETE /api/copy-rules/{id}` | a rule | The rules of [Which copy plays](COPY-RULES.md) |
| `GET`, `PATCH /api/me/settings` | the settings to change | The person's [settings](SETTINGS.md#a-persons-settings) |
| `GET /api/me/journal` | `before`, `limit` (50 by default, 200 at most) | Their own changes to likes, stars, ratings and exclusions, newest first |
| `POST /api/me/journal/{id}/undo` | | Undoes one of them |
| `GET /api/alerts` | | What needs their attention, such as a scrobble account whose service refused its credential |

## Targets

`{kind}` names what the mark is on:

| Mark | Kinds |
|---|---|
| Star | `release_group`, `release`, `artist` |
| Rating, exclusion | `recording`, `release_group`, `release`, `artist` |

- **A song is liked, not starred.** A like also reaches ListenBrainz and Last.fm ([Scrobbles](SCROBBLES.md#likes)), so
  `recording` is not a kind of star and answers `400`.
- **An edition stands for its album.** A mark set through a `release` is kept on its release group, and the answer names
  the group. Every edition of the album then shows the mark.
- Answers name the target as `{"kind": "recording" | "release_group" | "artist", "id": "<uuid>"}`.

## Exclusions

An exclusion keeps something out of one kind of choice made by chorus. It never hides it from the library.

| `scope` | Kept out of |
|---|---|
| `shuffle_radio` (default) | Shuffled queues and mixes |
| `recommendations` | Suggestions |
| `release_radar` | Nothing yet: it is accepted and stored, but no list reads it |

`GET /api/exclusions` without a `scope` lists them all.

## The journal

The journal holds a person's own changes to likes, stars, ratings and exclusions. It is private: curators have a
[history of the library](API-CURATION.md#history-and-undo) of their own, and it does not show these. Playlists have their
own history (`/api/playlists/{id}/history`).

## Other APIs

OpenSubsonic apps reach the same marks with `star`, `unstar` and `setRating`, and Jellyfin apps with favourites. The
mapping is in [OpenSubsonic](SUBSONIC.md) and [Jellyfin](JELLYFIN.md).

In Rust, `StarOn` and `MarkOn` in `chorus-client-core` pair a kind with an id, so a star on a song does not compile.
