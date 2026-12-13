# Per-user routes: stars, ratings, exclusions, preferences, and Subsonic playlists (A6)

Part of ROADMAP A6, the plan in [API-SURFACE.md](API-SURFACE.md). This file covers what a user keeps for themselves:
- album and artist **stars**;
- **ratings**;
- **shuffle/radio exclusions**;
- **preferences**;
- the Subsonic methods that were still missing: **playlists**.

Song likes were already built (`/api/likes`, SCROBBLES.md §Likes), and so were the native playlist routes (API-SURFACE.md §Playlist routes).

## The rules these routes keep
- **Scope `playlists`** on every route. It is the scope for "the user's own playlists, likes, ratings, exclusions, queue, preferences". Subsonic apps and chorus apps hold it by default, and scrobbler keys don't.
- **The caller's own rows only.** No route takes a user. Every store call is keyed by the principal's user, so user B can neither read nor change user A's marks. Each route has a two-user test: B's list is empty, B's clear answers `changed: false`, and A's mark is still there afterwards.
- **Public ids only.** Targets are uuids, never row ids. A row id such as `42` is a 400.

## Native routes
| Route | Body / query | Answer | Store |
|---|---|---|---|
| `GET /api/stars` | | `[StarDto {target, starred_at}]`, newest first | `stars` (new) |
| `PUT /api/stars/{kind}/{id}` | | `StarOut {target, starred, changed}` | `star_release_group` (new), `star_artist` |
| `DELETE /api/stars/{kind}/{id}` | | `StarOut` | same |
| `GET /api/ratings` | | `[RatingDto {target, stars}]` | `ratings` |
| `PUT /api/ratings/{kind}/{id}` | `{stars: 1..5}` | `RatingOut {target, stars, changed}` | `set_rating` |
| `DELETE /api/ratings/{kind}/{id}` | | `RatingOut` (`stars: null`) | `set_rating(None)` |
| `GET /api/exclusions` | `?scope=` (optional; all scopes without it) | `[ExclusionDto {scope, target}]` | `exclusions` |
| `PUT /api/exclusions/{kind}/{id}` | `?scope=` (default `shuffle_radio`) | `ExclusionOut {scope, target, excluded, changed}` | `set_exclusion` |
| `DELETE /api/exclusions/{kind}/{id}` | `?scope=` | `ExclusionOut` | `set_exclusion(false)` |

What `{kind}` can be:
- For ratings and exclusions, `{kind}` is a `TargetKind` (chorus-domain, a `wire_enum`): `recording`, `release_group`, `release`, `artist`.
- For stars, `{kind}` is a `StarKind`: `release_group`, `release`, `artist`. A song isn't starred, it is liked (`/api/likes`), because a like also reaches ListenBrainz and Last.fm. `recording` is therefore not a star kind: the path doesn't parse and the request is a 400, so the rule can't be broken by mistake.

Answers name the target as `TargetRef`: `{"kind": "recording" | "release_group" | "artist", "id": "<uuid>"}`.

### Decisions (session 007)
- **The shape follows `/api/likes`.** `PUT` sets and `DELETE` clears, per target in the path. Both answer what the mark is now and whether it changed, so a retried request is harmless and the UI never needs to read again.
- **`{kind}/{id}` in the path, not a target in the body.** `Found<T>` takes one path parameter, so `found::follow` was added for paths with more than one. It keeps the same contract:
  - a merged-away uuid answers 308, with `Location` naming the survivor;
  - an unknown uuid is a 404;
  - a malformed one is a 400.
  
  A body target would have meant one route per feature, but it would lose the redirect and differ from likes.
