# The client core

`chorus-client-core` holds everything a chorus client does that isn't drawing screens. The terminal app, the desktop app
and both Android apps are screens on top of it. This page is for developers of clients and of the core itself.

One rule shapes the crate: **the player actor alone owns the queue and the playback state.** A client sends commands
and draws snapshots. The audio engine plays "this track now, that one next" and never holds a list.

**Why:** when two parts each keep a queue, they drift, and playback jumps.

## Modules

| Modules | Do |
|---|---|
| `login`, `credentials`, `gate` | signing a device in, the stored keys, headers for a login page in front of the server ([AUTH](AUTH.md)) |
| `api` | the HTTP client: typed calls and one classification of errors |
| `line` | whether the server can be reached, one answer for the whole client |
| `mirror`, `sync`, `reads`, `writes`, `client` | the local copy of the library, how it is kept current, offline changes ([MIRROR](MIRROR.md)) |
| `flat`, `library`, `arrange`, `sorting` | the library in memory, its lists, filters and orders |
| `player`, `queue_sync`, `queue_view`, `playing` | the player actor, its queue and what a client shows of them |
| `audio` | decoding, resampling, sound settings and output |
| `outbox` | plays, kept until the server has them |
| `connect` | Chorus Connect: other devices and remote control ([CONNECT](CONNECT.md)) |
| `offline` | music kept on the device |
| `session` | starts all of the above for one login |
| `cover`, `accent`, `lyrics`, `search`, `explore`, `details`, `discover` | what pages are made of |
| `account_settings`, `sound_choice`, `prefs`, `sleep` | settings, a client's own files, the sleep timer |
| `now`, `media_keys` | what the system's player shows, and its buttons |
| `journal`, `listens`, `imports`, `sources`, `upkeep`, `playlists`, `smart_draft`, `copy_rules` | the words and steps of the management screens |
| `format` | credits, times and sort keys |

| Feature flag | Default | Adds |
|---|---|---|
| `cpal` | on | the sound card output |
| `media-keys` | on | MPRIS and media keys, on Linux |
| `test-util` | off | test audio and helpers for integration tests |

## API client

`api` is written by hand: thin, typed calls over the shared wire types.

### Wire types

`crates/chorus-wire` defines every JSON body of `/api/*` and every message of the event socket. The server serves these
types and derives its OpenAPI document from them; the core decodes them. A renamed field is therefore a compile error in
the client.

The rules of the crate:

- It depends on serde and `chorus-domain` only. utoipa is behind the `openapi` feature, which only the server uses.
- Every type derives both `Serialize` and `Deserialize`.
- Ids are written as aliases (`TrackId`), because the OpenAPI derive needs a named type.
- Query strings stay in `chorus-api`: a client writes them and never decodes them.

### The admission table

Every failure is classified once, in `api::Failure`. Everything that sends something later uses this table.

| Failure | Admission | Why |
|---|---|---|
| No connection, DNS, TLS, timeout | `Retry` | the request may never have arrived |
| 408, 429, 5xx | `Retry` | the server couldn't judge it |
| An answer that can't be decoded | `Retry` | every write that is sent again is idempotent |
| 401, 403 | `HoldForCredentials` | the key is wrong, not the data; a new login fixes it |
| 400, 404, 409, 422 and other 4xx | `Refused` | the same bytes would be refused again |

### Whether the server can be reached

`line.rs` keeps one answer for the whole client, so a request doesn't have to discover it by itself.

| What happens | What `Line` does |
|---|---|
| chorus answers anything | the server is there |
| A request gets no answer, or a login page or a proxy's 502 in its place | it asks with a small request over a new connection |
| That request is refused | it looks again after 1 s, then says "away" |
| That request gets no answer | it says "away" after 6 s |
| The system says there is no network (`Line::network(false)`) | "away" at once |
| Away | it asks again after 2 s, doubling to 30 s |

While the server is away, reads aren't sent. Changes are still tried or queued, so a wrong verdict loses nothing. When
the server is back, the outboxes are sent and a sync runs at once. After it, a song and queue edits that waited for the
server are tried without waiting any longer.

**An app says whose trouble it is:** this device has no network, chorus can't be reached, only the proxy in front of it
answers, a login page answers instead, or chorus is there and says itself what failed (a streaming service that limits
it, mostly). `Failure`'s words and the player's come from one place (`api/failure.rs`); the web's are in
`web/src/lib/trouble.ts`.

A slow connection isn't an absent one. A read that hasn't begun to answer after 3 s is asked over a new connection too,
because a phone's old connection may have died without a word.

## Mirror

The mirror is a SQLite copy of the server's library and of your own data, at
`<data dir>/chorus/<host-port>/<user>/mirror.db`. It answers while the server can't. [MIRROR](MIRROR.md) describes its
tables, reads and writes.

A damaged file is replaced by a new one when the app starts. Unsent changes and plays, pins and the list of downloaded
songs are carried over from it as far as they can be read; the library comes again from the server.

Queries are checked at run time, not by `sqlx::query!`: the prepared query data in the repository belongs to the
server's schema.

### Snapshot

