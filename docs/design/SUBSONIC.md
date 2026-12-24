# OpenSubsonic API

What chorus supports of the [OpenSubsonic](https://opensubsonic.netlify.app/) API, for people who connect an app such as
Symfonium or Feishin, and for developers. The code is `crates/chorus-subsonic`.

## Connecting an app

1. In the web app, add a device of the kind "Subsonic app", or run
   `chorusd device add --user alice --name "Symfonium"`.
2. In the app, enter the server's address, your user name, and the **app password** you were shown. Apps that support
   API keys can use the key instead.

Each app gets its own device, so you can revoke one without touching the others. Your chorus password does not work here
([why](AUTH.md#credentials)). Guest accounts cannot use this API.

Web players may be served from any address: `/rest` allows cross-origin requests, because it takes a credential in each
request and never the browser's session.

## Methods

The route is `/rest/{method}`, with or without `.view`. Scopes are those of the device ([Authentication](AUTH.md#scopes)).

### System

| Method | Notes |
|---|---|
| `ping`, `getLicense`, `tokenInfo` | Any device |
| `getOpenSubsonicExtensions` | No credential needed |
| `getUser`, `getUsers` | The caller, with the device's scopes as roles. All users only for a device with the `admin` scope |
| `startScan`, `getScanStatus` | Need `curate`, which a Subsonic app does not have by default |

### Browsing and searching (`library`)

| Method | Notes |
|---|---|
| `getArtists`, `getArtist`, `getAlbum`, `getSong` | Artists are indexed by letter, ignoring leading articles and accents |
| `getIndexes`, `getMusicDirectory` | The same library as folders: artist, album, songs. These are not the folders on disk |
| `getMusicFolders` | See [One music folder](#one-music-folder) |
| `getAlbumList2`, `getAlbumList` | `newest`, `recent`, `frequent`, `random`, `starred`, `highest`, `byGenre`, `byYear`, `alphabeticalByName`, `alphabeticalByArtist`. Pages of one random list belong together for ten minutes |
| `search3`, `search2`, `search` | Every word must match the start of a word; accents are ignored. `search3` with an empty query lists everything, which apps use to sync. Songs of the streaming services follow the library's ([below](#songs-of-the-streaming-services)) |
| `getGenres`, `getSongsByGenre` | See [Genres](GENRES.md) |
| `getRandomSongs` | By the person's shuffle setting, never a song hidden from shuffle. `size` 10 by default, 500 at most |
| `getSimilarSongs`, `getSimilarSongs2` | A mix around an artist, an album or a song ([Shuffle](SHUFFLE.md)) |
| `getTopSongs` | The artist's songs the person played most, then those of the library that most people play: by the [map of music](RADIO.md#the-map-of-music), or by ListenBrainz where the map doesn't know the artist. ListenBrainz is asked in the background, the first time an app wants the artist and again after 90 days, so the first answer may lack them |
| `getArtistInfo`, `getArtistInfo2`, `getAlbumInfo`, `getAlbumInfo2` | Text, MusicBrainz id, picture addresses and near artists ([Artist information](ARTIST-INFO.md)) |
| `getLyrics`, `getLyricsBySongId` | Plain text, or synced lines and words ([Lyrics](LYRICS.md)) |
| `getStarred`, `getStarred2`, `getNowPlaying` | The caller's own only: nobody sees what others play |

### Playing (`stream`)

| Method | Notes |
|---|---|
| `stream` | The original with `Range`, or converted as `format`, `maxBitRate` or the person's [playback quality](SETTINGS.md#playback-quality) say. `timeOffset` starts later in the song |
| `getTranscodeDecision`, `getTranscodeStream` | The app says what it can play; chorus answers whether the song plays as it is or what it is converted to |
| `download` | Always the original file |
| `getCoverArt` | `size` gives a thumbnail ([Cover art](COVER-ART.md)) |

### The person's own things (`playlists`)

| Method | Notes |
|---|---|
| `star`, `unstar` | A song is loved, which also reaches ListenBrainz and Last.fm. An album or artist is starred |
| `setRating` | Songs, albums and artists |
| `getPlaylists`, `getPlaylist`, `createPlaylist`, `updatePlaylist`, `deletePlaylist` | See [Playlists](#playlists) |
| `getPlayQueue`, `savePlayQueue`, `getPlayQueueByIndex`, `savePlayQueueByIndex` | See [The queue](#the-queue) |
| `getBookmarks`, `createBookmark`, `deleteBookmark` | A place in a song, one for each song and person. chorus's own apps don't show them |

### Plays (`scrobble`)

| Method | Notes |
|---|---|
| `scrobble` | With `submission=true` a listen of each `id`, at `time` or one song length ago. Otherwise only "now playing" |
| `reportPlayback` | The app says where it is in the song, and chorus counts the listen itself ([Scrobbles](SCROBBLES.md)) |

### Extensions

| Extension | Versions |
|---|---|
| `apiKeyAuthentication`, `transcodeOffset`, `transcoding`, `indexBasedQueue`, `playbackReport` | 1 |
| `songLyrics` | 1, 2 |

A method that is not listed here answers HTTP `404` with a Subsonic error that names it.

## Errors and formats

XML is the default, `f=json` and `f=jsonp` are supported. Errors come with HTTP `200` and one of these codes:

| Code | Meaning |
|---|---|
| 0 | Anything else; the text says what |
| 10 | A parameter is missing |
| 40 | Wrong user name or app password |
| 43 | More than one way to sign in was used, or one is incomplete |
| 44 | Invalid API key |
| 50 | The device or person may not do this |
| 70 | Not found |

A stream whose provider is paused after failures answers HTTP `503` with `Retry-After`.

Ids carry their kind: `ar-`, `al-`, `tr-` and `pl-`, followed by the public UUID. An album's id where a song is expected
is "not found". A song that only a streaming service has so far is `st-<service>.<its id there>`.

## Songs that only stream

Streamed songs and albums appear in searches, among starred things, in `recent` and `frequent`, on an artist's or album's
own page, and in playlists. The full lists hold what is here as files. A stream's `size` is 0, because it is not known
before the song is fetched.

### Songs of the streaming services

`search3`, `search2` and `search` fill the first page of songs up with those of the streaming services, 20 at most. A
device needs the `stream` scope for them. `search3` and `search2` do the same with albums and artists.

- **No song twice.** One that is among the library's answer is left out: same title, version and artist, and nearly the
  same length. One that is here but wasn't found by the words is listed as the library's own.
- **The library's answer never waits long**, 1.2 s at most, and never fails because of a service. A late service is
  there for the same search a moment later.
- **Few questions.** Apps search with every letter. The services are asked once the app has asked nothing else for 0.4 s,
  for three letters or more (two in Chinese, Japanese or Korean). An empty query, a full page and a later page ask nobody.
- **A row on the first use.** A song that is only shown isn't stored. It gets its place in the library when an app
  streams, downloads, stars, rates, scrobbles, bookmarks or queues it, or puts it into a playlist. Its `st-` id stays
  valid beside the `tr-` id it has from then on.
- **Albums and artists are never stored.** Their ids are `sa-<service>.<its id there>` and `sr-…`. `getAlbum`,
  `getArtist` and `getMusicDirectory` read them from the service. Their songs are used like any other found song. An
  album or artist itself can't be starred or rated, and has no `getAlbumInfo` or `getArtistInfo` [G-179].
- Before that, `getSong` and `getCoverArt` answer from what the search said, which the server remembers for a day and
  until it restarts. After that, a song that is used is looked up at its service.

## Playlists

- The caller sees their own playlists and those shared with them. `readonly` is true where they may only read. Only the
  owner may rename or delete one (error 50 otherwise).
- Only songs that can be played are listed. Entries without a song stay in the playlist unseen, and also survive
  `createPlaylist` with a `playlistId`, which replaces the listed ones.
- `songIndexToRemove` counts the entries as the app saw them. Songs are removed first, then added.
- All song ids are checked before anything is written.
- `comment` and `public` are ignored: chorus shares by invitation only.

## The queue

chorus keeps one queue per person, in two layers: what was started (an album, a playlist) and what the person added
([Connect](CONNECT.md)). Subsonic has one list, so the layers are joined in playing order.

- Saving the same list changes only the current song and the position. Apps that save every few seconds therefore leave
  the layers alone.
- Saving another list starts it as a new queue. Saving no songs clears the queue.
- The name of what was started, repeat, shuffle and past songs cannot be expressed. `changedBy` is always `chorus`.

## Conversion

| Request | Result |
|---|---|
| `format=raw` | The original |
| `format=opus` or `mp3` | The original if it is that format within the limit, otherwise converted |
| Only `maxBitRate` | Opus, if the file is lossless or above the limit |
| An unknown format, `maxBitRate=0` | Ignored; the person's setting counts |

Opus is made at 128 kbit/s and MP3 at 192 unless the request says otherwise, within 32 to 320. A converted song is sent
while it is made and kept in a cache (`--transcode-cache`; size in the [settings](SETTINGS.md#server-settings)). It is kept
only when the conversion finished, and made again when the file changes. Conversions that start in the middle of a song
are not kept. `--ffmpeg` names the program that converts.

## Users

`createUser`, `updateUser`, `deleteUser` and `changePassword` are not offered. Managing people and passwords needs a
browser session and never a device's credential. Use the Server page or `chorusd user`.

## One music folder

`getMusicFolders` answers one folder, "Music", also with several library directories, and `musicFolderId` is ignored. An
album may have one copy in one directory and another copy elsewhere, and the [copy rules](COPY-RULES.md) choose between
them. A filter by folder would split albums that the library shows as one.