- **A release stands for its release group.** An album's marks are on the group (REFACTOR-base-schema.md §9, the same as Subsonic's `star?albumId`). So `PUT /api/stars/release/{uuid}` stars the group, and the answer names the group. Clients that only know release uuids can still star and rate. The native library DTOs don't carry release-group uuids yet (the library-model agent adds them), so until then a client maps a listed group back through its releases.
- **Exclusion scope is a query parameter.** It defaults to `shuffle_radio`, today's only scope (`ExclusionScope`). A new scope needs no new route. An unknown scope is a 400.
- **Ratings are listed oldest first,** in the store's row order. The store keeps `rated_at`, but `ratings()` doesn't return it, and nothing needed it yet.
- **Shared helpers:**
  - `playlists::store_err` and `playlists::write` are now `pub(crate)` and serve both modules, instead of a second copy;
  - the store's `EntryFacts::hints()` replaces chorus-api's private `hints_of`, so that the native routes and Subsonic fill new entries' hints the same way.

## Preferences: all three built since (session 008) [G-006]
- **Copy preference pin (format selector).** The `copy_preference` table exists, but no store method reads or writes it, and playback doesn't honour it. It waits on a `Uid` for `Copy`, which the library-model agent is adding along with the copies API. It also needs the format selector to read the pin. Not built here, so that there is no second copy-uid scheme, and no route that stores a pin nothing obeys.
- **Default edition pin.** `release_group.default_pinned` is library-wide, not per user. Changing it is curation (`curate`) and belongs to the curation routes. There is no store method yet; the only writer is a test.
- **"Show hidden songs".** There is no storage for user settings. It needs a `user_setting` table (or a column) and a decision on how hidden rows are then served (sync, browse). Not built.

## Subsonic
**Already there before A6:**
- `star`/`unstar` for songs (likes), albums (group stars) and artists;
- `setRating` for songs, albums and artists.

**New:** `getPlaylists`, `getPlaylist`, `createPlaylist`, `updatePlaylist` and `deletePlaylist`, all scope `playlists`. They live in `crates/chorus-subsonic/src/playlists.rs` and run over the same store methods as the native routes.

| Method | Behaviour |
|---|---|
| `getPlaylists` | The caller's own and shared playlists, without entries. `username` may only name the caller; another name is error 50 (Subsonic reserves it for admins, chorus for nobody: no route takes a user). |
| `getPlaylist?id=pl-…` | The playlist with its `entry` songs. |
| `createPlaylist?name=…&songId=…` | A new playlist at the top level, with the songs in order. Answers the playlist (Subsonic ≥ 1.14). |
| `createPlaylist?playlistId=…&songId=…[&name=]` | Replaces the *listed* entries with the given songs (renames too when given a `name`). |
| `updatePlaylist?playlistId=…` | `name`, `songIndexToRemove` (repeatable), `songIdToAdd` (repeatable, appended), in one transaction. |
| `deletePlaylist?id=…` | Owner only. |

The response shape follows the OpenSubsonic spec (`Playlist`, `PlaylistWithSongs`):
- `id`, `name`, `owner`, `public` (always `false`), `songCount`, `duration`, `created`, `changed`;
- `coverArt`: the first song's album;
- `readonly`, the OpenSubsonic field: true for a viewer;
- `entry`: `Child` songs, with the caller's `starred` and `userRating`.

