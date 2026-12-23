# One UI for the browser, the desktop and the phone

_Approved by the owner on 2026-12-12. Replaces the parts of [DESIGN-UI](DESIGN-UI.md) it contradicts, and the Android part of [ADR 0007](../adr/0007-client-core.md) for the first phone app. Status per part: [GAPS](../GAPS.md)._

## 1. What was decided

| Topic | Decision |
|---|---|
| Look | The mockup "Listening room", solid colours, five themes: [STYLE](STYLE.md). Chosen on clickable mockups (`docs/design/mockups/`). Not Material, not Atlas's styles |
| Layout | Several layouts, independent of the style. References: Spotify desktop (three panes), Apple Music (wide) |
| First page | Home with shelves, discovery included (G-314) |
| Sound | The browser plays in the page. Desktop and phone always play through `chorus-client-core` |
| Phone | A Tauri app with a native Android service first; a fully native Android app later |
| Kept offline | Options per device, with a size limit: chosen playlists and albums, recently played, loved songs, everything |
| Client parity | A report; it never fails the build |
| Order | Daily listening first, then scrobbles, curation, administration |

## 2. Shape

```
            Svelte screens (one codebase, web/)
                 |  typed API      |  Player interface
      browser ---+--- desktop / phone
         |                  |
   HTTP to chorusd    Tauri commands + channels
   <audio> in page    chorus-client-core: mirror, outbox,
                      offline files, player, Connect
```

### 2.1 One typed API, two transports
Screens call the generated client (`web/src/lib/api/client.ts`). In the browser it sends HTTP. In the Tauri apps the same call becomes `(operationId, parameters, body)` for the crate `chorus-client-bridge` [G-337], so a screen never knows where it runs.

The bridge holds one exhaustive table over the OpenAPI operations. A new operation without a row fails a test, like the mirror's parity test does today.

| Kind | Answered by | Offline |
|---|---|---|
| local | the mirror, through `Reads` (the `MIRRORED` list of `tests/it/parity.rs`) | yes |
| queued | the outbox: shown at once, sent later | yes |
| forwarded | the server | says it needs the server |
| browser only | nothing; the reason is in the table (administration, account pages) | no |

### 2.2 The Player interface
Commands in, snapshots out; screens draw snapshots and never keep a queue.

- **Tauri:** the existing `Session`, its `Command`s and `Streams`, over Tauri channels.
- **Browser** [G-338]: the server's queue is the only queue. Two `<audio>` elements (the second preloads), Web Audio for levelling, Media Session for media keys, plays sent as play events.

### 2.3 Shared rules, not copies
Desktop and phone run client-core, so they use its rules directly: sorting, formats, queue sections, the current lyric line, the cover's accent. The browser has its own small copy in TypeScript, `web/src/lib/view.ts` [G-339]: the orders of each list with their names, sorting, the lyric line, clocks.

Neither copy can drift alone: both are tested against `crates/chorus-client-core/tests/view-examples.json` (Rust in `tests/it/view_examples.rs`, TypeScript with `npm test`, a stage of the gate). A changed rule starts there.

