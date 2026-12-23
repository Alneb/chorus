# Capabilities: every feature through every layer [G-112]

The owner (2026-12-11): "expand the way we do tests so that features in the code propagate to all
clients, API etc, and gaps as well". **"Done" = server + native API + client-core + web (which is the
desktop app too); Subsonic where the protocol has a call. The Kotlin app has a table of its own
([ANDROID.md](ANDROID.md)).**

**The terminal app is frozen** (the owner, 2026-12-22: "make sure the basic things work"): it gets fixes,
no new features. A new row's TUI cell says `n/a (frozen)`, which needs no gap; the rows it already has
are still checked.

## The shape: a table the tests read
The matrix lives in this file, as one Markdown table: one row per user-visible feature, one column per
layer. The same pattern as CLIENT-CORE.md's offline plan, which `parity.rs` parses and checks
against the code. A test (`chorus-client-core/tests/it/capabilities.rs`, planned) parses the table
and fails when the table and the code disagree:

| Check | Fails when |
|---|---|
| every `operationId` in the API column exists in the OpenAPI document | a route was renamed or removed |
| every OpenAPI operation is in some row, or in the test's exemption list with a reason | a new route has no row yet: write it, so its client and web cells must be filled or gapped |
| every client-core cell names a `pub async fn` / `pub fn` that exists in `crates/chorus-client-core/src` | a client method is missing or renamed |
| every TUI cell names an `Action` variant in `crates/chorus-tui/src/action.rs` (or a view: `view:Settings`) | an action the terminal app has was renamed or lost |
| every Subsonic cell names a method the Subsonic dispatcher knows (`chorus-subsonic`'s method enum), or is `n/a` | a Subsonic method went missing |
| an empty layer (`—`) has a gap id `G-nnn` in the Gaps column, and that id is registered in GAPS.md | a layer is silently missing |
| the Web column is a gap id (until phase D) or a page of `web/src/pages` (`Album`) | — |

So a feature missing from a layer is either a failing check or a registered gap, never silent.

## Cell vocabulary
- `name`: the thing exists (an operationId, a client-core function, a TUI action).
- `n/a (why)`: the layer has no such concept (Subsonic has no playlist ownership transfer).
- `n/a (frozen)`: the terminal app has no such feature and gets none.
- `—`: missing; the row's Gaps cell must hold a registered gap for it.
- `n/a (automatic: …)`: the layer does it with no user action (client-core's player records a
  listen, the session syncs), so there is no action to name.
- `n/a (present outside …)`: the layer has it where the check can't name it: the TUI signs in at
  start-up (`chorus-tui/src/login.rs`, not an `Action`), and the bare M1 web pages live in
  `web/src/*.svelte`, not under `web/src/pages`. The cell says where, so a reader can check by hand.
- One Web gap per area: G-200 browsing and search, G-201 the player, G-202 playlists, G-203 a
  person's marks, G-204 curation, G-205 the account page, G-206 the admin pages (plus older ids
  where one already named the page: G-050, G-086, G-092, G-131, G-155).

## The matrix
Every API operation has a row since session 013; new rows come with new routes; `debt.py` counts the API operations with no row yet
(`capability_gaps`), and that number may only fall.