### Decisions (session 007)
- **Ids are `pl-<uuid>`,** the playlist's public id, in the existing `ar-/al-/tr-` scheme. `SubsonicId` gained a `Playlist` variant, so every place that resolves an id had to decide what a playlist means there: `star` and `setRating` answer "not found".
- **Only playable entries are listed.** A Subsonic song needs a file, so an unmatched or ambiguous entry is left out, and so is a matched one with no present local copy. `songCount` and `duration` count the listed songs. Hidden recordings never reach Subsonic: today a recording is hidden exactly when it has no present copy, and `playable_tracks` needs one. If curators get a manual "hide" (A6 curation), this must also filter `recording.hidden`.
- **`songIndexToRemove` counts the listed songs,** as the app saw them, before any adds. This is Navidrome's order (remove, then add). An index past the end is error 0, and nothing is changed.
- **A replace through `createPlaylist` keeps the entries the app never saw.** The unmatched entries stay, so an app can't silently delete what it can't show. Replaced songs are appended after them. This is the conservative, reversible choice; see question 1.
- **`comment` and `public` are ignored.** chorus has no playlist comment, and it shares by invitation only (owner, session 006).
- **Access is the store's.** A playlist the caller can't see is error 70 (the same as one that doesn't exist). An editor's owner-only change (rename, delete) and a viewer's entry change are error 50.
- **Every song id is checked before anything is written.** An unknown id is error 70, and nothing is created or changed.
- **The store's `PlaylistRow` gained `created_at`** (the column already existed) for Subsonic's `created`.

## Store changes
- `WriteTx::star_release_group`: stars a group directly. `star_album` (a release) now calls it.
- `Store::stars(user)`: album and artist stars as `Target`s, newest first.
- `PlaylistRow.created_at`.
- `EntryFacts::hints()`.

No schema change.

## Clients and OpenAPI
- **client-core** (`crates/chorus-client-core/src/api.rs`), one typed call per route:
  - `stars()`, `set_star(StarOn, on)`;
  - `ratings()`, `set_rating(MarkOn, Option<Stars>)` (`None` clears);
  - `exclusions(Option<ExclusionScope>)`, `set_exclusion(MarkOn, ExclusionScope, on)`.
  
  `StarOn`/`MarkOn` pair a kind with a uuid, so a star on a recording can't be written (the type has no such case). Tests: `crates/chorus-client-core/tests/per_user.rs`.
- **Web client:** `web/src/lib/api/schema.ts` regenerated (`npm run gen:api`, `npm run check` clean). The generator and `client.ts` were brought to main's uuid-branding version (`…Uid` → `Brand<string, …>`), the same content as main's 3aeb6c9, so the merge is clean.
- **Operation ids are unique** (main's `operation_ids_are_unique` test): the routes here are `stars`/`star`/`unstar`, `ratings`/`rate`/`unrate`, `exclusions`/`exclude`/`include`; the playlist handlers carry main's explicit ids (`list_playlists`, `create_playlist`, `get_playlist`, `patch_playlist`, `delete_playlist`).
- `StarKind` and `TargetKind` are path-parameter enums, which the derive doesn't collect, so `openapi.rs` lists them as components explicitly and the generated clients can name them. The routes sit under a `personal` tag.

## Tests
- `crates/chorus-api/tests/per_user.rs` covers stars, ratings and exclusions, each with two users. It also checks:
  - a scrobbler key gets 403 and a bad key 401, on every route;
  - an unknown uuid, or a uuid of the wrong kind, is a 404;
  - starring a recording is refused;
  - a row id is a 400.
- `crates/chorus-subsonic/tests/http.rs` has `playlists_are_made_read_edited_and_deleted`, with a second user who gets error 70 on every playlist method, and `unmatched_entries_are_left_out_and_kept`.
- The store unit test for stars now checks `stars()`.

## Questions for the owner
**Answered by the owner (session 007, lead):** (1) keep the unseen entries, as built ("we should not lose"); a name-only `createPlaylist` always makes a new playlist. (2) a `user_setting` table behind a typed `Setting` enum, `GET/PATCH /api/me/settings`, built with the settings-into-DB step. (3) `/api/stars` stays ids only.

1. **Subsonic `createPlaylist` with `playlistId`: keep or drop the unmatched entries?**
   - (a) keep them (built: nothing the app couldn't see is lost);
   - (b) drop them, so the playlist is exactly what the app sent (Navidrome's behaviour; the playlist files would lose those lines too).
2. **"Show hidden songs" and other user settings:**
   - (a) a `user_setting(user_id, key, value)` table behind a typed `Setting` enum, plus `GET/PATCH /api/me/settings` (recommended);
   - (b) columns on `user`.
   
   Which settings beyond "show hidden" do you want synced between devices?
3. **Should stars be listed with album details** (name, artist) in `/api/stars`, so a "starred albums" page needs one call, or stay ids only, with the client joining against its synced library (as now)?

_Written in session-007 — 2026-12-09._
_Updated in session-012 — 2026-12-10 (gap registry ids; stale "not built" items corrected)._
