# Guest accounts: chorus for a friend

**Status: built: the account, the songs it reaches, its pages and its live
updates.** Gap [G-442]. The owner's words (2026-12-15): "i dont want to give my friend access to my library, and i dont want them downloading in my server", and
"i dont want two servers".

## What a guest is
An account on the same server that searches, streams, and keeps playlists, loves, a queue and a
history of its own. It never learns what the owner has, and nothing it does writes a file to the
library. An admin makes it a guest, or a group at the sign-in service does (`CHORUS_OIDC_GUEST_GROUP`, [AUTH](AUTH.md)
§Groups, [DEPLOY](../DEPLOY.md)); admin, curator and guest exclude each other.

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
| Account | `me`, `my_settings`, devices, password, pairing, log-out, an app signing itself out | their own, as now |
| Finding | `discover_search`, `discover_find`, `discover_album`, `discover_artist`, `discover_artist_songs`, `discover_artist_info`, `discover_album_info` | what the providers say, **without** the "you have it" marks and without library rows; an address inside the library answers 404 |
| Playing | `discover_materialise`, `stream`, `streams`, `track_look_up`, `track_skips`, `track_waveform`, covers | a stream, never a file (below); a waveform is empty, since only files are measured |
| Their things | playlists and folders, bringing a deleted playlist back (30 days), queue, loves, history, play events | their own rows, as now |
| Songs by id | `track`, `list_recording_lyrics`, `fetch_recording_lyrics` | only songs they reached themselves (below); lyrics only from the providers, never from the owner's files or corrections |
| Live updates | `events`, `sync`, `batch` | changes to their own playlists, loves, listens, queue, devices and settings, and what their own player loads |

Closed: library lists, statistics, snapshots, search of the library, genres, composers, downloads,
curation, admin, Discover's home page (it is made from the owner's library), shared playlists (they
name the owner's songs; sharing with a guest is refused), and what hangs on library pages a guest
doesn't have: ratings, stars, "keep out of shuffle", a song's own page, related artists, saving an
album, listening statistics, scrobbling services, Subsonic.

## Two leaks to close
1. **Songs by id.** A streamed song becomes rows shared by all accounts, and may join a recording the
   owner has. A guest may ask only about songs in `guest_song (user_id, recording_id)`, written
   when they play or save a search result. Any other id answers 404, in the same words as one that doesn't exist, also when it was merged into another
   (members are sent on to the survivor). A test asks every operation that takes a song's id.
2. **The copy that plays.** The player prefers the owner's file. For a guest the choice is made among
   stream copies only, and the answer names no path, folder, provenance or local quality. When a song
   joined one the owner has, its title, artist and cover come from the provider's claim, not from the
   library's (corrected) values, in a playlist's history too. The stream carries no date.

Two small things remain, and are accepted:
- The change feed's cursor counts every change on the server, so a guest can tell that *something*
  happened, and how much, never what.
- When the owner's files already hold timed lyrics of a song, the providers aren't asked for it, so
  a guest is told there are none. What a lookup answers a guest is said from the words they are shown
  alone, never why.

## What it costs the owner's server
The guest's streams go through the server, from its address: twice the listening is twice the
questions to YouTube, which is what brings its bot check. So a guest has a budget: 60 songs an hour
they never opened before (`GUEST_SONGS_AN_HOUR`), counted one by one also when an app asks for many at once; more answers 409. The apps ask
YouTube by themselves where that works ([CLIENT-LOOKUPS](CLIENT-LOOKUPS.md)), which takes this load off the server for guests and everybody else;
a guest in a browser still goes through it.

## The pages
`/api/me` says `standing: "guest"`. The web and the phone then have Search, Playlists,
Loved, History, the player and Settings (`web/src/lib/guest.ts` lists them); any other address shows
Search. Before anything is typed, Search holds what the guest played last and their playlists, or says in three
lines how it works. The queue ends when it ends: similar songs are found in the library. An artist's name leads to their page by name; songs and albums of the library have no link.
Menus leave out whatever the server would refuse. Saving means a playlist or a love; "Download" is
hidden everywhere (§No downloads).

An admin makes a guest on the Server page, under People. Adding a person asks which it is, a guest or somebody who
shares the library, and says what each can and cannot do; then it shows the address and name to pass on. An account
that is there already is changed in its menu. A member who becomes a guest starts with an empty queue; their playlists and loves keep the library's
songs, unseen, until they are a member again. Administrators and people who may tidy the library can't be guests.

The phone asks the same at sign-in and remembers it for a start without the server; its tabs are then Search,
Playlists, Loved, History and Settings (`ui/Guest.kt`), and its menus leave out the same.

The apps' own copy of the library (client-core's mirror) leaves out every kind the server refuses, so
a guest's phone holds only what is theirs, and no music.

## No downloads
The owner (2026-12-23): guests "may not download files from my server, they could read them". So a guest
takes no file, neither onto the server nor from it:

- **On the server** the original of a song, a chosen copy of it, the archives of albums and playlists and
  Subsonic's `download` are refused, and so is asking for a download into the library.
- **In the apps** nothing is kept on the device, neither what somebody asks to keep nor the songs played lately.
  The core asks what kind of account it is before it downloads anything, and again when the library changes or the
  server comes back (`offline/worker.rs`); a guest's device keeps nothing. What a member had kept is deleted when
  they become a guest, the next time the device reaches the server. Without the server, a guest's app plays nothing.
- **The pages** for kept music are gone for guests, with their settings and the entries in every menu.
- The player still reads ahead in the song that plays, and in the next one: that is playing.

**Nobody can stop a person from recording what they hear.** What plays on somebody's device has reached it. The
server can't tell an app that plays a song from a program that stores the same bytes, so a guest who writes such a
program, or records the sound card, has the song. These rules keep the apps from doing it; the hourly budget
below keeps it from being done in bulk with songs they never opened. Invite people you trust.

## Order
1. The flag (a migration), `Open`, everything closed, the test that walks the document, the switch
   on the server's People page.
2. `guest_song`, the choice among streams, the provider's names.
3. The pages and the app.

Each step leaves guests with less than they will have, never more.
