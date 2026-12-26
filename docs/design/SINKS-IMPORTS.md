# Services and imports

How chorus talks to ListenBrainz and Last.fm, and how it reads exported listening histories. Users find here which files
they can import; developers find the rules of the clients in `crates/chorus-providers`. What happens to a listen
afterwards is in [Scrobbles](SCROBBLES.md).

## Imports

Upload files under Settings in the web app, or use the command line:

```sh
chorusd import spotify alice ~/Downloads/spotify/        # a folder or files
chorusd import lastfm alice history.json --forward       # also send them to the connected accounts
```

| Format | Files |
|---|---|
| `listenbrainz` | The export zip from listenbrainz.org, a `.jsonl` file, or the older single JSON array |
| `lastfm` | Pages of `user.getRecentTracks` as JSON: one page, or an array of pages |
| `maloja` | `maloja_export_<date>.json` |
| `spotify` | The zip of the Extended Streaming History or of the Account data, or their `Streaming_History_Audio_*.json` and `StreamingHistory_music_*.json` |
| `youtube_music` | Google Takeout's zip, or the history from it, as JSON or as a web page |

- **Importing twice is harmless.** A listen that is there already is recognised, also when two exports overlap or a
  scrobbler sent it before. A listen that was deleted stays deleted.
- **A bad row does not stop a file.** It is skipped and counted with its reason, and the report shows the first 20.
- **A file that breaks off** keeps what was read before. Import it again when it is repaired.
- **Imports are not forwarded** unless you ask for it, and never to the service they came from.
- To combine exports of several services first, see [Merging listening histories](LISTEN-MERGE.md).

