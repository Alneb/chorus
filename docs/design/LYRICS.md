# Lyrics

Where chorus gets the words of a song, how it reads and stores them, which version is shown, and how clients follow them.
For administrators, integrators and developers.

## 1. Sources

| Source | What | Read |
|---|---|---|
| A file beside the song | `.lrc`, `.elrc`, `.txt`, `.srt`, `.ttml` | At every scan |
| The song's tags | Plain or timed lyrics | At every scan |
| LRCLIB | Timed or plain lyrics from the internet | For songs without timed lyrics (§8) |
| Bandcamp | What the artist wrote on the song's page (`bandcamp`) | For a song that streams from there and LRCLIB has nothing of, when somebody looks at it (§8) |
| Genius | Plain lyrics from the song's page | For songs that have no words from anywhere else, when somebody looks at them (§8) |
| A person | Words they wrote themselves | §7 |

chorus never writes lyrics into the library. What it fetches stays in the database.

Lyrics files often start with headers such as `[ar:]`, `[al:]`, `[ti:]`, `[au:]`, `[by:]`, `[re:]` and
`[length: 03:21]`. These are never shown as lines, although the value of `[length:]` looks like a time.

## 2. Formats

LRC with line times, enhanced LRC with word times, plain text, SubRip and TTML are read. SubRip and TTML are turned into
LRC when they are read, so the store, the API and the clients know one timed format. A cue or a `<p>` becomes a line, a
timed `<span>` a word. End times are dropped, and translations inside a TTML line are left out.

## 3. The model

A recording can have several versions, in the table `lyrics`:

| Field | Values |
|---|---|
| `kind` | `original`, `translation`, `romanised` |
| `sync` | `none`, `line`, `word` |
| `format` | `plain`, `lrc`, `enhanced_lrc`, `ttml` |
| `language` | A language tag such as `en` or `ja-Latn`, or none when it is unknown |
| `source` | `file`, `embedded`, `lrclib`, `genius`, `user`, and names reserved for other services |
| `body` | The text as the source gave it, with uniform line ends |

The text is stored rather than the parsed lines, so a better parser needs no migration. `sync` and `format` come from
parsing it.

| Table | Holds |
|---|---|
| `lyrics_own` | A person's own words, one text per person and recording |
| `lyrics_say` | A person's timing and first choice, kept through rescans |
| `lyrics_lookup` | What a service answered, and when |

`chorus_domain::lyrics` holds the parsed form, `Lyrics`: `Synced` (lines sorted by time, with words when they are timed),
`Plain`, or `Instrumental`. Only its constructors make one, so a client never meets unsorted or empty lines.

**Instrumental** is an answer too. A file that says only `[au: instrumental]` tells that the song has no words, so no
service is asked and clients show nothing.

## 4. Parsing rules

| Rule | Detail |
|---|---|
| Times | `[mm:ss]`, `[mm:ss.f]` to `[mm:ss.fff]`, `[mm:ss:ff]` and `[h:mm:ss.ff]`. Minutes may pass 59 |
| Several times on one line | One line each, with the same text |
| Headers | A line that is only `[key:value]`, or `[#:…]`, isn't shown |
| `[offset:±ms]` | Shifts every time; positive shows the lines sooner |
| `[la:]`, `[lang:]` | The language |
| Word times | `<mm:ss.xx>` inside a line. A line without a time of its own takes its first word's |
| A time without text | Kept: the line goes blank there |
| Text without a time in a timed file | Takes the time of the line before |
| Anything else in brackets, such as `[Chorus]` | Text |

## 5. Scanning

**Tags.** Words tagged as `ja-Latn` or the like are a romanisation, all others the original. chorus reads `LYRICS`, `UNSYNCEDLYRICS` and `LYRICS-<language>` in Vorbis comments, `USLT` and `SYLT` in ID3,
`©lyr` in MP4 and `Lyrics` in APE. Of several texts with one kind and language, the timed one is kept.

**Files beside the song.** The name must be the song's, in the same folder; letter case doesn't matter.

| File beside `song.flac` | Read as |
|---|---|
| `song.lrc` | The original |
| `song.es.lrc` | A translation when `song.lrc` exists, else the original |
| `song.ja-Latn.lrc` | A romanisation |

- The file is read again when it changes, and when its song's tags do.
- A file that names no song is logged and not used. One that fits several songs, such as `song.flac` and `song.opus`, is
  used for each.
- When a file goes, its version goes. When a song is missing, the lyrics in its tags are hidden until it returns.

## 6. Which version is shown

`chorus_domain::lyrics::precedence` sorts the versions, most important first:

1. the version that the person chose, or else their own words;
2. the kind: original, romanised, translation;
3. the timing: words, lines, plain, instrumental;
4. the source: `user`, `file`, `embedded`, `lrclib`, `genius`;
5. the newest.

The same text from two sources is shown once.

