# Guest accounts: chorus for a friend

**Status: design (session 020), step 1 built: the flag, and everything closed.** Gap [G-442]. The owner's words (2026-12-15): "i dont
want to give my friend access to my library, and i dont want them downloading in my server", and
"i dont want two servers".

## What a guest is
An account on the same server that searches, streams, and keeps playlists, loves, a queue and a
history of its own. It never learns what the owner has, and nothing it does writes a file to the
library. An admin makes it a guest; admin, curator and guest exclude each other.

## Refused unless opened
Every operation checks its rights in one extractor, `Authed<Scope>`. For a guest it answers 403,
always: the rule sits in `Principal::allows`, so Subsonic, the ListenBrainz-compatible routes and
the event socket follow it too. An operation opens itself by taking `Open<Scope>` instead, which
accepts both kinds of account and hands over which one it is. A new operation is therefore closed to guests until
somebody decides otherwise, and a test keeps the list of open ones: it walks the OpenAPI document as a
guest and compares what isn't 403 with the list below.

## What is open
| Area | Operations | What a guest gets |
|---|---|---|
| Account | `me`, `my_settings`, devices, password, pairing, log-out | their own, as now |
| Finding | `discover_search`, `discover_album`, `discover_artist`, `discover_artist_songs`, `discover_related_artists` | what the providers say, **without** the "you have it" marks and without library rows |
| Playing | `discover_materialise`, `stream`, `stream_copy`, `streams`, `track_look_up`, `track_skips`, `track_waveform`, covers | a stream, never a file (below) |
| Their things | playlists, queue, loves, ratings, history, play events, exclusions | their own rows, as now |
| Songs by id | `track`, `get_recording`, lyrics | only songs they reached themselves (below) |
| Events | `events`, `changes` | their own changes; library changes are left out |

Closed: library lists, statistics, snapshots, search of the library, genres, composers, downloads,
curation, admin, Discover's home page (it is made from the owner's library), shared playlists (they
name the owner's songs; sharing with a guest is refused).

## Two leaks to close
1. **Songs by id.** A streamed song becomes rows shared by all accounts, and may join a recording the
   owner has. A guest may ask only about songs in `guest_song (user_id, recording_id)`, written
   when they play or save a search result. Any other id answers 404, the same as one that doesn't exist.
2. **The copy that plays.** The player prefers the owner's file. For a guest the choice is made among
   stream copies only, and the answer names no path, folder, provenance or local quality. When a song
   joined one the owner has, its title, artist and cover come from the provider's claim, not from the
   library's (corrected) values.

## What it costs the owner's server
The guest's streams go through the server, from its address: twice the listening is twice the
questions to YouTube, which is what brings its bot check. So a guest has a budget: 60 songs an hour
they never opened before (`GUEST_SONGS_AN_HOUR`); more answers 409. The apps ask
YouTube by themselves where that works ([CLIENT-LOOKUPS](CLIENT-LOOKUPS.md)), which takes this load off the server for guests and everybody else;
a guest in a browser still goes through it.

## The apps
`/api/me` says `standing: "guest"`. The web and the apps then show Search, Playlists, Loved and History,
and hide the library, Discover's home, Downloads, Tidy up and Server. Saving means a playlist or a
love; "Download" is hidden on the web, and in the app keeps a song on the phone, as for anybody.

## Order
1. The flag (a migration), `Open`, everything closed, the test that walks the document, the switch
   on the server's People page.
2. `guest_song`, the choice among streams, the provider's names.
3. The pages and the app.

Each step leaves guests with less than they will have, never more.
