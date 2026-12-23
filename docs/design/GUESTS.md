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
| Playing | `discover_materialise`, `stream`, `streams`, `track_look_up`, `track_skips`, `track_waveform`, covers | a stream; the owner's file only as one (below); a waveform is empty, since only files are measured |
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
2. **What a song says of itself.** To a guest every song is a provider's stream: the answer names no path,
   folder, provenance or quality of a file. When a song joined one the owner has, its title, artist, length and
   cover come from the provider's claim, not from the library's (corrected) values, in a playlist's history too,
   and it names no album of the library.

## The owner's files
The owner (2026-12-23): guests may hear the files, "but they could not see whether they are local or streamed".
A song a guest found plays from the owner's file when there is one, sent as its provider would send it
(`playback::plan_for_guest`):

- **Only a song they reached** by searching for it, as above, and only a file at most 2 seconds longer or shorter than the
  length they were shown: another version would give itself away. Songs over 15 minutes come from the provider.
- **Never the file itself.** ffmpeg makes it into the provider's kind of stream first (WebM with Opus for YouTube,
  AAC for SoundCloud, MP3 for Bandcamp, at about their bitrate, in stereo), without tags, pictures or chapters.
  This copy is made whole, so it has a length and can be asked for in pieces, and is kept in the cache of converted songs. With another
  quality chosen in the settings both a file and a stream are converted alike.
- **The same headers**, for a file, a stream and one kept from before: no date, no name of a version, and
  `no-store`, so a browser keeps no copy.
- When the file can't be read, the provider's stream plays.
- An app that asks YouTube by itself still does so, for every song alike: that costs the server nothing. The server
  sends the file when the app is refused there, and to browsers.

**What still tells them apart.** Nothing a page or an app shows. Somebody who looks closely, with tools, can learn
that a song was on this server before they asked, and sometimes that it is a file:

| What | How much it says | What would close it |
|---|---|---|
| **The song's id** holds the time it was made (UUIDv7). A song new to the server has the time of the guest's click, one the owner has, or somebody else played, an older time. Songs scanned together have nearly the same time. | The surest sign, in every answer about a song | Ids of their own for each guest, translated in every operation that takes or gives one: a table and about a week of careful work |
| **The bytes.** Our copy says it was made by ffmpeg's library ("Lavf"), YouTube's says Google. The bitrate is steadier, a very quiet or very loud master sounds as the owner's does. | Sure, for somebody who opens the file in a program | Sending every stream through ffmpeg too: twice converted, and more work for the server |
| **The exact length** may differ from the provider's by up to 2 seconds. | Sure, for somebody who compares with YouTube's own | Only files of the very same length, which are few |
| **The start.** The first play of a file waits for ffmpeg (2 seconds for 4 minutes on a desktop processor, more on a small one), then all of it arrives at once; a stream waits for YouTube and arrives piece by piece. | Weak: a stream somebody played before also arrives at once | Holding files back artificially |
| **What YouTube refuses.** A song taken down since, or while YouTube refuses this server, still plays from the file. | Weak, and seldom | Nothing worth doing |
| **Timed lyrics** of the owner's files: the providers aren't asked then, and a guest is told there are none (below). | Weak: many songs have none | Asking the providers all the same |

A song no provider has can't give itself away: a guest never finds it.

Two small things remain, and are accepted:
- The change feed's cursor counts every change on the server, so a guest can tell that *something*
  happened, and how much, never what.
- When the owner's files already hold timed lyrics of a song, the providers aren't asked for it, so
  a guest is told there are none. What a lookup answers a guest is said from the words they are shown
  alone, never why.

## What it costs the owner's server
The guest's streams go through the server, from its address, and each question to YouTube brings its bot check
nearer. Songs the owner has as files ask nothing: ffmpeg works a few seconds once per song instead. For the others a guest has a budget: 60 songs an hour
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
