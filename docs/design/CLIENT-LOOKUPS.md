# Look-ups in the app: YouTube without the server

**Status: built for the apps' streams (session 020); search stays on the server.** Gap [G-450]. The owner's words (2026-12-15):
"youtube lookups in the client would be great, offloading the server and cleaning my IP", and about
writing our own: "you know yt-dlp can already use visionos right? isnt it better to just route it there in
a smarter way that built several paths that may break in the future".

## Decided
**The recipe comes from yt-dlp, the request from the app.** yt-dlp knows which of YouTube's clients gets a
stream's address with one plain request: no JavaScript, no PO token, no account (today `visionos`). The
server's yt-dlp, kept current by its updater (DISCOVERY.md §5), tells the app how that client introduces
itself. The app sends the one request and fetches the bytes. Anything else that happens, the app asks the
server for the stream, as it always did.

So there is no second extractor. When YouTube closes a client, yt-dlp changes its table, the server takes
the new yt-dlp, and the apps follow the same day without a release. A yt-dlp with no such client left means
an empty list, and everything goes through the server.

## Why not an extractor in the app
| Way | Why not |
|---|---|
| yt-dlp itself on the phone | Python and a JavaScript engine in the app, tens of MB, and its own updater |
| NewPipeExtractor, the Metrolist/InnerTune code, `rustypipe` | complete, but GPL-3.0 with JavaScript or PO-token machinery to ship and follow |
| `ytdown` (Apache-2.0/MIT), or our own table of clients | the identities are written in the code. yt-dlp changed its own about monthly in 2026, and every change would need an app release |

All of them were read for what YouTube expects; no code was taken (CREDITS.md). What they agree on: a
request without visitor data is taken for a bot, and YouTube gives that data to whoever asks.

## What runs where
| Step | Where | Why |
|---|---|---|
| Search | server | one cheap request that doesn't bring the bot check. Its answers are merged with the library and signed, so a song's name is never the app's word |
| Placing a hit (`discover_materialise`) | server | history, loves and playlists hang on its rows, as for every song |
| How to ask (`track_look_up`) | server | from its yt-dlp |
| A stream's address | **app** | this is what YouTube counts against an address |
| The bytes | **app** | the address holds only for the IP that asked (`ip` is among its signed parameters), so whoever asks must also fetch |
| Skips, lyrics, covers, plays | server | nothing to do with the bot check |

The server learns nothing new from the app: no names, no addresses, no bytes. It trusts a play as it trusts
any play of that person's. The browser can't do this (YouTube's answers don't allow other sites), so it keeps
using the server.

## How a song plays
1. `GET /api/library/tracks/{id}/look-up` answers the video and the clients, or `video: null`: a file or a
   kept stream plays, the quality setting wants a transcode, or there is no light client. A guest may ask
   about the songs they reached.
2. Once per start the app asks `youtubei/v1/visitor_id` for a visitor name, kept in memory only.
3. `youtubei/v1/player` answers the formats. The app takes Opus first, then the most bits; never the
   loudness-flattened version or a dub.
4. The answer says the length too, so the address goes to the player untried: opening one more connection
   only to try it cost a connection and a round trip. The player says whether it could read it; a refused address
   counts as a failure and the server's stream plays. The whole look-up may take 5 s, then the server is asked.
5. The bytes are read in parts of 10 MiB (YouTube slows down one long answer). The server's stream is the
   **spare**: when YouTube's breaks off, a change of network for instance, reading goes on from the
   spare at the same byte, if both have the same length.

A song tapped in a search or a list of the world's gets its place on the server first; its look-up begins as soon
as it has one, beside the other songs of the list. An address is used again for ten minutes, so the player, a
skip back and the songs fetched ahead ask once.

Songs fetched ahead and pinned songs take the same way, when their quality is the original or Opus at 128
kbps or more.

## When it fails
| What happens | What the app does |
|---|---|
| "confirm you're not a bot", 403, 429 | a new visitor name, once; then no look-ups for 15 minutes |
| three failures in a row of any other kind | the same 15 minutes |
| this song only (age, country, gone) | the server is asked for this song |
| an advertisement of more than 3 s comes first | the server is asked for this song |
| an older server | 404: the server is asked |

While its look-ups work, the app says so with each request (`x-chorus-looks-up`), and the server no longer resolves
YouTube's streams ahead for it. Skips are read without resolving the stream.

## What the app will and won't do for a server
A server tells the app what to send, so the app checks where: only to hosts under `youtube.com`, over
HTTPS, without the device's key, and it reads sound only from `googlevideo.com`. YouTube sees the
listener's address and no name.

## What it costs
- A song an app plays isn't kept in the server's stream cache, has no waveform, and isn't on the board of
  loading streams.
- An app's queue doesn't prepare a stream for a browser that takes over: that one starts in 2 to 3 s.
- "Made for kids" videos aren't given to `visionos`; they come from the server.

## Measured (2026-12-17, about ten requests from a home connection)
The player request took 0.12 to 0.21 s (the server's yt-dlp: 2 to 3 s). A 3.4 MB song arrived in 0.82 s.
The address is valid for six hours. The app's own code, from nothing to a checked address: 0.85 s.

Step by step (2026-12-22, two songs, a wired home connection): first connection 57 ms, visitor name 39 ms, player
request 101 and 187 ms; the file server: a connection 22 to 55 ms, one byte 10 ms, the player's own connection
22 ms, the first 64 KB 25 ms. A phone's mobile network makes every connection several times slower.

## Not built
**Search in the app** [G-450]. It would save one request per search, and the server would have to take names from the app for
rows every account shares: a wrong title would then show in other people's lists. It would need names
that stay with the person until the server has checked them. Not worth it while search brings no bot check.
