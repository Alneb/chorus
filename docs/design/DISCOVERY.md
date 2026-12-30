# Discovery: streaming services and suggestions

chorus can search YouTube Music, YouTube, SoundCloud and Bandcamp, play and download what it finds, and suggest music from
the user's listening. This page describes how that works. It is for administrators who set it up and for developers of the
server and its clients. Source code refers to the section numbers, so they stay as they are.

## 1. What it does

- Search shows the library and the services in one list.
- A song that was found plays, is loved and goes into playlists like any song of the library.
- Streams are kept on the server up to a limit, and a user can download a song into the library as a file.
- Suggestions come from the user's own listens and marks. There are no charts.

chorus uses no account at any service. <a id="a7"></a>In particular, YouTube Music is asked without one (A7).

<a id="q3"></a>**Order of the services (Q3).** When several services have a song, chorus takes the first of these.

1. A file of one's own, unless a person's [rule or pin](COPY-RULES.md) says otherwise.
2. YouTube Music's own song, or Bandcamp's page of the artist. Of the two the one with the better sound plays.
3. The artist's own channel: called as the artist and nothing else, such as "Kite", "KiteVEVO" or "Kite - Topic". An
   account at SoundCloud counts as one only when SoundCloud has verified it and it is called as the artist.
4. Any other video on YouTube.
5. Anything else at SoundCloud.

