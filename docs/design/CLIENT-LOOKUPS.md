# Look-ups in the app

The native apps can ask YouTube for a stream's address themselves and fetch the sound directly. The server then
neither resolves the song nor carries its bytes. Bandcamp's sound they fetch directly too. This page is for developers of the apps and for administrators who
want to know which machine talks to YouTube.

It applies to songs from YouTube Music, YouTube and [Bandcamp](#bandcamp). SoundCloud always goes through the server, and
so does every search.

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

3. The app asks YouTube for a visitor name (`youtubei/v1/visitor_id`) once per start and network, and keeps it in memory.
4. It asks `youtubei/v1/player` as one of the clients and chooses the stream.
5. It fetches the sound from `*.googlevideo.com` in parts of 10 MiB. The server's stream is kept as the spare address
   ([READ-AHEAD](READ-AHEAD.md)).

The server answers this from what it knows, without asking YouTube. A server that YouTube refuses, or whose budget is
used up, still says how. After an update of yt-dlp it names the clients of the previous version until the new one runs.

`video` is `null` when the app should use the server's stream: a file or a kept stream plays, the stream quality asks
for a conversion, or no suitable client is known.

With `?as_it_is=true` the quality setting doesn't count. The app adds it for downloads, which have a quality of their
own, and when the server can't get the song.

**Why the list comes from the server:** YouTube changes which clients work. The server reads them from its running
yt-dlp, which its updater keeps current ([DISCOVERY](DISCOVERY.md) §5). Only clients that need no JavaScript, no account
and no proof-of-origin token are sent. The apps follow a change without a new release.

### Bandcamp

Bandcamp's addresses hold for whoever has them, so the server reads the song's page and answers with the address:
`{"video": null, "clients": [], "sound": "https://….bcbits.com/…"}`. The app takes only HTTPS addresses at `*.bcbits.com`,
asks for one byte to learn the length, and plays from there. If that fails, the server's stream plays, and nothing
changes for YouTube's songs.

An app that asks YouTube by itself sends the header `x-chorus-looks-up`. The server then doesn't resolve YouTube's songs ahead for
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

### When the server is refused too

If the server answers 502 or 503 for a YouTube song, nobody else is left to ask. The app then asks YouTube once more by
itself, even during the 15 minutes. It uses a new visitor name, and takes the song as it is even if the quality setting
asks for a conversion.

- The next such question waits 1 minute, then 2, 4 and 8, and never more than 15. Nothing is asked in between.
- Once YouTube sends a song, or answers that only this song can't be had, the wait and the 15 minutes end.
- If this fails as well, the listener reads both reasons: the server's own words, then "YouTube refuses this device too",
  "This device gets no answer from YouTube either" or "This device can't get the song from YouTube either".

Downloads don't do this. They are tried again later and go on by themselves when the 15 minutes are over.

### On another network

On another network YouTube sees another address. The app then forgets the visitor name, the failures, the 15 minutes and
the addresses it found, and starts over. An app calls `Session::network(true)` when it is on another network. Android
tells its app; the desktop app looks every 5 seconds whether its own address on the way out is another one, which sends
nothing (`apps/chorus/src/network.rs`).

## What it changes

- The request comes from the device's address, not the server's, and saves the server's budget
  ([DISCOVERY](DISCOVERY.md) §4).
- The song isn't put into the server's stream cache. It has no measured loudness until it was played
  through the server. Its waveform the app draws itself ([READ-AHEAD](READ-AHEAD.md)).
- It doesn't appear among the streams that the server is loading.

The web page can't do this, because YouTube doesn't let pages of other sites read its answers.

The code is `crates/chorus-client-core/src/lookup.rs`.

## Limitations

- The look-ups have not been tried on many devices and networks [G-450].
- Searches always go through the server. YouTube refuses plays and searches separately, and chorus pauses each by
  itself ([DISCOVERY](DISCOVERY.md) §4), so a search usually works while plays are refused. A song from a search result can be played while YouTube refuses the
  server, but a song that is known by name only (from a chart or a full album list) must be searched for first.
- A new address within the same network isn't noticed, for example when a router reconnects.
- Downloads as MP3 or in a low quality need the server's conversion, and so the server's own access to YouTube.
