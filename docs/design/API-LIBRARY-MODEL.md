# Library reads on the new data model (A6, scope `library`)

The native API's view of the library **as modelled**: release groups (albums) with every edition
and why one is shown by default, an edition's media and printed tracks, a recording with where it
appears, who did what, and its copies (the format selector), artist profiles (aliases and
relations), and a route that streams one chosen copy. It is the "Library reads on the new model"
list of [API-SURFACE.md](API-SURFACE.md) §"What A6 adds", minus the per-entity history (the
curation area owns `/api/library/{kind}/{uuid}/history` and `/api/library/stats`).

## Routes

All `GET`, scope `library` unless noted, every `{id}` a public uuid resolved through `Found<T>`:
an unknown uuid is `404`, a malformed one (or an integer row id) `400`, a merged-away one `308`
with `Location` naming the survivor's URL (query string kept).

| Route | Answer (chorus-wire `catalog`) | operationId |
|---|---|---|
| `/api/library/release-groups` | `Page<ReleaseGroupDto>`: by title (offset paging) or, with `after`, by id (keyset paging for full copies, as the other lists) | `list_release_groups` |
| `/api/library/release-groups/{id}` | `ReleaseGroupPage`: the group, its editions oldest first, and `default` = `{edition, reason, rule_pick}` | `get_release_group` |
| `/api/library/releases/{id}` | `EditionPage`: one edition (date, status, country, barcode, packaging, disambiguation, formats, rank) with its media and tracks as printed | `get_release` |
| `/api/library/recordings/{id}` | `RecordingPage`: credit, ISRC, MBID, version, appearances (track, edition, group, disc, position, printed title), roles | `get_recording` |
| `/api/library/recordings/{id}/copies` | `CopyList`: the format selector, best first | `list_recording_copies` |
| `/api/library/recordings/{id}/versions` | `VersionList`: the song at every stream provider (studio, concerts, uploads, covers), without those that are its copies; `silent` names providers that gave no answer | `list_recording_versions` |
| `/api/library/artists/{id}/profile` | `ArtistProfile`: kind, disambiguation, MBID, aliases (primary first), relations, albums | `get_artist_profile` |
| `/stream/copies/{id}?s&exp&sig[&format&max_kbps&offset]` | the copy's audio; signed URL, no bearer (same as `/stream/{track}`) | `stream_copy` |

Client side: `chorus_client_core::catalog` (one typed `Api` method per route; test
`crates/chorus-client-core/tests/catalog.rs`), and the web client's generated `schema.ts`.

## Decisions and why

### The old album/track routes stay unchanged (owner, session 007)
`/api/library/albums`, `/tracks`, `/artists` are the flat, Subsonic-shaped view the mirror and the
TUI consume today; reshaping them would break every client at once. The new routes are added
beside them under new paths. A release in the old routes is an edition; `AlbumDto.id` is a
`ReleaseUid` and is directly usable with `/api/library/releases/{id}`. The owner kept these flat
routes as they are (session 008): a classic album/artist/track UI may be built on them, and they
stay at parity like every other route.

### Credits travel as parts
Every credit (group, edition, track, recording) is a list of `CreditPartDto { artist, name,
credited_as, join }`: the name **as printed** plus the linked artist's uuid and main name, so a
client renders "Metric feat. Brie Larson" and links each name, and can show "credited as
Kendrick Lamar, main name K. Lamar" where they differ. This is MusicBrainz's artist-credit model,
which the store already follows (`artist_credit`, `artist_credit_name`).

### The default edition and its reason: recomputed on read
The stored default (`release_group.default_release_id`) is kept by `settle_groups`
(`crates/chorus-store/src/library.rs`) in SQL; the *why* is not stored anywhere. Rather than add a
column that every settle would have to keep in step, the read recomputes it:
`chorus_domain::catalog::explain_default` is the same rule in Rust (visible first, then an owned
present lossless local copy, most present copies, most tracks, oldest row), and names the step
that separated the winner from the runner-up:

`pinned` · `only_edition` · `visible` · `owned_lossless` · `most_present_copies` · `most_tracks` ·
`first_added` · `stale`.

`stale` means the stored default is not what the rule picks today (a scan that hasn't settled, or
a pin whose edition went away); `rule_pick` then gives what the rule would pick. Each edition also
carries its `rank` (`owned_lossless`, `present_copies`, `tracks`) so the UI can show the evidence.
A store test checks the Rust rule against the SQL settle on real rows, so the two can't drift
apart silently; domain unit tests cover every reason.

### Hidden rows: excluded, as every existing library read
*(Since 2026-12-13 `hidden` is only what a person hid, and `owned` says a file is here: the lists name owned albums, the pages answer the rest.)* Every existing read filters `hidden = 0` and a hidden row looks deleted (the sync log presents it
the same way). The new reads do the same — a hidden release group, edition, recording or artist is
a `404`, a hidden track is left out of its medium, and the copy list of a visible recording shows
only present copies — but each store read takes a `HiddenRows` (`Exclude`/`Include`) so the
per-user "show hidden songs" setting (built since: `show_hidden`, [SETTINGS.md](SETTINGS.md)) only
has to choose the value. The API module passes one constant, `catalog::HIDDEN`. The group page
ranks hidden editions too (the rule does) but lists only the ones the caller may see.

