# YouTube look-ups in the app

The native apps can ask YouTube for a stream's address themselves and fetch the sound directly. The server then
neither resolves the song nor carries its bytes. This page is for developers of the apps and for administrators who
want to know which machine talks to YouTube.

It applies to songs from YouTube Music and YouTube. Other services always go through the server, and so does every
search.

## How a song plays

1. The app asks `GET /api/library/tracks/{id}/look-up` (scope `stream`; guests may ask too).
2. The server answers with the video and the clients that can be used:

   ```json
   {
     "video": "<video id>",
     "clients": [{ "name_id": 0, "host": "www.youtube.com", "context": {} }]
   }
   ```

   `context` is sent to YouTube as it is, and so is `params` for a client that has one.

3. The app asks YouTube for a visitor name (`youtubei/v1/visitor_id`) once per start and keeps it in memory.
4. It asks `youtubei/v1/player` as one of the clients and chooses the stream.
5. It fetches the sound from `*.googlevideo.com` in parts of 10 MiB. The server's stream is kept as the spare address
   ([READ-AHEAD](READ-AHEAD.md)).

`video` is `null` when the app should use the server's stream: a file or a kept stream plays, the stream quality asks
for a conversion, or no suitable client is known.

**Why the list comes from the server:** YouTube changes which clients work. The server reads them from its running
yt-dlp, which its updater keeps current ([DISCOVERY](DISCOVERY.md) §5). Only clients that need no JavaScript, no account
and no proof-of-origin token are sent. The apps follow a change without a new release.

An app that does this sends the header `x-chorus-looks-up`. The server then doesn't resolve YouTube's songs ahead for
it.

## Limits and safety

| What | Limit |
|---|---|
| The whole look-up | 5 s |
| A wait that YouTube asks for before the sound | 3 s; longer goes to the server |
| Size of an answer | 4 MiB |
| An address is used again for | 10 minutes |
| Hosts | HTTPS only: `*.youtube.com` for questions, `*.googlevideo.com` for sound |

## When it fails

The server's stream plays instead, and the listener notices nothing but a short wait.

| What happened | The app |
|---|---|
| This one video can't be had this way | uses the server for this song only |
| Three failures in a row | leaves YouTube alone for 15 minutes |
| YouTube refuses (403, 429 or a bot check) | tries once with a new visitor name; refused again, it rests for 15 minutes |

## What it changes

- The request comes from the device's address, not the server's, and saves the server's budget
  ([DISCOVERY](DISCOVERY.md) §4).
- The song isn't put into the server's stream cache. It has no waveform or measured loudness until it was played
  through the server.
- It doesn't appear among the streams that the server is loading.

The web page can't do this, because YouTube doesn't let pages of other sites read its answers.

The code is `crates/chorus-client-core/src/lookup.rs`.

## Limitations

- Searches always go through the server [G-450].