**WebAssembly was built and dropped (owner's doubt, 2026-12-12) [G-339].** client-core's rules compiled for the browser worked and were within the planned limit of 300 kB, but the gain didn't pay for it: 139 kB with gzip, more than the whole interface (94 kB), for about a hundred lines of rules; a Rust toolchain to build the pages; two more crates; and `wasm-unsafe-eval` in the content security policy.

### 2.4 Covers and serving
- In the apps, covers come from the core's cache through a Tauri protocol, so they work offline (G-026).
- `chorusd` serves the built UI (G-231) with a strict content security policy.

## 3. Build order

| Part | Contents | Gaps |
|---|---|---|
| W1 Base | tokens, layouts, routes, transports, virtual lists, keyboard, command palette, served by chorusd | G-231, G-101, G-342 |
| W2 Listening | Home, player, queue, library, album, artist and song pages, search, playlists, Discover, lyrics, loves, ratings, sorting | G-200 to G-203, G-155, G-140, G-187 |
| W3 Desktop | Tauri on Linux: the bridge, offline options, tray, media keys, sign-in | G-337, G-340, G-026, G-071 |
| W4 Phone | Tauri on Android: phone layout, foreground service, lock screen, downloads on Wi-Fi | G-341, G-073 |
| W5 Scrobbles | history, link fixing, accounts, statistics | G-086, G-050 |
| W6 Curation | inbox, edits, merges, sources, tag editor | G-204, G-199, G-305 |
| W7 Administration (browser) | users, folders, jobs, settings | G-206, G-092, G-096, G-131, G-205 |

**The order changed (owner, 2026-12-13): the web UI is finished first**, then the phone. The Android test app is written and parked in `apps/phone-test` [G-341]. In the emulator (Android 15) it compiled the core unchanged and played through five minutes of forced deep sleep without losing sound, while Android woke the page once a minute. Removing the app from the recent ones ended the music, since Tauri quits with its last window; a fix is written and not tried yet. The hour on a real phone has not been done.

**Main risk, tested before W2:** Android suspends a Tauri app's web view in the background (why ADR 0007 rejected Tauri mobile). The sound must not depend on the web view: a foreground service holds the process and the core plays. The test is a minimal app that plays for an hour with the screen off. If Android stops it, the phone decision goes back to the owner.

### Where it stands (2026-12-12)
- **Built, part of W1:** tokens and five themes, three layouts (panes, wide, phone), routes, the `Player` interface (`web/src/lib/player/types.ts`), the browser's player, lists that draw only what is on screen, keyboard shortcuts, chorusd serving the pages.
- **Also built from W1:** the command palette (Ctrl+K: what the player and pages can do, and the library's songs, albums and artists) and the menus, both on [Bits UI](https://bits-ui.com) (MIT, written for Svelte 5; Melt UI gives only the raw parts, and nothing else had both a menu and a palette). The page went from 50 to 93 kB with gzip. Menus don't lock the page behind them (`preventScroll={false}`): with the lock, a menu closed with Escape left the page dead to clicks.
- **Missing from W1:** the second transport, which comes with the bridge [G-337].
- **Built ahead of the order, from W2:** first versions of Home, the library, album, artist and playlist pages, Search, History and Settings. They were written before the base was finished; the owner asked to return to this plan, so the base and the Android test come next.
- **The shared rules** [G-339] are in TypeScript, tested with client-core's examples (§2.3). The need was real: the two copies had already drifted (a lyric line lit 150 ms early in the browser, 200 ms elsewhere; the clock rounded up in one and down in the other).
- **Sorting on a playlist's page**, with the orders and names of the terminal's `O` menu; the songs play in the order shown.
- **Playlists can be made and changed** [G-202]: create, rename, copy, delete (asked first), add songs from any menu, reorder by dragging (one song or all that are picked; on a phone "Select" in a song's menu gives the rows handles), copy and paste songs between lists (Ctrl+C, Ctrl+X, Ctrl+V, or the menus), drop songs from another list at their place, remove. Adding and removing offer "Undo" at once, and the playlist's menu takes back any of its last ten edits. Dragging works only in the playlist's own order, since a place in a sorted list means nothing.
- **Sound** [G-114, G-125, G-255]: Settings, Playing: loudness, crossfade, the equaliser’s presets and the speed (the browser keeps the pitch), the same choices and curves as the apps' engine (`player/effects.ts`). Kept in the browser. The crossfade uses the deck's two audio elements: the next song starts early over the end of this one, equally strong together; never between songs that follow each other on an album, in a song shorter than three crossfades, or when the sleep timer waits for the song's end. An iPhone's browser doesn't let a page set loudness, so there it is off. The equaliser's Web Audio filters are made only once a preset is chosen.
- **Home** [G-116]: "Back to these" (the last albums played), the week, "Most played" of the last 30 days with how often and a button that plays its songs, "Not heard for a while" (favourites nobody put on for half a year), newly added, picked at random. The counts come from the server (52 ms over 110,000 listens, 5 ms for a month). Shelves from outside (ListenBrainz weeklies, releases) come with [G-314].
- **Marks** [G-203]: love, rate and keep out of shuffle a song, album or artist, hate a song; "What you loved and rated" (from History) lists every change with its undo. An album's marks are on its release group, whichever edition is open.
- **A page per song** [G-200]: who made it, the albums it is on, and the files and streams it can play from, where the user can settle on one. An album's page lists its other editions; an artist's page has the portrait, the text with its source and licence, albums by kind, and related artists.
- **Sharing, folders, matching** [G-202]: a missing song of a playlist can be looked up at the stream sources or matched to a song of the library by hand.
- **The queue** [G-155]: as long as the list it came from; only the rows in sight exist. Every song to come has a handle that moves it anywhere, with a finger or a mouse; picked ones go together. Songs can be picked, copied, pasted and taken out. A moved row stays where it was put while the player confirms it. How to shuffle is on a right click of the shuffle button and in Settings.
- **The phone's player** (owner, 2026-12-16): the queue, the words and the facts open as a sheet over it, at `/now/more`, so Android's Back closes the sheet first. Swipe down closes the player or the sheet, up opens the queue, aside on the cover or the small player is the next or the last song, and a song row swiped right joins the queue.
- **Settings**: sound quality for the apps, hidden songs, apps and their passwords, the account's password, signing out everywhere, the library's totals.
- **Genres** [G-200]: a page of all, and one per genre with its albums, songs and a mix.
- **History in four parts** [G-086]: what was played (a listen can be deleted, also at the services that allow it), statistics, loved and rated, and unknown songs: texts without a song, linked by choosing one, and doubtful links to confirm. An unlinked listen still counts in the statistics.
- **Scrobbling in Settings** [G-050]: accounts and importing a history. The answer to an import comes before the files are read, so the page asks for the progress until it is done.
- **Tidy up** [G-204, G-305 part], for those who may correct the library: the open questions, those that are alike together with one answer for all, each with both sides (picture, play, album, year, length) and keys Y, N, L, 1, 2 ([REFACTOR-identification](../history/REFACTOR-identification.md) §3), every change with its undo, how a line of artists is read. "Correct it…" in a song's, album's or artist's menu opens one page with its details, editions or songs, merging with its double, splitting, and what each source says.
- **Server** [G-206], for administrators: music folders and scans (progress over the event socket), people, the server's settings with undo, stream sources and their updates, background work, everybody's apps.
- **Quiet reloads:** a page asks again for what changed and shows what it has meanwhile. The server's
  own background work (loudness, lyrics) changes songs for hours, so it counts at most every half
  minute, and never reloads a form somebody is typing in. "Picked at random" stays as picked.
- **Albums are listed once**, whatever their editions: the default edition stands for them, and the
  album's page leads to the others. Subsonic still lists each edition, since it knows none.
- **Playlist folders** are a tree in the side bar, and places of their own on the Playlists page.
- **Which copy plays** [G-203]: a rule for everything in Settings, with another for the apps on mobile data (a browser can't tell which network it is on); for an artist or album from its menu.
- **Two API types with one name** gave the pages the wrong list of sound qualities (the later one won in `openapi.json`). `schema_names_are_unique` now fails on that.
- **Compressed files:** the build leaves a `.gz` beside each script and stylesheet and chorusd sends it (94 kB instead of 295 kB).
- **openapi-fetch stays at 0.15.2:** 0.17's `Readable<T>` rewrites the response types and mangles the branded ids.

## 4. The client parity report [G-343]
- The matrix in [CAPABILITIES](CAPABILITIES.md) gets the columns Browser, Desktop and Phone instead of Web.
- A feature has one scenario ("love a song", "reorder a playlist offline"), tagged with its row and run on every client that can: Playwright (browser), `tauri-driver` (desktop), the emulator (phone), render tests (TUI).
- It writes `docs/PARITY.md`: per feature and client, *tested*, *built but untested*, *missing* or *not applicable (why)*, and what changed since the last run.
- It never fails the build. The existing checks still do: names in the matrix exist, API and mirror agree.

## 5. The look: how it was chosen
`python3 docs/design/mockups/src/build.py` builds one page per style from a shared app with invented records.

| Mockup | Owner's answer |
|---|---|
| Record sleeve, grown-up terminal | "the ones I hate the least" |
| Hi-fi equipment, gig poster | not chosen |
| all four | "why are they so square?" |
| Soft sleeve, first version (sleeve + terminal, soft corners) | "getting better"; not the colours; the style can still improve |
| Soft sleeve, second version (six palettes, waveform position bar, the record leaving its sleeve) | "citrus and ink are nice, but it needs something more than a change of colour" |
| Record crate (spines, the queue as a tape, gatefold albums, home in sentences, menu on top) | rejected: too big and loud, and none of its four ideas |
| Listening room, first version (Soft sleeve's three panes; light from the cover, thin lines, serif titles, play counts, charts, song details, a small drawing; themes Lamplight, Rosewood, Moss, Citrus, Ink) | "too light now"; the layout "is not bad"; the side bar's options are confusing; the drawing needs work and the phone something completely different; not sure they really like it |
| Listening room, second version (darker, heavier, plain or book titles, a side bar of real places, the phone designed on its own) | "i don't like the depth of the playbar": now one flat row on the same level as the panels, no shadows; then "a bit better, it's too thin now", and the problem is the gradient in the background: solid colours by default (the glow is a switch), a taller bar; "i want the controls and the visualizer in different lines": controls above, waveform below; "improve that bottom bar a bit": three groups (song, format and heart; controls over waveform; lyrics, next songs, device and volume); then **chosen**: "okay, we can work with this" |

**What the owner asked for after the crate:** the calm layout of Soft sleeve with atmosphere, finer detail and more information; illustration only with care; a warm and cosy mood; several themes. "The drawing can be polarising": illustration is an option, off by default, and every screen must look finished without it.

The waveform needs data no client has yet: peaks per song, measured on the server beside loudness [G-344].


## 6. Names, sources, sorting and the phone (owner feedback, 2026-12-14)

The owner's web notes of 2026-12-14 (items 1, 4, 5, 6, 11 and 12), as built; the long story, the prior
art and the choices are in [REFACTOR-phone-ui.md](../history/REFACTOR-phone-ui.md).

- **Every name goes to its page** (item 6): `lib/ui/links.ts` (`songTo`, `artistTo`, `albumTo`) and
  `To.svelte` (a real link, or words when there is nowhere to go), with `SongNames.svelte` for the
  two-line "title / artist · album". Song rows, the queue, the player bar, the Now page and panel,
  Home, History, album cards and stream rows use them. A click on a link inside a row never also
  plays or picks the row (`onLink`).
- **Where a song plays from** (item 5): `Source.svelte`, a disc for a file in the library (the mark b16c6d41 gave the format cell), the
  stream mark in the accent colour for a stream, beside `formatFrom` (which names the service). It reads the track's
  `streamed`, so it shows the copy that plays by default; a row of the history shows what sounded then
  (`ListenDto.played_from`, from the play's copy). That a song has both a file and a stream is on its page only: the rows' `TrackDto` doesn't say it [G-396].
- **One sort control** (item 12): `SortBy.svelte` over `sorting.svelte.ts`, remembered per view (each playlist its own)
  in this browser. Album, playlist, artist, search, loved and history lists sort on the client;
  each list's orders and names are client-core's (`ListKind`) [G-392]. Plays and stars are orders too
  (`songKeys`: plays are read when a list is first sorted by them) [G-393]. The server-paged library lists
  and History in another order than time are sorted by the server, over everything there is [G-394, G-399]; an
  album with songs that aren't here keeps them in the chosen order and plays in it [G-395].
- **Page headers in one order** (item 4): `PageHead` takes `acts` (Play, Shuffle, love, keep here,
  "···") and `views` (only yours, sort), the views apart on the right, on their own line on a phone.
- **History** (item 1): what plays now on top (on which device, since when, its cover and links
  when it is the player's own song), then rows with time, cover, linked names, source, length,
  undelivered scrobbles and a menu. A skipped one says so; the time's tooltip names the device and how
  much was heard [G-390] [G-391].
- **The phone** (item 11): the menu is a bottom sheet with its subject's name; touch targets are
  44 px; the Now page fills the screen with a close bar, the song's menu and a "Playing on"
  button; the mini player has a device button, and says "Playing on …" in the accent colour when
  another device plays. Moving playback back to the phone works by the rules of [CONNECT](CONNECT.md) [G-398] and swipes are there [G-397].
