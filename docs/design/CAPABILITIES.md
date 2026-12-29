# Capabilities

The matrix on this page lists every feature you can see in chorus and shows which layer has it. It is for developers:
tests read it, so it can't drift from the code.

A feature is complete when the server, the native API, `chorus-client-core` and the web interface have it, and the
Subsonic API where that protocol has a call. The web interface is also the desktop app. The Kotlin app has a table of
its own in [ANDROID](ANDROID.md#10-parity-with-the-web).

The terminal app gets fixes and no new features. A new row's TUI cell says `n/a (frozen)`, which needs no gap. The rows
it already has are still checked.

## Cells

| Cell | Meaning |
|---|---|
| `name` | the layer has the feature under this name |
| `n/a (why)` | the layer has no such concept, or the feature doesn't belong there |
| `n/a (automatic: …)` | the layer does it without a user action, so there is no action to name |
| `n/a (present outside …)` | the layer has it in a place the check can't name; the cell says where |
| `n/a (frozen)` | the terminal app doesn't have it and won't get it |
| `—` | missing; the Gaps cell must name a gap registered in [GAPS](../GAPS.md) |

What a name is depends on the column.

| Column | Names |
|---|---|
| API | an `operationId` of the OpenAPI document |
| Subsonic | a method of the Subsonic API |
| client-core | a public function of `chorus-client-core` |
| TUI | a variant of `Action`, or a view (`view:Settings`) |
| Web | a page of `web/src/pages` |
| Gaps | ids in [GAPS](../GAPS.md) that concern the feature, open or closed |

## What is checked

`crates/chorus-client-core/tests/it/capabilities.rs` parses the matrix and fails when:

- a cell names something the code doesn't have;
- a layer is missing (`—`) without a gap id;
- a gap id isn't registered in GAPS.md.

A new API operation needs a row. `docs/scripts/debt.py` counts the operations without one (`capability_gaps`), and that
number may only fall. `docs/scripts/drift.py` and `docs/scripts/android_parity.py` read the matrix too.

To add a feature, add its row, fill the cells of the layers that have it, and register a gap for each layer that should
have it and doesn't.

Keep the matrix as the last table of this page: every table row after its heading is read as a row of it.

## The matrix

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
| A song's details, its copies and its other versions at the providers | `get_recording`, `list_recording_copies`, `list_recording_versions` | `getSong` | `recording`, `recording_copies`, `recording_versions`, `copies`, `any_song_page` | `view:Page` | `Song` | G-200 |
| Library totals (files per codec) | `library_stats` | n/a (no such call) | `library_stats` | `view:Settings` | `Settings` | G-200 |
| The old album, artist and track lists (the model routes replace them) | `albums`, `album`, `artists`, `artist`, `tracks`, `track` | n/a (Subsonic keeps its own album view) | `albums_after`, `album`, `artists_after`, `artist`, `tracks_after`, `track` | n/a (the TUI browses the model documents in the mirror; `track` serves the player, see the play row) | n/a (the web is to use the model routes) | |
| A random mix (the user's shuffler over the library) | `random_tracks` | `getRandomSongs` | `random_tracks`, `play_mix` | `PlayMix` | `Home`, `Songs` | G-259, G-200 |
| A radio around a song, album, artist or playlist, its controls and its end | `start_radio`, `radio`, `turn_radio`, `stop_radio` | n/a (`getSimilarSongs` gives a mix, below) | `start_radio`, `radio`, `turn_radio`, `stop_radio` | `MixAround`, `StopRadio` | `Song`, `Album`, `Artist`, `Playlist` | G-183 |
| What the radio learned, and changing it | `taste`, `say_artist`, `forget_artist`, `forget_taste`, `say_genre` | n/a (no such call) | `taste`, `say_artist`, `forget_artist`, `forget_taste`, `say_genre` | n/a (`HideArtist` turns an artist away; the page is in the web and Android apps) | `Learned` | G-183 |
| A mix around a song, album or artist | `mix_around` | `getSimilarSongs`, `getSimilarSongs2`, `getTopSongs` | n/a (the apps start a radio) | n/a (the apps start a radio) | n/a (the apps start a radio) | |
| The whole library shuffled, as ids, for a queue as long as the library | `shuffled` | n/a (`getRandomSongs` answers songs) | `shuffled` | n/a (`PlayMix` draws its own) | `Home`, `Songs`, `Genre` | |
| A sorted library as ids | `track_ids` | n/a (a client pages through `search3` or an album list) | `track_ids` | n/a (it queues from its mirror) | n/a (a song played there goes on as a radio) | |
| Many reads in one request | `batch` | n/a (Subsonic has no such call) | n/a (it reads its mirror; the app passes the web page's own through) | n/a (it reads the mirror) | n/a (no page of its own: every page reads through it) | |
| Browse by genre | `genres`, `genre_tracks`, `genre_albums`, `genre_index` | `getGenres`, `getSongsByGenre`, `getAlbumList2` | `genres`, `genre_tracks`, `genre_albums`, `genre_line` | `Genres`, `PlayMix` | `Genres`, `Genre` | G-200 |
| Browse by composer (the files' tags) | `composers`, `composer_tracks` | n/a (no such call) | `composers`, `composer_tracks`, `composer_line` | `Composers` | `Genres`, `Genre` | G-119 |
| The albums on a label, from an album that names it | `label_albums` | n/a (no such call) | `label_albums` | n/a (frozen) | `Label` | G-057 |
| The albums of a series, from an album that is in it | `series` | n/a (no such call) | `series` | n/a (frozen) | `Series` | G-057 |
| Browse by year and decade | `album_years`, `albums` | `getAlbumList2`, `getAlbumList` | `album_years`, `arranged` | `Sort`, `view:Library` | `Grid` | G-120 |
| Albums some of whose songs have no file here | `holed_albums` | n/a (no such call) | `holed_albums` | n/a (frozen) | `Tidy` | G-176 |
| Music to get: albums wanted whole or in better quality, artists to follow, where to buy | `wanted`, `want_album`, `forget_wanted`, `follow_artist`, `unfollow_artist` | n/a (no such call) | `wanted`, `want_album`, `forget_wanted`, `follow_artist`, `unfollow_artist` | n/a (frozen) | `Wanted` | G-035 |
| Albums that are here in lossy files alone | `lossy_albums` | n/a (no such call) | `lossy_albums` | n/a (frozen) | `Tidy` | G-176 |
| Lossy files whose song is here in a lossless file too | `spare_files` | n/a (no such call) | `spare_files` | n/a (frozen) | `Tidy` | G-135 |
| Search the library | `search` | `search3`, `search2`, `search` | `search`, `server_hits` | `Search`, `view:Search` | `Search` | G-200 |
| Search the stream providers (YouTube Music, YouTube) through the server | `discover_search` | `search3`, `search2`, `search` | `discover_search`, `search` | `ShowDiscover`, `Search`, `view:Discover` | `Search` | G-179, G-187 |
| Play, love or playlist a stream found by a search (the server gives it a track) | `discover_materialise` | `stream`, `star`, `createPlaylist` | `materialise`, `note` | `Activate`, `Enqueue`, `PlayNext`, `Love`, `Hate`, `view:Discover` | `Search` | G-187 |
| Play music that lies on the device and not on the server | `own_songs` | n/a (no such call) | `own_songs` | n/a (frozen) | n/a (present outside the web's calls: the desktop app's core has it, `web/src/lib/ownFiles.svelte.ts`) | |
| Play the audio CD in the computer's own drive | `look_at_disc` | n/a (no such call) | `look_at_disc` | n/a (frozen) | `Home` | G-485 |
| Copy the audio CD in the computer's own drive into the library | `copy_disc`, `copy_disc_song` | n/a (no such call) | `copy_disc`, `copy_disc_song` | n/a (frozen) | `Home` | G-485 |
| Upload music from a computer or phone into one's library, with covers and lyrics | `begin_upload`, `send_upload`, `give_up_upload` | n/a (no such call) | `begin_upload`, `send_upload`, `give_up_upload` | n/a (frozen) | `Downloads` | |
| Bring what one bought on Bandcamp into one's library, see one's wishlist there, and what an artist wrote on an album's page | `bandcamp`, `connect_bandcamp`, `set_bandcamp`, `disconnect_bandcamp`, `fetch_purchases`, `bandcamp_lists`, `bandcamp_notes` | n/a (no such call) | `bandcamp`, `connect_bandcamp`, `set_bandcamp`, `disconnect_bandcamp`, `fetch_purchases`, `bandcamp_lists`, `bandcamp_notes` | n/a (frozen) | `Settings`, `Grid`, `Album` | G-219 |
| Discover home: new releases, artists for you, albums you don't have, albums magazines praise, songs to try, songs to rediscover; "not interested" | `discover_home`, `discover_dismiss_artist` | n/a (no such call) | `discover_home`, `dismiss_artist` | n/a (frozen) | `Search` | G-314, G-183, G-186, G-187 |
| One's music as a map: artists as places, areas, plays by year, the day's suggestions among them | `taste_map` | n/a (no such call) | `taste_map` | n/a (frozen) | `TasteMap` | G-486 |
| Who took part in an album and its songs, by Discogs' public file | `album_people` | n/a (no such call) | `album_people` | n/a (frozen) | `Album`, `Song` | G-487 |
| Open an album or artist in full (every track, missing albums too), find a song's stream, save an album | `discover_album`, `discover_artist`, `discover_artist_songs`, `discover_concerts`, `discover_find`, `discover_save_album` | n/a (no such call) | `full_album`, `full_artist`, `artist_songs`, `concerts`, `find_song`, `save_album` | `OpenWhole`, `StarAlbum`, `Activate`, `view:Discover` | `Found`, `FoundArtist`, `Album`, `Artist` | G-366, G-187, G-446 |
| Own a streamed song: its file comes into the library | `downloads`, `ask_downloads`, `forget_download`, `clear_downloads` | n/a (no such call) | `downloads`, `ask_downloads`, `forget_download`, `clear_downloads` | `Download` | `Downloads`, `Playlist`, `Album`, `Tidy` | G-168, G-175, G-420 |
| Download folder, name pattern preview and format | `preview_download_pattern` | n/a | `preview_download_pattern` | n/a (frozen) | `Server` | G-168 |
| How a playing stream is loading (resolving, bytes, buffering, failure reason) | `streams` | n/a (its apps see the HTTP stream) | `streams` | n/a (frozen) | `Now`, `Songs` | G-421 |
| The songs of the library an artist is named on that stand on other people's albums | `artist_appears_on` | n/a (no such call) | `artist_appears_on` | n/a (frozen) | `Artist` | G-181 |
| Artists related to an artist (bands, members, those who share people, similar) | `discover_related_artists` | `getArtistInfo2` | `related_artists` | n/a (frozen) | `Artist` | G-181, G-247, G-187 |
| Waveform in the position bar | `track_waveform` | n/a (no such call) | `track_waveform` | n/a (frozen) | `Now` | G-344 |
| Skip the parts of a stream that aren't music (SponsorBlock) | `track_skips` | n/a (no such call) | `track_skips` | n/a (frozen) | `Now` | G-187 |
| Get a stream from YouTube by itself, without the server's address | `track_look_up` | n/a (no such call) | `track_look_up` | n/a (frozen) | — | G-450 |
| Stream provider and extractor health | `discover_providers` | n/a (no such call) | `discover_providers`, `providers`, `providers_line` | `ShowDiscover`, `view:Discover` | — | G-187 |
| Play a track (its preferred copy, a signed stream URL) | `stream` | `stream`, `download` | `track`, `source` | `Activate`, `TogglePlay`, `view:Now` | `Songs`, `Now` | G-201 |
| Play one chosen copy of a song | `stream_copy` | n/a (one file per song in Subsonic) | `play_copy` | `PlayCopy` | `Song` (chosen for good, not once) | G-201 |
| Cover art | `cover`, `artist_image`, `found_cover`, `playlist_cover` | `getCoverArt` | `load`, `fetch_signed` | `ToggleCover`, `view:Now` | `Album`, `Now` | G-200 |
| The story of a song | `recording_info` | n/a (no such call) | `recording_info` | n/a (frozen) | `Song` | G-489 |
| Artist and album information | `artist_info`, `release_group_info`, `discover_artist_info`, `discover_album_info` | `getArtistInfo`, `getArtistInfo2`, `getAlbumInfo`, `getAlbumInfo2` | `artist_info`, `release_group_info`, `found_artist_info`, `found_album_info`, `info_lines` | `Info` | `Artist`, `Album`, `FoundArtist`, `Found` | G-200, G-333, G-373 |
| Discogs' pages of an album, an edition, an artist or a label | `discogs_page`, `discogs_list`, `discogs_search` | n/a (no such call) | `discogs_page`, `discogs_list`, `discogs_search` | n/a (frozen) | `Discogs` | G-333 |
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
| A year told as a story, screen by screen, with pictures to share (Wrapped) | `wrapped` | n/a (no such call) | `wrapped` | n/a (frozen) | `Wrapped` | |
| A year or a month told back, with a picture to share | `listen_recap` | n/a (no such call) | `listen_recap` | n/a (frozen) | `Recap` | G-228 |
| Most played artists, and listening statistics | `heard_artists`, `listen_stats` | n/a (no such call) | `heard_artists`, `listen_stats` | n/a (frozen) | `Stats` | G-086 |
| Fix listen links (unlinked, suspicious, link, unlink, re-resolve) | `unlinked`, `suspicious`, `link`, `unlink`, `resolve`, `find_listen` | n/a | `unlinked`, `suspicious`, `link_text`, `unlink_text`, `resolve_listens`, `find_listen` | `Listens`, `Activate`, `ListenRemove`, `ListensResolve` | `Links` | G-086 |
| Names and lyrics in other scripts, with their Latin reading | `romanise` | n/a (search finds by the reading) | `romanise` | n/a (frozen) | `Songs`, `Album`, `Artist`, `Now`, `Search` | G-367 |
| The queues left before, to go back to | `past_queues`, `past_queue` | n/a (no such call) | `past_queues`, `past_queue` | n/a (frozen) | `Now` | G-477 |
| The shared queue and Chorus Connect (play here, move playback, remote control) | `get`, `edit`, `events` | `getPlayQueue`, `savePlayQueue`, `getPlayQueueByIndex`, `savePlayQueueByIndex` | `queue`, `edit_queue`, `events`, `command`, `transfer`, `play_here` | `Enqueue`, `PlayNext`, `MoveUp`, `MoveDown`, `Remove`, `ClearQueue`, `Devices`, `view:Queue` | `Now` | G-155, G-201 |
| Another app's player (what it plays now; pause, next, volume from here; the queue there and back) | `steer_app`, `hand_app`, `take_app` | n/a | `steer_app`, `hand_app`, `take_app` | n/a (frozen) | `History` | G-461 |
| Sync the library and per-user data into the mirror | `changes`, `snapshot_artists`, `snapshot_release_groups`, `snapshot_releases`, `snapshot_recordings`, `snapshot_recording_copies`, `sync_sums`, `tell_kept` | n/a (Subsonic apps keep their own cache) | `sync`, `snapshot_artists`, `snapshot_release_groups`, `snapshot_releases`, `snapshot_recordings`, `snapshot_recording_copies`, `tell_kept`, `pass` | n/a (automatic: the session syncs at start and on every change push) | n/a (the browser reads the server; the desktop web UI goes through client-core) | |
| Browse playlists | `list_playlists`, `get_playlist` | `getPlaylists`, `getPlaylist` | `playlists`, `playlist`, `playlist_page` | `ShowPlaylists`, `view:Playlists` | `Playlists`, `Playlist` | |
| Create, rename, copy or delete a playlist | `create_playlist`, `patch_playlist`, `copy_playlist`, `delete_playlist` | `createPlaylist`, `updatePlaylist`, `deletePlaylist` | `create_playlist`, `patch_playlist`, `copy_playlist`, `delete_playlist` | `AddToPlaylist`, `PlaylistRename`, `PlaylistCopy`, `PlaylistDelete` | `Playlists`, `Playlist` | |
| Pin a playlist to the top of one's own lists | `patch_playlist` | n/a (no such call) | `patch_playlist` | n/a (frozen) | `Playlists` | |
| Smart playlists: rules fill a playlist | `create_playlist`, `patch_playlist`, `preview_smart_playlist` | n/a (they read as playlists) | `create_smart_playlist`, `patch_playlist`, `preview_smart_playlist` | `NewSmart`, `PlaylistRules`, `RuleRemove` | `Playlist`, `Playlists` | G-117 |
| A playlist's entries (add, remove, move, match an unmatched entry; love every song) | `add_entries`, `remove_entries`, `move_entry`, `match_entry`, `find_entry`, `like_all` | `updatePlaylist` | `add_entries`, `add_entries_as`, `remove_entries`, `move_entry`, `match_entry`, `find_entry`, `like_all` | `AddToPlaylist`, `MoveDown`, `MoveUp`, `Remove`, `Activate` | `Playlist` | G-202 |
| Which of one's playlists hold a song | `list_recording_playlists` | n/a (no such question in Subsonic) | `playlists_holding` | n/a (frozen) | n/a (present outside the pages: the "add to playlist" menu, `web/src/lib/playlists.ts`) | |
| An album or a playlist as one archive, a song as its file | `album_archive`, `playlist_archive` | `download` | n/a (an archive is for a browser; the apps keep songs by themselves) | n/a (frozen) | `Album`, `Playlist` | |
| Keep a playlist at ListenBrainz, and follow one of there | `put_on_listenbrainz`, `take_off_listenbrainz`, `follow_playlist` | n/a (no such call) | — | n/a (frozen) | `Playlist`, `Playlists` | G-069 |
| A playlist's history and undo | `playlist_history`, `undo_playlist_edit` | n/a (no history in Subsonic) | `playlist_history`, `undo_playlist_edit` | `PlaylistHistory`, `Activate` | `Playlist` | |
| Share a playlist (members by user name) | `set_member` | n/a (Subsonic has only a public flag) | `set_member` | `PlaylistSharing`, `Activate`, `MemberRemove` | `Playlist` | G-202 |
| Playlist folders | `create_folder`, `patch_folder`, `delete_folder` | n/a (no folders in Subsonic) | `create_folder`, `patch_folder`, `delete_folder` | n/a (frozen) | `Playlists` | G-133, G-202 |
| Bring back a deleted playlist | `deleted_playlists`, `restore_playlist` | n/a (no such call in Subsonic) | `deleted_playlists`, `restore_playlist` | n/a (frozen) | `Playlists` | G-202 |
| Bring one's playlists from another service's export, chosen from a list | `look_at_export`, `look_at_playlist_link`, `bring_playlist` | n/a (no such call) | `look_at_export`, `look_at_playlist_link`, `bring_playlist` | n/a (frozen) | `Playlists` | G-206 |
| Restore a deleted imported playlist | `deleted_imports`, `restore_import` | n/a | `deleted_imports`, `restore_import`, `deleted_import_line` | `view:Settings` | `Playlists` | G-202 |
| Import a folder of playlist files; write playlist files now (admin) | `admin_import_playlist_dir`, `admin_sync_playlist_files` | n/a | n/a (admin on a device only when granted) | n/a (admin on a device only when granted) | `Server` | G-206 |
| Star an album or artist | `stars`, `star`, `unstar` | `star`, `unstar`, `getStarred`, `getStarred2` | `stars`, `set_star`, `toggle_album_star` | `StarAlbum` | `Album`, `Artist` | G-203 |
| Hide a song, album or artist (exclusions) | `exclusions`, `exclude`, `include` | n/a (hidden songs never reach Subsonic apps) | `exclusions`, `set_exclusion`, `toggle_hidden` | `Hide` | `Song`, `Album`, `Artist` | G-203 |
| My journal of likes, ratings, stars and hides, with undo | `my_journal`, `undo_my_change` | n/a | `my_journal`, `undo_my_change` | `Journal`, `Activate` | `Marks` | G-203 |
| Choose which copy plays (copy pins and copy rules) | `copy_pins`, `set_copy_pin`, `clear_copy_pin`, `copy_rules`, `set_copy_rule`, `delete_copy_rule` | n/a (one file per song in Subsonic) | `copy_pins`, `set_copy_pin`, `pin_copy`, `copy_rules`, `set_copy_rule`, `delete_copy_rule`, `set` | `SongPage`, `Activate`, `PinOnEdition`, `view:Settings` | `Song` | G-203 |
| My settings (stream quality per network, show hidden, download what is loved, ListenBrainz's playlists) | `my_settings`, `set_my_settings` | n/a | `my_settings`, `set_my_settings`, `current`, `set_quality`, `change` | `Settings`, `SettingNext`, `SettingPrev`, `view:Settings` | `Settings` | G-205 |
| My scrobble accounts: see them | `sink_list` | n/a | `sinks`, `account_line`, `account_detail` | `view:Settings` | `Settings` | G-050 |
| My scrobble accounts: link, switch on or off, retry, remove | `sink_set_listenbrainz`, `sink_lastfm_start`, `sink_lastfm_finish`, `sink_enable`, `sink_disable`, `sink_retry`, `sink_past`, `sink_send_past`, `sink_remove` | n/a | `set_listenbrainz_token`, `lastfm_start`, `lastfm_finish`, `set_sink_enabled`, `retry_sink`, `send_past`, `remove_sink`, `connect_listenbrainz`, `start_lastfm`, `finish_lastfm` | `view:Settings`, `AccountRetry`, `AccountRemove` | `Settings` | G-215, G-050 |
| Download my data (history, playlists, what I love) as one ZIP | `own_data` | n/a (no such call in Subsonic) | `own_data` | n/a (frozen) | `Settings` | |
| My devices, app passwords, password and "log out everywhere"; letting a device manage the server | `my_devices`, `account_create_device`, `account_revoke_device`, `account_device_admin`, `account_device_password`, `account_change_password`, `logout_everywhere` | n/a | n/a (a person's own account action: browser session only) | n/a (a person's own account action: browser session only) | `Settings` | G-205 |
| An app signs out: its own key is revoked | `device_sign_out` | n/a (a Subsonic app forgets its password itself) | `sign_out` | n/a (the TUI keeps its login in a file the person deletes) | n/a (the app's Settings → Account → "Sign out") | |
| Sign a device in (pairing, password or IdP token, who am I) | `methods`, `device_start`, `device_token`, `token`, `oidc_device_exchange`, `me` | n/a (a Subsonic app signs in with an app password) | `methods`, `pair_start`, `pair_poll`, `password_token`, `idp_exchange`, `whoami`, `log_in` | n/a (at start-up, `chorus-tui/src/login.rs`, before any action) | n/a (a browser signs in with a session, not a device key) | |
| Approve or deny a device's pairing | `device_pending`, `device_approve`, `device_deny` | n/a | n/a (a person's own account action: browser session only) | n/a (a person's own account action: browser session only) | n/a (present outside `web/src/routes`: `web/src/Pair.svelte`) | |
| Browser sign-in and sign-out (password, OIDC) | `password_login`, `logout`, `oidc_login`, `oidc_callback` | n/a | n/a (browser session only) | n/a (browser session only) | n/a (present outside `web/src/routes`: `App.svelte`, `lib/PasswordLogin.svelte`, `lib/session.ts`) | |
| Review inbox (merge suggestions, batch decisions) | `list_reviews`, `get_review`, `decide_review`, `decide_reviews` | n/a | `reviews`, `review`, `decide_review`, `decide_reviews` | `Journal`, `ReviewAccept`, `ReviewReject` | `Tidy` | G-204 |
| Library history and undo | `list_history`, `entity_history`, `undo_event` | n/a | `history`, `entity_history`, `undo_event` | `Journal`, `Activate` | `Tidy`, `Edit` | G-204 |
| Write the library's values into the files' tags (preview, write, take back) | `song_folders`, `file_tags`, `preview_tag_write`, `tag_write`, `apply_tag_write`, `undo_tag_write`, `undo_tag_write_files`, `tag_writes` | n/a | `song_folders`, `file_tags`, `preview_tag_write`, `tag_write`, `apply_tag_write`, `undo_tag_write`, `undo_tag_write_files`, `tag_writes` | n/a (frozen) | `Edit`, `Tidy` | G-198 |
| Put the files where the naming rules say (rules, preview, move, take back) | `moves`, `move_rules`, `check_move_rules`, `preview_move`, `file_move`, `apply_move`, `undo_move` | n/a | n/a (browser-only) | n/a (frozen) | `Tidy`, `Edit` | — |
| Edit the library (artist, album, edition, song, copy; move a track) | `edit_artist`, `edit_release_group`, `edit_release`, `edit_recording`, `edit_copy`, `move_track` | n/a | `edit_artist`, `edit_release_group`, `edit_release`, `edit_recording`, `edit_copy`, `move_track` | n/a (frozen) | `Edit` | G-133, G-204 |
| What genres a song or an album has, to correct them | `recording_genres`, `release_group_genres` | n/a | `recording_genres`, `release_group_genres` | n/a (frozen) | `Edit` | G-331 |
| Rename a genre, hide it, show it again | `edit_genre`, `hidden_genres` | n/a | `edit_genre`, `hidden_genres` | n/a (frozen) | `Edit`, `Genres` | G-331 |
| Choose an artist's picture, and take it back | `choose_artist_picture`, `unchoose_artist_picture` | n/a | `choose_picture`, `unchoose_picture` | n/a (frozen) | `Edit` | G-335 |
| Choose an album's cover, and take it back | `choose_album_cover`, `unchoose_album_cover` | n/a | `choose_picture`, `unchoose_picture` | n/a (frozen) | `Edit` | G-335 |
| Merge and split (songs, editions, albums, artists; genres are only merged) | `merge_entities`, `split_recording`, `split_copies`, `split_release`, `split_release_group`, `split_artist` | n/a | `merge`, `split_recording`, `split_copies`, `split_release`, `split_release_group`, `split_artist` | n/a (frozen) | `Edit` | G-133, G-204 |
| Credit rules (how artist credits are split) | `list_credit_rules`, `put_credit_rule` | n/a | `credit_rules`, `put_credit_rule` | n/a (frozen) | `Tidy` | G-133, G-204 |
| Library scans (start one, see its progress, end it) | `start_scan`, `scan_status`, `cancel_scan` | `startScan`, `getScanStatus` | `start_scan`, `scan_status`, `cancel_scan`, `scan_line` | `view:Settings` | `Server` | G-204 |
| Users (create, admin, curator, guest, disable, delete, bring back, password, log out) | `admin_users`, `admin_create_user`, `admin_set_admin`, `admin_set_guest`, `set_curator`, `admin_set_disabled`, `admin_delete_user`, `admin_restore_user`, `admin_set_password`, `admin_logout_user` | n/a | n/a (admin on a device only when granted) | n/a (admin on a device only when granted) | `Server` | G-206 |
| Every user's devices (admin) | `admin_devices`, `admin_revoke_device` | n/a | n/a (admin on a device only when granted) | n/a (admin on a device only when granted) | `Server` | G-206 |
| The extractor's automatic updates: status, history, hold, check now (admin) | `admin_extractor`, `admin_extractor_hold`, `admin_extractor_check` | n/a | `admin_extractor`, `set_extractor_hold`, `check_extractor` | n/a (admin on a device only when granted) | `Server` | G-187 |
| YouTube cookies for when YouTube refuses the server: upload, remove (admin) | `admin_extractor_set_cookies`, `admin_extractor_remove_cookies` | n/a | `upload_youtube_cookies`, `remove_youtube_cookies` | n/a (the file comes from a browser) | `Server` | |
| The server at a glance: overview with problems, storage and caches (empty one), outside services' health, recent warnings and errors (admin; SERVER-PAGE.md) | `admin_overview`, `admin_storage`, `admin_empty_cache`, `admin_sources`, `admin_log` | n/a | `admin_overview`, `admin_storage`, `admin_empty_cache`, `admin_sources`, `admin_log` | n/a (admin on a device only when granted) | `Server` | |
| Which outside services work, now and over the last day (numbers and errors for administrators) | `services` | n/a (no such call) | `services` | n/a (frozen) | `Settings` | |
| Tell that something went wrong (the apps do it by themselves too), and what was told (admin) | `report`, `admin_reports`, `admin_finish_report` | n/a | `report`, `admin_reports`, `admin_finish_report` | n/a | `Server` | |
| The server's CD drives and the audio CDs it copied: how far, how well, copy one again (admin) | `admin_discs`, `admin_copy_disc_again` | n/a | `admin_discs`, `admin_copy_disc_again` | n/a (admin on a device only when granted) | `Server` | |
| What the server does by itself: each job, how it last went, run it now, stop it (admin) | `admin_background`, `admin_run_background`, `admin_stop_background` | n/a | `admin_background`, `admin_run_background`, `admin_stop_background` | n/a (admin on a device only when granted) | `Server` | |
| Background jobs and every user's scrobble accounts (admin) | `jobs_status`, `admin_sinks`, `set_lastfm_app` | n/a | n/a (admin on a device only when granted) | n/a (admin on a device only when granted) | `Server` | G-206 |
| Server settings, with undo (admin) | `admin_settings`, `set_admin_settings`, `undo_admin_setting` | n/a | `admin_settings`, `set_admin_settings`, `undo_admin_setting` | n/a (admin on a device only when granted) | `Server` | G-092 |
| Libraries, one's own for a person (admin) | `admin_libraries`, `admin_add_library`, `admin_set_library`, `admin_remove_library`, `admin_use_library` | n/a | `admin_libraries`, `admin_add_library`, `admin_set_library`, `admin_remove_library`, `admin_use_library` | n/a (admin on a device only when granted) | `Server` | |
| Library folders (admin) | `admin_library_dirs`, `admin_add_library_dir`, `admin_set_library_dir`, `admin_remove_library_dir` | `getMusicFolders` | `admin_library_dirs`, `admin_add_library_dir`, `admin_set_library_dir`, `admin_remove_library_dir` | n/a (admin on a device only when granted) | `Server` | G-206 |
