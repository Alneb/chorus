# Synced lyrics

**Status:** built in session 012 (2026-12-10): the LRC parser (`chorus_domain::lyrics`), the scan
of sidecar `.lrc` files and embedded lyrics tags into the `lyrics` table, the service area, the
native route, OpenSubsonic `getLyricsBySongId` + `getLyrics`, the LRCLIB provider, the
client-core method with its disk cache and its "which line is current" function, and the TUI's
Now playing view (§10).

**Why now:** lyrics are one of the owner's four "switch from tuna" features (library + queue +
MPRIS, cover art + accent, synced lyrics, the visualiser). The owner, session 012: "why are they
not [built], we have lrc files and tags already". Decided order: lyrics right after the services
refactor, the visualiser after them.

**Sources, in the owner's order (session 005):** embedded tags and `.lrc` files first, then
LRCLIB, then Musixmatch/Genius (unofficial APIs: last resort, behind the provider trait, each can
be turned off). The library stays **read-only**: chorus never writes lyrics into files or next to
them; whatever a provider finds goes into the database only.

## 1. What the owner's library holds (measured read-only, 2026-12-10)

The laptop's mirror of the library: 2,747 audio files.

| What | Count |
|---|---:|
| `.lrc` sidecars | 2,258 |
| …whose stem matches an audio file in the same folder (exact case) | 2,256 |
| …synced (`[mm:ss.xx]` stamps; every one in that two-decimal shape) | 1,995 |
| …plain text without stamps | 134 |
| …header-only, all of them exactly `[au: instrumental]` | 129 |
| Audio files with an embedded `LYRICS` tag (Vorbis comments, holding full LRC text) | 1,918 |
| …of which also have a sidecar | 1,918 |
| Audio files with a sidecar but no tag | 338 |
| Audio files with neither | 487 |

