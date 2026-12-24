# Jellyfin API

chorus answers the music part of [Jellyfin](https://jellyfin.org)'s API, so that apps made for a Jellyfin server, such as
[Finamp](https://github.com/jmshrv/finamp), can play from it. This page is for people who connect such an app and for
developers. The code is `crates/chorus-jellyfin`.

## Connecting an app

Enter the server's address followed by `/jellyfin`, for example `https://music.example.org/jellyfin`.

| Way to sign in | When |
|---|---|
| **Quick Connect** | Always. The app shows a code; approve it on chorus's `/pair` page while signed in. It is chorus's own [pairing](AUTH.md#device-pairing) |
| **Name and password** | With `--auth-mode local` |

The app becomes a device of the kind `jellyfin_app`, listed and revoked like any other. Signing out in the app revokes it
too. It may read the library, stream, keep the person's playlists and loves, and scrobble. Nobody is an administrator
through this API, and guest accounts cannot use it.

A login gate in front of chorus must let `/jellyfin/` through ([Deployment](../DEPLOY.md)).

### Finding the server by itself

With `--jellyfin-discovery true` (`CHORUS_JELLYFIN_DISCOVERY`), chorus answers the broadcast by which Jellyfin apps look
for servers, on UDP port 7359. It answers with `--public-url` and `/jellyfin`, and only to senders on a private network. It
is off by default because it opens a port. In a container it needs the host's network, since a broadcast does not reach a
bridge.

## What is answered

Paths and parameter names ignore case, as in Jellyfin. Older spellings such as `/Users/{id}/Items` are read as the newer
ones. Anything not listed is a `404`.

| Part | Requests |
|---|---|
| Server | `System/Info`, `System/Info/Public`, `System/Ping`, `System/Endpoint`, `Branding/Configuration`, `DisplayPreferences`, `Plugins` (none) |
| Signing in | `QuickConnect/Enabled`, `/Initiate`, `/Connect`, `Users/AuthenticateByName`, `Users/AuthenticateWithQuickConnect`, `Sessions/Logout` |
| Person | `Users`, `Users/Me`, `Users/{id}` (the caller only), `UserViews` (one library, "Music"). `Users/Public` is always empty |
| Lists | `Items` for songs, albums, artists, playlists and genres, with filters and sorting; `Items/{id}`, `Items/Latest`, `Artists`, `Artists/AlbumArtists`, `Genres`, `MusicGenres` |
| Filters | `Items/Filters`, `Items/Filters2`: genres and years. `Studios` is always empty |
| Mixes | `{kind}/{id}/InstantMix`, `{kind}/{id}/Similar` |
| Audio | `Items/{id}/File`, `/Download`, `/PlaybackInfo`, `Audio/{id}/stream`, `/universal`, `/main.m3u8`, `/master.m3u8`, `/Lyrics` |
| Pictures | `Items/{id}/Images/Primary`, without a credential, as in Jellyfin |
| Marks | `UserFavoriteItems/{id}`: a love for a song, a star for an album or artist |
| Playlists | Make, rename, replace, add, remove, move and delete; shared ones too |
| Plays | `Sessions/Playing`, `/Progress`, `/Stopped`, `/Ping` |
| Remote control | `Sessions`, `Sessions/Capabilities`, `Sessions/Capabilities/Full`, the socket |

**Why under `/jellyfin`:** Jellyfin's paths, such as `/Artists`, would collide with the pages of the web app. Jellyfin can
itself be served under a base path, so its apps accept one.

## Behaviour

**Lists.** The full lists hold what is here as files. Streamed songs and albums appear in searches, among loves, in
playlists, in what was played, and on an artist's or album's own page. A random list is dealt like a deck of cards: a
device gets pages without repeats, and the deck is forgotten after ten quiet minutes.

**Songs of the streaming services** follow the library's in a search for songs, by the same rules as in
[Subsonic's searches](SUBSONIC.md#songs-of-the-streaming-services): on the first page while it has room, 20 at most, and
only for a device with the `stream` scope. A search narrowed to favourites, a genre, a year or an album stays in the
library. See [their ids](#ids-of-songs-that-only-stream).

**Audio.** The original is sent when the app lists its format and the bit rate fits. Otherwise chorus makes Opus or MP3,
whichever is nearer to what the app named; a request for AAC gets MP3. HLS is MP3 in pieces of ten seconds, cut
out of one conversion while it is made, so a jump waits only until the conversion got there. An MP3 that is sent as it
is comes as one piece. A service that is paused after failures answers `503` with `Retry-After`.

**Plays.** The app reports a position every few seconds. chorus turns that into events (started, paused, resumed, seeked,
ended) and decides by its own rule whether it was a [listen](SCROBBLES.md). A claimed position is not time heard.

**Remote control.** An app that plays is shown in [Connect](CONNECT.md). One that announces media control and opens the
socket can be steered from there: play, pause, next, previous, seek, and the volume if it lists that command.
It is also given a queue, by Jellyfin's `Play` message with `PlayNow`.

**The app's queue** is read from `NowPlayingQueue` in the playback reports. Jellyfin's own apps send all of it and mark
the song by `PlaylistItemId`; Finamp sends only what comes after the song, and only when it reports its queue.

## Ids of songs that only stream

A song that was only shown has no row in the library, but Jellyfin's apps expect a uuid. chorus makes one from the
stream: 2 bits for the service, 66 for the song's name there and 54 for a check under the server's key.

- **The same stream always has the same id.** It is a uuid of version 8, and the library's own ids are version 7, so the
  two never meet. Nothing is stored for it.
- **It can be read back** for YouTube Music, YouTube and SoundCloud, also after a restart: a song in an app's old queue
  plays, whether it was used before or not.
- **Bandcamp names a song by its page,** which is too long. The id holds a hash of it, looked for among the songs shown
  lately and those that are in the library. After a restart, a Bandcamp song that nobody used is not found.
- **Only this server can make one.** Pictures need no credential, and an id somebody made up must not tell what people
  search for here. With a new server key, the ids that apps kept name nothing.
- **It stays valid** beside the row's own id. An app that asks with it gets the item under it, so an app that restores
  its queue finds its songs. Lists name the song by its row's id, so an app may take the two for two songs.

| Request | A song that was only shown |
|---|---|
| Item details, `Items?ids=`, its picture | As the search showed it, which the server remembers for a day and until it restarts. No row |
| Lyrics, removing a love | Not found. No row |
| `Similar` | An empty list. No row |
| `PlaybackInfo`, every kind of audio and download, a love, a playlist, a playback report, `InstantMix` | It gets its row first. If nobody remembers the song, its service is asked for it |
| The rest of `NowPlayingQueue` in a report | It gets its row if the server remembers it; else it is left out, since reports come every few seconds |

**Albums and artists** of the services follow the library's in a search too. Their ids hold a hash, as Bandcamp's songs' do,
so they are known for a day after they were shown and until the server restarts. `Items` with one as `ParentId`,
`AlbumIds`, `ArtistIds` or `AlbumArtistIds` reads its songs or albums from the service. They never get a row.

## Not supported

- Deleting songs or changing the library. Playlists can be deleted.
- "Mark as played": a listen is something that was heard.
- The list of accounts before signing in.

## Limitations

- Albums and artists of the streaming services can be opened, but not loved, and there is no mix from them [G-179].
- Songs of the streaming services have not been tried with Finamp itself [G-179].
- Remote control and moving the queue have not been tested with Finamp itself [G-461].