The routes are in [Accounts and administration](API-ADMIN.md#imports).

### Limits

| Limit | Value |
|---|---|
| Upload | 1 GiB in all |
| One line of a `.jsonl` file | 1 MiB |
| One item of a JSON file | 4 MiB; a larger one is skipped and counted |
| Times | 1970 to 2100 |

Files are read as a stream, so a long history needs no more memory than a short one.

### Spotify

Spotify exports when a song ended and how long it played, but not the song's length.

- Podcasts, audiobooks, videos and rows without a title are skipped, as is everything under 15 seconds. A song must be over
  30 seconds long, and half of it heard, so less than 15 seconds can never count.
- If the song is in the library, its length decides by the [usual rule](SCROBBLES.md#what-counts-as-a-listen). Otherwise it
  counts from 30 seconds, as at Spotify.
- The Account data tells only the minute a song ended. The middle of it is taken, at most 30 seconds off, so the same
  listen out of the extended history is not added again.
- The IP address, the user agent and the user name in the file are not stored.

### YouTube Music

There is no API for this history. Ask Google Takeout for the YouTube history, as JSON. The web page it writes otherwise
is read too, when its dates name the month in one of seven languages or are written as in German, and a time zone that
stands for one place only.

- Only what was opened in YouTube Music is read. Other videos and searches are skipped.
- The artist is the channel's name. For a channel that is not the artist's own, a title of the form "Artist - Song" is
  believed instead.
- The file does not say how long a song played. The start of the next one tells: followed within 15 seconds, it was
  skipped; within 4 minutes, that time is judged by the usual rule; later than that, it counts.

### Maloja

Maloja does not say whether its time is the start or the end of a listen. Artists written as "Main • Feature" are split
into two.

## Playlists from other services

Everybody, guests too, brings their playlists from another service's export (`crates/chorus-services/src/playlist_files/`):
`POST /api/playlists/exports` takes the files and lists the playlists in them, and `POST /api/playlists/exports/{id}` makes
one of them. The upload is kept for an hour and only for whoever sent it.

- What a file is, its content says and not its name, because Google writes names and headings in the person's language.
- Read are Exportify's CSV, Spotify's "Account data" (`Playlist1.json`…, and the liked songs in `YourLibrary.json`),
  Google Takeout's CSV, the CSV of converters such as TuneMyMusic and Soundiiz, and `.m3u8`, `.xspf` and `.jspf`; each
  alone or in a zip.
- Google's files hold only the ids of videos. Their songs are asked for at YouTube Music one by one.
- `POST /api/playlists/exports/link` reads one public or unlisted playlist at YouTube by its address, up to 1,000 songs.
- Songs are matched as in any other import. Those the library lacks are looked for afterwards and stream.
- One upload may hold 200,000 songs.
- When the files hold a Spotify history too, `history` names its format, and the apps offer to import it as well.

## ListenBrainz

| Topic | What chorus does |
|---|---|
| Requests | One listen goes as `single`, more as `import`, at most 1,000 at a time |
| A refused batch | It is halved until the bad listens are alone, so that one cannot fail the others |
| Rate limits | The service's own headers are obeyed. Until its window opens again, no request is sent |
| Feedback | By MusicBrainz id, or by ListenBrainz's own id of the listen |
| An answer that is not JSON | Counts as a failure to try again; a blocked client gets a web page with status 200 |

Listens before October 2002 or over 10,240 bytes are refused without asking.

What is sent: artist, title, album, and in `additional_info` the names `chorus` and its version, the player, the length,
the track number, MusicBrainz ids, the ISRC, and the page and service it was heard at.

### Playlists at ListenBrainz

A person can keep a playlist of theirs at ListenBrainz too, and follow a public one of somebody else here
(`crates/chorus-services/src/listenbrainz.rs`). Both are in the web app and the phone app. The playlists that ListenBrainz itself makes for
people are another matter ([Discover](DISCOVERY.md#12-listenbrainzs-playlists)).

**Kept there** (`PUT /api/playlists/{id}/listenbrainz`)

- Only by its owner's choice, playlist by playlist, with their own account at the server's ListenBrainz address. It is
  private there unless they say that anyone may see it.
- ListenBrainz holds MusicBrainz recordings only. A song without a recording id is left out, and the page says how many
  are. A playlist without a single one is refused.
- It is made at once. Afterwards a pass every 10 minutes sends the name and songs when they are not the ones last sent,
  which a hash tells without asking. A change is one look, at most one deletion, and additions of 100 songs each.
- What somebody changes there is undone by the next change here. Whether it is public there stays, as do the people it is
  shared with there.
- One that was deleted there isn't made again by itself. The playlist's page says so and offers it.
- Taking it off asks whether the copy there stays. When it can't be deleted there, it stays on. Deleting the playlist in
  chorus leaves the copy; bringing the playlist back goes on with it. A new owner of the playlist starts without one.

**Followed here** (`POST /api/playlists/follow`)

- It takes the address of the playlist's page. Only the id in it is used: the playlist is asked for from the server's own
  ListenBrainz address, without an account. A private one can't be told from a missing one.
- It becomes an `external` playlist in the folder `ListenBrainz`, its songs matched as those of any import. Nobody changes
  its songs in chorus, nor through its files; its name and folder are its owner's.
- It is read again every 12 hours. An entry that is still in it stays the same entry, so what was found for its song
  stays. One that is gone or no longer public keeps its songs, says so, and is asked for once a week.

**Failures.** One that fails is tried again after 10 minutes, then twice as long each time, a day at most. A pass ends when
ListenBrainz says to wait or doesn't answer. A refused token (401) stops the account and raises its alert, as with listens.

## Last.fm

| Topic | What chorus does |
|---|---|
| Requests | At most 50 scrobbles at a time, signed as Last.fm asks |
| Linking an account | Through Last.fm's own page. chorus never sees the password |
| Errors | The code in the answer counts, not the HTTP status |
| The daily limit | Waits until midnight UTC |
| An ignored scrobble | Failed, with Last.fm's reason. Listens older than about two weeks are among them |

| Last.fm error | Treated as |
|---|---|
| 8, 11, 16 | A failure to try again |
| 29 | A rate limit |
| 4, 9, 14, 15 | The person has to link the account again |
| 10, 13, 26 | The server's API account is refused; Last.fm pauses for everyone ([The Last.fm API account](SCROBBLES.md#the-lastfm-api-account)) |
| Others | The request was wrong; failed |

### Last.fm without Pro

Last.fm allows API keys of accounts without Pro to scrobble and to send "now playing". Loves and reading a history answer
error 33.

- Scrobbling works. Loves stay in chorus.
- After the first refused love, the waiting ones are dropped, none is queued for a week, and the person gets one alert.
  After that week the next love asks again; a new API account is asked at once.
- To bring in a Last.fm history, import a file.

## The clients

- **One HTTP client for all services** (`chorus_providers::http`): 10 seconds to connect, 30 for a request. The User-Agent
  is `chorus/<version>`, with the project's address where a service asks for a contact, and nothing about the server or
  its people.
- **Redirects are not followed.** A redirected `POST` loses its body, and the credential could leak to another host. The
  error says to check the address.
- **A client never retries by itself.** It answers one result per listen, classified as transient, rate-limited, bad data
  or bad credential; the [outbox](SCROBBLES.md#outbox) decides.
- **Errors name no address and no credential.** Last.fm's read requests carry the API key in the address.

### Bounded answers

An answer is read only up to a limit, so that a wrong address or a hostile server cannot fill the memory.

| Kind | Used for | Limit | Beyond it |
|---|---|---|---|
| `Ack` | Everything that writes | 1 MiB | Tried again; the service may have taken the request |
| `Page` | Checking tokens, listens, Last.fm reads | 4 MiB | Failed |
| `Catalogue` | MusicBrainz | 16 MiB | Failed |
| Error pages | All | 64 KiB | Cut off; the status decides |

Where only the first entries of a long list are needed, reading stops after them (`read_first_items`).

### Code

| Part | Where |
|---|---|
| ListenBrainz and Last.fm clients | `listenbrainz.rs`, `lastfm.rs` in `crates/chorus-providers/src` |
| File parsers | `crates/chorus-providers/src/import/` |
| Accounts and credentials | `crates/chorus-server/src/sinks.rs` |
| Storing imported listens | `crates/chorus-server/src/import.rs` |

A parser gives raw facts and decides nothing. In particular it says whether a time is the start, the end or unknown, and
the server judges the listen. Tests run against local mock servers and small made-up files, never against the services.