The sidecars carry the downloader's headers on 1,251 files: `[re:]`, `[ar:]`, `[al:]`, `[ti:]`,
`[au:]`, `[by:]` and `[length: 03:21]`. `length` is the dangerous one: its value is a time, so a
reader that only asks "does this look like numbers" makes the song's duration a lyric line at
3:21 (coldstore's lyrics module found this first). No file has a BOM, CRLF line ends, enhanced
word timing or several stamps on one line; the parser handles all of those anyway, because
LRCLIB and other people's files do. 75 Ogg files carry a Vorbis comment literally named `SYLT`
holding a path fragment (`Roses/[1991]`): junk from some tagger, not ID3 synchronised lyrics.
Two `.lrc` files have no audio file: one stem differs from its track's, one name ends in a
newline.

So: **2,256 of 2,747 files (82 %) get lyrics from the scan alone**, 129 of them as an
"instrumental" verdict; LRCLIB is asked about the remaining 487.

## 2. Prior art

| What | Licence | What we take | What we avoid |
|---|---|---|---|
| **tuna** (`src/lyrics.rs`, the owner's player) | owner's | the order sidecar → tag → LRCLIB; LRCLIB `/api/get` with the duration, falling back to `/api/search`; "current line" = the last line whose time ≤ position + 0.2 s; several stamps on one line become several lines | parsing into `f64` seconds; header lines turned into text; a fetch per play, uncached |
| **coldstore** (`backend/src/music/lyrics.rs`, ported from tuna) | owner's | a mandatory origin on every answer ("the UI says which source gave the text"); a header-only sidecar is a **verdict** (`[au: instrumental]` must not send the track to LRCLIB to paste someone's words over an instrumental); `[length: 3:21]` must not become a line; `hh:mm:ss` stamps | untimed lines appended after the timed ones (we keep them in place, see §4) |
| **LRC format** (de-facto; Wikipedia "LRC (file format)") | — | `[mm:ss.xx]` stamps with 1–3 fractional digits, `[mm:ss]`, several stamps per line, ID tags (`ar`, `ti`, `al`, `au`, `by`, `re`, `ve`, `length`, `#` comments), `[offset:+/-ms]` (positive = lyrics shown **sooner**), the enhanced/"A2" form with word stamps `<mm:ss.xx>` | — |
| **OpenSubsonic `songLyrics`** (spec) | — | the structured shape: per version `lang` (required; `und`/`xxx` when unknown), `synced`, `offset` (ms, positive = sooner), `line[]` with `start` (ms, omitted for unsynced) and `value`; v2's `kind` (`main`, `translation`, `pronunciation`); classic `getLyrics(artist, title)` → `{artist, title, value}` | the v2 `enhanced` cue lines (word timing with byte ranges) for now [G-093] |
| **Navidrome** (`LyricsPriority`) | GPL-3.0 | sidecars match the audio file's name with another extension; a configurable list of sources (default `.ttml,.yaml,.yml,.elrc,.lrc,.srt,.txt,embedded`) | `.yaml`/`.yml` sidecars |
| **Jellyfin** (lyrics providers, LrcParser) | GPL-2.0-only | inspiration only: lyrics as a provider plugin, LRCLIB as one provider | code (licence) |
| **LRCLIB** (`lrclib.net/docs.txt`) | API (data CC0-ish, see the site) | `/api/get?track_name&artist_name&album_name&duration` (duration in seconds, ±2 s), 404 `TrackNotFound`; `/api/search` (≤ 20 results); fields `instrumental`, `plainLyrics`, `syncedLyrics`; a User-Agent naming the client is **required**; ~90 requests/min per IP for an identified client; honour `Retry-After` on 429 | registration (`Lrclib-Api-Key`): not needed at one user's volume |
| **lofty 0.26** (already a dependency) | MIT/Apache-2.0 | native tag reads: Vorbis `LYRICS`/`UNSYNCEDLYRICS`, ID3v2 `USLT` (with language and description) and `SYLT` (parsed from its binary frame with `SynchronizedTextFrame::parse`), MP4 `©lyr`, APE `Lyrics` | lofty's generic `ItemKey::Lyrics` alone: it drops `UNSYNCEDLYRICS` in Vorbis and `SYLT` |

Credits are in `docs/CREDITS.md`.

## 3. The data model

Already in the schema (`lyrics`, SCHEMA-AUDIT's lyrics change): several versions per recording,
each with a `kind` (`original`, `translation`, `romanised`), a `sync` (`none`, `line`, `word`), a
`format` (`plain`, `lrc`, `enhanced_lrc`, `ttml`), a BCP 47 `language`, the `source` (`file`,
`embedded`, `lrclib`, `musixmatch`, `genius`, `netease`, `qq`, `user`), a `file_id` for the two
local sources, `offset_ms`, `fetched_at`, a public `uuid`, and the uniqueness rule
`(recording, source, kind, language, file)`: a rescan or refetch replaces a version instead of
adding one.

**What is stored:** the source's text, normalised (BOM dropped, CRLF → LF), not a parsed form.
The stored text is the evidence (what the file said), the parser can improve without a migration,
and parsing a few kilobytes per request costs microseconds. `sync` and `format` are derived from
the parse when the row is written, so a query can ask "which songs have synced lyrics" without
parsing.

**`offset_ms`** is an adjustment **on top of** the text: 0 from every source today. The text's own
`[offset:]` is applied by the parser, so it can never be applied twice. A person's own
timing and choice [G-034] are kept apart (`lyrics_say`, one row per user, recording, source, kind and language,
so a rescan or a new look-up doesn't lose them): the lines come sooner or later, by a minute at most,
and one version stands first. An offset per copy isn't kept: a nudge is of the song's words, whichever
copy plays.

**Instrumental:** a version with no lyric lines whose only content says "instrumental" (the
owner's 129 `[au: instrumental]` files; LRCLIB's `instrumental: true`) is stored as a version
like any other and parses to `Lyrics::Instrumental`. It counts as "this song has lyrics
information", so LRCLIB is not asked, and clients show nothing (the owner wants blank space, not
"no lyrics" boxes).

### The domain type (`chorus_domain::lyrics`)

```text
Lyrics = Synced(Synced)        // ≥ 1 line, sorted by time; each line's words sorted too
       | Plain(Plain)          // ≥ 1 non-blank line; blank lines kept as stanza breaks
       | Instrumental
Line   = { at: Position, text, words: Vec<Word> }   // words empty unless word-synced
Word   = { at: Position, text }
```

Every invariant is a constructor's job (the fields are private): `Synced::new` sorts its lines
(stably, so lines sharing a stamp keep the file's order) and refuses an empty list; word times
are made non-decreasing. A `Lyrics` can only be built by the parser or these constructors, so a
client never meets an unsorted or empty set. `Synced::line_at(position)` answers "which line is
current" by binary search; the client adds the version's offset and a small lead.

`Version` is what the scan and the providers hand the store: the normalised text plus what the
parse found (`sync`, `format`, `language`), built only by `Version::from_text` (None when the text
holds nothing usable), so a row's `sync` can never disagree with its body.

## 4. Parsing rules (LRC and plain text)

One parser for every source; a text without stamps comes back as plain lyrics.

- **Line ends:** `\n`, `\r\n` and lone `\r`; a leading BOM is dropped.
- **Stamps** at the start of a line, any number of them: `[mm:ss]`, `[mm:ss.f]`, `[mm:ss.ff]`,
  `[mm:ss.fff]` (tenths, hundredths, milliseconds), `[mm:ss:ff]` (a colon before the hundredths,
  seen in the wild) and `[h:mm:ss.ff]` (a dot in the last field tells it from the previous form).
  Minutes may exceed 59. Each stamp makes its own line with the same text (a chorus sung twice).
- **Headers:** a line that is exactly one `[key:value]` with an alphabetic key (`ar`, `ti`,
  `length`, `offset`, `la`, …, or `#` for a comment) is metadata, never a lyric line, even when
  the value looks like a time. `[offset:±ms]` shifts every stamp (positive = sooner); `[la:]` /
  `[lang:]` gives the language when it is a valid language tag.
- **Enhanced LRC (word sync):** `<mm:ss.xx>` stamps inside a line split it into words; the line's
  text is the words joined. A line with word stamps but no line stamp takes its first word's time.
- **Anything else is text:** `[Chorus]`, an unclosed `[`, a stray `<`: kept verbatim. Only
  header lines and blank lines inside a synced text are left out; no lyric text is ever dropped.
- **Untimed text in a synced file** (a credit line, "Lyrics by …") takes the time of the line
  before it, so it shows in place; before the first stamp it takes 0.
- **Empty timed lines** (`[01:02.00]` alone) are kept: they mark an instrumental break, and the
  current line goes blank there.
- **Instrumental:** no lyric line, and every header value or text line that is left says
  "instrumental" (case, brackets and punctuation ignored).

## 5. Scan behaviour

The scanner stays read-only. Lyrics come in two ways, both during the normal scan:

1. **Embedded**, while reading an audio file's tags (stage 3, `read`): the native tag read that
   fills `file_tags` also collects lyrics fields (keys matched by shape, case-insensitively:
   `LYRICS`, `UNSYNCEDLYRICS`, `UNSYNCED LYRICS`, `LYRICS-<lang>`/`LYRICS:<lang>`,
   ID3 `USLT` (its language field when it is a real one, not `xxx`/`und`), ID3 `SYLT` in
   milliseconds or, in an MP3, in MPEG frames [G-095], MP4 `©lyr`, APE
   `Lyrics`; also ID3 `TXXX` whose description is one of those names). On a re-read the file's
   embedded versions are replaced; a file whose tags no longer hold lyrics loses them. Several
   texts of one kind and language in one file (a `LYRICS` with LRC and an `UNSYNCEDLYRICS` with
   plain text) are one slot of the unique index: the best one (synced over plain) is kept. They follow the audio file: a missing file's versions are hidden by the
   read query (its `file.missing_since`), and come back with it.
2. **Sidecar `.lrc` files** are walked like audio files: each is a `file` row of kind `lyrics`
   with its own size + mtime fingerprint, so a changed `.lrc` is re-read even when its song is
   not. A new stage, `lyrics`, runs after `read` (so a song and its new sidecar can arrive in one
   scan) and reads the sidecars that are new or changed **or whose song was re-read** (a retag
   can move the song to another recording; the sidecar follows it). It logs under its own name
   (`stage = "lyrics"`); the curation API's progress shows it as part of `read` (no new
   `ScanStage` value, so the wire enum and the web client are unchanged). A sidecar that is not
   UTF-8 is decoded lossily with a log line, never dropped.

**Sidecar formats** [G-094]: `.lrc` and `.elrc` (word stamps), plain `.txt`, `SubRip` `.srt` and TTML
`.ttml`. The last two are turned into LRC when they are read (`chorus_domain::lyrics_file`), so the
store, the API and the clients know one timed format: each cue or `<p>` is a line, a TTML's timed
`<span>`s are its words, `xml:lang` its language, and translations or romanisations inside a
line are left out. The end times are dropped (LRC has none).

**Sidecar matching:** same folder, same stem, one of those extensions in any case, and the stem compared
case-insensitively (`Song.LRC` beside `song.flac`). `song.<lang>.lrc` (`song.es.lrc`,
`song.ja-Latn.lrc`) is a version in that language: a **translation** when a bare `song.lrc` also
exists, else the original; a `Latn` script subtag on a non-Latin language makes it
**romanised**. A sidecar matching no song keeps its `file` row (so it is not re-read every scan)
and is logged; a sidecar matching several songs (`song.flac` and `song.opus` side by side)
attaches to each.

**Removal:** a completed walk deletes the `file` rows of sidecars it did not see, and their
versions with them (`ON DELETE CASCADE`), before marking missing audio files. A sidecar that
returns is new again and is read. Audio counts (`ScanCounts`, the library totals, a library
directory's file count) count audio files only.

## 6. Precedence (which version is shown first)

One pure function, `chorus_domain::lyrics::precedence`, orders a recording's versions; every
adapter shows them in that order. Key, most significant first:

1. **kind:** original, then romanised, then translation (the original is what is sung);
2. **timing:** word-synced, line-synced, plain, instrumental (a synced version is the one a
   player can follow; tuna and coldstore both preferred synced);
3. **source:** `user` (a person's choice beats every file), `file` (the owner's own sidecar),
   `embedded`, `lrclib`, `musixmatch`, `genius`, `netease`, `qq`;
4. the newest `fetched_at`, then the id (a total order: the answer never flickers).

Two versions with the same text (the owner's 1,918 files hold the same LRC in the tag and the
sidecar) are both kept in the database, but the read path shows the text once, under the better
source (the sidecar).

**Which sources run:** the local ones on every scan. LRCLIB runs only for recordings with **no**
version at all (an instrumental verdict counts as one), so a provider never overrides the files;
that is the owner's order applied as a gate, not only as a sort.

## 7. API

- **Native:** `GET /api/library/recordings/{id}/lyrics`, scope `library` (like every library
  read), hidden rows per the caller's setting, a merged-away id answers 308 like the other
  recording routes. Answer: `LyricsList { recording, versions: [LyricsDto] }`, best first. A
  `LyricsDto` holds `id` (the version's uuid), `kind`, `source`, `language`, `offset_ms`, and
  `content`, a tagged union: `{ "type": "synced", "lines": [{ "at_ms", "text", "words"? }] }`,
  `{ "type": "plain", "lines": [..] }` or `{ "type": "instrumental" }`. No versions → an empty
  list, not a 404 (the recording exists; it has no lyrics yet).
- **OpenSubsonic:** `getLyricsBySongId?id=` (the `songLyrics` extension, versions 1 and 2)
  answers `lyricsList.structuredLyrics[]` from the same service and order: `lang` (`und` when
  unknown), `synced`, `offset`, `line[{start?, value}]`, `displayArtist`/`displayTitle`. An
  instrumental version is left out (Subsonic has no way to say it; an empty list says the same to
  a player). Classic `getLyrics?artist=&title=` answers the best version of the best-ranked song
  (chorus-search) whose title and artist match (case-insensitively), as plain text; an empty `lyrics` element when
  none. With `enhanced=true` (version 2) each version says its `kind` (`main`, `translation`,
  `pronunciation`) and word-synced lines carry their words' times (`cueLine`); without it, as the extension
  says, only the words as sung are listed, or what there is when nobody has those.
- **A person's word on them:** `PUT` on the same path, scope `playlists`: `{ version, offset_ms, first }`;
  the caller's lists then carry their timing and have the chosen version first (`first: true`), over
  Subsonic and Jellyfin too.
- **A person's own words** [G-093]: `PUT …/lyrics/own`, scope `playlists`: `{ text }`, plain or LRC, 100 kB at
  most; without `text` they are taken back. Kept apart from the scan's and the providers' (`lyrics_own`, one text per
  user and recording), so nothing replaces them and nobody else is shown them. They are a version like any other
  (source `user`) that stands first until its writer chooses another, over Subsonic and Jellyfin too. The web's
  lyrics panel starts from the version shown, so a wrong word is corrected where it stands.
- A version can't be hidden: choosing another one does what is wanted of it.

## 8. Providers

`chorus-providers::lyrics` defines the `LyricsSource` trait (one method: look up by artist,
title, album, duration → `Found(texts) | Instrumental | NotFound`, errors classified with
`retry`). The first source is **LRCLIB**:

- **On by default** (like MusicBrainz lookups, owner Q17), turned off with
  `chorusd serve --lrclib false` (`CHORUS_LRCLIB=false`); `--lrclib-url`, `--lrclib-interval-ms`
  and `--lrclib-sweep-secs` beside it. All of them can stand in the settings file
  ([DEPLOY](../DEPLOY.md)), and the server setting `lyrics_lookup` (Server → Settings, on by default) stops new lookups without a restart [G-096]. Each future source (Musixmatch, Genius) gets its own
  switch [G-097].
- A background sweep in `chorusd` (like the MusicBrainz sweep): recordings with a present copy,
  **no synced version and no instrumental verdict** (so a song with only plain lyrics, e.g. a
  `.txt` sidecar, still gets LRCLIB's synced text; the file's text is kept), and no LRCLIB
  attempt in the last 30 days; songs with no lyrics at all first, then plain-only ones, a small
  batch per pass [G-220].
- **On demand** [G-220]: `POST /api/library/recordings/{id}/lyrics/fetch` (scope `library`,
  operation `fetch_recording_lyrics`) asks LRCLIB about one song now, through the **same**
  rate-limited client as the sweep (one `Arc<LrclibLookup>` in `chorusd`, behind the API port
  `chorus_api::ports::LyricsFetch`), so on-demand calls and the sweep share the one-per-second
  gate and the `Retry-After` pause. The answer is `LyricsFetchResult { outcome, lyrics }`;
  `outcome` says what happened: `found`, `instrumental`, `not_found` (asked now),
  `has_synced`, `instrumental_files`, `asked_recently` (not asked: the gate or a stored answer
  under 30 days old stands), `not_playable` (no present copy with a duration), `unavailable`
  (network or rate limit; nothing stored, ask again later), `off` (`--lrclib false`). `lyrics`
  is the recording's list after the call, so the client needs no second read. The gate is the
  sweep's, checked exactly by parsing the stored versions (`lyrics_fetch::lookup_now`).
  client-core's `LyricsStore::load` calls it once per song per session when the list has no
  synced version and no instrumental verdict (`needs_look`). The server makes every internet
  call and holds every key; clients only talk to the server (owner, 2026-12-11).
- `GET /api/get` with artist (the credit as printed), title, album and the duration in whole
  seconds; nothing else (no search fallback: a search can return another take, and a wrong
  lyric is worse than none).
- **Rate:** one request at a time, at most one per second (LRCLIB asks for 200–500 ms between
  requests and allows ~90/min to an identified client). A 429 or 503 pauses the source for its
  `Retry-After` (capped at an hour), the MusicBrainz rule.
- **User-Agent:** `chorus/<version> (https://github.com/Alneb/chorus)`: the project, never the
  owner.
- **Cache:** each answer is a `lyrics_lookup` row (recording, source, outcome `found` /
  `instrumental` / `not_found`, at), asked again after 30 days; a found answer is a `lyrics`
  row with `source = 'lrclib'` (synced and plain share one slot: the synced text wins), an
  instrumental one a version holding `[au: instrumental]`, so the read path treats it like the
  owner's instrumental sidecars. Errors are logged with their class, never swallowed: a
  transient failure is asked again on the next pass, a rate limit or an auth refusal ends the
  pass, and a permanent one (LRCLIB refusing the request itself) is kept as `not_found`, so it
  is not re-sent every ten minutes. A song without a duration is not asked (LRCLIB matches on
  it) and takes no place in a pass: 60 of them had once filled every one. Owned songs come first.
- **Code:** `chorus_providers::lrclib` (the client), `chorus_services::lyrics_fetch` (the
  `LyricsLookup` seam and the sweep, tested with a fake), `chorus_server::lyrics` (flags, the
  adapter, the background task stopped with the server).

## 9. Clients

- **client-core:** `Api::recording_lyrics` is an **online** read (CLIENT-CORE's offline plan
  table); `lyrics::LyricsStore` (on `Session` as `lyrics`) writes each answer to
  `<mirror dir>/lyrics/<recording>.json` and answers from it when the server can't be reached,
  so a song heard online shows its lyrics offline later. The words of every song kept on the device are
  fetched with it (`bring`), also of songs kept before 0.0.10; the app's page reads and fills the same store
  through its bridge. The files are a few kilobytes each
  (the whole library is about 10 MB), so there is no budget or pruning yet.
  `chorus_client_core::lyrics::current_line(&Lyrics, offset, position)` is the pure "which line
  now" function (the domain's binary search plus the version's offset and a 200 ms lead, tuna's
  feel).
- **TUI:** the Now playing lyrics area, see §10.

## 10. The TUI view

Built (session 012; the follow rules in [TUI.md](TUI.md) §"Synced lyrics on Now playing"). The
lyrics area's height comes from the screen alone, so nothing moves when lyrics arrive. Synced:
the sung line on the area's middle row in the accent, the lines around it dim, the text moving up
one row per line; plain lyrics slide from top to bottom with the song's progress; instrumental,
none, loading and unreadable stay blank. The lyrics keys (scrub, select, copy: tuna's `↑↓`, `Enter`, `v`, `y`) are G-091.

## 11. Gaps

- [G-093] hiding a version or adding a user's own.
- [G-097] Musixmatch and Genius providers (unofficial APIs, last resort, each with its own
  switch), NetEase/QQ word-synced lyrics.


## Owner requests after trying the TUI (2026-12-11)
- **Plain `.txt` sidecars are read** (built, session 013): YouTube Music downloaders save lyrics as
  `song.txt` (86 in the owner's library, none with an `.lrc` beside it); a `.txt` naming no
  song is ignored quietly [G-094].
- **On-demand lookup** [G-220, built: §8]: the sweep reached a song with exact, synced LRCLIB lyrics only
  after hundreds of others, so the client asks the server to look a song up when it shows one
  without synced lyrics; the server keeps every key and makes every call (owner: "the clients
  don't directly contact the internet except for the server"). The sweep's gate becomes "no
  synced version and no instrumental verdict", so a plain file still gets LRCLIB's synced
  version (the file's text is kept).
- **Clickable, keyboard-driven lyrics in the TUI** [G-221, built in session 017]: on Now playing
  the list keys (`j`/`k`, arrows, `gg`/`G`, the wheel) pick a line, starting from the sung one, and
  the text stays on it instead of following the song. Enter, or a tap on any line, plays from it
  (`lyrics::line_start`, the inverse of `current_line`, so the line that lights is the one
  picked, lead and offset included). Esc, playing from a line, or the next song follows again. Lyrics
  without times can be scrolled the same way, but have nothing to seek to.
