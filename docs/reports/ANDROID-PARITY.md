# The Kotlin app beside the web

Written by `docs/scripts/android_parity.py --write` from [ANDROID.md §10](../design/ANDROID.md); do not edit by hand.
The yardstick is every feature the web has in the [capability matrix](../design/CAPABILITIES.md).

**100 %** of what the phone should do (a partial feature counts half): 90 done, 0 partial, 0 missing, of 90; and 29 left to the web on purpose.

## Missing (0)


## Partial (0)


## Done (90)

- Love / hate a song — `love`, `hate`
- Rate a song, album or artist (a song's rating wins over love/hate) — `rate`
- This device's stream quality — `settings`, `change_setting`
- Resumable listen imports — `imports`, `import_listens`
- Hand a playlist over — `hand_over`
- Browse albums and their editions — `albums`, `page`, `editions`
- Artist pages (discography, credits) — `page`, `popular`, `elsewhere`, `discography`, `related`, `ties`, `wrote`
- A song's details, its copies and its other versions at the providers — `details`, `told`, `choose_copy`, `versions`
- Library totals (files per codec) — `totals`
- A random mix (the user's shuffler over the library) — `play`
- A radio around a song, album, artist or playlist, its controls and its end — `start_radio`, `something_new`, `radio`, `turn_radio`, `stop_radio`
- What the radio learned, and changing it — `taste`, `say_artist`, `forget_artist`, `recall_artist`, `forget_taste`, `say_genre`, `bring_back`
- The whole library shuffled, as ids, for a queue as long as the library — `play`
- Browse by genre — `heaps`, `gather`
- Browse by composer (the files' tags) — `heaps`, `gather`
- The albums on a label, from an album that names it — `on_label`
- The albums of a series, from an album that is in it — `gather`
- Browse by year and decade — `heaps`, `sort`
- Albums some of whose songs have no file here — `holed_albums`, `own_edition`
- Music to get: albums wanted whole or in better quality, artists to follow, where to buy — `wanted`, `want`, `forget_wanted`, `unfollow_artist`
- Search the library — `search`
- Search the stream providers (YouTube Music, YouTube) through the server — `search_streams`
- Play, love or playlist a stream found by a search (the server gives it a track) — `play_listed`, `place_listed`
- Upload music from a computer or phone into one's library, with covers and lyrics — `begin_upload`, `send_upload`, `add`
- Bring what one bought on Bandcamp into one's library, see one's wishlist there, and what an artist wrote on an album's page — `bandcamp`, `signed_in_at_bandcamp`, `connect_bandcamp`, `set_bandcamp`, `disconnect_bandcamp`, `fetch_purchase`, `bandcamp_albums`, `bandcamp_notes`, `bandcamp_notes_far`
- Discover home: new releases, artists for you, albums you don't have, albums magazines praise, songs to try, songs to rediscover; "not interested" — `discover`, `dismiss`: An article opens on the web only
- Open an album or artist in full (every track, missing albums too), find a song's stream, save an album — `far_album`, `far_artist`, `whole_album`, `save_far`
- Own a streamed song: its file comes into the library — `own`, `own_far`, `ownEvery`, `arriving`, `fetches`, `retry_fetch`, `forget_fetch`, `clear_fetches`
- How a playing stream is loading (resolving, bytes, buffering, failure reason) — `loading`
- The songs of the library an artist is named on that stand on other people's albums — `also_on`
- Artists related to an artist (bands, members, those who share people, similar) — `related`
- Waveform in the position bar — `waveform`
- Skip the parts of a stream that aren't music (SponsorBlock) — `start`
- Play a track (its preferred copy, a signed stream URL) — `play`
- Play one chosen copy of a song — `choose_copy`
- Cover art — `cover`
- The story of a song — `about`
- Artist and album information — `about`
- Discogs' pages of an album, an edition, an artist or a label — `discogs`, `discogs_list`
- Lyrics (synced when the file has timings) — `words`
- Look a song's lyrics up now (LRCLIB, on demand) — `words`
- Move a song's lines sooner or later; pick a version of its words — `say_words`
- A year or a month told back, with a picture to share — `recap`
- A year told as a story, screen by screen, with pictures to share (Wrapped) — `wrapped`, `WrappedStory`
- Choose an artist's picture, and take it back — `choose_picture`, `unchoose_picture`
- Choose an album's cover, and take it back — `choose_picture`, `unchoose_picture`
- Where each value came from: every source's claims and the links (sources explorer) — `correcting`
- "This match is wrong": unlink from a source for good — `not_this_match`, `take_back_corrections`
- "Use this value": a source's claim becomes the field's manual edit — `use_claim`
- Record a listen (scrobble) — `play`
- Listen history (browse, what plays now, delete a listen) — `history`, `sounding`, `forget_listen`, `listen_is`, `listen_is_not`, `listen_was`, `choosable`
- Recently and most played albums and songs — `home`, `read_heard`, `most_of`
- How often one song or artist was played, first and last — `played`
- Most played artists, and listening statistics — `statistics`
- One's music as a map: artists as places, areas, plays by year, the day's suggestions among them — `taste_map`
- Who took part in an album and its songs, by Discogs' public file — `took_part`
- Fix listen links (unlinked, suspicious, link, unlink, re-resolve) — `listen_is`, `listen_is_not`, `listen_was`
- Names and lyrics in other scripts, with their Latin reading — `latin`
- The shared queue and Chorus Connect (play here, move playback, remote control) — `queue`, `play_on`, `arrange`, `jump`, `unqueue`
- Another app's player (what it plays now; pause, next, volume from here; the queue there and back) — `steer_app`, `hand_app`, `take_app`
- The queues left before, to go back to — `past_queues`, `go_back_to`
- Browse playlists — `playlists`
- Create, rename, copy or delete a playlist — `make_playlist`, `rename_playlist`, `copy_playlist`, `delete_playlist`
- Smart playlists: rules fill a playlist — `make_smart_playlist`, `playlist_rules`, `preview_rules`, `change_rules`
- A playlist's entries (add, remove, move, match an unmatched entry; love every song) — `add_to_playlist`, `take_out`, `move_in_playlist`, `seek_entry`, `guess_offers`, `pick_entry`, `love_playlist`
- Keep a playlist at ListenBrainz, and follow one of there — `put_on_listenbrainz`, `take_off_listenbrainz`, `follow_playlist`
- A playlist's history and undo — `playlist_changes`, `undo_playlist_change`
- Share a playlist (members by user name) — `members`, `share`, `unshare`
- Pin a playlist to the top of one's own lists — `pin_playlist`
- Playlist folders — `folders`, `make_folder`, `rename_folder`, `delete_folder`, `put_in_folder`
- Bring one's playlists from another service's export, chosen from a list — `playlist_sources`, `look_at_export`, `look_at_playlist_link`, `bring_playlist`
- Bring back a deleted playlist — `deleted_playlists`, `restore_playlist`
- Restore a deleted imported playlist — `deleted_playlists`, `restore_playlist`
- Star an album or artist — `star`
- Hide a song, album or artist (exclusions) — `hide`
- My journal of likes, ratings, stars and hides, with undo — `my_changes`, `undo_my_change`
- Choose which copy plays (copy pins and copy rules) — `choose_copy`, `copy_rules`, `set_copy_rule`, `drop_copy_rule`
- My settings (stream quality per network, show hidden, download what is loved, ListenBrainz's playlists) — `settings`, `change_setting`, `metered`
- My scrobble accounts: see them — `scrobblers`
- Alerts (an account needing credentials) — `alerts`
- My scrobble accounts: link, switch on or off, retry, remove — `link_listenbrainz`, `link_lastfm`, `finish_lastfm`, `switch_scrobbler`, `retry_scrobbler`, `remove_scrobbler`, `past_listens`, `send_past_listens`
- Download my data (history, playlists, what I love) as one ZIP — `own_data`
- My devices, app passwords, password and "log out everywhere"; letting a device manage the server — `sign_out`, `webPage`: the server lets only a signed-in browser do the rest: the phone opens its page
- Edit the library (artist, album, edition, song, copy; move a track) — `correct`
- What genres a song or an album has, to correct them — `correcting`
- Library scans (start one, see its progress, end it) — `server_now`, `scan`
- YouTube cookies for when YouTube refuses the server: upload, remove (admin) — `youtube_account`, `signed_in_at_youtube`, `connect_youtube`, `disconnect_youtube`
- The server at a glance: overview with problems, storage and caches (empty one), outside services' health, recent warnings and errors (admin; SERVER-PAGE.md) — `server_now`
- Which outside services work, now and over the last day (numbers and errors for administrators) — `services`
- Tell that something went wrong (the apps do it by themselves too), and what was told (admin) — `report`, `crashed`

## Left to the web (29)

- Albums that are here in lossy files alone (tidying the library stays on the web)
- Lossy files whose song is here in a lossless file too (tidying the library stays on the web)
- Play the audio CD in the computer's own drive (a phone has no drive; the desktop app shows the web pages)
- Copy the audio CD in the computer's own drive into the library (a phone has no drive; the desktop app shows the web pages)
- An album or a playlist as one archive, a song as its file (a ZIP is for a computer; the phone keeps songs by itself)
- Download folder, name pattern preview and format (administration stays on the web)
- Write a song's words, or correct them, for oneself (long texts are written at a keyboard; the phone shows them)
- Open a source's own record (a MusicBrainz release with its tracks, a catalogue album) (curating the library stays on the web)
- Link a song, album, edition or artist to a source's record by hand (curating the library stays on the web)
- The metadata sources: on/off and what each has said (curating the library stays on the web)
- Find the right release: ask a source now, candidates judged against ours (curating the library stays on the web)
- Which recording does a song sound like (AcoustID, on demand) (curating the library stays on the web)
- Import a folder of playlist files; write playlist files now (admin) (administration stays on the web)
- Review inbox (merge suggestions, batch decisions) (curating the library stays on the web)
- Library history and undo (curating the library stays on the web)
- Write the library's values into the files' tags (preview, write, take back) (curating the library stays on the web)
- Put the files where the naming rules say (rules, preview, move, take back) (curating the library stays on the web)
- Rename a genre, hide it, show it again (curating the library stays on the web)
- Merge and split (songs, editions, albums, artists; genres are only merged) (curating the library stays on the web)
- Credit rules (how artist credits are split) (curating the library stays on the web)
- Users (create, admin, curator, guest, disable, delete, bring back, password, log out) (administration stays on the web)
- Every user's devices (admin) (administration stays on the web)
- The extractor's automatic updates: status, history, hold, check now (admin) (administration stays on the web)
- Background jobs and every user's scrobble accounts (admin) (administration stays on the web)
- The server's CD drives and the audio CDs it copied: how far, how well, copy one again (admin) (administration stays on the web)
- What the server does by itself: each job, how it last went, run it now, stop it (admin) (administration stays on the web)
- Server settings, with undo (admin) (administration stays on the web)
- Libraries, one's own for a person (admin) (administration stays on the web)
- Library folders (admin) (administration stays on the web)
