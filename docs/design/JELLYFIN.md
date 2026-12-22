# The Jellyfin API: Finamp and friends

chorus answers the music part of [Jellyfin](https://jellyfin.org)'s API, so an app made for a Jellyfin server plays from
chorus. Crate: `crates/chorus-jellyfin`. The guide is what [Finamp](https://github.com/jmshrv/finamp) asks and which
fields it can't do without; other apps use the same requests. Jellyfin (GPL-2.0) and Finamp (MPL-2.0) were read for
behaviour; no code was copied. Built 2026-12-22 [G-459].

## Signing in
The server's address in the app is chorus's own followed by `/jellyfin`: `https://music.example.org/jellyfin`.

- **Quick Connect** works on every server. The app shows a code; somebody signed in to chorus approves it on the web
  page's `/pair`. It is chorus's own pairing ([AUTH](AUTH.md)) under Jellyfin's names, with the same limits.
- **Name and password** works where chorus has passwords (`local` mode), with the same limit on failed attempts.

Either way the app becomes a device of kind `jellyfin_app` with an API key. It is listed with the others and revoked like
them; signing out in the app revokes it too. Its scopes are a Subsonic app's: read, stream, own playlists and loves,
scrobble. Nobody is an administrator over this API.

Checked with Feishin 1.17.0's web version on 2026-12-22 (it only knows name and password): login, lists, search,
pictures, playing, seeking, plays reported.

A login gate in front of chorus must let `/jellyfin/` through, as it does `/rest/` ([DEPLOY](../DEPLOY.md)).

**Found by itself [G-462].** With `--jellyfin-discovery true` (`CHORUS_JELLYFIN_DISCOVERY`) chorus answers the question
Jellyfin's apps send to the whole network (UDP port 7359) with `--public-url` and `/jellyfin`. Off by default: it
opens a port. Only senders on a private network are answered. In a container it needs the host's network, as a
broadcast doesn't reach a bridge.

## Why under `/jellyfin`
Jellyfin's own paths (`/Artists`, `/Playlists`, `/Search`) meet the web app's pages at the root. Jellyfin can be served
under a base path, so its apps accept one. Paths and query names ignore case there, and the apps rely on it, so the
crate has one route and matches lower-cased paths itself.

## What is answered
| Part | Requests |
|---|---|
| Server | `System/Info[/Public]`, `System/Ping`, `Branding/Configuration`, `DisplayPreferences` (fixed) |
| Person | `Users/Me`, `Users/{id}` (the caller only), `UserViews` (one library, "Music") |
| Lists | `Items` for songs, albums, artists, playlists and genres, with filters (album, artist, genre, year, loved, played, first letter, search) and every sort Finamp offers; `Artists`, `Artists/AlbumArtists`, `Genres`, `Items/Latest` |
| Narrowing | `Items/Filters`: the genres and years there are; `Studios`: always none |
| Suggestions | `{kind}/{id}/InstantMix` (the person's shuffler over the item's genre), `…/Similar` |
| Audio | `Items/{id}/File` and `/Download` (the original), `Audio/{id}/stream[.ext]`, `/universal`, `/main.m3u8`, `Items/{id}/PlaybackInfo`, `Audio/{id}/Lyrics` |
| Pictures | `Items/{id}/Images/Primary`, without a credential as in Jellyfin |
| Own marks | `UserFavoriteItems/{id}`: a love for a song, a star for an album or artist |
| Playlists | make, rename, replace, add, remove, move, delete; also those shared with the person |
| Plays | `Sessions/Playing`, `/Progress`, `/Stopped` |

Older spellings (`/Users/{id}/Items/…`) are read as the newer ones. Anything else is a 404.

**Lists** are kept as ids in order (`chorus-services`' `listing`), per person, until their marks or the library change;
a page then reads only its own rows. A **random** order is the exception: a device gets a shuffled deck for each such
list. Finamp asks for every page of one from its start, so there a request for the first page takes the next cards, the
last page comes short, and the one after is a new shuffle. A single request for a few random ones gets its full number:
at the deck's end only pages within two minutes of each other count as scrolling, and one that asks for fewer than the
request before starts anew. A deck is forgotten after ten quiet minutes. OpenSubsonic's random album list uses it too.

**Streamed songs and albums** show where somebody looks for something: in a search, among loves and what was played, and
on an artist's or album's own page (and in playlists). The full lists of songs, albums and artists hold what is here. A
stream's `Container` is what its service sends (`webm`, `m4a`, `mp3`), its `Size` is missing, and it isn't `IsRemote`,
since it comes through chorus like a file.

**Streams.** The original is sent when the app lists its format and the bitrate fits, or asks for it. Otherwise chorus
makes Opus or MP3, whichever is nearer to what was named; a request for AAC gets MP3. HLS is one segment, the whole song
as MP3.

**Plays.** The app reports a position every few seconds. chorus keeps events, not positions: started, paused, resumed,
seeked, ended. One more is written when enough was heard for a listen, so an app that dies later still gets it. The
listen rule stays chorus's own ([SCROBBLES](SCROBBLES.md)): a claimed position is not time heard.

**Remote control.** An app that plays is shown in Chorus Connect ([CONNECT](CONNECT.md#apps-of-other-apis-2026-12-22-g-461)). One that posts
`Sessions/Capabilities[/Full]` with `SupportsMediaControl` and opens `/socket` gets buttons there: they arrive as
`Playstate` messages (`Unpause`, `Pause`, `NextTrack`, `PreviousTrack`, `Seek`), the volume as `GeneralCommand`
`SetVolume` when it lists that command. Written after Finamp's own PlayOn code; not tried with the app yet.

**A service that is paused** after failures answers 503 with `Retry-After`, here and over Subsonic, and "no other service
has this song" is remembered for 15 minutes, so an app's retries don't search again.

## Not answered on purpose
- Deleting songs or changing the library: chorus's own clients do that.
- "Mark as played": a listen is something that was heard.
- The list of accounts before signing in is always empty.

## Left
- HLS in short pieces, so a jump in a transcoded song needn't wait for the whole file [G-460].
- Moving the queue between one of these apps and a chorus device, and controlling chorus from them [G-461].