**Why SoundCloud is last:** anybody can post a cover or a mashup there under the song's name, and the credits are written by
who posts it. In 4 and 5 a song is only a guess until a person confirms it ([§10](#uploads-by-others)).

## 2. Architecture

```text
client ── /api/discover/* ──► chorusd
                                ├─ Bandcamp, YouTube Music search: requests from Rust
                                ├─ other searches and stream addresses: chorus-extract (Python: yt-dlp, ytmusicapi)
                                ├─ stream cache and downloads
                                └─ suggestions: ListenBrainz, MusicBrainz, the catalogue file, the map of music
```

**The sidecar.** `chorus-extract` is one Python process that chorusd starts and talks to over its standard input and output.
It resolves a stream: it finds the address of the sound at a service. **Why Python:** the services change often, and yt-dlp
follows them within days. Its packages are updated without a new chorus (§5).

| Rule | Value |
|---|---|
| Requests at once | 4 |
| Deadline | 5 s for a search, 10 s for an address or a page |
| A hang | after 2 late requests in a row it is asked for a sign of life, and restarted if none comes in 5 s or all workers are stuck |
| Restart after a failure | after 1 s, doubling up to 60 s |
| Memory | `--extract-memory-mib` |
| Health | *degraded* for 10 minutes after a warning that predicts breakage, *broken* after 3 failures in a row |

Work that nobody waits for takes a worker only when another one stays free.

**The sandbox.** With bubblewrap (`bwrap`), the sidecar sees only the system's programs, its own environment and code, and
one folder that it can write to. With `systemd-run` it has only the memory limit. Without either it runs as chorusd's user,
and the server warns at every start.

**Options of `chorusd serve`:**

| Flag | Variable | Default | Meaning |
|---|---|---|---|
| `--discover` | `CHORUS_DISCOVER` | `true` | the streaming services |
| `--extract-env` | `CHORUS_EXTRACT_ENV` | found | the Python environment |
| `--extract-source` | `CHORUS_EXTRACT_SOURCE` | found | the folder with the `chorus_extract` package |
| `--extract-js` | `CHORUS_EXTRACT_JS` | `deno,quickjs` | JavaScript runtimes, the preferred first |
| `--extract-sandbox` | `CHORUS_EXTRACT_SANDBOX` | `auto` | `auto`, `bwrap`, `systemd-run` or `none` |
| `--extract-memory-mib` | `CHORUS_EXTRACT_MEMORY_MIB` | 1536 | the memory limit |
| `--extract-updates` | `CHORUS_EXTRACT_UPDATES` | `true` | automatic updates (§5) |
| `--extract-uv` | `CHORUS_EXTRACT_UV` | on `PATH` | the `uv` program that installs updates |
| `--extract-index` | `CHORUS_EXTRACT_INDEX` | PyPI | the package index |
| `--ytm-native-search` | `CHORUS_YTM_NATIVE_SEARCH` | `true` | search YouTube Music from Rust, with the sidecar as fallback |
| `--discover-pre-resolve` | `CHORUS_DISCOVER_PRE_RESOLVE` | `true` | resolve the next song of the queue ahead |
| `--invidious` | `CHORUS_INVIDIOUS` | none | the Invidious sites to use when YouTube refuses the server (§4) |
| `--sponsorblock` | `CHORUS_SPONSORBLOCK` | `false` | ask SponsorBlock which parts of a video aren't music (§6) |
| `--sponsorblock-url` | `CHORUS_SPONSORBLOCK_URL` | the public server | the SponsorBlock server |

The environment is the first of `--extract-env`, `<data>/extract/current` and `/usr/lib/chorus/extract/env`, which the
container image brings. `<data>` is the folder of the database. Without an environment the services are off, and the server
still starts.

## 3. Data model

| Kept in the database | Table |
|---|---|
| A stream somebody played or kept, as a copy of a recording | `copy` with `kind = remote`, `provider` and `provider_ref` |
| Who posted it, and an upload's own title and channel | `copy.poster` (`service`, `artist`, `other`), `posted_as`, `posted_by` |
| Songs to download | `download` |
| Look-ups for playlist songs and listens, and their best guesses | `playlist_entry_lookup`, `listen_lookup`, `entry_guess`, `text_guess` |
| Which artists belong or sound together | `artist_edge` |
| The extractor's environments, hold and history | `extractor_env`, `extractor_hold`, `extractor_step` |

**Not stored:**

- **Resolved URLs.** They are in memory until 10 minutes before they expire, or for 30 minutes when the service doesn't
  say. Two requests for one song share one resolve. **Why:** a resolve takes seconds, and an address is valid for hours.
- **Provider search answers:** an in-memory LRU of 10 minutes, with 512 answers.
- **Rows of a search.** Nothing is written for a song that nobody touches (§6).

## 4. Providers and the extractor sidecar

| Service | Search | Stream address | Sound |
|---|---|---|---|
| YouTube Music | from Rust; the sidecar when the answer has an unknown form | yt-dlp | Opus |
| YouTube | yt-dlp | yt-dlp | Opus |
| SoundCloud | its own API, through yt-dlp | yt-dlp | AAC, sent in pieces (HLS) |
| Bandcamp | from Rust | from Rust; yt-dlp as fallback | MP3 128 kbps |

YouTube holds what isn't on YouTube Music, such as concerts and uploads. SoundCloud tracks that play only in its own apps
are left out. Sound is passed on as it comes and is not converted, unless the listener's settings ask for it.

**Whole concerts.** The page of an artist has a button that looks for their concerts on YouTube. It keeps what is
between 25 minutes and 5 hours long, is by the artist or has their name in its title, and says that it is a concert;
tributes, covers, reactions, playlists and albums are left out (`crates/chorus-domain/src/concert.rs`). A concert plays as
one long song, as sound. **Why a button:** every search counts against what YouTube lets the server ask.

**SoundCloud's albums and artists.** An album is a playlist that its owner marks as an album, EP or single. Other
playlists aren't shown. A record is left out when none of its first songs can play, which is the case for most records of
labels. An account counts as an artist when it has songs and is verified or has 100 followers. Anybody can take a band's
name there, so on the page of an artist, SoundCloud's part is used only when no other service knows the name.

**Links.** An address in place of words is asked for at its own service only: songs, albums and artists of YouTube Music
and Bandcamp, and videos of YouTube. A YouTube link costs one light request, not a resolve. Links of other sites are
refused with a sentence that says which ones work.

A link to a Spotify song (`open.spotify.com/track/…` or `spotify:track:…`) is looked up in the catalogue file
([CATALOGUE](CATALOGUE.md)); Spotify isn't asked. The services are then searched for that song, and the answer is the song
alone, or the rows that may be it when none is sure. A song the file doesn't have, or a server without the file, gets a
refusal that says so.

**Lengths.** Bandcamp's search tells no length; the page of a song does. chorus reads up to 40 such pages an hour and
keeps the lengths, since two songs of one name are told apart by them. A page without one is read again after a week.

A Bandcamp artist may use a domain of their own, so a link can name any site. The server therefore reads such a page from
public addresses only, takes a stream only from Bandcamp's own servers, and hands a page it can't read to yt-dlp only when
it is on bandcamp.com.
yt-dlp needs the look of a browser there (`curl-cffi`), or Bandcamp refuses it. A song whose page has nothing to play isn't
an unreadable page: the app says that Bandcamp doesn't let it be played, and another service's copy is looked for.

**One service never breaks the others.**

- **Pause after failures:** 3 failures within 60 s pause a service for 5 minutes. Then one request tries it again. Playing
  has a pause of its own, open for a minute, because YouTube may refuse single videos while its search still answers.
  "Not found" and trouble of the sidecar itself don't count.
- **Rate:** 5 requests a second for YouTube Music, 2 for each other service, for all users together. Background work
  always leaves one free.

**YouTube's budget.** YouTube and YouTube Music see the same address, so they share one budget:

| Who asks | Limit |
|---|---|
| Somebody who waits | 1 request a second, after a burst of 5 |
| Work nobody waits for, such as downloads and the next song | 140 an hour |
| Of these, chorus's own look-ups in the catalogue (pictures, albums, artists, names) | 36 an hour |
| Of these, finding the songs of playlists and listens | 24 an hour, counted on their own |
| Of these, streams chorus asks for by itself | none once it made 12 calls in the hour |
| All but the first, in an hour that had 250 requests | none |

After a bot check or "too many requests", the work nobody waits for pauses for 30 minutes, and twice as long each time, up
to 8 hours. Searches and plays are tried again after 1, 2, 5, 15 and 30 minutes, one at a time; after an hour without a
refusal the count starts again. A song refused by the bot check is asked once more, in yt-dlp's own way. The counts and
the pause are in `extract/youtube-budget.json`, so a restart doesn't reset them.

A bot check for a stream pauses only streams. YouTube answers searches, albums and artists all the while, and the look-ups
behind the pictures and texts of streamed songs go on. "Too many requests" pauses everything.

**Invidious sites.** An operator can list sites that run [Invidious](https://invidious.io)
([how](../DEPLOY.md#invidious-sites)). They give a video's sound when YouTube refuses the server. The code is
`stream/invidious.rs`; it knows only the API that every such site has, and no site by name.

- **The order.** YouTube is asked as a stranger, then the sites, then YouTube with the uploaded cookies. While YouTube's
  pause lasts, the sites are asked at once. Where there are cookies, the sites get 5 seconds together: YouTube then
  answers sooner than a slow site. Another service's row of the song (§6) comes last.
- **Only a bot check or "too many requests"** leads to the sites. A song YouTube keeps from everybody, a broken extractor
  or a full hour of the budget doesn't.
- **Only for people.** The sites serve what somebody plays or downloads. Songs prepared ahead, searches, chorus's own
  look-ups and the canary never reach them. An app that fetches the next song early counts as playing it.
- **One request for a song.** `/api/v1/videos/{id}` lists the formats. The best Opus is tried first, then the best of the
  others, 3 at most: `/latest_version` leads to the sound, and its first byte is asked for. The size must be the one the
  site listed, and the length that of the stream, within 5 seconds or 2.5 %. The last address of the redirects is what is
  played. It is kept like any other address, at most 6 hours.
- **Limits.** One song at a time; 6 a minute, 3 for work nobody waits for, and 40 an hour of those. A song asks at most 3
  sites. The counts are in memory, so a restart resets them.
- **A site that fails is left alone:** after an error or no answer for 20 seconds, 2, 10 and 30 minutes, then 2 hours (the only site is asked twice before); after "too many
  requests" for at least 10 minutes, or as long as it says; after a bot check, a login page or a refusal of its API for 12
  hours. **Why so long:** such a page says that programs aren't welcome, and chorus never tries to get past one.
- **Safety.** Requests go over https to public addresses only, redirects included. A page in place of the sound is never
  played or kept. When a proxy fails in the middle of a song, another address is asked for once.
- **YouTube's pause goes on.** A song that came through a site says nothing about YouTube.

`GET /api/admin/sources` lists every configured site from the start, with its last answer and until when it is left alone.

**YouTube cookies.** An administrator can upload the cookies of a YouTube account, for when YouTube asks chorus to sign in
"to confirm you're not a bot" ([how to get them](../DEPLOY.md#youtube-cookies)).

- **A stranger first.** The first request goes without them, and with Invidious sites the second one goes there. After a
  bot check, the next one uses a yt-dlp session with the cookies. For the next 30 minutes the cookies are used at once, which saves a request that would most likely fail.
  After "too many requests" they aren't used: that is about the address, whoever asks.
- **Only for people.** They serve what somebody plays or downloads. Searches, chorus's own look-ups, songs prepared as a
  guess and the updater's canary never use them, to spare the account.
- **The budget** counts a bot check answered with the cookies as an answer. The pauses after a stranger's bot check don't
  stop who may use them, and an upload has the same effect on a pause that is running. When the cookies are refused too,
  everybody waits as described above.
- **Files.** The server keeps the youtube.com and google.com lines in `extract/cache/youtube-cookies/uploaded.txt`, readable
  by its own account only. YouTube renews cookies as they are used; the sidecar keeps the renewed ones in a second file,
  written beside it and renamed. All its workers share one session and take turns. **Why:** two sessions with a copy each
  would make each other's cookies invalid. The sidecar looks at the upload for every song, so a new one or a removal needs
  no restart.
- **Tried at once.** An upload is tried with one song, as the account alone, and the page says how it went. The upload is kept
  either way. **Why:** on the owner's server the first song that needed the cookies came 19 hours after the upload, and by
  then YouTube had ended them (2026-12-26).
- **Kept in use.** YouTube renews cookies only as they are used. Unused for six hours, they are used for one song, and what
  YouTube renewed is kept as after any other use. At most four requests a day; cookies it signed out are left alone.
- **From a private window.** A browser in use renews its cookies every few minutes, and YouTube then refuses the copy.
  An upload with cookies of Google's mail, calendar or documents comes from such a browser: the page says so (`everyday`).
- **Signed in from the phone.** The Android app opens Google's login page in its own browser, hands the cookies on and
  forgets them without signing out ("YouTube sign-in" in its settings, for an administrator). Only the server uses that
  sign-in afterwards. Google may refuse a login inside an app; the upload on the web stays for that.
- **An end.** When YouTube signs the account out, the cookies aren't used again, and the Server page says so.
- **A secret.** No answer, error or log line has any of the content.

`PUT` and `DELETE /api/admin/extractor/cookies` upload and remove them; `GET /api/admin/extractor` says when they were
uploaded, whether YouTube still accepts them, how often a song was asked for with them, and why the last ones failed. The
sidecar counts, in a file beside the cookies; a new upload is counted anew.

The native apps can ask YouTube themselves, from their own address ([CLIENT-LOOKUPS](CLIENT-LOOKUPS.md)).

## 5. Extractor updates

Services change, so the server keeps yt-dlp, yt-dlp-ejs and ytmusicapi current by itself. A new set runs only after it was
tested [G-161]. Updates need `uv`.

1. **Layout.** Each set of versions has its own folder, `<data>/extract/envs/<yt-dlp>-<ytmusicapi>-<yt-dlp-ejs>/`. The link
   `current` names the running one and `previous` the one before.
2. **Check.** Once a day, first 10 minutes after the start, the package index is asked for newer versions. When the
   extractor is broken, it is asked at once and then hourly. Only if no stable version helps, yt-dlp's nightly build goes
   through the same steps. The next newer stable version replaces it.
3. **Install.** Each package is checked against the SHA-256 that the index publishes; a missing one is a failure. The set
   goes into a new environment, with its dependencies pinned by hash.
4. **Canary.** A second sidecar runs the new set and answers known questions:

   | Probe | Passes when |
   |---|---|
   | YouTube Music search | the expected song is found, with an album and the right length |
   | YouTube stream | an Opus stream is found and its first 64 KiB can be read |
   | SoundCloud search | at least one song that can play is found |
   | SoundCloud stream | one of the first two songs found can be read |
   | Bandcamp stream | yt-dlp, the way out when chorus can't read a page itself, finds a known song, and it can be read |
   | Warnings | none that predicts breakage |

   The running set is asked only what the new one failed, or took more than 6 seconds for. What both fail doesn't count
   against the new one. What takes the new one more than twice as long, also when it is asked again, does. While YouTube
   plays for nobody, neither speed nor SoundCloud nor Bandcamp keeps a new set out. The questions can be replaced in
   `<data>/extract/canary.json`. While YouTube refuses the server or the budget is used up, the update waits.
5. **Swap.** `current` is changed in one step. The old sidecar finishes its requests, for up to 10 s.
6. **Watch.** For 30 minutes the failures and warnings are compared with those of the old set. If the extractor breaks, or a
   rate is more than twice the old one, the server goes back to the previous set. The failed set isn't tried again; a
   newer one is.
7. **Clean up.** Only the current, the previous and a held set stay on the disk.
8. **Hold.** An administrator can pin the running set.
9. **Named stages.** Each step is written to the history with its name: `check`, `download`, `verify`, `install`, `canary`,
   `swap`, `watch`, `rollback`, `prune`, `hold`, `release`. A failed canary, a rollback and a hold are shown to
   administrators.

| Command | Does |
|---|---|
| `chorusd extract status` | the sets, the hold and the history |
| `chorusd extract update` | checks now, and installs, tests and swaps |
| `chorusd extract hold --reason <text>` | pins the running set |
| `chorusd extract release` | allows updates again |

They work while the server runs. The same is in `GET /api/admin/extractor`, `POST /api/admin/extractor/check` and
`POST /api/admin/extractor/hold`.

## 6. Remote hits, materialising and streaming

**A hit carries its own data.** Each song in a search answer has a signed `hit`, valid for 24 hours. It holds the stream, the
title, the artists, the album, the length, the year and the picture. **Why:** the server stores nothing for songs nobody
touches, and a client can't invent one.

**Materialising** gives a hit its place in the library: `POST /api/discover/materialise` with `{"hit": "…"}`. The answer is a
track like any other. Clients do this when a song is played, queued, loved or put into a playlist.

- If the library has the same recording, the stream becomes one more copy of it. Otherwise the artist, album and song are
  created from the hit.
- Asking twice gives the same track.
- The codec is the service's usual one until the first play tells the real one. Until then `codec_known` is false, and
  clients name only the service.

<a id="b3-as-built"></a>**Streaming.** The track plays through the usual stream routes. The server resolves the address,
fetches the sound with ranges and passes it on.

- An address that stops working is resolved again, also in the middle of a song, but only once until new bytes come.
  **Why:** a service that refuses everything must not be asked for one address after another.
- A broken connection goes on from the last byte. When the service's file server is away, chorus tries 6 times with growing
  pauses, about 15 s in all, before the song breaks off.
- Transcodes read the stream in the same way: the server fetches it and hands it to ffmpeg, and keeps it in the stream cache
  (§7). A stream that breaks off never leaves half a transcode in the cache.
- Whoever asks for a transcode that is still being made waits up to 10 s for the whole of it. **Why:** nobody can seek in an
  answer that is still being made, and players ask again when they couldn't.
- An HLS stream is first made one file, also for a transcode.
- The song that plays and the one after it are resolved ahead. A search resolves nothing.
- When a service refuses a song, or gives an address that refuses the sound, another service's stream plays in its place, if the match is sure (§10). It keeps that
  place for 3 hours, so all parts of a song come from one recording. The service that refused isn't searched for it. When all
  others answered and none has the song, it isn't looked for again for 15 minutes; one that failed is asked again at once.
- Which copy plays, when there are several, is in [COPY-RULES](COPY-RULES.md).

**Skipping parts that aren't music.** With `--sponsorblock`, chorus asks SponsorBlock about a YouTube video while it resolves
it. `GET /api/library/tracks/{id}/skips` gives the parts, and the player jumps over each of them once in a play. Only the
first 5 characters of a hash of the video's id are sent. **Why it is off by default:** the data's licence (CC BY-NC-SA) is
non-commercial.

### Reachable, owned, hidden

These are three separate facts about a song:

| Fact | Means | Decides |
|---|---|---|
| **hidden** | a person hid it | it appears only in the list of hidden things |
| **reachable** | it is known and not hidden | its page, search, Loved songs, playlists, history |
| **owned** | a file of it is in the library | the lists of songs, albums, artists and genres, and shuffling the library |

- A loved stream is reachable and not owned. It is under Loved songs and not among the library's albums.
- An album is owned when one of its songs is. Its page shows all songs, and the missing ones play from a service.
- Scanning sets `owned`; it is taken back when the last file goes. Then the song stays reachable.
- One user's streams don't appear in the lists of another.
- `owned` is part of every recording, release and artist in the API and in the clients' mirror.

Streamed songs have lyrics, pictures and MusicBrainz data like owned ones. An album of which only some songs are known is
matched by its title, its artist and all known songs; anything less links nothing.

### Saving an album

`POST /api/discover/save` puts an album into the user's collection without downloading it.

1. Songs whose stream is known get their place at once, and the album is loved.
2. The others are looked for in the background: first the album itself at the services. When four songs of five agree by
   title and length, or every length does at its place in five songs or more, its songs are taken from that list, also
   those written in another script. What is left is looked for song by song. Only sure matches are taken. When a
   service doesn't answer, chorus tries again every 2 hours, 24 times at most.
3. What isn't sure stays on the album's page for a person to choose.

With `own` the album is downloaded, and the wish is kept with the search (`album_save.owns`): what is found later is
downloaded too, without anybody asking again. While YouTube refuses the server the search goes on at the other services,
and at YouTube once it answers. With `unloved` the songs only get their places, for a phone that keeps the album.

A single song played from an album's page is looked for by itself. If that isn't sure, the album at the services decides:
the song there with the same title and length, or the one at the same place when no other song on it is as long. A song
of a playlist whose file names the album is looked for there too, by title and length.

A saved album without files is under Loved albums, not among the library's albums.

### Playlist songs not in the library

A background job looks for streams of the playlist songs that the library lacks, so they play like the others.

- A sure match is taken. For an unsure one the best guess is kept, and clients show it with a "?".
- A song is also sure when its title and album are the same, no length speaks against it, and only the script of the
  artist's name differs.
- A guess needs a reason: a title like the song's, and with it the artist, the album or the length. A title in other
  words passes when all three of those agree; one in another script, when the artist and the length do. A row without
  that is no answer, and an old guess goes with it.
- YouTube Music tells a song's names in English. When that isn't sure and the song is written in Japanese or Korean, it
  is asked once more in that language (`Tongue`). The two answers are one song where they have one id.
  The song keeps the title it was asked for by, and the artist and album the names of the English answer, so that no
  second artist or album comes of it.
- An artist is also known by the page YouTube Music links, which is the same in every language (`artist_page.rs`). A name
  nobody has here, with a known page, is another name of that artist. A name somebody has stays theirs; two artists with one
  page are judged like others that may be one ([IDENTITY](IDENTITY.md#5-artists-one-entity-many-names)).
- After an update the kept guesses are judged once more from the rows they came from. One that may no longer be a guess
  goes, or gives way to a better row. No service is asked.
- A pass runs every hour and looks up 12 songs, with 4 minutes between two.
- A song that wasn't found is tried again after 60 days, or after a day when not every service answered.
- An entry that is nothing but an address at YouTube gets that very video, without a search or a guess
  (`Playlists::name_addresses`, `stream/called.rs`). YouTube tells other sites the title and channel of a video (oEmbed), and
  asks for no sign-in there. 150 are named every ten minutes, one a second.
- An album whose list YouTube Music doesn't have is asked for again after 60 days; after a day when it gave no answer.

- A song that only another library of the server has a file of counts as one the library lacks, for those who keep it
  without the file: a guest with whom a playlist is shared, for example. The playlist stays as it is. What was found becomes
  a stream of that same song (`silent.rs`, `voice`), so it plays for them. After the playlist songs, the hour's look-ups
  that are left go to these.

The same job does this for listens that name a song the library lacks ([SCROBBLES](SCROBBLES.md)), and for loved songs
nobody here has listened to. A love that came with a MusicBrainz id only has no names to search by. MusicBrainz is asked for
its title and artist first, and from then on it is looked for like the others.

- The ids are asked about together. What that leaves open is asked for one by one, in half of a MusicBrainz pass at most.
- An id MusicBrainz doesn't know is asked about again after a day, then at doubling intervals of up to 32 days.
- With `--musicbrainz false` such a love waits until a song with its id is in the library.

### Songs nobody kept

Looking at a song or guessing one puts it into the database. A best guess is deleted 14 days after it was made when its
playlist entry or listen has its song by then.

A streamed song is deleted 30 days after it was found when nobody played, loved, listed, queued or marked it, and no app keeps
it ([SYNC](SYNC.md#what-an-app-keeps)). Nothing is deleted while an app that was used in the last 180 days hasn't said what
it keeps, which apps before 0.0.18 can't. The server looks every hour (`Store::drop_unkept`).

## 7. The stream cache and owning a song

**The cache.** A song that was played from a service stays on the server, so it plays again without asking anybody.

- It is in `stream-cache/` beside the database, one file for each song.
- The setting `stream_cache_gb` limits it: 25 GB by default, and 0 keeps nothing. The songs played longest ago go first.
- Songs that somebody loves, has in a playlist or on a loved album, or waits to download, are in `stream-cache/pinned/`.
  They don't count against the limit.
- A song is fetched once, however many ask for it at the same time, and everyone who listens reads the growing file. A jump of more than 512 KiB past its end is
  answered by the service directly.
- Streams in pieces (HLS) and streams of unknown length aren't kept.

**Loading.** While a streamed song loads, the server tells its listener how far it is: `resolving`, `fetching` with the bytes,
or `failed` with the reason, which stays for 120 s. It is sent as `streams` on the event socket, and `GET /api/streams`
answers it once. Administrators see the streams of all users.

### Owning a song

A download makes a tagged file in the library of who asks. It needs the `curate` scope, because several people may share
that library; a member with [a library of their own](LIBRARIES.md) needs none. It
starts when a person asks for it. With the user setting `like_owns`, which is off by default, loving a streamed song asks
too.

| State | Means |
|---|---|
| `waiting` | in the queue |
| `filed` | the file is in its folder and joins the library in a moment; where that fails, a scan adds it |
| `done` | the song has its file |
| `failed` | with the reason; it can be asked for again |

- One song is fetched at a time. When its service refuses it, its other streams here are tried, then a sure match at another
  service. A failure that may pass is tried 4 times, 10 minutes apart.
- If the library is read-only, its folder is missing or the disk is full, the songs wait, and this doesn't count as a try.
- A file whose length differs from the song's by more than 5 s or 2.5 %, whichever is larger, is refused.
- Title, artists, album, date, numbers, genre and cover are written into the file, with the service's address as the
  comment.
- An existing file is never overwritten.
- The file joins the library as soon as it is in its folder, without a scan, and the song people have stays the same one. When
  the queue is empty, one scan puts the new files' albums together.
- Whoever asks (a button, a heart with "download what I love", another app) wakes the downloads at once.

**Where files go.** The server settings `download_dir` and `download_pattern` decide. `download_dir` must be inside a library
directory; unset, it is the first one. The default pattern is:

```text
{source}/{albumartist}/{album}[ ({year})]/[{disc}-][{track:02} ]{title}
```

The fields are `source`, `albumartist`, `artist`, `album`, `title`, `year`, `disc`, `track` and `genre`. `{track:02}` pads a
number, and a part in `[…]` is left out when its field is empty. `source` is `YTMusic`, `YouTube`, `SoundCloud` or
`Bandcamp Streams`. An album that already has downloads keeps its folder. `POST /api/downloads/preview` shows an example or
says why a pattern can't be used.

### Uploads

Music from somebody's own computer or phone goes into their own library, for whoever may add files to it; guests can't.

- A file comes in pieces of at most 1 MiB, so that a lost connection goes on where it was. It waits in a hidden folder on the
  music disk, as a CD being copied does. One without a new piece for a day is given up, and so are all when the server
  restarts.
- When it is whole it is read. What isn't music is refused. A file the library has to the last byte isn't kept twice.
- It is named by its tags with the download pattern, with `Uploads` as `source`. Without an artist and an album it goes to
  `Uploads/Unsorted`. The file itself isn't changed. A scan adds it a few seconds after the last one.
- Lyrics, a CUE sheet, a rip's log and the cover are sent after a song and lie beside it. What is there already stays.
- A ZIP archive, as Bandcamp sends an album, is opened by the app, which sends the songs in it: the server unpacks
  none that is sent to it. The web reads the archive's list and takes out one song at a time; the phone unpacks it into its cache while
  there is room. Hidden files and those behind a password are left out. Each folder in it is an album with its cover.
- A file another library has too shares its space where the disk can, and nobody is told.

### Formats

The setting `download_format` is the default; a request can name another one.

| Value | File | Converted |
|---|---|---|
| `original` (default) | Opus, AAC or MP3, as the service sends it | never |
| `opus` | `.opus` | to 160 kbps, unless the stream is Opus |
| `m4a` | `.m4a` | to AAC 256 kbps, unless the stream is AAC |
| `mp3` | `.mp3` | to 320 kbps, unless the stream is MP3 |

**Why `original`:** streams are lossy already, and converting them loses more.

## 8. The catalogue

The catalogue is an optional local file with metadata of Spotify's songs: names, ISRCs, albums, genres, popularity, audio
features and pictures. An administrator prepares it from a public dataset, and chorus only reads it. Its format is in
[CATALOGUE](CATALOGUE.md).

chorus uses it to recognise songs by ISRC, to list whole albums and an artist's best-known songs, for pictures, and as one
source of related artists. It never decides what a song *is*, and it isn't a source of new releases, because it is a
snapshot.

**Setting it up:**

1. Run the preparation script outside the server. It needs Python 3.11 with `duckdb`, `pyarrow` and `regex`, and it can be
   stopped and run again:

   ```sh
   python3 docs/scripts/catalogue-prepare.py --min-popularity 10 --work /path/to/work --extras
   ```

   `--min-popularity 10` gives a file of about 5 GB, and `1` one of about 19 GB with rarer songs. `--extras` adds audio
   features, credits and pictures.
2. Start the server with `--catalogue <file>` (`CHORUS_CATALOGUE`).

Without the file the features that use it are off, and nothing else changes. If it can't be opened, the server starts without
it and warns.

**Catalogue links.** A background job links the library's songs to the file, by ISRC first and then by artist and title.
Text matches follow the same rules as merging recordings ([IDENTITY](IDENTITY.md)). A doubtful song stays unlinked.
`chorusd metadata link-catalogue` does it at once.

**Name keys.** Names are compared by a key, and the script computes it like the server does. Both are tested with
`crates/chorus-domain/tests/fixtures/name-keys.jsonl`. A change of the rules needs a new file.

## 9. Merged search

`GET /api/discover/search` asks all services at once. Clients show the library's results at once and add the services' rows
below them as they come.

| Parameter | Meaning | Default | Limits |
|---|---|---|---|
| `q` | the words | required | 300 characters |
| `kinds` | `tracks`, `albums`, `artists` | all | |
| `limit` | rows of each kind from each service | 20 | 50 |
| `wait_ms` | how long to wait for the services | 1500 | 100 to 10,000 |

- **A service never fails the search.** `providers` lists each one as `ok`, `late`, `paused` or `failed`. The answer of a late
  one is kept, so the same search a moment later shows it.
- **Each thing appears once.** Rows of the same song at several services become one, and `also` names the others. It is the
  same song when the title without version words, the first artist and the version agree, and the lengths differ by 6 s or
  2.5 % at most. A concert or another cut stays a row of its own. Albums and artists are compared by name.
- **Order:** first what the words name exactly, then rows with every word, then the rest, each in the services' own order. A
  song's page comes before a video of it, and SoundCloud last.
- Songs that only the catalogue knows aren't listed, because nothing can play them.

## 10. Matching a song to a stream

The matcher (`chorus_domain::stream_match`) decides whether a service's row is the wanted song. It is used for playlist
songs, listens, albums and replacement streams.

| Part | Weight | Full marks when |
|---|---|---|
| Title | 0.40 | equal without additions such as "Remastered" |
| Artist | 0.30 | one of the wanted artists is credited, under any known name |
| Length | 0.25 | within 3 s |
| Album | 0.05 | equal |

- **Versions:** a live, karaoke or other version in place of the wanted one multiplies the score by 0.55.
- **Lengths** further apart than 30 s or 5 %, whichever is larger, multiply it by 0.6.
- **A song's own page** wins a tie against a video.
- How often a row was played doesn't count. **Why:** the famous recording would win over the concert that was asked for.

**Other names of a song.** With an ISRC, the title and artist that the catalogue file has for it count as well as the ones
asked for. When the song isn't found under its own name, the services are asked once more in those words. A reading
of another length or version is another recording and is left out: one ISRC is now and then on two songs. For listens and
for a stream that replaces a refused one the services aren't asked a second time; the names count for the rows that came.

A score of 0.92 without a conflict is a sure match and is taken. Anything less is offered to a person, the likeliest first.
Of several sure rows the first in the [order of the services](#q3) is taken.
A piece named only by its composer is offered too: when the rows credit the composer beside quite different players, only
the album or the player's name says which recording is meant.

| Purpose | Largest difference in length |
|---|---|
| Playing (`MatchProfile::Stream`) | 6 s or 2.5 %, whichever is larger |
| Owning (`MatchProfile::Own`) | 3 s or 1 %, whichever is larger |

**Why owning is stricter:** a wrong file costs more than a wrong play.

### Uploads by others

A video or an upload is sure only when the artist's own channel posted it. Somebody else's is shown and played as a guess,
with a "?", and only when all of this holds:

- No own page of the song and no channel of the artist was found.
- It names the title and the artist, and its length is within the narrower limit above (owning).
- Its title and channel say nothing that the wanted song doesn't: cover, tribute, karaoke, live, remix, sped up, slowed,
  nightcore, "vs", mashup, medley, instrumental, acoustic, demo, 8-bit, music box, lesson, backing track, reaction and
  the like, in several languages (`Thing` in `crates/chorus-domain/src/words.rs`).

It never stands in for a stream that was refused, since nobody would see that it is a guess.

**Uploads that play already.** A background job looks for the official stream of songs that somebody heard, loves or has in
a playlist and that only an upload of somebody else plays. It starts with uploads that say they are something else, then
goes by how often a song was played. YouTube Music and Bandcamp are asked, for 12 songs an hour like the other look-ups.

- **Found:** the song plays from it, and the upload is retired. Listens, loves, playlist entries and pins are the song's
  and stay. When the stream is here as another song, the two become one, unless MusicBrainz knows them as two.
- **Not found:** the upload stays and the song is asked for again after a week, then after longer times. An upload that says
  it is something else is retired once both services have answered: the song is silent then.
- **Left alone:** what a person pinned, linked to a listen or matched to a playlist entry by hand. A retired upload that
  somebody picks again plays again and is left alone from then on.
- Each change is in the server's log. A restart goes on where the job was.

`POST /api/discover/find` looks for a listed song this way. It changes nothing and never chooses when it isn't sure.

## 11. Suggestions

`GET /api/discover/home` gives shelves of 20 things, each with the reason why it is there:

| Shelf | Holds |
|---|---|
| `new_releases` | new albums, EPs and singles of artists the user follows |
| `coming_releases` | what those artists announced for the next three months |
| `artists_for_you` | artists that people with the same artists play, and some near those the user likes in other ways |
| `albums_for_you` | albums the library lacks, by artists the user plays |
| `praised` | albums that the [music magazines](#magazines) the user chose praise, narrowed to their taste |
| `songs_for_you` | songs from the [song file](#song-file), ListenBrainz's recommendations, and the best-known songs of suggested artists |
| `rediscover` | songs played at least 5 times and not in the last 270 days, 2 of each artist at most |

**Blending.** ListenBrainz (weight 2), the [map of music](RADIO.md#the-map-of-music) (1), MusicBrainz (0.5) and the
catalogue (0.5) each propose up to 100 artists. An artist scores
`weight / (60 + rank)` for each source that names it, so what several propose rises. Of any 10 in a row, each source has at
least one while it has some left. At most 3 suggestions rest mainly on the same artist. The song file's songs, ListenBrainz's
and those of the suggested artists are joined the same way, with equal weights. The last two need the user's ListenBrainz
account; the song file needs none.

**Daily lists.** Artists, albums and songs are prepared once a day: 20 artists, 30 albums and 30 songs for each user. What
was shown rests for 14 days; when no other artist is left, those shown longest ago come first. A song the
user heard in any recording isn't there, nor one they don't want played. An artist who is turned away leaves every shelf
at once.

<a id="magazines"></a>
**Praised by magazines.** Each user chooses whom they trust among seven magazines (`chorus_domain::review`), Bandcamp
Daily among them, in the setting `reviewers`. Nobody is chosen at first, and a magazine nobody chose is never asked. An
administrator turns all of them off with `magazine_lookup`.

- **Reading.** The list a magazine publishes for readers' programs (RSS) is asked for once a day for the whole server, or
  every 2 hours while it doesn't come. A new choice is read at once. The site's `robots.txt` is read first each time,
  and a list it closes isn't read.
- **Columns.** Bandcamp Daily's list also names its columns on a genre ("The Best Jazz on Bandcamp, November 2026"). Their
  albums stand only on the column's page, which is read once: 6 pages a day at most, 3 seconds apart.
- **Which album.** Each magazine names albums in its own way, so there is a rule for each, and the list of magazines is
  fixed. The album is then looked for by exactly those names: at MusicBrainz, else at the streaming services. An article
  about something else finds none and is left out. What wasn't found is looked for again every 5 days until its review is
  90 days old.
- **For whom.** An album is shown when the user plays its artist, when the artist is near one of theirs (the related
  artists and the map of music), or when it has one of the 20 genres their artists play most. `fits` says which. Its
  genres are the column's own and those ListenBrainz has for the artist. What a user [said of a genre](RADIO.md) counts
  too. While nothing is known of a user's taste, everything is shown, without a reason.
- **Order.** Artists the user plays, then those near them, then genres. In each part what several of the user's magazines
  praise comes first, then the newest. Reviews of the last 60 days count.
- **Left out:** albums the library has, and artists the user turned away.
- **Each album** names its magazines (`praise`), with the address of the article, which the web links to.
- **When there is none** the page says why: the lists are still being read, a magazine doesn't answer or closes its list
  (`trouble`), or it praised nothing that fits.
- **Privacy.** A magazine learns that this server read its list. The choice is never shown to other users, and what fits
  a user is worked out on the server when they look.

**Familiar or new.** The setting `songs_to_try` says whose songs come first: those by artists the user plays, by ones they
don't know, or both as they were found. A day's list has at most 20 of its 30 songs of one kind while there are both, and
the choice only orders it, so it holds at once.

**The reason for a song.** One from the song file names the song of the user's that speaks most for it (`because`). The
web and the phone show "because you play" with that song's artist, or the song itself when both are by the same artist.

**Songs to try play at once.** When the day's list is made, a service is asked for each song. A row that surely is the
song is kept with it; one that isn't sure is looked for when somebody plays it.

**Pictures** are fetched in the background, so a page waits for none.

- **Songs:** the cover in the Cover Art Archive that ListenBrainz names with the song, else the picture of the row that was
  found, else a service is asked for its album. The first needs no service, so songs have covers while YouTube refuses.
- **Albums and releases:** their record's picture, else a service's.
- **Artists:** every 2 hours those suggested then are looked for: the library's own picture, else a portrait from the
  sources, else the cover of one of their albums ([COVER-ART](COVER-ART.md)).
- When the archive doesn't answer, no service is asked in its place: the page asks the archive again.
- The archive is on unless the setting `cover_lookup` or `--cover-art-archive false` turns it off.

**Not interested.** `POST /api/discover/dismiss` stops an artist from being suggested, or takes that back.

**Why an artist is there.** The answer names up to three of the user's artists and who proposed the new one. When ListenBrainz
or the map did, the apps say "people who play X and Y play them too". For a band's member or a guest on the same songs
they say "because you play X".

**Related artists.** `GET /api/discover/artists/{id}/related` lists artists of the library who share people with
an artist, then artists near them: played by the same people (ListenBrainz, Last.fm, YouTube Music) or
credited on the same songs (the catalogue).

- **Their order:** each source says how near an artist is, and the words of several add up. ListenBrainz' counts whole,
  Last.fm's 0.8, the catalogue's and YouTube Music's half. So an artist whom two sources name usually comes before one
  whom a single source names.
- **Last.fm** is asked in the background, once a month for each artist, when the server has an
  [API account](SCROBBLES.md#the-lastfm-api-account) whose owner has Last.fm Pro. Without one nothing is asked. Its answers
  are forgotten after 30 days.
- **YouTube Music** is never asked for this. Its artist pages name related artists, and chorus keeps those of the pages it
  reads anyway: for a picture, an artist nobody else has albums of, or a page somebody opens.
- **Who is meant:** a MusicBrainz id leads. A name counts only when it means one artist among the library's and those the
  sources with ids name. Anybody else is left out.
- An artist whom the user dismissed, left out of recommendations or gave one star isn't listed as near.
- **Members and bands** aren't in this list: `GET /api/library/artists/{id}/info` names them.

In the suggestions Last.fm and YouTube Music count as much as MusicBrainz and the catalogue, a quarter of ListenBrainz. That
is a cautious guess: neither was measured, as no public data has their lists.

`--similar-artists false` (`CHORUS_SIMILAR_ARTISTS`) turns off the questions to ListenBrainz about artists and new releases, and those to Last.fm about artists.

<a id="who-one-likes"></a>
### Who one likes

Plays count, 3 of one day at most, and half as much after half a year. **Why:** coming back to somebody says more than one
long evening. Loves, stars and ratings add to it. What the [radio learned](RADIO.md#outside-the-radio) moves it by up to a
third. This weight orders the shelves and says where suggestions start.

- **Followed:** the user loves a song of theirs, starred them or rated them above 3. Otherwise they were heard on at least
  2 days, with 2 plays' worth left after fading. A rating below 3 prevents it.
- **Where they start:** the 120 artists with the most weight.
- **How a neighbour counts:** the weight times the nearness cubed, so one close neighbour beats several distant ones.
  **Why:** 360 listeners of the public data had some of their artists hidden. Of the first 50 suggestions 35 in 100 were
  hidden ones; without the cube, and from 60 artists, 30. On 24 dates of one listener's history it was no worse.
- **What was tried and left out:** genres, MusicBrainz's and Discogs', made the suggestions no better or worse.
- **Known:** 10 plays, or any love, star or rating. A known artist isn't suggested as a discovery.
- **Refused:** excluded, dismissed or rated 1. Nothing of theirs is suggested.

<a id="similar-taste"></a>
### People with similar taste

The [map of music](RADIO.md#the-map-of-music) is made from what tens of thousands of ListenBrainz' listeners play, so an artist
near several of the user's is one that people with the same taste play. The server reads it from its own file and asks nobody.
Without a map, artists are chosen as before.

**The sides of a taste.** The 120 favourites are put in groups, the strongest first: one that the map has near an earlier
favourite joins it, any other begins a side. Of any 20 suggestions in a row at most 4 come from one side, while there are others.

**Measured** on listeners the map used wasn't made from. Of 557, 30 in 100 of the artists they play were hidden at random. Of
388, the last 30 in 100 of their history was hidden: which artists did they take up later? "Right" is a hidden artist among
the first 20 suggestions. The weight below was the best on 600 others first and was checked on these. A first small trial drew
from the same people: at most 9 of the 557 were in it, and some of the 388 may have been.

| ListenBrainz' lists | | Hidden artists: before | with the map | Taken up later: before | with the map |
|---|---|---|---|---|---|
| Rebuilt, for all favourites | Right ones | 40.4 % | 43.4 % (+3.0 ±0.7) | 4.2 % | 4.4 % (+0.2 ±0.4) |
| | Among the 500 best known | 74 % | 60 % | 77 % | 62 % |
| | Different artists suggested to all | 1,713 | 2,562 | 1,282 | 1,998 |
| Real, for one favourite in seven | Right ones | 22.9 % | 22.5 % (-0.3 ±0.4) | 2.9 % | 2.7 % (-0.2 ±0.2) |
| | Among the 500 best known | 86 % | 79 % | 86 % | 77 % |
| | Different artists suggested to all | 667 | 895 | 666 | 900 |

So the suggestions are about as right as before, on the rebuilt lists a little more. They name fewer artists everybody
knows, and differ more between people.

- **Real and rebuilt lists:** real ones were at hand for one in seven of the favourites, and there only those favourites count,
  for the map too. On them the map found no more right ones: slightly fewer, within the error. The others were rebuilt from other people's public listens by
  ListenBrainz' rule, since asking for every artist would be thousands of requests. When the map speaks for all favourites
  beside those few real lists, 28.0 % are right (+5.2 ±0.9), and 3.2 % (+0.3 ±0.3): it helps most where ListenBrainz wasn't asked
  or doesn't know an artist. MusicBrainz and the catalogue weren't in the measurement.
- **The map's weight:** half of ListenBrainz'. With the same weight only 47 and 44 in 100 were famous, but on the real lists
  right ones were lost (-2.9 ±0.8 and -0.6 ±0.4); three quarters lost some too. With a quarter 42.3 % were right and 69 in 100 famous.
- **The sides:** the largest side of a person's taste fell from 23 in 100 suggestions to 19.
- **Days that change** cost some: further down the list fewer are right. In places 41 to 60 it is 19 % of the hidden artists and
  4.0 % of those taken up later.

<a id="song-file"></a>
### Songs from the song file

The song file says which songs the same people play. With it everybody who plays music gets songs to try, without a
ListenBrainz account, and nobody is asked. It is made from ListenBrainz' public listens by `song-map.py`
([Data files](DATA-FILES.md)), and read as the map of music is: read only, a new file taken up without a restart.

**How songs are chosen.** Two things count the same, each measured against the best song:

1. **The artist is near the user's favourites** on the map of music, as for [suggested artists](#similar-taste), times the
   square root of how known the song is among the artist's own.
2. **The song goes with the songs the user plays.** The file has 128 numbers for each song. Songs the same people play have
   like ones. The user's 200 most played songs, heard twice or more, are summed up and compared with every song.

By an artist the user knows, the artist's weight takes the place of the nearness and the songs count a quarter.

- **The list** is as long as whoever asks wants it: the shelf asks for 600, and shows 30 a day of them. Two songs by new
  artists come before one by a known artist, and two songs of one artist at most in each kind.
- **Spread:** of any 20 in a row at most 8 come from one side of the taste, while there are others.
- **Few that everybody knows:** of any 10 in a row at most 2 are famous, while there are others: one of the 2,000 songs with
  the most listeners in the data. The day's list can pass that by a few: it puts what was shown lately last.
- **Why a song is there:** each names the song of the user's that speaks most for it.
- **Nothing** comes before 10 of the user's songs are in the file. Songs they heard and artists they turned away are left out.
- **Without the map** the songs alone decide. That found fewer right ones, and more that everybody knows.
- **Without the file** the shelf is as before: it needs a ListenBrainz account. When it is empty, the page says whether nobody
  could propose songs or none were found yet (`no_songs`).

| Table | Holds |
|---|---|
| `artist` | MusicBrainz id |
| `song` | Each song with 15 listeners or more: MusicBrainz id, title, who plays it, its share of the listeners of the artist's best known song, whether it is famous, and its numbers in 8 bits |

A song's numbers sum up over all people of the data, and a song needs 15 of them, so no person can be told from the file. It
has no count of listeners. Nothing of the server or its users goes in, and Spotify's popularity isn't used.

**Measured** on listeners the file wasn't made from, by the first 30 songs of artists new to them. The weights were chosen on
447 people and are reported on others: 317 had 30 in 100 of their artists hidden at random, and 313 the last 30 in 100 of their
history. "Before" is the two best known songs of the nearest artists. The server had nothing for somebody without an account.

| Songs of new artists | Hidden artists: before | with the song file | Taken up later: before | with the song file |
|---|---|---|---|---|
| Right ones of 30 | 25.5 % | 28.7 % | 4.0 % | 6.2 % |
| Right and not famous | 20.1 % | 22.8 % | 3.8 % | 5.1 % |
| Right ones of 300 | 11.2 % | 15.0 % | 2.0 % | 3.4 % |
| Famous ones of 30 | 12 % | 14 % | 7 % | 12 % |
| Different songs suggested to all | 5,455 | 5,195 | 5,901 | 5,646 |

- **Why famous songs are held back:** otherwise 31 in 100 are famous, and 30.9 % right (6.8 % by what they took up in time).
  All of that gain was famous songs, and fewer of the others were right than before. Holding them back costs 2.2 ±0.6 points
  of the right ones, and finds more songs that people haven't met elsewhere. Songs just below the 2,000 move up. Taking
  points off a song by its listeners lost more for the same.
- **By artists they know** (measured before famous songs were held back), 46.6 % were right and 45.3 % before (+1.2 ±0.6); of
  those taken up later 9.4 % and 8.5 % (+0.9 ±0.5).
- **The spread** costs nothing with 8 of 20. With 4, as for artists, 36 in 100 were famous, not 31 (before they were held back).
- **More numbers for each song** changed little: 64, 96, 128 and 256 alone found 27.4, 27.9, 27.8 and 27.8 %. With more, fewer
  songs were famous.
- **More data** changed little too: from 10, 20 and 40 of the 256 files of listens, 29.0, 29.3 and 29.3 % were right. More files
  bring more songs with few listeners. So 40 are used.
- **Lists of the nearest songs of each song,** as the map has them for artists, were worse than before: 17.0 % with 100 for
  each song, and the file would be bigger.
- **What Spotify's catalogue says of a song** made the list worse (-2.1 ±1.0): label, language, genres, year and credits. Among
  songs with few listeners alone it helped a little (+0.9 ±0.7), by genres and year. Credits, languages and the sound's
  details brought nothing there either. So it isn't used.
- **Weak points:** the map in the measurement was made from the same 40 files, not all. Users of ListenBrainz aren't everybody.
  The mix with ListenBrainz' own recommendations wasn't measured, nor was anybody asked whether they liked the songs. A hidden
  song is one they played: a good one they never met counts as wrong.

<a id="radar"></a>
### Release radar

Once a day the server asks ListenBrainz for everything that came out in the last 30 days. It is one request for all users,
and it names nobody. The comparison with the followed artists happens on the server.

- At most 30 releases are kept, 3 of one artist, the best-liked artists first.
- Compilations, DJ mixes and spoken word are left out, and so is what the library has.
- A release leaves the shelf after 35 days, also when nothing newer took its place.
- They are the first shelf and the playlist "Release Radar", with the first two songs of each. A user who deletes the
  playlist doesn't get it back by itself; the Playlists page of the web brings it back.

**What is to come.** A second request asks for what is announced for the next 90 days. The same rules choose from it, and it
is the shelf "Coming soon", the soonest first. A release leaves the shelf the day it is out.

## 12. ListenBrainz's playlists

With the user setting `lb_weeklies`, off by default, chorus brings the playlists that ListenBrainz makes for the user. It
needs the user's ListenBrainz account ([SCROBBLES](SCROBBLES.md)).

- They are looked for when they are turned on and every 6 hours, and put into the playlist folder `ListenBrainz`, each once.
- The switch is on the web's playlists page, over "Made for you", and in the settings.
- Weekly lists leave after 12 weeks. Yearly ones stay. Daily ones aren't taken.
- A deleted one doesn't come back.
- Songs that the library lacks are looked up like those of any playlist (§6).

## 13. Missing songs and imports

- **Missing songs of an album:** `GET /api/library/holes` lists the albums that are mostly here as files, the ones with the
  fewest missing songs first.
- **Albums in lossy files alone:** `GET /api/library/lossy` lists the albums with at least three songs here and no
  lossless file in any edition, those the caller plays most first.
- **Listened but not owned:** `GET /api/listens/songs?by=most&owned=false` lists what the user hears and has no file of.
- **Spotify playlists:** a CSV file from Exportify in a library directory is imported like any playlist file. Songs are
  matched by ISRC and text.

### Wanted

Each user has a list of music to get (`GET /api/wanted`) [G-035].

- **An album** is added by its address, so it may be in the library or only at a service. The server decides what is
  wanted of it: the songs without a file, or, when all of them are here, lossless files. An album that is here whole and
  lossless is refused with 409.
- **Crossed off by itself.** Nothing marks an album as got. Whenever the list is read, the library's files tell how much
  of it is here, however they came: bought, ripped or downloaded.
- **An artist who is followed** adds to the list what they put out from then on. The daily look at new releases (§11,
  Release radar) puts their albums and EPs there; singles, compilations, mixes, spoken word and what is here already
  are left out. An album that came this way and was taken off doesn't come back.
- **Where to buy:** the album's own Bandcamp page where its address is one, else a search at Bandcamp; and searches at
  Qobuz and Discogs. These are links for the browser: chorus asks the shops nothing and buys nothing.

<a id="audio-cds"></a>
### Audio CDs

An audio CD put into a drive of the server is copied into the library by itself [G-483]. Nobody presses anything.

1. **Noticing.** Every 5 s the server reads what udev wrote about each drive. It never opens a drive for this. A disc
   counts once two looks agree. Drives that a remote console pretends to have are left out.
2. **Which disc.** `cyanrip` reads the table of contents, which gives MusicBrainz's disc id. Of several releases with
   that id, the one with the disc's own barcode is taken, else an official one, with a cover, the earliest. A disc that
   was copied already is left alone.
3. **The drive's offset.** Every kind of drive reads a fixed number of samples too early or too late. It is found out
   once per model, with the first disc other people have copied too, and kept.
4. **Copying.** Every part is read until two readings agree. Each song is then compared with other people's copies
   (AccurateRip): *checked* means the very same sound.
5. **Filing.** The songs become FLAC files with MusicBrainz's names, numbers and ids, placed by the download pattern in
   the top folder `CDs`. A scan adds them, and the cover comes as for any other album. Their origin is `rip_verified` or `rip`.
6. **The disc comes out** when all of it was read without errors.

| Case | What happens |
|---|---|
| MusicBrainz doesn't know the disc | It is copied as "Audio CD" with the day. The Server page links to where MusicBrainz can be told |
| MusicBrainz doesn't answer | It is asked again after the copying |
| Songs beside files on one disc | Copied when MusicBrainz knows the disc, else left alone: games have such discs |
| Places that can't be read | The songs are kept and named on the Server page, and the disc stays in |
| Copied again | The same files are replaced and keep their tags. A checked song is never replaced by an unchecked one |
| The server is stopped | The disc is begun again at the next start |
| No room, no music folder, read-only mode | It waits and tries again every minute |

<a id="audio-cds-desktop"></a>
### The CD in a computer's own drive

The desktop app (Linux) plays a CD straight from the drive of the computer it runs on, and copies it into the server's
library when someone who may curate presses **Copy** [G-485].

1. **Noticing.** Every 2 s the app reads what udev wrote, as the server does. The drive is only opened for a new audio CD.
2. **Which disc.** The app tells the server where the disc's songs begin (`POST /api/discs/look`). The server works out
   MusicBrainz's disc id from that and asks which album it is. An unknown disc is an "Audio CD" with the day, and is
   asked for again when it is put in again.
3. **Its songs become tracks,** so they stand in a queue and count as plays like any song. Such a copy has the kind `cd`
   and no address. No list of the library shows a song that is only on a CD. If the album is here as files, the
   disc's songs are those songs.
4. **Playing.** The app's player takes the song from the drive as long as the disc is in it, 20 s ahead. A place that
   can't be read is silent; two seconds in a row end the song. Any other device says that the song is on a CD.
5. **Copying.** The app only reads: it sends each song's raw sound in pieces, with five sectors more on both sides, and
   waits while music plays from the disc. The server does the rest:
   - It asks AccurateRip what other people's copies of the disc came to. Only the disc's numbers leave the server;
     `--accuraterip false` asks nobody.
   - A drive reads a fixed number of samples off. The server finds that number from the first song others have, and
     remembers it for the drive's model.
   - A song others have the same is checked and done. Any other song is read again until two readings are equal, four
     times at most; then it is kept and told as doubtful.
   - The finished album is filed as the server's own drives' discs are. A copy that sends nothing for ten minutes is
     given up.

[Deployment](../DEPLOY.md#cd-drives) says how a container gets the drive.

## 14. Playlist files with streams

A playlist file can hold streams. In M3U8 the location is the service's address, which other players can open too, and
chorus's own line names the stream:

```text
#EXTINF:264,Radiohead - Karma Police
#EXTALB:OK Computer
#EXTCHORUS:entry=<uuid>;recording=<uuid>;remote=ytmusic:<video id>
https://music.youtube.com/watch?v=<video id>
```

JSPF and XSPF carry the same value in their extension fields. When a file is read, `remote=` or a known address (YouTube,
SoundCloud, Bandcamp) gives the entry its stream. No service is asked until it plays.

A playlist is as old as its oldest song's date in the file, or as the `date` the JSPF gives; a list ListenBrainz made is as
old as the week or year in its name. The day it was imported counts only when nothing older is known. The apps sort by this
date and don't show it.

## 15. API

Exact fields are in the [OpenAPI document](OPENAPI.md).

| Route | Scope | Does |
|---|---|---|
| `GET /api/discover/search` | `library` | searches the services (§9) |
| `POST /api/discover/materialise` | `stream` | gives a hit its place (§6) |
| `POST /api/discover/find` | `library` | finds the stream of a listed song (§10) |
| `POST /api/discover/save` | `playlists` | saves an album (§6) |
| `GET /api/discover/album`, `/album/info` | `library` | an album from anywhere, with all songs; its text and links |
| `GET /api/discover/artist`, `/artist/songs`, `/artist/info` | `library` | an artist from anywhere, their best-known songs, their text and links |
| `GET /api/discover/home` | `library` | the shelves (§11) |
| `GET /api/discover/artists/{id}/related` | `library` | related artists (§11) |
| `POST /api/discover/dismiss` | `library` | not interested (§11) |
| `GET /api/discover/providers` | `library` | the state of each service and of the extractor |
| `GET /cover/found/{token}` | none; the address is signed | the picture of a found song, album or artist |
| `GET /api/library/tracks/{id}/skips` | `stream` | the parts to skip (§6) |
| `GET /api/streams` | `stream` | how loading goes (§7) |
| `GET`, `POST /api/downloads` | `curate` | the list; asks for songs (§7) |
| `DELETE /api/downloads/{id}`, `POST /api/downloads/clear` | `curate` | takes one off the list; clears `done` or `failed` |
| `POST /api/downloads/preview` | `admin` | tries a pattern (§7) |
| `GET`, `POST /api/wanted`; `DELETE /api/wanted/{id}` | `playlists` | the music to get (§13); adds an album; takes one off |
| `POST /api/wanted/artists`; `DELETE /api/wanted/artists/{id}` | `playlists` | follows an artist; no longer |
| `GET /api/admin/discs`; `POST /api/admin/discs/{id}/again` | `admin` | the CD drives and the discs copied (§13); copies one again |
| `POST /api/uploads`; `POST`, `DELETE /api/uploads/{id}` | `curate`, or a library of one's own | begins an upload; its next piece, giving it up (§7) |

`at` in the album and artist routes is an address that the server gave: a thing of the library, of a service or of a metadata
source. Lists mark a service with a short badge, such as `YT`, `SC` or `BC`. Pictures always come from chorusd, so clients
never contact a service for them ([COVER-ART](COVER-ART.md)).

## 16. What a found song can do

This holds for every client and is tested in `crates/chorus-api/tests/it/discover.rs`: a hit plays, can be loved, and can
be put into a playlist beside a song that has a file. After that, no client needs to treat it differently.

## 17. Tests

| Area | Where | How |
|---|---|---|
| API | `crates/chorus-api/tests/it/discover.rs` | a real server with fake services |
| Pauses, budget, resolve cache | `crates/chorus-providers/src/stream/` | the time is passed in, so nothing waits |
| Matcher | `crates/chorus-domain/src/stream_match/tests.rs` | titles, versions and lengths |
| Catalogue | `docs/scripts/test_catalogue_prepare.py` | the name keys of the shared fixture; a small dataset with a known result; a run that was stopped and goes on |

**Catalogue:** run `python3 docs/scripts/test_catalogue_prepare.py`. It needs `duckdb`, `pyarrow` and `regex`. The example
program `search_eval` in `chorus-providers` measures search and matching against the real services.

## 18. Failure modes

| What happens | What chorus does |
|---|---|
| YouTube changes and streams fail | looks for an update at once; kept songs still play, and a sure match at another service replaces others |
| The sidecar hangs, crashes or uses too much memory | restarts it; the requests under way fail, and no service is blamed |
| An update is bad | doesn't take it, or goes back to the previous set |
| A service is down or refuses | pauses it; search and playback go on with the others |
| A service's file server doesn't answer | tries again for about 15 s; then the player asks once more, and says why the song doesn't play. No other service is asked |
| A video is taken down | plays another service's stream when the match is sure, else shows the reason |
| Only some services answered a look-up | doesn't write the song off, and asks again a day later |
| The catalogue file is missing | leaves out what depends on it |

**Whose trouble it is** is always said. `StreamError::said` turns a failure into one sentence, and every app shows it: the
player, search, the downloads and the server page. The causes (`stream/said.rs`):

| Cause | What an app says |
|---|---|
| The service refuses this server (a bot check, a 429) | "YouTube refuses this server, which asked it too often; chorus asks it again in 12 min". A song that doesn't play for it adds "Songs that are files on the server still play" |
| chorus waits by itself, within its budget | "chorus is holding back so that YouTube doesn't block this server; …" |
| No answer, or not in time | "the server gets no answer from YouTube" |
| The service fails itself (5xx) | "YouTube has a problem of its own" |
| It gave an address and then not the audio | "YouTube refused to send this song" |
| chorus can't read its answers | "YouTube changed something that chorus can't read yet" |
| Another country, an age check, protected, not out yet | says which; nothing is paused for it |
| The song is gone | "this song is no longer on its streaming service" |

**A look-up nobody answered isn't "not found".** `Discover::silence` keeps, for half a minute, why a service gave a person
no answer. A song looked for (`SongFound`, `EntryFound`), a song's versions (`VersionList`) and an artist's albums
(`FullArtistDto`) carry it as `why`, and an artist's page or best known songs that only a silent service could tell of
answer 409 with it. Without a `why` the services were only too slow. What an app says of a list some songs of which
can't be had ends with the last such reason.

## 19. In the code

| Part | Where |
|---|---|
| Services, pauses, budget, addresses | `crates/chorus-providers/src/stream/` |
| The sidecar's supervisor and updates | `crates/chorus-providers/src/extract/`; Python in `extract/src/chorus_extract/` |
| Search, hits, stream cache | `crates/chorus-services/src/discover/` |
| Who posted a stream; uploads that give way | `chorus_domain::stream_match` (`poster.rs`); `crates/chorus-services/src/official.rs`, `crates/chorus-store/src/uploads.rs` |
| Downloads; patterns and formats | `crates/chorus-services/src/downloads.rs`; `chorus_domain::naming`, `chorus_domain::download` |
| Taste and blending; daily lists; releases | `chorus_domain::recommend`; `crates/chorus-services/src/recommend.rs`, `artists_to_try.rs`, `suggestions.rs`, `releases.rs` |
| The wanted list | `crates/chorus-services/src/wanted.rs`, `crates/chorus-store/src/wanted.rs` |
| Audio CDs | `crates/chorus-services/src/discs.rs`, `discs/`; `crates/chorus-store/src/disc.rs`, `disc_song.rs`; `apps/chorus/src/disc.rs` |
| Uploads | `crates/chorus-services/src/uploads.rs`, `landing.rs`; `web/src/lib/uploads.ts`, `zip.ts`, `uploading.svelte.ts`; the phone's `Uploads.kt`, `Unzip.kt` |
| Praised by magazines | `chorus_domain::review`, `crates/chorus-providers/src/{reviews,robots}.rs`, `crates/chorus-services/src/reviews.rs`, `crates/chorus-store/src/praise.rs` |
| Flags and background jobs | `crates/chorus-server/src/discover.rs`, `weeklies.rs` |

## 20. Privacy and legal notes

- Services get search words and song ids from the server's address. They never learn which user asked. ListenBrainz's
  playlists and recommendations are read with the user's own account.
- The sidecar sees questions, never users.
- chorus ships no credentials of any service and no Spotify data.
- Whether you may stream or download from a service depends on its terms and on your country's law. This is your
  responsibility.

<a id="metadata-contract"></a>
## 21. The contract with metadata

Discovery finds and plays streams; [METADATA](METADATA.md) §8 decides what a recording is. The types between them are in
`chorus_domain`.

| Discovery reads | Type |
|---|---|
| the wanted song: title, artists, album, length | `stream_match::Wanted` |
| other names of an artist | `stream_match::NameEvidence`, with `Aliases` as its book |
| other readings of a song by its ISRC | `stream_evidence::MatchKnowledge::readings` |
| whether a song was published as a video first | `stream_match::SongOrigin` |

| Discovery gives | Type |
|---|---|
| what a service's row said, and how the matcher decided | `stream_evidence::StreamObservation`, through an `EvidenceSink` |
| the ISRC a service tells of its stream | `RemoteHit::isrc`, kept as a claim when the hit gets its place |
| permission to keep a file of a match | `stream_match::OwnPermit` |

The server fills the names from the library, and the readings from the catalogue file (`discover/readings.rs`). The
observations and `OwnPermit` are used by the evaluation program only.

Rules:

- A stream never creates or merges an identity alone. It can confirm one that ids or curated sources made.
- The name of a channel never becomes another name of an artist.
- `OwnPermit` is given for a sure match, or when a person confirmed exactly that stream.

## Bandcamp purchases

Each person connects their own account, and what they bought stands in their own library [G-219]. Guests can too.

- Bandcamp has no interface for buyers. chorus reads the pages a signed-in browser reads, with the value of its cookie
  `identity`: Android takes it from Bandcamp's own login page inside the app, and on the web the person pastes it. It is
  sealed with the server's key, bound to the person, and sent only to Bandcamp's own addresses over https; the place the
  files lie at gets it neither. The list is read twice a day, and one question follows the other after three seconds.
- **In the library:** the public page of each purchase is read, a few at a time, and its songs become streams. An album is
  saved for that person, a single gets a star, and a song bought alone a heart. That heart stays here: it isn't sent to
  Last.fm or ListenBrainz. An album that is here already is only linked.
- **Playing:** the first time, a song streams like any other of Bandcamp's, in 128 kbps, and the apps fetch it there
  themselves ([Look-ups in the app](CLIENT-LOOKUPS.md)). Meanwhile the server fetches the purchase without a word, in FLAC
  where Bandcamp has it, and keeps its songs in `bandcamp-full/` beside the database (`bandcamp/full.rs`). From the next
  play on, whoever bought it hears that, made into their stream quality like any file. To the person the album is still
  one that streams: it isn't in the downloads, and the format shown is the stream's. All of them take 20 GB at most, and
  the songs played longest ago make room. A play that began with the plain stream ends with it: players ask for a song in
  parts. An album that couldn't be had is tried again after six hours at the earliest, when it plays.
- **The wishlist, and the new releases** of the artists and labels they follow there (its feed, `fan_dash_feed_updates`),
  are read from Bandcamp when somebody looks at them (`bandcamp/wishes.rs`), and kept in memory for half an
  hour. The Bandcamp filter of the album list shows them beside what was bought. chorus changes nothing there.
- **What the artist wrote** on an album's page, and whom they credit, stands under the album ("From the artist"), read when
  it is looked at. A song's lyrics there are asked for after LRCLIB and before Genius (docs/design/LYRICS.md §8).
- **Downloading** for good is for whoever may add files. An album asked for whole comes from the purchase and not from another
  service, in FLAC where Bandcamp has it. New purchases download by themselves only if the person says so. The archive is
  unpacked in `bandcamp-spool/` beside the database, and nothing in it decides where a file goes: its songs and cover are
  handed on as uploads of that person, so tags, folders, room, limits and files that are here already are treated as there.
- A purchase whose files here are compressed (ripped from elsewhere, say) says so on its album page, and comes from Bandcamp
  at a press. The files that were here stay beside the new ones, which play from then on as the better copy.
- A download that fails for now is tried six times, from an hour apart to a day; then the settings say why. When Bandcamp
  asks for patience, everything waits as long as it says.
- A sign-in that ended stops all questions, and the settings ask for a new one. Disconnecting forgets the cookie and the
  list; the albums stay.

## Limitations

- YouTube Music's moods, charts and new releases aren't used [G-162].
- A song written in Chinese characters only is asked for in Japanese too, which may not help a Chinese
  song.
- An artist whose page at YouTube Music isn't known here yet can become a second one when a song is found by a name in
  another script. Pages are learned as songs are found.
- Missing songs and wanted albums aren't downloaded by themselves [G-175].
- Albums and artists of the services can be found and opened in Subsonic and Jellyfin apps, but not loved there [G-179].
- YouTube Music's related artists are known only of artists whose page was read for something else.
- The magazines are a fixed list: a blog of one's own choice can't be added. What supporters collect on Bandcamp isn't read,
  because its `robots.txt` closes that part to programs.
- Songs to try need a ListenBrainz account, and the weekly playlists are ListenBrainz' own: the map has no say in those.
- Songs heard in other apps can't be captured into chorus [G-185].
- A YouTube Music account can't be connected [G-188].
- Purchases on Bandcamp were not tried with a real account yet [G-219]. The purchases an account hides stay hidden.
- A song whose service names no album, and no listen or playlist either, is a single until an album that lists it
  is opened [G-362].
- The terminal app has no Downloads screen [G-420].