**Latin letters below the lines.** Under an original in another script, the web and the phone show the song's own
romanised version when it has one: line for line when both have as many, else by their times, up to half a second apart.
When fewer than half of the lines find theirs, or there is no such version, the server's reading is shown
([METADATA](METADATA.md#romanised-names)).

## 7. API

| Route | Scope | Does |
|---|---|---|
| `GET /api/library/recordings/{id}/lyrics` | `library` | All versions, best first |
| `POST /api/library/recordings/{id}/lyrics/fetch` | `library` | Asks LRCLIB now, then the song's page at Bandcamp, then Genius (§8) |
| `PUT /api/library/recordings/{id}/lyrics` | `playlists` | The caller's timing and first choice: `{"version", "offset_ms", "first"}`. A minute at most either way |
| `PUT /api/library/recordings/{id}/lyrics/own` | `playlists` | The caller's own words: `{"text"}`, plain or LRC, 100 kB at most. Without `text` they are taken back |

A version has `id`, `kind`, `source`, `language`, `offset_ms`, `first` and `content`:

```json
{ "type": "synced", "lines": [{ "at_ms": 12340, "text": "First line" }] }
{ "type": "plain", "lines": ["First line", "Second line"] }
{ "type": "instrumental" }
```

- A line with word times also has `words`, each with `at_ms` and `text`.
- `offset_ms` is added on top of the times. The text's own `[offset:]` is already applied.
- A recording without lyrics answers an empty list, not 404.
- What a person writes or chooses is for them alone.

**OpenSubsonic.** `getLyricsBySongId` answers the same versions in the same order. With `enhanced=true` it adds the kind
and word times. `getLyrics` finds the song by artist and title and answers plain text. Instrumental versions are left out,
because the format can't say it. See [OpenSubsonic](SUBSONIC.md) and [Jellyfin](JELLYFIN.md).

## 8. Fetching

chorus asks LRCLIB about songs that have **no timed lyrics and aren't known to be instrumental**. A song with only plain
text is asked about too. The fetched timed version is then shown first, and the plain one is kept.

| Option | Default | Meaning |
|---|---|---|
| `--lrclib` | on | Ask LRCLIB |
| `--lrclib-url` | lrclib.net | The server to ask |
| `--lrclib-interval-ms` | 1000 | Between requests |
| `--lrclib-sweep-secs` | 600 | Between background passes |
| `--genius` | on | Ask Genius last, on demand |
| `--genius-token-file` | none | Search Genius too, with this access token |

The server setting `lyrics_lookup` turns new lookups off without a restart.

- **In the background,** up to 60 songs a pass.
- **On demand,** when a client shows a song without timed lyrics. Both share one pace.
- The artist, title, album and length are sent. When LRCLIB has none, it is asked once more without the album. An album
  that chorus itself named after a lone song is never sent.
- LRCLIB takes only a length within 2 seconds, and a video is often longer than the record. So its search is asked last:
  of a song with the same artist, title and version, at most 30 seconds longer or shorter, the words are taken without
  their times.
- A song without a known length isn't asked about.
- An answer stands for 30 days, "not found" too. A failure is not an answer and is tried again.
- When LRCLIB says "wait", chorus waits.

**Genius** (`chorus_providers::genius`) comes last: only on demand, and only for a song with no words at all when LRCLIB
has none or can't answer.

- Its robots rules leave the song pages open and close its search and its API, so chorus uses neither. The address
  follows from the artist and the title. When the whole title has no page, the title without a note such as "(Live)" or
  "Remastered" is tried, then without its album's name, then the first of several artists.
- With an access token of your own (`--genius-token-file`, free at genius.com/api-clients), what the address didn't find is
  searched for at api.genius.com, Genius's interface for programs. That finds names in other scripts too.
- Web search engines are not used: Google, Bing, Brave, Mojeek and Qwant forbid programs in their robots rules, and
  DuckDuckGo asked for proof of a person at the second question (2026-12-24).
- The page must name the same artist and title, or it isn't read.
- One page every two seconds at most, under chorus's own name. When Genius refuses, it is left alone for an hour.
- The words have no times. Names of parts such as "[Chorus]" are left out. LRCLIB is still asked again after 30 days, and
  a timed version it then has comes first.
- Without a token, names without Latin letters aren't found, as Genius writes those addresses in its own way.

The fetch route answers `outcome` and `lyrics`, the list after the call:

| `outcome` | Meaning |
|---|---|
| `found`, `instrumental`, `not_found` | LRCLIB was asked now |
| `has_synced`, `instrumental_files` | Not needed |
| `asked_recently` | The answer of the last 30 days stands |
| `not_playable` | There is no copy with a known length |
| `unavailable` | LRCLIB can't answer now; nothing is stored |
| `off` | Lookups are off |

The client is `chorus_providers::lrclib`. `chorus_services::lyrics_fetch` runs the passes through its `LyricsLookup`
trait, which another service would implement too.

## 9. Clients

- `LyricsStore` in the client core keeps every answer on the device, and fetches the words of every song kept for offline
  use. When the server can't be reached, it answers from there.
- It asks the server for a lookup once per song and session, when there is nothing timed.
- `current_line` tells which line to light up, with the version's offset and 200 ms ahead, so that a line lights as it
  starts to be sung.
- The desktop app's page uses the same store.
- How lyrics look and are operated is in [Web](WEB.md), [Android](ANDROID.md) and [Terminal](TUI.md).

## Limitations

- Musixmatch, NetEase and QQ Music are not supported [G-097].