A client without a mirror copies the library in bulk (one that is far behind
[compares](MIRROR.md#looking-itself-over) instead): `GET /api/sync/snapshot/{kind}` in
pages of 500. Pages follow ids, not offsets, so a row deleted between two pages can't shift the next one. Rows the walk
didn't see are removed at its end.

### Sync engine

One pass of `sync` does this:

1. It asks for what changed: `GET /api/sync?since=<cursor>&limit=2000`.
2. It maps each change to the documents that show it, through one exhaustive `match` on `Change`.
3. It fetches those documents, up to 64 in one `POST /api/batch` and two batches at a time.
4. It writes the documents and the new cursor in one transaction. After a crash the pass repeats, and nothing is half
   applied.
5. It continues while the server has more.

| Limit | Value |
|---|---|
| Behind by more than this, the client compares its copy instead | 2,000 changes |
| Single requests at a time | 8 |
| A failed request is asked again | 7 times, from 500 ms doubling to 30 s |
| Wait the server may ask for (`Retry-After`) | 60 s at most |

A pass runs at start, when the server says something changed, every 5 minutes, and on demand.

## Player actor

The player is a tokio task. It owns the queue, the transport (idle, loading, playing, paused or stopped), the position
and the current play. The queue is a `chorus_domain::queue::Queue`, so an edit follows the same rules as on the server.

- **Commands** go in through `PlayerHandle`: edits of the queue, play, pause, next, previous, seek, volume, stop.
- **Snapshots** come out of a `watch` channel. A slow client sees only the newest. The position is republished once a
  second, and a client works out the values between from `position_at`.

| Rule | Value |
|---|---|
| `Previous` restarts the song | when more than 3 s of it have played |
| Quick skips | after the third in a row, nothing is loaded until a song stays 400 ms |
| Songs that fail one after another | playback stops after 3 |
| The next song is prepared | when 60 s are left |
| The next song can't be loaded without the server | asked again for about 10 minutes |

Every instruction to the audio engine carries a `LoadId`, and the engine's events carry it back. An event of an older
load is ignored, so pressing "next" at the very end of a song can't skip twice.

`TrackSource` turns a track into something playable: a kept file first, else a freshly signed URL. This never blocks the
command loop.

### Play events

Only the player knows both the transport and the queue, so it writes the plays that become listens
([SCROBBLES](SCROBBLES.md)).

| What happened | Event |
|---|---|
| A song starts | `started`, with a new play id |
| Pause, resume, seek | `paused`, `resumed`, `seeked` |
| The song ends | `ended` with `completed` |
| Next, or another song is chosen | `ended` with `skipped` |
| Stop, or another device takes over | `ended` with `stopped` |
| The engine fails | `ended` with `error`; it never counts as a skip |

The times of one play come from a monotonic clock, so a clock that is set during a song can't make time run backwards.

## Queue sync

The server keeps the queue that all your devices share. The player keeps three things:

| Part | Is |
|---|---|
| `base` | the last queue the server confirmed |
| `pending` | edits it hasn't confirmed |
| `local` | `base` with `pending` applied: what plays and shows |

Every edit is applied to `local` at once, and one edit at a time is sent to `POST /api/queue`.

| Answer | What happens |
|---|---|
| 200 | the edit is confirmed, and the answer becomes `base` |
| 409: the queue has changed | the server's queue becomes `base`, and the pending edits are applied to it again |
| Refused | the edit is dropped, and the snapshot carries the reason |
| `Retry` | sent again after 1 s, doubling to 30 s |
| 401, 403 | held until the next login |

- **Your edits are replayed, never discarded.** Edits made offline are applied on top of what other devices did
  meanwhile. One that no longer fits, such as removing a song that is already gone, is dropped with a notice.
- **A move finds its place again** by the songs that were around it, in a queue that changed meanwhile
  ([RADIO](RADIO.md#what-a-person-placed-stays)).
- **Entry ids** made on the device are provisional. When the server gives others, pending edits and the playing entry
  are renamed, and playback goes on.
- **A restart keeps the pending edits:** they are in the mirror's `queue_pending` row.
- **An edit whose answer was lost** counts as confirmed when the server's queue already holds its songs.
- **An edit refused because the sign-in ended** waits, and goes out as soon as the server lets the queue be read again.

## AudioBackend

The player talks to sound through the trait `AudioBackend`: `load`, `preload`, `play`, `pause`, `seek`, `stop`,
`set_volume`, `position`. It never blocks. Events come back over a channel.

| Implementation | Use |
|---|---|
| `Engine` on a device | the default sound card |
| `Engine` as `Silent` | real time without sound |
| `Engine` as `Wav` | writes a 32-bit float WAV file |
| `FakeBackend` | tests with a clock moved by hand, and `--audio none` |

The engine decodes with symphonia, and with libopus for Opus. rubato resamples when a file's rate differs from the
output's; where a song of the same rate follows, one resampler runs on into it, so the seam isn't heard.

- **Threads.** A worker thread decodes into a ring of about half a second. The sound card's callback reads from it and
  never blocks, allocates or locks. Streams are read on threads of their own, ahead of what sounds
  ([READ-AHEAD](READ-AHEAD.md)).
- **Events match what is heard.** Markers in the ring say where a song starts and ends, and act when the reader reaches
  them.
- **Gapless.** The next song is decoded into the same ring right after the last sample.
- **Seeking** lands on the exact sample. After a seek the decoder starts 200 ms earlier for Opus and 50 ms earlier for
  MP3, because those codecs need earlier sound to settle.
- **The device goes away.** The engine opens the new default device and plays on. Without one it looks again every
  second.
- **Surround** of 3 to 8 channels becomes stereo.

### Sound

The settings are kept on the device in `sound.toml`.

| Setting | Values |
|---|---|
| Loudness | off, per song, per album (ReplayGain), with a preamp |
| Crossfade | 0 to 12 s in steps of 2; never between songs that follow each other on an album |
| Equaliser | presets over 10 bands, ±12 dB |
| Speed | 0.5× to 2× at the same pitch |

A pause fades out over 150 ms, and playing fades in over 30 ms.

## Outbox

`outbox` keeps plays until the server has them. An event is written to SQLite before anything else happens with it.

- Events are sent oldest first, at most 500 in a request, and deleted once the server has confirmed them. Sending one
  twice is harmless: the server knows them by play and number.
- When a batch is refused, its plays are sent one by one. The ones still refused go to `play_outbox_refused` with the
  reason.
- A failure is tried again after 1 s, doubling to 5 minutes, and at once when the server is back.
- A batch says when it was sent by the device's clock, so the server can correct a clock that is wrong.

Other changes made offline have an outbox of their own: [MIRROR §Writes](MIRROR.md#writes).

## The offline plan

What a client can do without the server, for each API operation, and the call behind it.

- **mirror:** a read the local mirror answers, with the server's own answer.
- **derived:** a read put together from the mirror, which says a little less than the server's
  ([MIRROR](MIRROR.md#flat-pages)).
- **kept:** a read answered with what this device was told the last time, if it was.
- **queued:** a write that works offline. It shows at once and is sent in order when the server is there: the changes
  of `writes::Op`, plays, and edits of the queue.
- **online:** it needs the server. Offline the call fails at once, and a client shows it as unavailable. Most deletes,
  changes of playlist members, curation, administration and logins are here.

**Why deletes and member changes aren't queued:** sent late, they could undo what somebody else did meanwhile.

The desktop app's bridge ([APP](APP.md#3-the-bridge)) follows the same table: without the server it answers the page's
reads as the table says.

`crates/chorus-client-core/tests/it/parity.rs` compares this table with the code. Every operation of the OpenAPI
document must be in it exactly once, so a new route needs a row, and every read is asked as the bridge asks it.

| Operation | Route | Offline | client-core |
|---|---|---|---|
| `account_change_password` | `PUT /api/me/password` | online | — (browser only, or a person's own account action) |
| `account_create_device` | `POST /api/devices` | online | — (browser only, or a person's own account action) |
| `account_device_password` | `GET /api/devices/{id}/password` | online | — (browser only, or a person's own account action) |
| `account_revoke_device` | `DELETE /api/devices/{id}` | online | — (browser only, or a person's own account action) |
| `account_device_admin` | `POST /api/devices/{id}/admin` | online | — (browser only, or a person's own account action) |
| `alerts` | `GET /api/alerts` | online | `alerts` (an `alerts` sync change bumps `SyncView::alerts`; apps ask again) |
| `bring_playlist` | `POST /api/playlists/exports/{id}` | online | `bring_playlist` |
| `discogs_page` | `GET /api/discogs/{kind}/{id}` | online | `discogs_page` (never kept: Discogs' terms) |
| `discogs_list` | `GET /api/discogs/{kind}/{id}/list` | online | `discogs_list` (editions or records, page by page) |
| `discogs_search` | `GET /api/discogs/search` | online | `discogs_search` |
| `discover_search` | `GET /api/discover/search` | online | `discover_search`, `discover::search` (the server searches; remote hits are stateless, DISCOVERY.md §6) |
| `discover_materialise` | `POST /api/discover/materialise` | online | `materialise` (a `discover::Row`'s `hit` becomes a track; `Library::note` names it until the mirror has it) |
| `look_at_export` | `POST /api/playlists/exports` | online | `look_at_export` |
| `look_at_playlist_link` | `POST /api/playlists/exports/link` | online | `look_at_playlist_link` |
| `taste_map` | `GET /api/discover/map` | online | `taste_map` (one's music as a map; `made_at` null: not made yet) |
| `discover_home` | `GET /api/discover/home` | online | `discover_home` (shelves with why; skip kinds you don't know) |
| `discover_related_artists` | `GET /api/discover/artists/{id}/related` | online | `related_artists` (most aren't in the library) |
| `discover_album` | `GET /api/discover/album` | online | `full_album` (every track, each with how it plays; `complete: false` means there may be more) |
| `discover_artist_songs` | `GET /api/discover/artist/songs` | online | `artist_songs` (what an artist is known for, at most ten) |
| `discover_concerts` | `GET /api/discover/concerts` | online | `concerts` (whole concerts on YouTube, each as one long song) |
| `discover_artist_info` | `GET /api/discover/artist/info` | online | `found_artist_info` (a text about an artist the library doesn't have, and links) |
| `discover_album_info` | `GET /api/discover/album/info` | online | `found_album_info` (the same of an album) |
| `discover_artist` | `GET /api/discover/artist` | online | `full_artist` (every album, missing ones too) |
| `discover_find` | `POST /api/discover/find` | online | `find_song` (asks the providers; a person chooses when it is unsure) |
| `discover_save_album` | `POST /api/discover/save` | online | `save_album` (the server must read the album's list) |
| `discover_dismiss_artist` | `POST /api/discover/dismiss` | online | `dismiss_artist` ("not interested") |
| `follow_playlist` | `POST /api/playlists/follow` | online | — (the web's; the phone doesn't have it yet) |
| `put_on_listenbrainz` | `PUT /api/playlists/{id}/listenbrainz` | online | — (the web's; the phone doesn't have it yet) |
| `take_off_listenbrainz` | `DELETE /api/playlists/{id}/listenbrainz` | online | — (the web's; the phone doesn't have it yet) |
| `track_waveform` | `GET /api/library/tracks/{id}/waveform` | online | `track_waveform` (offline: a plain position bar; a stream the app reads past the server is drawn by `audio/drawn.rs`) |
| `track_skips` | `GET /api/library/tracks/{id}/skips` | online | `track_skips` (the player asks for a `streamed` track and jumps over the parts) |
| `track_look_up` | `GET /api/library/tracks/{id}/look-up` | online | `track_look_up` (`lookup::LookUps` asks YouTube with it; the player and the offline worker fall back to the server, CLIENT-LOOKUPS.md) |
| `discover_providers` | `GET /api/discover/providers` | online | `discover_providers`, `discover::providers` (live provider and extractor health) |
| `add_entries` | `POST /api/playlists/{id}/entries` | queued | Op::AddEntries (`add_entries` sends it) |
| `admin_libraries` | `GET /api/admin/libraries` | online | `admin_libraries` |
| `admin_add_library` | `POST /api/admin/libraries` | online | `admin_add_library` |
| `admin_set_library` | `PATCH /api/admin/libraries/{id}` | online | `admin_set_library` |
| `admin_remove_library` | `DELETE /api/admin/libraries/{id}` | online | `admin_remove_library` |
| `admin_use_library` | `PUT /api/admin/users/{user}/library` | online | `admin_use_library` |
| `admin_add_library_dir` | `POST /api/admin/library-dirs` | online | `admin_add_library_dir` |
| `admin_create_user` | `POST /api/admin/users` | online | — (browser only, or a person's own account action) |
| `admin_devices` | `GET /api/admin/devices` | online | — (browser only, or a person's own account action) |
| `admin_extractor` | `GET /api/admin/extractor` | online | `admin_extractor` (`chorusd extract status`) |
| `admin_extractor_hold` | `POST /api/admin/extractor/hold` | online | `set_extractor_hold` (`chorusd extract hold`/`release`) |
| `admin_extractor_check` | `POST /api/admin/extractor/check` | online | `check_extractor` (`chorusd extract update`) |
| `admin_extractor_set_cookies` | `PUT /api/admin/extractor/cookies` | online | `upload_youtube_cookies` |
| `admin_extractor_remove_cookies` | `DELETE /api/admin/extractor/cookies` | online | `remove_youtube_cookies` |
| `admin_overview` | `GET /api/admin/overview` | online | `admin_overview` (SERVER-PAGE.md) |
| `admin_storage` | `GET /api/admin/storage` | online | `admin_storage` |
| `look_at_disc` | `POST /api/discs/look` | online | `look_at_disc` |
| `own_songs` | `POST /api/own-songs` | online | `own_songs` |
| `copy_disc` | `POST /api/discs/copies` | online | `copy_disc` (`disc_copy` reads and sends) |
| `copy_disc_song` | `POST /api/discs/copies/{id}/songs/{number}` | online | `copy_disc_song` |
| `begin_upload` | `POST /api/uploads` | online | `begin_upload` |
| `send_upload` | `POST /api/uploads/{id}` | online | `send_upload` |
| `give_up_upload` | `DELETE /api/uploads/{id}` | online | `give_up_upload` |
| `bandcamp` | `GET /api/bandcamp` | online | `bandcamp` |
| `bandcamp_lists` | `GET /api/bandcamp/lists` | online | `bandcamp_lists` |
| `bandcamp_notes` | `GET /api/bandcamp/notes` | online | `bandcamp_notes` |
| `connect_bandcamp` | `PUT /api/bandcamp` | online | `connect_bandcamp` |
| `set_bandcamp` | `PATCH /api/bandcamp` | online | `set_bandcamp` |
| `disconnect_bandcamp` | `DELETE /api/bandcamp` | online | `disconnect_bandcamp` |
| `fetch_purchases` | `POST /api/bandcamp/fetch` | online | `fetch_purchases` |
| `admin_discs` | `GET /api/admin/discs` | online | `admin_discs` |
| `admin_copy_disc_again` | `POST /api/admin/discs/{id}/again` | online | `admin_copy_disc_again` |
| `admin_empty_cache` | `POST /api/admin/storage/{cache}/empty` | online | `admin_empty_cache` |
| `admin_sources` | `GET /api/admin/sources` | online | `admin_sources` |
| `admin_log` | `GET /api/admin/log` | online | `admin_log` |
| `wrapped` | `GET /api/wrapped` | online | `wrapped` |
| `services` | `GET /api/services` | online | `services` |
| `report` | `POST /api/reports` | online | `report` |
| `admin_reports` | `GET /api/admin/reports` | online | `admin_reports` |
| `admin_finish_report` | `POST /api/admin/reports/{report}/done` | online | `admin_finish_report` |
| `admin_background` | `GET /api/admin/background` | online | `admin_background` |
| `admin_run_background` | `POST /api/admin/background/run` | online | `admin_run_background` |
| `admin_stop_background` | `POST /api/admin/background/stop` | online | `admin_stop_background` |
| `admin_import_playlist_dir` | `POST /api/admin/playlists/imports` | online | — (browser only, or a person's own account action) |
| `admin_library_dirs` | `GET /api/admin/library-dirs` | online | `admin_library_dirs` |
| `admin_logout_user` | `POST /api/admin/users/{user}/logout` | online | — (browser only, or a person's own account action) |
| `admin_remove_library_dir` | `DELETE /api/admin/library-dirs/{id}` | online | `admin_remove_library_dir` |
| `admin_revoke_device` | `DELETE /api/admin/devices/{id}` | online | — (browser only, or a person's own account action) |
| `admin_set_admin` | `PUT /api/admin/users/{user}/admin` | online | — (browser only, or a person's own account action) |
| `admin_set_guest` | `PUT /api/admin/users/{user}/guest` | online | — (browser only, or a person's own account action) |
| `admin_set_disabled` | `PUT /api/admin/users/{user}/disabled` | online | — (browser only, or a person's own account action) |
| `admin_delete_user` | `DELETE /api/admin/users/{user}` | online | — (browser only, or a person's own account action) |
| `admin_restore_user` | `POST /api/admin/users/{user}/restore` | online | — (browser only, or a person's own account action) |
| `admin_set_library_dir` | `PATCH /api/admin/library-dirs/{id}` | online | `admin_set_library_dir` |
| `admin_set_password` | `PUT /api/admin/users/{user}/password` | online | — (browser only, or a person's own account action) |
| `admin_settings` | `GET /api/admin/settings` | online | `admin_settings` |
| `admin_sinks` | `GET /api/admin/sinks` | online | — (browser only, or a person's own account action) |
| `set_lastfm_app` | `PUT /api/admin/lastfm` | online | — (browser only, or a person's own account action) |
| `admin_sync_playlist_files` | `POST /api/admin/playlist-files/sync` | online | — (browser only, or a person's own account action) |
| `admin_users` | `GET /api/admin/users` | online | — (browser only, or a person's own account action) |
| `album` | `GET /api/library/albums/{id}` | derived | `album` |
| `albums` | `GET /api/library/albums` | derived | `albums_after` |
| `artist` | `GET /api/library/artists/{id}` | derived | `artist` |
| `artist_image` | `GET /artist-image/{id}` | online | a signed URL the UI fetches |
| `artists` | `GET /api/library/artists` | derived | `artists_after` |
| `changes` | `GET /api/sync` | online | `sync` |
| `clear_copy_pin` | `DELETE /api/copy-pins/{recording}` | online | `set_copy_pin` |
| `copy_pins` | `GET /api/copy-pins` | online | `copy_pins` |
| `copy_playlist` | `POST /api/playlists/{id}/copy` | online | `copy_playlist` |
| `copy_rules` | `GET /api/copy-rules` | mirror | `copy_rules` online; `Reads` answers from the mirror offline |
| `cover` | `GET /cover/{id}` | online | a signed URL the player or UI fetches |
| `found_cover` | `GET /cover/found/{token}` | online | a signed URL the player or UI fetches: the picture of a search row |
| `create_folder` | `POST /api/playlist-folders` | online | `create_folder` |
| `create_playlist` | `POST /api/playlists` | queued | Op::CreatePlaylist (`create_playlist_as` sends it); a smart one or one in a folder is online |
| `preview_smart_playlist` | `POST /api/playlists/preview` | online | `preview_smart_playlist` |
| `decide_review` | `POST /api/reviews/{id}` | online | `decide_review` |
| `decide_reviews` | `POST /api/reviews/batch` | online | `decide_reviews` |
| `delete` | `DELETE /api/likes/{recording}` | queued | Op::Like (`set_like` sends it) |
| `delete_copy_rule` | `DELETE /api/copy-rules/{id}` | online | `delete_copy_rule` |
| `deleted_imports` | `GET /api/playlists/deleted-imports` | online | `deleted_imports` |
| `deleted_playlists` | `GET /api/playlists/deleted` | online | `deleted_playlists` |
| `delete_folder` | `DELETE /api/playlist-folders/{id}` | online | `delete_folder` |
| `delete_listen` | `DELETE /api/listens/{id}` | online | `delete_listen` |
| `delete_playlist` | `DELETE /api/playlists/{id}` | online | `delete_playlist` |
| `device_approve` | `POST /api/auth/device/approve` | online | — (browser only, or a person's own account action) |
| `device_deny` | `POST /api/auth/device/deny` | online | — (browser only, or a person's own account action) |
| `device_pending` | `POST /api/auth/device/pending` | online | — (browser only, or a person's own account action) |
| `device_sign_out` | `POST /api/device/sign-out` | online | `sign_out` |
| `device_start` | `POST /api/auth/device/start` | online | `pair_start` |
| `device_stream_quality` | `GET /api/devices/{id}/stream-quality` | online | `device_stream_quality` (this device's own; `account_settings::device_quality`) |
| `device_token` | `POST /api/auth/device/token` | online | `pair_poll` |
| `edit` | `POST /api/queue` | queued | queue intents (`queue_sync`) (`edit_queue` sends it) |
| `past_queues` | `GET /api/queue/past` | online | `past_queues` |
| `past_queue` | `GET /api/queue/past/{id}` | online | `past_queue` |
| `edit_artist` | `PATCH /api/library/artists/{id}` | online | `edit_artist` |
| `edit_copy` | `PATCH /api/library/copies/{id}` | online | `edit_copy` |
| `edit_recording` | `PATCH /api/library/recordings/{id}` | online | `edit_recording` |
| `file_tags` | `POST /api/file-tags` | online | `file_tags` |
| `preview_tag_write` | `POST /api/tag-writes` | online | `preview_tag_write` |
| `apply_tag_write` | `POST /api/tag-writes/{id}/apply` | online | `apply_tag_write` |
| `undo_tag_write` | `POST /api/tag-writes/{id}/undo` | online | `undo_tag_write` |
| `undo_tag_write_files` | `POST /api/tag-writes/{id}/undo-files` | online | `undo_tag_write_files` |
| `edit_release` | `PATCH /api/library/releases/{id}` | online | `edit_release` |
| `edit_release_group` | `PATCH /api/library/release-groups/{id}` | online | `edit_release_group` |
| `entity_history` | `GET /api/library/{kind}/{id}/history` | online | `entity_history` |
| `events` | `GET /api/events` | online | `events` |
| `exclude` | `PUT /api/exclusions/{kind}/{id}` | queued | Op::Exclude (`set_exclusion` sends it) |
| `exclusions` | `GET /api/exclusions` | mirror | `exclusions` online; `Reads` answers from the mirror offline |
| `get` | `GET /api/queue` | mirror | `queue` online; `Reads` answers from the mirror offline |
| `get_artist_profile` | `GET /api/library/artists/{id}/profile` | mirror | `artist_profile` online; `Reads` answers from the mirror offline |
| `get_playlist` | `GET /api/playlists/{id}` | mirror | `playlist` online; `Reads` answers from the mirror offline |
| `get_recording` | `GET /api/library/recordings/{id}` | mirror | `recording` online; `Reads` answers from the mirror offline |
| `get_release` | `GET /api/library/releases/{id}` | mirror | `release` online; `Reads` answers from the mirror offline |
| `album_people` | `GET /api/library/releases/{id}/people` | online | `album_people` (who took part, by Discogs' public file) |
| `get_release_group` | `GET /api/library/release-groups/{id}` | mirror | `release_group` online; `Reads` answers from the mirror offline |
| `get_review` | `GET /api/reviews/{id}` | online | `review` |
| `import_get` | `GET /api/imports/{id}` | online | `import` |
| `import_list` | `GET /api/imports` | online | `imports` |
| `import_start` | `POST /api/imports` | online | `start_import` |
| `include` | `DELETE /api/exclusions/{kind}/{id}` | queued | Op::Exclude (`set_exclusion` sends it) |
| `jobs_status` | `GET /api/admin/jobs` | online | — (browser only, or a person's own account action) |
| `library_stats` | `GET /api/library/stats` | online | `library_stats` |
| `link` | `PUT /api/listens/links/{key}` | online | `link_text` |
| `list` | `GET /api/likes` | mirror | `likes` online; `Reads` answers from the mirror offline |
| `list_credit_rules` | `GET /api/library/credit-rules` | online | `credit_rules` |
| `find_listen` | `POST /api/listens/links/{key}/find` | online | `find_listen` |
| `heard_albums` | `GET /api/listens/albums` | online | `heard_albums` |
| `heard_songs` | `GET /api/listens/songs` | online | `heard_songs` |
| `play_counts` | `GET /api/listens/counts` | online | `play_counts` |
| `song_played` | `GET /api/listens/songs/{id}` | online | `song_played` |
| `artist_played` | `GET /api/listens/artists/{id}` | online | `artist_played` |
| `heard_artists` | `GET /api/listens/artists` | online | `heard_artists` |
| `listen_stats` | `GET /api/listens/stats` | online | `listen_stats` |
| `listen_recap` | `GET /api/listens/recap` | online | `listen_recap` |
| `listens` | `GET /api/listens` | online | `listens` |
| `playing_now` | `GET /api/listens/now` | online | `playing_now` |
| `list_history` | `GET /api/history` | online | `history` |
| `list_playlists` | `GET /api/playlists` | mirror | `playlists` online; `Reads` answers from the mirror offline |
| `list_recording_copies` | `GET /api/library/recordings/{id}/copies` | mirror | `recording_copies` online; `Reads` answers from the mirror offline |
| `list_recording_versions` | `GET /api/library/recordings/{id}/versions` | online | `recording_versions` |
| `recording_genres` | `GET /api/library/recordings/{id}/genres` | online | `recording_genres` (only the page that corrects them asks) |
| `find_entry` | `POST /api/playlists/{id}/entries/find` | online | `find_entry` (the server searches the providers) |
| `list_recording_lyrics` | `GET /api/library/recordings/{id}/lyrics` | kept | `recording_lyrics`; `lyrics::LyricsStore` keeps each answer on disk, so a song heard online shows its words offline (LYRICS.md §9) |
| `fetch_recording_lyrics` | `POST /api/library/recordings/{id}/lyrics/fetch` | online | `fetch_recording_lyrics`; `LyricsStore` asks once per song per session when it has nothing synced (the server's provider looks it up now) |
| `say_recording_lyrics` | `PUT /api/library/recordings/{id}/lyrics` | online | `say_recording_lyrics` (`LyricsStore::say` keeps the answer on disk too) |
| `write_own_lyrics` | `PUT /api/library/recordings/{id}/lyrics/own` | online | `write_own_lyrics` (the desktop app's page keeps the answer on disk through `LyricsStore::heard`) |
| `choose_artist_picture` | `PUT /api/library/artists/{id}/picture` | online | `choose_picture` |
| `unchoose_artist_picture` | `DELETE /api/library/artists/{id}/picture` | online | `unchoose_picture` |
| `choose_album_cover` | `PUT /api/library/release-groups/{id}/picture` | online | `choose_picture` |
| `unchoose_album_cover` | `DELETE /api/library/release-groups/{id}/picture` | online | `unchoose_picture` |
| `list_release_groups` | `GET /api/library/release-groups` | mirror | `release_groups, release_groups_after` online; `Reads` answers from the mirror offline |
| `list_reviews` | `GET /api/reviews` | online | `reviews` |
| `downloads` | `GET /api/downloads` | online | `downloads` |
| `ask_downloads` | `POST /api/downloads` | online | `ask_downloads` (the server fetches in the background) |
| `forget_download` | `DELETE /api/downloads/{id}` | online | `forget_download` |
| `clear_downloads` | `POST /api/downloads/clear` | online | `clear_downloads` |
| `preview_download_pattern` | `POST /api/downloads/preview` | online | `preview_download_pattern` (admin: the server's library folders) |
| `streams` | `GET /api/streams` | online | `streams` (how the playing streams are going now) |
| `logout` | `POST /auth/logout` | online | — (browser only, or a person's own account action) |
| `logout_everywhere` | `POST /api/me/logout` | online | — (browser only, or a person's own account action) |
| `match_entry` | `POST /api/playlists/{id}/entries/match` | online | `match_entry` |
| `me` | `GET /api/me` | online | `whoami` |
| `merge_entities` | `POST /api/merges` | online | `merge` |
| `methods` | `GET /api/auth/methods` | online | `methods` |
| `move_entry` | `POST /api/playlists/{id}/entries/move` | queued | Op::MoveEntries (`move_entries` sends it) |
| `like_all` | `POST /api/playlists/{id}/like-all` | online | `like_all` (one server transaction over every entry) |
| `move_track` | `POST /api/library/tracks/{id}/move` | online | `move_track` |
| `my_devices` | `GET /api/devices` | online | — (browser only, or a person's own account action) |
| `my_journal` | `GET /api/me/journal` | online | `my_journal` |
| `my_settings` | `GET /api/me/settings` | mirror | `my_settings` online; `Reads` answers from the mirror offline |
| `oidc_callback` | `GET /auth/oidc/callback` | online | — (browser only, or a person's own account action) |
| `oidc_device_exchange` | `POST /api/auth/oidc/device-exchange` | online | `idp_exchange` |
| `oidc_login` | `GET /auth/oidc/login` | online | — (browser only, or a person's own account action) |
| `password_login` | `POST /auth/login` | online | — (browser only, or a person's own account action) |
| `patch_folder` | `PATCH /api/playlist-folders/{id}` | online | `patch_folder` |
| `patch_playlist` | `PATCH /api/playlists/{id}` | queued | Op::RenamePlaylist, Op::PinPlaylist (`patch_playlist` sends them); its folder and rules are online |
| `album_archive` | `GET /api/library/albums/{id}/archive` | online | a ZIP a browser saves |
| `own_data` | `GET /api/data` | online | `own_data` |
| `playlist_archive` | `GET /api/playlists/{id}/archive` | online | a ZIP a browser saves |
| `list_recording_playlists` | `GET /api/library/recordings/{id}/playlists` | online | `playlists_holding`: a hint when a song is added |
| `playlist_history` | `GET /api/playlists/{id}/history` | online | `playlist_history` |
| `playlist_cover` | `GET /cover/playlist/{id}` | online | a signed URL the player or UI fetches |
| `post_events` | `POST /api/plays` | queued | the play-event outbox (`post_plays` sends it) |
| `put` | `PUT /api/likes/{recording}` | queued | Op::Like (`set_like` sends it) |
| `put_credit_rule` | `PUT /api/library/credit-rules` | online | `put_credit_rule` |
| `random_tracks` | `GET /api/library/random-tracks` | online | `random_tracks` |
| `radio` | `GET /api/radio` | online | `radio` |
| `mix_around` | `GET /api/library/mix-around` | online | — (apps of 0.0.17 and before; now `start_radio`) |
| `start_radio` | `POST /api/radio` | online | `start_radio` |
| `turn_radio` | `PUT /api/radio` | online | `turn_radio` |
| `stop_radio` | `DELETE /api/radio` | online | `stop_radio` |
| `taste` | `GET /api/taste` | online | `taste` |
| `say_artist` | `PUT /api/taste/artists/{id}` | online | `say_artist` |
| `forget_artist` | `DELETE /api/taste/artists/{id}` | online | `forget_artist` |
| `forget_taste` | `DELETE /api/taste` | online | `forget_taste` |
| `say_genre` | `PUT /api/taste/genres` | online | `say_genre` |
| `genres` | `GET /api/genres` | derived | `genres` |
| `genre_index` | `GET /api/genres/index` | online | `genre_index` |
| `genre_tracks` | `GET /api/genres/{id}/tracks` | derived | `genre_tracks` |
| `genre_albums` | `GET /api/genres/{id}/albums` | derived | `genre_albums` |
| `hidden_genres` | `GET /api/genres/hidden` | online | `hidden_genres` |
| `edit_genre` | `PATCH /api/genres/{id}` | online | `edit_genre` (two are made one with `merge`) |
| `composers` | `GET /api/composers` | derived | `composers` |
| `composer_tracks` | `GET /api/composers/{id}/tracks` | derived | `composer_tracks` |
| `album_years` | `GET /api/library/years` | online | `album_years` |
| `label_albums` | `GET /api/labels/albums` | online | `label_albums` |
| `series` | `GET /api/series/{id}` | online | `series` |
| `holed_albums` | `GET /api/library/holes` | online | `holed_albums` |
| `lossy_albums` | `GET /api/library/lossy` | online | `lossy_albums` |
| `spare_files` | `GET /api/library/spare` | online | `spare_files` |
| `wanted` | `GET /api/wanted` | online | `wanted` |
| `want_album` | `POST /api/wanted` | online | `want_album` |
| `forget_wanted` | `DELETE /api/wanted/{id}` | online | `forget_wanted` |
| `follow_artist` | `POST /api/wanted/artists` | online | `follow_artist` |
| `unfollow_artist` | `DELETE /api/wanted/artists/{id}` | online | `unfollow_artist` |
| `artist_info` | `GET /api/library/artists/{id}/info` | online | `artist_info` |
| `artist_appears_on` | `GET /api/library/artists/{id}/appears-on` | online | `artist_appears_on` |
| `batch` | `POST /api/batch` | online | — (the web page's own) |
| `release_group_info` | `GET /api/library/release-groups/{id}/info` | online | `release_group_info` |
| `recording_info` | `GET /api/library/recordings/{id}/info` | online | `recording_info` (the story of a song) |
| `release_group_genres` | `GET /api/library/release-groups/{id}/genres` | online | `release_group_genres` (only the page that corrects them asks) |
| `entity_sources` | `GET /api/metadata/{kind}/{id}/sources` | online | `entity_sources` (claim lists are large; the mirror keeps the shown values: METADATA.md §17 Q7) |
| `metadata_sources` | `GET /api/metadata/sources` | online | `metadata_sources` |
| `metadata_record` | `GET /api/metadata/records/{source}/{kind}/{external_id}` | online | `metadata_record` |
| `metadata_lookup` | `POST /api/metadata/lookup` | online | `metadata_lookup` (asks the source now) |
| `link_entity_source` | `POST /api/metadata/{kind}/{id}/links` | online | `link_entity_source` (curate) |
| `unlink_entity_source` | `DELETE /api/metadata/{kind}/{id}/links/{source}` | online | `unlink_entity_source` (curate) |
| `use_entity_claim` | `POST /api/metadata/{kind}/{id}/fields/{field}/use` | online | `use_entity_claim` (curate) |
| `rate` | `PUT /api/ratings/{kind}/{id}` | queued | Op::Rate (`set_rating` sends it) |
| `ratings` | `GET /api/ratings` | mirror | `ratings` online; `Reads` answers from the mirror offline |
| `remove_entries` | `POST /api/playlists/{id}/entries/remove` | queued | Op::RemoveEntries (`remove_entries` sends it) |
| `resolve` | `POST /api/listens/resolve` | online | `resolve_listens` |
| `romanise` | `POST /api/romanise` | online | `romanise` |
| `restore_playlist` | `POST /api/playlists/deleted/{id}/restore` | online | `restore_playlist` |
| `restore_import` | `POST /api/playlists/deleted-imports/restore` | online | `restore_import` |
| `scan_status` | `GET /api/admin/scans` | online | `scan_status` |
| `search` | `GET /api/search` | derived | `search` |
| `set_admin_settings` | `PATCH /api/admin/settings` | online | `set_admin_settings` |
| `set_copy_pin` | `PUT /api/copy-pins/{recording}` | online | `set_copy_pin` |
| `set_copy_rule` | `PUT /api/copy-rules` | online | `set_copy_rule` |
| `set_curator` | `PUT /api/admin/users/{user}/curate` | online | — (browser only, or a person's own account action) |
| `set_device_stream_quality` | `PUT /api/devices/{id}/stream-quality` | online | `set_device_stream_quality` (this device's own) |
| `set_member` | `PUT /api/playlists/{id}/members` | online | `set_member` |
| `set_my_settings` | `PATCH /api/me/settings` | online | `set_my_settings` |
| `shuffled` | `GET /api/library/shuffled` | online | `shuffled` |
| `sink_disable` | `POST /api/sinks/{account}/disable` | online | `set_sink_enabled` |
| `sink_enable` | `POST /api/sinks/{account}/enable` | online | `set_sink_enabled` |
| `sink_lastfm_finish` | `POST /api/sinks/lastfm/finish` | online | `lastfm_finish` |
| `sink_lastfm_start` | `POST /api/sinks/lastfm/start` | online | `lastfm_start` |
| `sink_list` | `GET /api/sinks` | online | `sinks` |
| `sink_past` | `GET /api/sinks/{account}/past` | online | `past` |
| `sink_remove` | `DELETE /api/sinks/{account}` | online | `remove_sink` |
| `sink_retry` | `POST /api/sinks/{account}/retry` | online | `retry_sink` |
| `sink_send_past` | `POST /api/sinks/{account}/past` | online | `send_past` |
| `sink_set_listenbrainz` | `PUT /api/sinks/listenbrainz/token` | online | `set_listenbrainz_token` |
| `snapshot_artists` | `GET /api/sync/snapshot/artists` | online | `snapshot_artists` |
| `snapshot_recording_copies` | `GET /api/sync/snapshot/recording-copies` | online | `snapshot_recording_copies` |
| `snapshot_recordings` | `GET /api/sync/snapshot/recordings` | online | `snapshot_recordings` |
| `snapshot_release_groups` | `GET /api/sync/snapshot/release-groups` | online | `snapshot_release_groups` |
| `snapshot_releases` | `GET /api/sync/snapshot/releases` | online | `snapshot_releases` |
| `split_artist` | `POST /api/library/artists/{id}/split` | online | `split_artist` |
| `split_copies` | `POST /api/library/recordings/{id}/copies/split` | online | `split_copies` |
| `split_recording` | `POST /api/library/recordings/{id}/split` | online | `split_recording` |
| `split_release` | `POST /api/library/releases/{id}/split` | online | `split_release` |
| `split_release_group` | `POST /api/library/release-groups/{id}/split` | online | `split_release_group` |
| `star` | `PUT /api/stars/{kind}/{id}` | queued | Op::Star (`set_star` sends it) |
| `stars` | `GET /api/stars` | mirror | `stars` online; `Reads` answers from the mirror offline |
| `start_scan` | `POST /api/admin/scans` | online | `start_scan` |
| `cancel_scan` | `DELETE /api/admin/scans` | online | `cancel_scan` |
| `stream` | `GET /stream/{id}` | online | a signed URL the player or UI fetches |
| `stream_copy` | `GET /stream/copies/{id}` | online | a signed URL the player or UI fetches |
| `suspicious` | `GET /api/listens/suspicious` | online | `suspicious` |
| `sync_sums` | `GET /api/sync/sums/{kind}` | online | `sync_sums` |
| `tell_kept` | `PUT /api/sync/kept` | online | `tell_kept` |
| `tag_write` | `GET /api/tag-writes/{id}` | online | `tag_write` |
| `tag_writes` | `GET /api/tag-writes` | online | `tag_writes` |
| `song_folders` | `GET /api/song-folders` | online | `song_folders` |
| `moves` | `GET /api/moves` | online | — (browser only, or a person's own account action) |
| `file_move` | `GET /api/moves/{id}` | online | — (browser only, or a person's own account action) |
| `move_rules` | `GET /api/moves/rules` | online | — (browser only, or a person's own account action) |
| `check_move_rules` | `POST /api/moves/rules/check` | online | — (browser only, or a person's own account action) |
| `preview_move` | `POST /api/moves` | online | — (browser only, or a person's own account action) |
| `apply_move` | `POST /api/moves/{id}/apply` | online | — (browser only, or a person's own account action) |
| `undo_move` | `POST /api/moves/{id}/undo` | online | — (browser only, or a person's own account action) |
| `steer_app` | `POST /api/apps/{device}/command` | online | `steer_app` |
| `hand_app` | `POST /api/apps/{device}/hand` | online | `hand_app` |
| `take_app` | `POST /api/apps/{device}/take` | online | `take_app` |
| `token` | `POST /api/auth/token` | online | `password_token` |
| `track` | `GET /api/library/tracks/{id}` | derived | `track` |
| `track_ids` | `GET /api/library/track-ids` | online | `track_ids` |
| `tracks` | `GET /api/library/tracks` | online | `tracks_after` |
| `transfer_playlist` | `PUT /api/playlists/{id}/owner` | online | `transfer_playlist` |
| `undo_admin_setting` | `POST /api/admin/settings/history/{id}/undo` | online | `undo_admin_setting` |
| `undo_event` | `POST /api/history/{id}/undo` | online | `undo_event` |
| `undo_my_change` | `POST /api/me/journal/{id}/undo` | online | `undo_my_change` |
| `undo_playlist_edit` | `POST /api/playlists/{id}/history/{edit}/undo` | online | `undo_playlist_edit` |
| `unlink` | `DELETE /api/listens/links/{key}` | online | `unlink_text` |
| `unlinked` | `GET /api/listens/unlinked` | online | `unlinked` |
| `unrate` | `DELETE /api/ratings/{kind}/{id}` | queued | Op::Rate (`set_rating` sends it) |
| `unstar` | `DELETE /api/stars/{kind}/{id}` | queued | Op::Star (`set_star` sends it) |

## Offline manager

`offline` keeps music on the device, in `files/` beside the mirror and nowhere else.

| What | How |
|---|---|
| Pins | albums, artists, playlists, songs and your loved songs; kept until you unpin them |
| Smart cache | the next 5 songs of the queue and what played lately; on by default |
| Limit of the smart cache | 2 GB unless you choose 1, 5, 10, 20 or 50 GB; the least recently played go first |
| Room left on the device | 500 MB stay free. Songs of the smart cache go for it first; then nothing downloads until there is room, and the Downloads screen says so |
| Format | Opus at 192 (default), 128 or 64 kbit/s |
| Downloads at a time | 2, on any network |

- **One file per recording.** A single and its album share the file, and it plays for every track of that song.
- **A download goes on where it stopped,** also after a restart. A part that isn't finished is kept for 7 days.
- **Covers and lyrics** of what is kept are kept too.
- **The player prefers a kept file.** A copy you chose for one play is streamed.

## Connect client

`connect` holds one socket to `/api/events` and translates between it and the player. [CONNECT](CONNECT.md) describes
the protocol and what a client keeps.

- It reconnects by itself. `ConnectHandle::awake()` tells it that the app came to the front or the network changed.
- `ConnectView` holds the devices, which one plays, and how current the queue is: `Checking`, `Remembered` or
  `Current`. Don't show the song of a queue that is still `Checking` as what plays.
- While another device plays, this one loads nothing, and edits only change the queue.

## Session, library, playing

`session::start(&Account, &Options)` wires one login together and returns a `Session` and its `Streams`.

| Option | Meaning |
|---|---|
| `audio` | `Device`, `Silent` or `None`; a device that can't be opened falls back to `Silent` |
| `connect` | whether to announce this device on Chorus Connect |
| `data_dir` | where the mirror, covers, lyrics and kept music go |

`Streams` carries the player's snapshots, Connect, the state of the sync, and problems to show. `Session::shutdown()`
takes 2 s at most.

At start the queue the mirror remembers is loaded, paused at its last position.

- **`library`** loads the mirror's albums, artists and playlists into memory, for lists that need no query.
- **`playing`** answers what a client draws: the position now, the current entry and the next ones.

## Pages, covers and settings

| Module | Notes |
|---|---|
| `cover` | keeps covers on disk within 256 MiB, not counting those of kept music, which are asked for until they are here, at most 1024 px a side. "No cover" is remembered for 30 s at first, up to an hour |
| `accent` | picks a colour from a cover and makes it readable on a dark or light ground (contrast 4.5:1) |
| `lyrics` | the server's lyrics, else the copy on the device; a line lights up 200 ms early ([LYRICS](LYRICS.md)) |
| `search` | waits up to 3 s for the server's ranked search, then uses the mirror |
| `explore`, `details` | the artist, album, playlist and song pages, from the mirror |
| `imports` | reads listening histories to upload, up to 1 GiB |
| `sleep` | pauses after 15, 30, 45, 60 or 90 minutes, or at the end of the track |
| `prefs` | a client's TOML files, written atomically; a broken file is reported with its line and never replaced |

## Threads

The core is async on tokio: the player, the sync and the outboxes are tasks. The sound card's callback and the decoder
have threads of their own, and touch neither tokio nor SQLite.

## Tests

- **Against a real server in process.** The tests in `tests/it/` run the real router over a real store. They cover
  signing in, sync, offline changes, Connect and streams.
- **Without a sound card.** Engine tests pull the output by hand and compare every sample, also across a gapless seam.
  ffmpeg makes their audio.
- **Shared examples.** `tests/view-examples.json` is checked by the core and by the web interface, so their rules for
  sorting and times agree ([WEB](WEB.md#23-shared-rules)).

## Limitations

- The terminal app has no screens for keeping music on the device [G-012].