| Feature | API | Subsonic | client-core | TUI | Web | Gaps |
|---|---|---|---|---|---|---|
| Love / hate a song | `put`, `delete`, `list` | `star`, `unstar`, `getStarred2` | `set_like`, `likes` | `Love`, `Hate` | `Song`, `Songs` | G-203 |
| Rate a song, album or artist (a song's rating wins over love/hate) | `rate`, `unrate`, `ratings` | `setRating` | `set_rating`, `ratings`, `rate`, `rating` | `Rate1`, `Rate2`, `Rate3`, `Rate4`, `Rate5`, `Unrate` | `Song`, `Album`, `Artist` | G-203 |
| This device's stream quality | `device_stream_quality`, `set_device_stream_quality` | n/a (a Subsonic app is a device; its key's override applies) | `device_stream_quality`, `set_device_stream_quality` | `view:Settings` | `Settings` | G-205 |
| Alerts (an account needing credentials) | `alerts` | n/a | `alerts` | `view:Settings` | on every page, leading to `Settings` or `Server` | G-033 |
| Resumable listen imports | `import_start`, `import_list`, `import_get` | n/a | `start_import`, `imports`, `import`, `files_at`, `import_line` | `view:Settings` | `Settings` | G-131 |
| Hand a playlist over | `transfer_playlist` | n/a | `transfer_playlist` | `MemberOwner` | `Playlist` | G-131, G-202 |
| Browse albums and their editions | `list_release_groups`, `get_release_group`, `get_release` | `getAlbumList2`, `getAlbumList`, `getAlbum` | `release_groups`, `release_groups_after`, `release_group`, `release`, `album_page`, `arranged` | `ShowLibrary`, `OpenPage`, `LibraryFilter`, `Sort`, `view:Library`, `view:Page` | `Grid`, `Album` | G-200 |
| Artist pages (discography, credits) | `get_artist_profile` | `getArtists`, `getArtist`, `getIndexes`, `getMusicDirectory` | `artist_profile`, `artist_page` | `OpenPage`, `NextArtist`, `PrevArtist`, `view:Page` | `Artist` | G-200 |
| A song's details, its copies and its other versions at the providers | `get_recording`, `list_recording_copies`, `list_recording_versions` | `getSong` | `recording`, `recording_copies`, `recording_versions`, `copies`, `song_page` | `view:Page` | `Song` | G-200 |
| Library totals (files per codec) | `library_stats` | n/a (no such call) | `library_stats` | `view:Settings` | `Settings` | G-200 |
| The old album, artist and track lists (the model routes replace them) | `albums`, `album`, `artists`, `artist`, `tracks`, `track` | n/a (Subsonic keeps its own album view) | `albums_after`, `album`, `artists_after`, `artist`, `tracks_after`, `track` | n/a (the TUI browses the model documents in the mirror; `track` serves the player, see the play row) | n/a (the web is to use the model routes) | |
| A random mix (the user's shuffler over the library) | `random_tracks` | `getRandomSongs` | `random_tracks`, `play_mix` | `PlayMix` | `Home`, `Songs` | G-259, G-200 |
| A mix around a song, album or artist | `mix_around` | `getSimilarSongs`, `getSimilarSongs2`, `getTopSongs` | `mix_around` | `MixAround` | `Song`, `Album`, `Artist` | G-248 |
| The whole library shuffled, as ids, for a queue as long as the library | `shuffled` | n/a (`getRandomSongs` answers songs) | `shuffled` | n/a (`PlayMix` draws its own) | `Home`, `Songs`, `Genre` | |
| A sorted library as ids, so a song played from it queues the whole list | `track_ids` | n/a (a client pages through `search3` or an album list) | `track_ids` | n/a (it queues from its mirror) | `Songs` | |
| Many reads in one request | `batch` | n/a (Subsonic has no such call) | n/a (it reads its mirror; the app passes the web page's own through) | n/a (it reads the mirror) | n/a (no page of its own: every page reads through it) | |
| Browse by genre | `genres`, `genre_tracks`, `genre_albums`, `genre_index` | `getGenres`, `getSongsByGenre`, `getAlbumList2` | `genres`, `genre_tracks`, `genre_albums`, `genre_line` | `Genres`, `PlayMix` | `Genres`, `Genre` | G-200 |
| Browse by composer (the files' tags) | `composers`, `composer_tracks` | n/a (no such call) | `composers`, `composer_tracks`, `composer_line` | `Composers` | `Genres`, `Genre` | G-119 |
| Browse by year and decade | `album_years`, `albums` | `getAlbumList2`, `getAlbumList` | `album_years`, `arranged` | `Sort`, `view:Library` | `Grid` | G-120 |
| Albums some of whose songs have no file here | `holed_albums` | n/a (no such call) | `holed_albums` | n/a (frozen) | `Tidy` | G-176 |
| Search the library | `search` | `search3`, `search2`, `search` | `search`, `server_hits` | `Search`, `view:Search` | `Search` | G-200 |
| Search the stream providers (YouTube Music, YouTube) through the server | `discover_search` | — | `discover_search`, `search` | `ShowDiscover`, `Search`, `view:Discover` | `Search` | G-179, G-187 |
| Play, love or playlist a stream found by a search (the server gives it a track) | `discover_materialise` | n/a (kept streams are ordinary songs) | `materialise`, `note` | `Activate`, `Enqueue`, `PlayNext`, `Love`, `Hate`, `view:Discover` | `Search` | G-187 |
| Discover home: new releases, artists for you, albums you don't have, songs to try, songs to rediscover; "not interested" | `discover_home`, `discover_dismiss_artist` | n/a (no such call) | `discover_home`, `dismiss_artist` | n/a (frozen) | `Search` | G-314, G-183, G-186, G-187 |
| Open an album or artist in full (every track, missing albums too), find a song's stream, save an album | `discover_album`, `discover_artist`, `discover_artist_songs`, `discover_find`, `discover_save_album` | n/a (no such call) | `full_album`, `full_artist`, `artist_songs`, `find_song`, `save_album` | `OpenWhole`, `StarAlbum`, `Activate`, `view:Discover` | `Found`, `FoundArtist`, `Album`, `Artist` | G-366, G-187, G-446 |
| Own a streamed song: its file comes into the library | `downloads`, `ask_downloads`, `forget_download`, `clear_downloads` | n/a (no such call) | `downloads`, `ask_downloads`, `forget_download`, `clear_downloads` | `Download` | `Downloads`, `Playlist`, `Album`, `Tidy` | G-168, G-175, G-420 |
| Download folder, name pattern preview and format | `preview_download_pattern` | n/a | `preview_download_pattern` | n/a (frozen) | `Server` | G-168 |
| How a playing stream is loading (resolving, bytes, buffering, failure reason) | `streams` | n/a (its apps see the HTTP stream) | `streams` | n/a (frozen) | `Now`, `Songs` | G-421 |
| Artists related to an artist (bands, members, those who share people, similar) | `discover_related_artists` | `getArtistInfo2` | `related_artists` | n/a (frozen) | `Artist` | G-181, G-247, G-187 |
| Waveform in the position bar | `track_waveform` | n/a (no such call) | `track_waveform` | n/a (frozen) | `Now` | G-344 |
| Skip the parts of a stream that aren't music (SponsorBlock) | `track_skips` | n/a (no such call) | `track_skips` | n/a (frozen) | `Now` | G-187 |
| Get a stream from YouTube by itself, without the server's address | `track_look_up` | n/a (no such call) | `track_look_up` | n/a (frozen) | — | G-450 |
| Stream provider and extractor health | `discover_providers` | n/a (no such call) | `discover_providers`, `providers`, `providers_line` | `ShowDiscover`, `view:Discover` | — | G-187 |
| Play a track (its preferred copy, a signed stream URL) | `stream` | `stream`, `download` | `track`, `source` | `Activate`, `TogglePlay`, `view:Now` | `Songs`, `Now` | G-201 |
| Play one chosen copy of a song | `stream_copy` | n/a (one file per song in Subsonic) | `play_copy` | `PlayCopy` | `Song` (chosen for good, not once) | G-201 |
| Cover art | `cover`, `artist_image`, `found_cover`, `playlist_cover` | `getCoverArt` | `load`, `fetch_signed` | `ToggleCover`, `view:Now` | `Album`, `Now` | G-200 |
| Artist and album information | `artist_info`, `release_group_info`, `discover_artist_info`, `discover_album_info` | `getArtistInfo`, `getArtistInfo2`, `getAlbumInfo`, `getAlbumInfo2` | `artist_info`, `release_group_info`, `found_artist_info`, `found_album_info`, `info_lines` | `Info` | `Artist`, `Album`, `FoundArtist`, `Found` | G-200, G-333, G-373 |
| Lyrics (synced when the file has timings) | `list_recording_lyrics` | `getLyrics`, `getLyricsBySongId` | `recording_lyrics`, `load`, `best`, `current_line` | `view:Now` | `Now` | G-201 |
| Move a song's lines sooner or later; pick a version of its words | `say_recording_lyrics` | n/a (what was set shows in `getLyricsBySongId`) | `say_recording_lyrics` | n/a (frozen) | `Now` | G-034 |
| Write a song's words, or correct them, for oneself | `write_own_lyrics` | n/a (what was written shows in `getLyricsBySongId`) | `write_own_lyrics` | n/a (frozen) | `Now` | G-093 |
| Look a song's lyrics up now (LRCLIB, on demand) | `fetch_recording_lyrics` | n/a (no lookup call; the server's sweep covers Subsonic players) | `fetch_recording_lyrics`, `load` | n/a (automatic: `load` asks once per song per session when nothing is synced) | `Now` | G-201 |
| Where each value came from: every source's claims and the links (sources explorer) | `entity_sources` | n/a (no such concept) | `entity_sources` | `Sources` | `Edit` | G-305 |
| Link a song, album, edition or artist to a source's record by hand | `link_entity_source` | n/a (no such concept) | `link_entity_source` | `Activate` | `Edit` | G-305 |
| "This match is wrong": unlink from a source for good | `unlink_entity_source` | n/a (no such concept) | `unlink_entity_source` | `SourceUnlink` | `Edit` | G-305 |
| "Use this value": a source's claim becomes the field's manual edit | `use_entity_claim` | n/a (no such concept) | `use_entity_claim` | `Activate` | `Edit` | G-305 |
| The metadata sources: on/off and what each has said | `metadata_sources` | n/a (no such concept) | `metadata_sources`, `source_status_line` | `view:Settings` | `Tidy` | G-305 |
| Open a source's own record (a MusicBrainz release with its tracks, a catalogue album) | `metadata_record` | n/a (no such concept) | `metadata_record`, `record_lines` | `SourceRecord` | `Tidy` | G-305 |
| Find the right release: ask a source now, candidates judged against ours | `metadata_lookup` | n/a (no such concept) | `metadata_lookup` | `SourceLookup` | `Edit` | G-305 |
| Which recording does a song sound like (AcoustID, on demand) | `metadata_lookup` | n/a (no such concept) | `metadata_lookup` | `SourceLookup` on a song | `Edit` | G-305 |
| Record a listen (scrobble) | `post_events` | `scrobble` | `post_plays`, `push`, `flush`, `spawn_flusher` | n/a (automatic: client-core's player records a play; no user action) | `Now` | G-201 |
| Listen history (browse, what plays now, delete a listen) | `listens`, `playing_now`, `delete_listen` | n/a (no listen history call) | `listens`, `playing_now`, `delete_listen` | `Listens`, `ListenRemove` | `History` | G-086 |
| Recently and most played albums and songs | `heard_albums`, `heard_songs`, `play_counts` | `getAlbumList2` | `heard_albums`, `heard_songs`, `play_counts` | `Listens` | `Home` | G-116 |
| How often one song or artist was played, first and last | `song_played`, `artist_played` | n/a (no such call) | `song_played`, `artist_played` | n/a (frozen) | `Song`, `Artist` | G-116 |
| A year or a month told back, with a picture to share | `listen_recap` | n/a (no such call) | `listen_recap` | n/a (frozen) | `Recap` | G-228 |
| Most played artists, and listening statistics | `heard_artists`, `listen_stats` | n/a (no such call) | `heard_artists`, `listen_stats` | n/a (frozen) | `Stats` | G-086 |
| Fix listen links (unlinked, suspicious, link, unlink, re-resolve) | `unlinked`, `suspicious`, `link`, `unlink`, `resolve`, `find_listen` | n/a | `unlinked`, `suspicious`, `link_text`, `unlink_text`, `resolve_listens`, `find_listen` | `Listens`, `Activate`, `ListenRemove`, `ListensResolve` | `Links` | G-086 |
| Names and lyrics in other scripts, with their Latin reading | `romanise` | n/a (search finds by the reading) | `romanise` | n/a (frozen) | `Songs`, `Album`, `Artist`, `Now`, `Search` | G-367 |
| The queues left before, to go back to | `past_queues`, `past_queue` | n/a (no such call) | `past_queues`, `past_queue` | n/a (frozen) | `Now` | G-477 |
| The shared queue and Chorus Connect (play here, move playback, remote control) | `get`, `edit`, `events` | `getPlayQueue`, `savePlayQueue`, `getPlayQueueByIndex`, `savePlayQueueByIndex` | `queue`, `edit_queue`, `events`, `command`, `transfer`, `play_here` | `Enqueue`, `PlayNext`, `MoveUp`, `MoveDown`, `Remove`, `ClearQueue`, `Devices`, `view:Queue` | `Now` | G-155, G-201 |
| Another app's player (what it plays now; pause, next, volume from here) | `steer_app` | n/a | `steer_app` | n/a (frozen) | `History` | — |
| Sync the library and per-user data into the mirror | `changes`, `snapshot_artists`, `snapshot_release_groups`, `snapshot_releases`, `snapshot_recordings`, `snapshot_recording_copies` | n/a (Subsonic apps keep their own cache) | `sync`, `snapshot_artists`, `snapshot_release_groups`, `snapshot_releases`, `snapshot_recordings`, `snapshot_recording_copies`, `pass` | n/a (automatic: the session syncs at start and on every change push) | n/a (the browser reads the server; the desktop web UI goes through client-core) | |
| Browse playlists | `list_playlists`, `get_playlist` | `getPlaylists`, `getPlaylist` | `playlists`, `playlist`, `playlist_page` | `ShowPlaylists`, `view:Playlists` | `Playlists`, `Playlist` | |
| Create, rename, copy or delete a playlist | `create_playlist`, `patch_playlist`, `copy_playlist`, `delete_playlist` | `createPlaylist`, `updatePlaylist`, `deletePlaylist` | `create_playlist`, `patch_playlist`, `copy_playlist`, `delete_playlist` | `AddToPlaylist`, `PlaylistRename`, `PlaylistCopy`, `PlaylistDelete` | `Playlists`, `Playlist` | |
| Smart playlists: rules fill a playlist | `create_playlist`, `patch_playlist`, `preview_smart_playlist` | n/a (they read as playlists) | `create_smart_playlist`, `patch_playlist`, `preview_smart_playlist` | `NewSmart`, `PlaylistRules`, `RuleRemove` | `Playlist`, `Playlists` | G-117 |
| A playlist's entries (add, remove, move, match an unmatched entry; love every song) | `add_entries`, `remove_entries`, `move_entry`, `match_entry`, `find_entry`, `like_all` | `updatePlaylist` | `add_entries`, `add_entries_as`, `remove_entries`, `move_entry`, `match_entry`, `find_entry`, `like_all` | `AddToPlaylist`, `MoveDown`, `MoveUp`, `Remove`, `Activate` | `Playlist` | G-202 |
| Which of one's playlists hold a song | `list_recording_playlists` | n/a (no such question in Subsonic) | `playlists_holding` | n/a (frozen) | n/a (present outside the pages: the "add to playlist" menu, `web/src/lib/playlists.ts`) | |
| An album or a playlist as one archive | `album_archive`, `playlist_archive` | `download` | n/a (an archive is for a browser; the apps keep songs by themselves) | n/a (frozen) | `Album`, `Playlist` | |
| A playlist's history and undo | `playlist_history`, `undo_playlist_edit` | n/a (no history in Subsonic) | `playlist_history`, `undo_playlist_edit` | `PlaylistHistory`, `Activate` | `Playlist` | |
| Share a playlist (members by user name) | `set_member` | n/a (Subsonic has only a public flag) | `set_member` | `PlaylistSharing`, `Activate`, `MemberRemove` | `Playlist` | G-202 |
| Playlist folders | `create_folder`, `patch_folder`, `delete_folder` | n/a (no folders in Subsonic) | `create_folder`, `patch_folder`, `delete_folder` | n/a (frozen) | `Playlists` | G-133, G-202 |
| Bring back a deleted playlist | `deleted_playlists`, `restore_playlist` | n/a (no such call in Subsonic) | `deleted_playlists`, `restore_playlist` | n/a (frozen) | `Playlists` | G-202 |
| Restore a deleted imported playlist | `deleted_imports`, `restore_import` | n/a | `deleted_imports`, `restore_import`, `deleted_import_line` | `view:Settings` | `Playlists` | G-202 |
| Import a folder of playlist files; write playlist files now (admin) | `admin_import_playlist_dir`, `admin_sync_playlist_files` | n/a | n/a (admin on a device only when granted) | n/a (admin on a device only when granted) | `Server` | G-206 |
| Star an album or artist | `stars`, `star`, `unstar` | `star`, `unstar`, `getStarred`, `getStarred2` | `stars`, `set_star`, `toggle_album_star` | `StarAlbum` | `Album`, `Artist` | G-203 |
| Hide a song, album or artist (exclusions) | `exclusions`, `exclude`, `include` | n/a (hidden songs never reach Subsonic apps) | `exclusions`, `set_exclusion`, `toggle_hidden` | `Hide` | `Song`, `Album`, `Artist` | G-203 |
| My journal of likes, ratings, stars and hides, with undo | `my_journal`, `undo_my_change` | n/a | `my_journal`, `undo_my_change` | `Journal`, `Activate` | `Marks` | G-203 |
| Choose which copy plays (copy pins and copy rules) | `copy_pins`, `set_copy_pin`, `clear_copy_pin`, `copy_rules`, `set_copy_rule`, `delete_copy_rule` | n/a (one file per song in Subsonic) | `copy_pins`, `set_copy_pin`, `pin_copy`, `copy_rules`, `set_copy_rule`, `delete_copy_rule`, `set` | `SongPage`, `Activate`, `PinOnEdition`, `view:Settings` | `Song` | G-203 |
| My settings (stream quality per network, show hidden, download what is loved, ListenBrainz's playlists) | `my_settings`, `set_my_settings` | n/a | `my_settings`, `set_my_settings`, `current`, `set_quality`, `change` | `Settings`, `SettingNext`, `SettingPrev`, `view:Settings` | `Settings` | G-205 |
| My scrobble accounts: see them | `sink_list` | n/a | `sinks`, `account_line`, `account_detail` | `view:Settings` | `Settings` | G-050 |
| My scrobble accounts: link, switch on or off, retry, remove | `sink_set_listenbrainz`, `sink_lastfm_start`, `sink_lastfm_finish`, `sink_enable`, `sink_disable`, `sink_retry`, `sink_remove` | n/a | `set_listenbrainz_token`, `lastfm_start`, `lastfm_finish`, `set_sink_enabled`, `retry_sink`, `remove_sink`, `connect_listenbrainz`, `start_lastfm`, `finish_lastfm` | `view:Settings`, `AccountRetry`, `AccountRemove` | `Settings` | G-215, G-050 |
| My devices, app passwords, password and "log out everywhere"; letting a device manage the server | `my_devices`, `account_create_device`, `account_revoke_device`, `account_device_admin`, `account_device_password`, `account_change_password`, `logout_everywhere` | n/a | n/a (a person's own account action: browser session only) | n/a (a person's own account action: browser session only) | `Settings` | G-205 |
| An app signs out: its own key is revoked | `device_sign_out` | n/a (a Subsonic app forgets its password itself) | `sign_out` | n/a (the TUI keeps its login in a file the person deletes) | n/a (the app's Settings → Account → "Sign out") | |
| Sign a device in (pairing, password or IdP token, who am I) | `methods`, `device_start`, `device_token`, `token`, `oidc_device_exchange`, `me` | n/a (a Subsonic app signs in with an app password) | `methods`, `pair_start`, `pair_poll`, `password_token`, `idp_exchange`, `whoami`, `log_in` | n/a (at start-up, `chorus-tui/src/login.rs`, before any action) | n/a (a browser signs in with a session, not a device key) | |
| Approve or deny a device's pairing | `device_pending`, `device_approve`, `device_deny` | n/a | n/a (a person's own account action: browser session only) | n/a (a person's own account action: browser session only) | n/a (present outside `web/src/routes`: `web/src/Pair.svelte`) | |
| Browser sign-in and sign-out (password, OIDC) | `password_login`, `logout`, `oidc_login`, `oidc_callback` | n/a | n/a (browser session only) | n/a (browser session only) | n/a (present outside `web/src/routes`: `App.svelte`, `lib/PasswordLogin.svelte`, `lib/session.ts`) | |
| Review inbox (merge suggestions, batch decisions) | `list_reviews`, `get_review`, `decide_review`, `decide_reviews` | n/a | `reviews`, `review`, `decide_review`, `decide_reviews` | `Journal`, `ReviewAccept`, `ReviewReject` | `Tidy` | G-204 |
| Library history and undo | `list_history`, `entity_history`, `undo_event` | n/a | `history`, `entity_history`, `undo_event` | `Journal`, `Activate` | `Tidy`, `Edit` | G-204 |
| Write the library's values into the files' tags (preview, write, take back) | `preview_tag_write`, `tag_write`, `apply_tag_write`, `undo_tag_write`, `tag_writes` | n/a | `preview_tag_write`, `tag_write`, `apply_tag_write`, `undo_tag_write`, `tag_writes` | n/a (frozen) | `Edit`, `Tidy` | G-198 |
| Put the files where the naming rules say (rules, preview, move, take back) | `moves`, `move_rules`, `check_move_rules`, `preview_move`, `file_move`, `apply_move`, `undo_move` | n/a | n/a (browser-only) | n/a (frozen) | `Tidy`, `Edit` | — |
| Edit the library (artist, album, edition, song, copy; move a track) | `edit_artist`, `edit_release_group`, `edit_release`, `edit_recording`, `edit_copy`, `move_track` | n/a | `edit_artist`, `edit_release_group`, `edit_release`, `edit_recording`, `edit_copy`, `move_track` | n/a (frozen) | `Edit` | G-133, G-204 |
| Choose an artist's picture, and take it back | `choose_artist_picture`, `unchoose_artist_picture` | n/a | n/a (the apps have no picture picker yet) | n/a (frozen) | `Edit` | G-335 |
| Merge and split (songs, editions, albums) | `merge_entities`, `split_recording`, `split_release`, `split_release_group` | n/a | `merge`, `split_recording`, `split_release`, `split_release_group` | n/a (frozen) | `Edit` | G-133, G-204 |
| Credit rules (how artist credits are split) | `list_credit_rules`, `put_credit_rule` | n/a | `credit_rules`, `put_credit_rule` | n/a (frozen) | `Tidy` | G-133, G-204 |
| Library scans (start one, see its progress, end it) | `start_scan`, `scan_status`, `cancel_scan` | `startScan`, `getScanStatus` | `start_scan`, `scan_status`, `cancel_scan`, `scan_line` | `view:Settings` | `Server` | G-204 |
| Users (create, admin, curator, guest, disable, delete, bring back, password, log out) | `admin_users`, `admin_create_user`, `admin_set_admin`, `admin_set_guest`, `set_curator`, `admin_set_disabled`, `admin_delete_user`, `admin_restore_user`, `admin_set_password`, `admin_logout_user` | n/a | n/a (admin on a device only when granted) | n/a (admin on a device only when granted) | `Server` | G-206 |
| Every user's devices (admin) | `admin_devices`, `admin_revoke_device` | n/a | n/a (admin on a device only when granted) | n/a (admin on a device only when granted) | `Server` | G-206 |
| The extractor's automatic updates: status, history, hold, check now (admin) | `admin_extractor`, `admin_extractor_hold`, `admin_extractor_check` | n/a | `admin_extractor`, `set_extractor_hold`, `check_extractor` | n/a (admin on a device only when granted) | `Server` | G-187 |
| The server at a glance: overview with problems, storage and caches (empty one), outside services' health, recent warnings and errors (admin; SERVER-PAGE.md) | `admin_overview`, `admin_storage`, `admin_empty_cache`, `admin_sources`, `admin_log` | n/a | `admin_overview`, `admin_storage`, `admin_empty_cache`, `admin_sources`, `admin_log` | n/a (admin on a device only when granted) | `Server` | |
| What the server does by itself: each job, how it last went, run it now, stop it (admin) | `admin_background`, `admin_run_background`, `admin_stop_background` | n/a | `admin_background`, `admin_run_background`, `admin_stop_background` | n/a (admin on a device only when granted) | `Server` | |
| Background jobs and every user's scrobble accounts (admin) | `jobs_status`, `admin_sinks`, `set_lastfm_app` | n/a | n/a (admin on a device only when granted) | n/a (admin on a device only when granted) | `Server` | G-206 |
| Server settings, with undo (admin) | `admin_settings`, `set_admin_settings`, `undo_admin_setting` | n/a | `admin_settings`, `set_admin_settings`, `undo_admin_setting` | n/a (admin on a device only when granted) | `Server` | G-092 |
| Library folders (admin) | `admin_library_dirs`, `admin_add_library_dir`, `admin_set_library_dir`, `admin_remove_library_dir` | `getMusicFolders` | `admin_library_dirs`, `admin_add_library_dir`, `admin_set_library_dir`, `admin_remove_library_dir` | n/a (admin on a device only when granted) | `Server` | G-206 |

## Why a table in a doc, not code
- The owner's third pain is docs vs reality. A table the tests read is a doc that can't drift.
- It is readable as the answer to "what is half-done?" without running anything.
- Prior art: the offline-plan table (CLIENT-CORE.md, `parity.rs`), the gap registry (`gaps.py`),
  and Rust's own `tests/ui` expectations. Kubernetes' API "feature gates" table and Firefox's
  `browser-compat-data` (MDN BCD, CC0) also keep a per-feature, per-platform support matrix as
  data checked in CI. That last one is the closest model: support is data, and tests compare it
  with reality.

_Written in session-013 — 2026-12-11 (design; the check is G-112's build)._

## What the matrix shows (session 013)
All 150 API operations sit in 51 rows (`capability_gaps` 137 → 0). Cells marked `—`, per layer
(no table here on purpose: every `| ` line after §The matrix is read as a matrix row):

- **Subsonic: 2** — the play queue (`getPlayQueue`/`savePlayQueue`, G-153) and scans
  (`startScan`/`getScanStatus`, G-218).
- **client-core: 1** — playing one chosen copy (`/stream/copies/{id}`, G-213). Every other route
  a device key may call has its typed method.
- **TUI: 24** — the real hole. Measured against the owner's "done" (server + native API +
  client-core + TUI; Subsonic where it applies), 26 of 51 rows are done and 25 are half-done:
  24 of those 25 lack the TUI, and 23 of the 24 already have their client-core methods (the
  25th, Connect, lacks only Subsonic's play queue).
- **Web: 46** — expected before phase D (G-200–G-206 by area, with G-050, G-086, G-092, G-131,
  G-155); the other five rows are `n/a` (sign-in, pairing approval, sync, the old list routes).

The terminal app's holes, which this session's order of work was about, were closed until it was frozen.