### Copies: the format selector
`CopyDto` has kind (local, cached, remote…), media (audio/video), codec, lossless, bitrate,
sample rate, bit depth, channels, duration, provenance, service (the download or purchase's
service, from its folder or chorus's own download), status, the segment (`segment_start_ms`,
`segment_end_ms`, for CUE-sheet tracks), the file path relative to the library, provider, the
track and edition whose tags named it (`found_on_*`), `added_at`, `plays_by_default` (the copy the
plain `/stream/{track}` plays today) and a signed `stream_url`. Order: present first, lossless,
higher bitrate, oldest.

`plays_by_default` reuses the stream's own rule (`served_copy`: a present local whole-file copy,
highest bitrate first), so it is exactly what `/stream/{track}` serves. That rule does not rank
lossless above lossy: a FLAC with an unknown bitrate can lose to an Opus. Worth revisiting with
the copy-preference pin (per-user area).

### `/stream/copies/{id}`: one chosen copy (owner, session 007)
Same auth and Range handling as `/stream/{track}`: a signed URL (`stream/copies/{uuid}` is the
signed resource, so a signature for one copy or one track never opens another), checked against
the signer's current state, the same `format`/`max_kbps`/`offset` wishes, transcoding through the
same `playback::deliver`. Only a present local whole-file copy streams; a segment, a remote or a
missing copy is `404` and its `stream_url` is `null`. `stream_url` is also `null` without the
`stream` scope, as everywhere. To give the URL a typed id, `Copy` became an entity with
`Uid`/`HasUid` (commit f41d0c9; copies never merge, so a copy uuid never redirects).

### Relations and roles are read, but nothing writes them yet
`artist_relation` and `credit_role` exist in the schema but no importer fills them, so
`relations` and `roles` are empty lists today. The reads and their enums
(`ArtistRelationKind`, `CreditRole`, `FactSource`, `ArtistKind`) are built and tested against the
schema's CHECK lists (a store test writes every enum value), so they light up when MusicBrainz
import or manual edits start writing.

### `user_override`: applied since the manual edits (session 008)
When this was written no read applied overrides and nothing wrote them. The manual-edits step is
their first writer and applies them to these reads ([MANUAL-EDITS.md](MANUAL-EDITS.md)).

## Code map

- `crates/chorus-domain/src/catalog.rs`: the enums, `HiddenRows`, `EditionRank`, `explain_default`.
- `crates/chorus-domain/src/asset.rs`: `CopyMedia`.
- `crates/chorus-store/src/catalog.rs`: the reads (`release_groups_page/after`, `release_group`,
  `group_editions`, `edition`, `edition_media`, `recording_detail`, `recording_copies`,
  `copy_file`, `artist_profile`), store tests.
- `crates/chorus-wire/src/catalog.rs`: DTOs.
- `crates/chorus-api/src/catalog.rs`: routes; `crates/chorus-api/src/library.rs`: `stream_copy`
  (sharing `respond` and `Signed::wish` with `stream`).
- `crates/chorus-services/src/playback.rs`: `plan_copy`, `deliver` (shared by both streams).
- Tests: `crates/chorus-api/tests/library_model.rs`, `crates/chorus-client-core/tests/catalog.rs`.

## Prior art

- MusicBrainz's data model (release group → release → medium → track → recording, artist credits
  with join phrases, artist aliases and relationship types): the shapes and the enum values. No
  code; the store schema already follows it.
- Navidrome (GPL-3.0) and the OpenSubsonic spec: albums as one flat list, which is why the old
  routes stay as the Subsonic-shaped view. Jellyfin (GPL-2.0-only; inspiration only): a media
  item's "media sources" list with a per-source stream, the idea behind the copy list and
  `/stream/copies/{id}`. No code copied from either.

## Questions for the owner

1. ~~**The old album list:**~~ **Answered (owner, session 008): keep the flat `/api/library/{albums,artists,tracks}` routes**, at parity like every other route (a classic album/artist/track UI may be built on them). Was: keep `/api/library/albums` as editions forever, or turn it into a
   release-group list once the clients use the new pages? (Default: keep it; nothing breaks.)
2. ~~**Default copy rule:**~~ **Answered (owner, session 007): lossless first**, then by quality; a missing bitrate tag never loses to a lossy copy (built in A6 close-out, G-006; copy rules and pins override it). Was: should `/stream/{track}` prefer a lossless copy over a higher-bitrate
   lossy one (today it ranks by bitrate only)? Or wait for the per-user copy pin?
3. ~~**308 body:**~~ **Answered (owner, session 007): the survivor's uuid also goes in the body**, `{"error":"merged","into":"<uuid>"}` (built in the A6 close-out). Was: API-SURFACE.md says "308 plus the new uuid in the body"; `Found` sends the
   survivor's URL in `Location` (body is the error JSON). Enough, or add the uuid to the body?

## Built since this was written
- Per-entity history and library stats: [API-CURATION.md](API-CURATION.md).
- Applying `user_override`: [MANUAL-EDITS.md](MANUAL-EDITS.md).

## Not built
- Streaming segments and disc copies (`/stream/copies/{id}` answers 404 for them) [G-007]. Remote
  copies stream since session 017 (DISCOVERY.md §B3 as built).

_Written in session-007 — 2026-12-09._
_Updated in session-012 — 2026-12-10 (gap registry ids; stale "not built" items corrected)._

_Updated in session-012 — 2026-12-11 (owner-request audit: questions 1–3 answered in sessions 007–008, written back)._
_Updated in session-017 — 2026-12-12 (remote copies stream: G-007)._
